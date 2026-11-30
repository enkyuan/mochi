use crate::{analysis, edit, evidence, mirror, trackers};
use anyhow::{Context, Result, ensure};
use headless_chrome::{Browser, LaunchOptions};
use regex::Regex;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use url::Url;

// Library wait_until_navigated waits for networkAlmostIdle; long-polling pages
// need only their own document's DOMContentLoaded event before extraction.
pub(crate) fn navigate_dom(tab: &headless_chrome::Tab, url: &Url) -> Result<()> {
    use headless_chrome::protocol::cdp::{Page, types::Event};
    let frame = tab
        .call_method(Page::GetFrameTree(None))?
        .frame_tree
        .frame
        .id;
    let (sender, receiver) = std::sync::mpsc::sync_channel(32);
    let listener = tab.add_event_listener(Arc::new(move |event: &Event| {
        if let Event::PageLifecycleEvent(event) = event
            && event.params.frame_id == frame
            && event.params.name == "DOMContentLoaded"
        {
            let _ = sender.try_send(event.params.loader_id.clone());
        }
    }))?;
    let result = (|| -> Result<()> {
        let navigation = tab.call_method(Page::Navigate {
            url: url.to_string(),
            referrer: None,
            transition_Type: None,
            frame_id: None,
            referrer_policy: None,
        })?;
        ensure!(
            navigation.error_text.is_none(),
            "navigation failed: {:?}",
            navigation.error_text
        );
        ensure!(
            navigation.is_download != Some(true),
            "navigation returned a download"
        );
        if let Some(loader) = navigation.loader_id {
            let deadline = std::time::Instant::now() + Duration::from_secs(45);
            loop {
                let loaded = receiver
                    .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .context("document readiness deadline exceeded")?;
                if loaded == loader {
                    break;
                }
            }
        }
        Ok(())
    })();
    tab.remove_event_listener(&listener)?;
    result
}

fn needs_webgl(url: &Url) -> Result<bool> {
    let mut launch = LaunchOptions::default_builder();
    launch
        .window_size(Some((1440, 900)))
        .idle_browser_timeout(Duration::from_secs(60));
    if let Some(path) = std::env::var_os("MOCHI_CHROME") {
        launch.path(Some(path.into()));
    }
    let browser = Browser::new(launch.build().map_err(|e| anyhow::anyhow!(e))?)?;
    let tab = browser.new_tab()?;
    tab.call_method(headless_chrome::protocol::cdp::Page::AddScriptToEvaluateOnNewDocument{source:"(()=>{const get=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=function(kind,options){if(/^webgl2?$|^experimental-webgl$/.test(kind))window.__mochiUsesWebgl=true;return get.call(this,kind,options)}})()".into(),world_name:None,include_command_line_api:None,run_immediately:None})?;
    navigate_dom(&tab, url)?;
    tab.evaluate("new Promise(resolve=>setTimeout(resolve,1500))", true)?;
    Ok(tab.evaluate("window.__mochiUsesWebgl===true", false)?.value == Some(json!(true)))
}

pub struct Options {
    pub max_pages: usize,
    pub extract: bool,
    pub keep_trackers: bool,
    pub ignore_robots: bool,
}

pub struct PipelineOptions {
    pub analyze: bool,
    pub jobs: usize,
    pub cache_dir: Option<PathBuf>,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            analyze: false,
            jobs: 4,
            cache_dir: None,
        }
    }
}
pub fn page_key(mut u: Url, base: &Url) -> Option<Url> {
    if !matches!(u.scheme(), "http" | "https") || !mirror::same_site(&u, base) {
        return None;
    }
    let ext = Path::new(u.path())
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "svg"
            | "webp"
            | "avif"
            | "ico"
            | "pdf"
            | "zip"
            | "mp4"
            | "webm"
            | "mp3"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "css"
            | "js"
            | "mjs"
            | "json"
            | "xml"
            | "txt"
            | "rss"
    ) {
        return None;
    }
    let path = u.path().trim_end_matches('/').to_string();
    u.set_path(if path.is_empty() { "/" } else { &path });
    u.set_query(None);
    u.set_fragment(None);
    Some(u)
}
const EXTRACT: &str = r#"JSON.stringify({title:document.title,lang:document.documentElement.lang,canonical:document.querySelector('link[rel=canonical]')?.href||null,meta:Object.fromEntries([...document.querySelectorAll('meta')].map(m=>[m.name||m.getAttribute('property')||m.httpEquiv,m.content])),text:document.body?.innerText||'',headings:[...document.querySelectorAll('h1,h2,h3,h4,h5,h6')].map(h=>({tag:h.tagName,text:h.innerText})),links:[...document.querySelectorAll('a[href]')].map(a=>({href:a.href,text:a.innerText})),images:[...document.images].map(i=>({src:i.currentSrc||i.src,alt:i.alt})),forms:[...document.forms].map(f=>({action:f.action,method:f.method,fields:[...f.elements].map(i=>({tag:i.tagName,type:i.type,name:i.name}))})),jsonld:[...document.querySelectorAll('script[type="application/ld+json"]')].map(s=>s.textContent)})"#;
pub fn clone_site(start: &str, out: &Path, options: &Options) -> Result<mirror::MirrorReport> {
    clone_with_options(start, out, options, &PipelineOptions::default())
}

pub fn clone_with_options(
    start: &str,
    out: &Path,
    options: &Options,
    pipeline: &PipelineOptions,
) -> Result<mirror::MirrorReport> {
    clone_internal(start, out, options, pipeline, None)
}

/// Add richer source evidence without changing existing clone option structs.
pub fn clone_with_evidence(
    start: &str,
    out: &Path,
    options: &Options,
    pipeline: &PipelineOptions,
    source: &evidence::CaptureOptions,
) -> Result<mirror::MirrorReport> {
    clone_internal(start, out, options, pipeline, Some(source))
}

fn discovered_page(u: Url, base: &Url, source: bool) -> Option<Url> {
    let query = u.query().map(str::to_owned);
    let mut page = page_key(u, base)?;
    if source {
        page.set_query(query.as_deref());
    }
    Some(page)
}

fn clone_internal(
    start: &str,
    out: &Path,
    options: &Options,
    pipeline: &PipelineOptions,
    source: Option<&evidence::CaptureOptions>,
) -> Result<mirror::MirrorReport> {
    ensure!(options.max_pages > 0, "max-pages must be positive");
    if let Some(source) = source {
        source.validate()?;
        ensure!(
            options.max_pages <= 1000 / source.viewports.len(),
            "source capture exceeds 1000 snapshot budget; reduce max-pages or viewports"
        );
    }
    ensure!(
        (1..=16).contains(&pipeline.jobs),
        "jobs must be between 1 and 16"
    );
    let base = Url::parse(&if start.contains("://") {
        start.to_string()
    } else {
        format!("https://{start}")
    })?;
    ensure!(
        matches!(base.scheme(), "http" | "https") && base.host_str().is_some(),
        "expected HTTP(S) URL"
    );
    ensure!(
        !(pipeline.analyze || source.is_some()) || base.as_str().len() <= 8192,
        "analysis URL exceeds 8 KiB"
    );
    ensure!(
        !out.exists() || (out.is_dir() && out.read_dir()?.next().is_none()),
        "output directory must be new or empty"
    );
    if let Ok(meta) = out.symlink_metadata() {
        ensure!(
            !meta.file_type().is_symlink(),
            "output directory must not be a symlink"
        );
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("mochi/0.2")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else if attempt
                .previous()
                .first()
                .is_some_and(|first| !mirror::same_site(first, attempt.url()))
            {
                attempt.error("cross-site HTTP redirect refused")
            } else {
                attempt.follow()
            }
        }))
        .build()?;
    let robots_url = base.join("/robots.txt")?;
    let robots = match client.get(robots_url).send() {
        Ok(r) if r.status().is_success() => {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(r, mirror::MAX_BODY), &mut bytes)?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        Ok(r) if r.status().is_client_error() => String::new(),
        result if options.ignore_robots => {
            drop(result);
            String::new()
        }
        _ => anyhow::bail!("robots.txt unavailable; retry or use --ignore-robots"),
    };
    let first = discovered_page(base.clone(), &base, source.is_some())
        .context("start URL is not a page")?;
    let mut queue = VecDeque::from([first.clone()]);
    let mut seen = BTreeSet::from([first]);
    let loc = Regex::new(r"<loc>\s*(.*?)\s*</loc>")?;
    let mut sitemaps: Vec<String> = robots
        .lines()
        .filter_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("sitemap"))
                .map(|(_, s)| s.trim().into())
        })
        .collect();
    if sitemaps.is_empty() {
        sitemaps.push(base.join("/sitemap.xml")?.to_string())
    }
    for sm in sitemaps.into_iter().take(32) {
        if let Ok(u) = base.join(&sm)
            && let Ok((bytes, _)) = mirror::fetch(&client, &u, false)
        {
            for cap in loc.captures_iter(&String::from_utf8_lossy(&bytes)) {
                if let Ok(u) = base.join(&html_escape::decode_html_entities(&cap[1]))
                    && let Some(u) = discovered_page(u, &base, source.is_some())
                    && seen.len() < 100_000
                    && seen.insert(u.clone())
                {
                    queue.push_back(u)
                }
            }
        }
    }
    let may_probe = options.ignore_robots
        || robotstxt::DefaultMatcher::default().one_agent_allowed_by_robots(
            &robots,
            "mochi",
            base.as_str(),
        );
    let software_gpu =
        source.is_some() && may_probe && needs_webgl(&base).context("detect rendering backend")?;
    let mut launch = LaunchOptions::default_builder();
    launch
        .window_size(Some((1440, 900)))
        .idle_browser_timeout(Duration::from_secs(180))
        .ignore_certificate_errors(false)
        .enable_gpu(software_gpu)
        .args(if software_gpu {
            vec![
                std::ffi::OsStr::new("--hide-scrollbars"),
                std::ffi::OsStr::new("--use-gl=angle"),
                std::ffi::OsStr::new("--use-angle=swiftshader"),
                std::ffi::OsStr::new("--enable-unsafe-swiftshader"),
            ]
        } else if source.is_some() {
            vec![std::ffi::OsStr::new("--hide-scrollbars")]
        } else {
            vec![]
        });
    if let Some(path) = std::env::var_os("MOCHI_CHROME") {
        launch.path(Some(path.into()));
    }
    let browser = Browser::new(launch.build().map_err(|e| anyhow::anyhow!(e))?)
        .context("launch Chromium; install Chrome or set MOCHI_CHROME")?;
    let tab = browser.new_tab()?;
    tab.set_default_timeout(Duration::from_secs(45));
    if source.is_some() {
        tab.call_method(headless_chrome::protocol::cdp::Page::AddScriptToEvaluateOnNewDocument {
            source:"(()=>{const raf=window.requestAnimationFrame.bind(window);window.__mochiPaint=()=>new Promise(resolve=>raf(()=>raf(resolve)));window.requestAnimationFrame=callback=>raf(time=>{if(!window.__mochiFramesFrozen)callback(time)});const get=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=function(kind,options){return get.call(this,kind,/^webgl2?$|^experimental-webgl$/.test(kind)?{...options,preserveDrawingBuffer:true}:kind==='2d'?{...options,willReadFrequently:true}:options)};const roots=new WeakMap();Object.defineProperty(window,'__mochiShadowRoots',{value:roots});const attach=Element.prototype.attachShadow;Element.prototype.attachShadow=function(options){const root=attach.call(this,options);roots.set(this,root);return root}})()".into(),world_name:None,include_command_line_api:None,run_immediately:None,
        })?;
    }
    let assets = Arc::new(Mutex::new(BTreeSet::new()));
    let external = Arc::new(Mutex::new(BTreeSet::new()));
    let (a, e, b) = (assets.clone(), external.clone(), base.clone());
    tab.register_response_handling(
        "capture",
        Box::new(move |event, _| {
            if let Ok(u) = Url::parse(&event.response.url) {
                if mirror::same_site(&u, &b) {
                    if let Ok(mut a) = a.lock()
                        && a.len() < 100_000
                    {
                        a.insert(u);
                    }
                } else if let Ok(mut e) = e.lock() {
                    e.insert(u.host_str().unwrap_or("").to_string());
                }
            }
        }),
    )?;
    let mut pages = Vec::new();
    let mut metadata = Vec::new();
    let mut skipped = Vec::new();
    let mut capture_number = 0;
    while let Some(u) = queue.pop_front() {
        if pages.len() >= options.max_pages {
            break;
        }
        if !options.ignore_robots
            && !robotstxt::DefaultMatcher::default().one_agent_allowed_by_robots(
                &robots,
                "mochi",
                u.as_str(),
            )
        {
            skipped.push(json!({"url":u,"reason":"robots.txt"}));
            continue;
        }
        println!("  [{}] {u}", pages.len() + 1);
        let evidence_number = capture_number;
        capture_number += 1;
        let result = (|| -> Result<()> {
            let mut stable = false;
            for _ in 0..2 {
                navigate_dom(&tab, &u).context("navigate source document")?;
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(300));
                    if tab
                        .evaluate("document.readyState==='complete'", false)
                        .ok()
                        .and_then(|r| r.value)
                        == Some(json!(true))
                    {
                        stable = true;
                        break;
                    }
                }
                if stable {
                    break;
                }
            }
            ensure!(stable, "source document did not settle after navigation");
            let status = tab
                .evaluate(
                    "performance.getEntriesByType('navigation')[0]?.responseStatus || 0",
                    false,
                )?
                .value
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            ensure!(status < 400, "HTTP {status}");
            ensure!(
                tab.evaluate("document.contentType.includes('html')", false)?
                    .value
                    == Some(json!(true)),
                "not an HTML document"
            );
            tab.evaluate("new Promise(r=>setTimeout(r,800))", true)
                .context("settle source document")?;
            if source.is_none() {
                tab.evaluate("(async()=>{for(let y=0,n=0;y<(document.body?.scrollHeight||0)&&n<200;y+=600,n++){scrollTo(0,y);await new Promise(r=>setTimeout(r,120))}scrollTo(0,0);await new Promise(r=>setTimeout(r,400))})()",true)?;
            }
            let data = tab
                .evaluate(EXTRACT, false)
                .context("extract source document")?
                .value
                .context("missing page data")?;
            let data: Value = serde_json::from_str(data.as_str().context("invalid page data")?)?;
            let final_url = Url::parse(&tab.get_url())?;
            ensure!(
                mirror::same_site(&final_url, &base),
                "page redirected outside site"
            );
            if options.extract {
                let dir = out.join("extract");
                std::fs::create_dir_all(&dir)?;
                let name = format!("page-{:05}", pages.len());
                std::fs::write(
                    dir.join(format!("{name}.json")),
                    serde_json::to_vec_pretty(&data)?,
                )?;
                std::fs::write(
                    dir.join(format!("{name}.txt")),
                    data["text"].as_str().unwrap_or(""),
                )?;
                let dimensions = tab.evaluate("JSON.stringify({width:Math.max(document.documentElement.scrollWidth,1440),height:Math.max(document.documentElement.scrollHeight,900)})", false)?.value.context("missing screenshot dimensions")?;
                let dimensions: Value = serde_json::from_str(
                    dimensions
                        .as_str()
                        .context("invalid screenshot dimensions")?,
                )?;
                let png = tab.capture_screenshot(
                    headless_chrome::protocol::cdp::Page::CaptureScreenshotFormatOption::Png,
                    None,
                    Some(headless_chrome::protocol::cdp::Page::Viewport {
                        x: 0.0,
                        y: 0.0,
                        width: dimensions["width"]
                            .as_f64()
                            .context("invalid screenshot width")?,
                        height: dimensions["height"]
                            .as_f64()
                            .context("invalid screenshot height")?,
                        scale: 1.0,
                    }),
                    true,
                )?;
                std::fs::write(dir.join(format!("{name}.png")), png)?;
            }
            if let Some(links) = data["links"].as_array() {
                for link in links {
                    if let Some(href) = link["href"].as_str()
                        && let Ok(v) = Url::parse(href)
                        && let Some(v) = discovered_page(v, &base, source.is_some())
                        && seen.len() < 100_000
                        && seen.insert(v.clone())
                    {
                        queue.push_back(v)
                    }
                }
            }
            if pipeline.analyze {
                let captured = tab
                    .evaluate(analysis::CAPTURE_SCRIPT, false)?
                    .value
                    .context("missing DOM snapshot")?;
                let raw = captured.as_str().context("invalid DOM snapshot")?;
                ensure!(
                    raw.len() as u64 <= analysis::MAX_SNAPSHOT_BYTES,
                    "DOM snapshot exceeds 8 MiB"
                );
                let snapshot: analysis::Snapshot = serde_json::from_str(raw)?;
                ensure!(snapshot.url.len() <= 8192, "snapshot URL exceeds 8 KiB");
                ensure!(
                    mirror::same_site(&Url::parse(&snapshot.url)?, &base),
                    "snapshot redirected outside site"
                );
                let path = out
                    .join("analysis/pages")
                    .join(format!("page-{:05}.json", pages.len()));
                crate::util::write(out, &path, raw.as_bytes())?;
            }
            let source_paths = if let Some(source) = source {
                evidence::capture_page(&tab, out, evidence_number, source, &base)
                    .context("capture source viewport")?
            } else {
                Vec::new()
            };
            metadata
                .push(json!({"url":u,"final_url":final_url,"status":status,"title":data["title"],"source_evidence":source_paths}));
            pages.push(u.clone());
            Ok(())
        })();
        if let Err(err) = result {
            skipped.push(json!({"url":u,"reason":format!("{err:#}")}))
        }
    }
    tab.deregister_response_handling_all()?;
    drop(tab);
    // Provenance for collectors that run after the clone (scripts/tokens/collect-scrolled-state.mjs):
    // the engine that took the snapshots and when the last page was captured, in Unix milliseconds.
    let browser_version = browser.get_version().ok().map(|v| v.product);
    let captured_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    drop(browser);
    ensure!(!pages.is_empty(), "no pages loaded: {skipped:?}");
    let assets = assets
        .lock()
        .map_err(|_| anyhow::anyhow!("capture lock poisoned"))?
        .clone();
    let site = out.join("site");
    let mirror = if source.is_some() {
        mirror::mirror_with_client_sources
    } else {
        mirror::mirror_with_options
    };
    let report = mirror(
        &client,
        &pages,
        assets,
        &site,
        &mirror::DownloadOptions {
            jobs: pipeline.jobs,
            cache_dir: pipeline.cache_dir.clone(),
        },
    )?;
    edit::localize(&site, &base)?;
    if !options.keep_trackers {
        trackers::strip(&site)?;
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(
            &json!({"source":base,"render_backend":if software_gpu{"swiftshader"}else{"default"},"hide_scrollbars":source.is_some(),"browser":browser_version,"capturedAt":captured_at,"pages":metadata,"assets_fetched":report.assets_fetched,"cache_revalidations":report.cache_revalidations,"failures":report.failures,"skipped":skipped,"external_hosts":*external.lock().map_err(|_|anyhow::anyhow!("capture lock poisoned"))?}),
        )?,
    )?;
    ensure!(
        report.saved_pages > 0,
        "no pages could be saved; see manifest.json"
    );
    if pipeline.analyze {
        let analysis = analysis::analyze(out)?;
        let analyzed = analysis
            .pages
            .iter()
            .filter(|page| page.status == "analyzed")
            .count();
        println!(
            "Structural analysis: {}/{} pages, {} templates, {} component candidates (analysis/report.json)",
            analyzed,
            analysis.pages.len(),
            analysis.templates.len(),
            analysis.component_candidates.len()
        );
    }
    if source.is_some() {
        let evidence = evidence::inspect(out)?;
        println!(
            "Source evidence: {}/{} captures complete within the recorded initial light-DOM/CSSOM scope (reconstruction/report.json)",
            evidence.complete,
            evidence.captures.len()
        );
    }
    Ok(report)
}
