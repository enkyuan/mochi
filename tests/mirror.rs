use axum::{Router, extract::Query, http::HeaderMap, routing::get};
use std::collections::{BTreeSet, HashMap};
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mirror_preserves_html_rsc_and_every_answer_of_an_asset_path() {
    const HTML: &str = r#"<h1>Acme</h1><script>self.__next_f.push([1,"0:null\n"])</script><img src="/image.svg?v=1"><img src="/image.svg?v=2">"#;
    let app = Router::new()
        .route(
            "/",
            get(|headers: HeaderMap| async move {
                if headers.get("RSC").is_some_and(|v| v == "1") {
                    ([("content-type", "text/x-component")], "0:null\n")
                } else {
                    ([("content-type", "text/html")], HTML)
                }
            }),
        )
        .route(
            "/image.svg",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                q.get("v").cloned().unwrap_or_default()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let report = tokio::task::spawn_blocking(move || {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let report = mochi::mirror::mirror(&client, &[base], BTreeSet::new(), &root).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("index.html")).unwrap(),
            HTML
        );
        assert_eq!(
            std::fs::read_to_string(root.join("index.rsc")).unwrap(),
            "0:null\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("image.svg")).unwrap(),
            "1"
        );
        report
    })
    .await
    .unwrap();
    assert_eq!(report.saved_pages, 1);
    assert_eq!(report.assets_fetched, 2);
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    server.abort();
    for (query, body) in [("?v=1", "1"), ("?v=2", "2"), ("?v=3", "1"), ("", "1")] {
        let (status, _, got) = served(tmp.path(), &format!("/image.svg{query}")).await;
        assert_eq!((status, got.as_str()), (200, body), "{query}");
    }
}

/// Status, content type and body the preview server answers for `path`.
async fn served(site: &std::path::Path, path: &str) -> (u16, String, String) {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let request = axum::http::Request::builder()
        .uri(path)
        .body(axum::body::Body::empty())
        .unwrap();
    let response = mochi::serve::router(site.to_path_buf())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status().as_u16();
    let kind = response.headers().get("content-type");
    let kind = kind.map_or(String::new(), |v| v.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, kind, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_service_gives_one_file_per_picture_and_size() {
    const HTML: &str = r#"<img src="/_image?href=%2Fa.png&amp;w=900"><img src="/_image?href=%2Fb.png&amp;w=900" srcset="/_image?href=%2Fb.png&amp;w=900 1x, /_image?href=%2Fb.png&amp;w=1800 2x"><img src="/avatar/7"><img src="data:image/svg+xml,%3Csvg filter='url(%23noise)'%3E">"#;
    let app = Router::new()
        .route("/", get(|| async { axum::response::Html(HTML) }))
        .route(
            "/avatar/7",
            get(|| async { ([("content-type", "image/png")], "seven") }),
        )
        .route(
            "/_image",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                (
                    [("content-type", "image/webp")],
                    format!("{} at {}", q["href"], q["w"]),
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let report = tokio::task::spawn_blocking(move || {
        let client = reqwest::blocking::Client::new();
        mochi::mirror::mirror(&client, &[base], BTreeSet::new(), &root).unwrap()
    })
    .await
    .unwrap();
    server.abort();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let webp = |href: &str, w: u32| (200, "image/webp".to_owned(), format!("{href} at {w}"));
    let missing = (404, String::new(), String::new());
    // An edit of the site's text leaves the addresses alone.
    let edit = mochi::edit::Replacer::new("image", "picture", true, false).unwrap();
    mochi::edit::replace(tmp.path(), &edit).unwrap();
    for (path, want) in [
        ("/_image?href=%2Fa.png&w=900", webp("/a.png", 900)),
        ("/_image?href=%2Fb.png&w=900", webp("/b.png", 900)),
        ("/_image?href=%2Fb.png&w=1800", webp("/b.png", 1800)),
        // No picture rather than another one.
        ("/_image?href=%2Fc.png&w=900", missing.clone()),
        ("/_image", missing),
        (
            "/avatar/7",
            (200, "image/png".to_owned(), "seven".to_owned()),
        ),
    ] {
        assert_eq!(served(tmp.path(), path).await, want, "{path}");
    }
    let names: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("_image"))
        .collect();
    assert_eq!(names.len(), 3);
    assert!(names.iter().all(|n| n.ends_with(".webp")), "{names:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_alias_collision_keeps_first_page() {
    let app = Router::new()
        .route("/about", get(|| async { "first page" }))
        .route("/about/index.html", get(|| async { "second page" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let report = tokio::task::spawn_blocking(move || {
        let client = reqwest::blocking::Client::new();
        let pages = [
            base.join("about").unwrap(),
            base.join("about/index.html").unwrap(),
        ];
        let r = mochi::mirror::mirror(&client, &pages, BTreeSet::new(), &root).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("about/index.html")).unwrap(),
            "first page"
        );
        r
    })
    .await
    .unwrap();
    assert_eq!(report.saved_pages, 1);
    assert_eq!(report.failures.len(), 1);
    assert!(
        report.failures[0]["error"]
            .as_str()
            .unwrap()
            .contains("collision")
    );
    server.abort();
}

#[test]
fn javascript_url_constructors_are_not_css_resources() {
    let base = url::Url::parse("https://example.test/_next/static/chunks/app.js").unwrap();
    let refs = mochi::mirror::refs(
        "new URL(e,t); new URL(e.canonicalUrl,window.location.href); const image='/assets/real.png';",
        &base,
    );
    assert_eq!(
        refs.into_iter()
            .map(|u| u.path().to_owned())
            .collect::<Vec<_>>(),
        vec!["/assets/real.png"]
    );
    let base = url::Url::parse("https://example.test/assets/style.css").unwrap();
    assert!(
        mochi::mirror::refs("body{background:url(bg.png)}", &base)
            .iter()
            .any(|u| u.path() == "/assets/bg.png")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn versioned_javascript_keeps_both_versions_and_exact_response_receipts() {
    let app = Router::new()
        .route(
            "/",
            get(|| async {
                (
                    [("content-type", "text/html")],
                    "<script src='/module.js?v=1'></script><script src='/module.js?v=2'></script>",
                )
            }),
        )
        .route(
            "/module.js",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                (
                    [("content-type", "text/javascript")],
                    format!("export const version={};", q["v"]),
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::task::spawn_blocking(move || {
        let root = tempfile::tempdir().unwrap();
        let client = reqwest::blocking::Client::new();
        let report = mochi::mirror::mirror_with_client_sources(
            &client,
            std::slice::from_ref(&base),
            BTreeSet::new(),
            root.path(),
            &mochi::mirror::DownloadOptions::default(),
        )
        .unwrap();
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        let index = mochi::responses::Responses::load(root.path()).unwrap();
        for version in [1, 2] {
            let url = base.join(&format!("module.js?v={version}")).unwrap();
            let stored = index.find(&url, &base).unwrap();
            assert_eq!(
                std::fs::read_to_string(root.path().join(&stored.file)).unwrap(),
                format!("export const version={version};")
            );
            let hash = mochi::cache::fingerprint(url.as_str().as_bytes());
            assert_eq!(
                std::fs::read_to_string(root.path().join(format!(".mochi-source/{hash}.blob")))
                    .unwrap(),
                format!("export const version={version};")
            );
        }
    })
    .await
    .unwrap();
    server.abort();
}

#[test]
fn native_module_imports_resolve_against_the_importing_file_without_regex_guesses() {
    let base = url::Url::parse("https://example.test/theme/assets/entry.js").unwrap();
    let refs = mochi::mirror::refs(
        "import {x} from './dependency.js';export * from '../shared.mjs';const load=()=>import(`./lazy.js`);const label='not-a-module.js';",
        &base,
    );
    for path in [
        "/theme/assets/dependency.js",
        "/theme/shared.mjs",
        "/theme/assets/lazy.js",
    ] {
        assert!(
            refs.iter().any(|url| url.path() == path),
            "{path}: {refs:?}"
        );
    }
    assert!(!refs.iter().any(|url| url.path().contains("not-a-module")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_that_asks_for_fewer_requests_gets_them_and_every_file_arrives() {
    use axum::{http::StatusCode, response::IntoResponse};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    // Three pictures, then nothing for a second.
    #[derive(Default)]
    struct Limit {
        served: usize,
        refused: usize,
        until: Option<Instant>,
    }
    let limit = Arc::new(Mutex::new(Limit::default()));
    let shared = Arc::clone(&limit);
    let page: String = (0..8)
        .map(|i| format!("<img src='/img/{i}.png'>"))
        .collect();
    let app = Router::new()
        .route(
            "/",
            get(|| async { ([("content-type", "text/html")], page) }),
        )
        .route(
            "/img/{name}",
            get(move || async move {
                let mut limit = shared.lock().unwrap();
                if limit.until.is_some_and(|until| Instant::now() < until) {
                    limit.refused += 1;
                    return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")]).into_response();
                }
                limit.served += 1;
                if limit.served == 3 {
                    limit.until = Some(Instant::now() + Duration::from_millis(900));
                }
                "png".into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::task::spawn_blocking(move || {
        let root = tempfile::tempdir().unwrap();
        let client = reqwest::blocking::Client::new();
        let report = mochi::mirror::mirror(&client, &[base], BTreeSet::new(), root.path()).unwrap();
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        for i in 0..8 {
            assert!(root.path().join(format!("img/{i}.png")).is_file(), "{i}");
        }
        let limit = limit.lock().unwrap();
        assert_eq!(limit.served, 8);
        // Only requests that were on their way: one per worker at most.
        assert!((1..=4).contains(&limit.refused), "{}", limit.refused);
    })
    .await
    .unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pictures_from_other_hosts_are_copied_and_nothing_else() {
    use axum::http::{HeaderMap, StatusCode};
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmoved";
    let app = Router::new()
        .route(
            "/u/7",
            get(
                |Query(q): Query<HashMap<String, String>>, headers: HeaderMap| async move {
                    let sent = |name: &str| headers[name].to_str().unwrap().to_owned();
                    assert!(sent("accept").starts_with("image/avif,image/webp"));
                    assert_eq!(sent("referer"), "http://127.0.0.1:9/");
                    (
                        [("content-type", "image/webp")],
                        format!("seven at {}", q["s"]),
                    )
                },
            ),
        )
        .route(
            "/moved.png",
            get(|| async { axum::response::Redirect::to("/real") }),
        )
        .route(
            "/real",
            get(|| async { ([("content-type", "binary/octet-stream")], PNG) }),
        )
        .route(
            "/page.png",
            get(|| async { axum::response::Html("sign in") }),
        )
        .route("/gone.png", get(|| async { StatusCode::NOT_FOUND }))
        .route(
            "/{name}",
            get(
                |axum::extract::Path(name): axum::extract::Path<String>| async move {
                    let body = match name.as_str() {
                        "plain.svg" => "<svg/>",
                        _ => "<svg><script>1</script></svg>",
                    };
                    ([("content-type", "image/svg+xml")], body)
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    // The same machine under another name is another host.
    let site = url::Url::parse("http://127.0.0.1:9/").unwrap();
    let base = site.clone();
    let at = move |path: &str| url::Url::parse(&format!("http://localhost:{port}{path}")).unwrap();
    let urls: BTreeSet<_> = [
        "/u/7?s=64",
        "/u/7?s=128",
        "/moved.png",
        "/plain.svg",
        "/script.svg",
        "/page.png",
        "/gone.png",
    ]
    .iter()
    .map(|path| at(path))
    .chain(
        [
            "https://www.google-analytics.com/collect?v=1",
            "http://127.0.0.1:9/own.png",
        ]
        .map(|url| url::Url::parse(url).unwrap()),
    )
    .collect();
    let (report, refused) = tokio::task::spawn_blocking(move || {
        let mut report = mochi::mirror::MirrorReport::default();
        mochi::external::copy(&base, &root, urls.clone(), 3, &mut report).unwrap();
        // A public page cannot point at a private network.
        let mut refused = mochi::mirror::MirrorReport::default();
        let public = url::Url::parse("https://site.example/").unwrap();
        mochi::external::copy(&public, &root, urls, 3, &mut refused).unwrap();
        (report, refused)
    })
    .await
    .unwrap();
    server.abort();
    assert_eq!(report.external_fetched, 4);
    let mut failures: Vec<String> = report
        .failures
        .iter()
        .map(|f| {
            let name = f["url"].as_str().unwrap().rsplit('/').next().unwrap();
            format!(
                "{name} {}",
                f["error"].as_str().unwrap().split(": ").last().unwrap()
            )
        })
        .collect();
    failures.sort();
    assert_eq!(
        failures,
        [
            "gone.png HTTP 404 Not Found",
            "page.png not a picture, font or media file (\"text/html; charset=utf-8\")",
            "script.svg script element",
        ]
    );
    assert_eq!(refused.external_fetched, 0);
    assert_eq!(refused.failures.len(), 8);
    let index = mochi::responses::Responses::load(tmp.path()).unwrap();
    for (path, body) in [
        ("/u/7?s=64", &b"seven at 64"[..]),
        ("/u/7?s=128", b"seven at 128"),
        ("/moved.png", PNG),
        ("/plain.svg", b"<svg/>"),
    ] {
        let stored = index.find(&at(path), &site).unwrap();
        assert!(stored.file.starts_with(".mochi-responses/hosts/localhost/"));
        assert_eq!(std::fs::read(tmp.path().join(&stored.file)).unwrap(), body);
    }
    assert!(index.find(&at("/script.svg"), &site).is_none());
}

/// Image services put sizes, whole addresses and folders into their paths, and servers send files
/// as something else than their name says.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picture_is_stored_whatever_its_address_looks_like() {
    use axum::{extract::OriginalUri, response::IntoResponse};
    let long = format!("/{}.png", "a".repeat(300));
    let odd = [
        "/v2/resize:fit:1400/1*abc.png",
        "/fetch/https%3A%2F%2Fcdn.test%2Fa.png",
        "/caf%E9.png",
        "/200",
        "/200/300",
        "/600x400/",
        "/logo.svg",
        "/badge.png",
        &long,
    ];
    let page: String = odd.map(|path| format!("<img src=\"{path}\">")).concat();
    let app = Router::new()
        .route("/", get(|| async { axum::response::Html(page) }))
        .fallback(get(|OriginalUri(uri): OriginalUri| async move {
            let body = format!("picture at {}", uri.path());
            match uri.path() {
                "/badge.png" => ([("content-type", "image/svg+xml")], "<svg/>".to_owned()),
                // No browser runs this: the type says it is a picture.
                "/logo.svg" => (
                    [("content-type", "image/png")],
                    "<svg onload=\"x()\"/>".to_owned(),
                ),
                "/zipped.png" => {
                    let headers = [("content-type", "image/png"), ("content-encoding", "gzip")];
                    return (headers, body).into_response();
                }
                path if path.starts_with("/favicon") => {
                    return axum::http::StatusCode::NOT_FOUND.into_response();
                }
                _ => ([("content-type", "image/png")], body),
            }
            .into_response()
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let site = url::Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let elsewhere = url::Url::parse(&format!("http://localhost:{port}/")).unwrap();
    let mut urls: BTreeSet<_> = odd.map(|path| elsewhere.join(path).unwrap()).into();
    urls.insert(elsewhere.join("/zipped.png").unwrap());
    let base = site.clone();
    let report = tokio::task::spawn_blocking(move || {
        let client = reqwest::blocking::Client::new();
        let assets: BTreeSet<_> = odd_urls(&base, &urls);
        let mut report =
            mochi::mirror::mirror(&client, std::slice::from_ref(&base), assets, &root).unwrap();
        mochi::external::copy(&base, &root, urls, 3, &mut report).unwrap();
        report
    })
    .await
    .unwrap();
    server.abort();
    let failures: Vec<&str> = report
        .failures
        .iter()
        .map(|f| f["error"].as_str().unwrap())
        .collect();
    assert_eq!(
        failures,
        ["not copied from its host: sent compressed (gzip)"]
    );
    assert_eq!(report.external_fetched, odd.len());
    let index = mochi::responses::Responses::load(tmp.path()).unwrap();
    for path in odd {
        let (kind, want) = match path {
            "/badge.png" => ("image/svg+xml", "<svg/>".to_owned()),
            "/logo.svg" => ("image/png", "<svg onload=\"x()\"/>".to_owned()),
            _ => ("image/png", format!("picture at {path}")),
        };
        let (status, sent, body) = served(tmp.path(), path).await;
        assert_eq!((status, sent.as_str(), &body), (200, kind, &want), "{path}");
        let stored = index.find(&elsewhere.join(path).unwrap(), &site).unwrap();
        let file = tmp.path().join(&stored.file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), want, "{path}");
        // A copy from elsewhere is served by its name alone.
        let extension = kind.trim_start_matches("image/").trim_end_matches("+xml");
        assert_eq!(file.extension().unwrap(), extension, "{path}");
    }
}

/// The same paths on the site at `base`.
fn odd_urls(base: &url::Url, urls: &BTreeSet<url::Url>) -> BTreeSet<url::Url> {
    let own = |url: &url::Url| base.join(&url[url::Position::BeforePath..]).unwrap();
    urls.iter()
        .filter(|url| url.path() != "/zipped.png")
        .map(own)
        .collect()
}
