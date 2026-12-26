use crate::{
    responses::{Responses, Stored},
    util,
};
use axum::{
    Router,
    body::Body,
    extract::{Request, State},
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
};
use std::{path::PathBuf, sync::Arc};
use tower::ServiceExt;
use tower_http::services::ServeFile;

struct Site {
    root: PathBuf,
    responses: Responses,
}

async fn file(State(site): State<Arc<Site>>, req: Request) -> Response {
    let root = &site.root;
    let uri = req.uri().clone();
    let url = match url::Url::parse(&format!("http://localhost{uri}")) {
        Ok(u) => u,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    // Another query of the same path can have another answer.
    let stored = site.responses.find(&url, &url);
    if let Some(local) = stored.and_then(|s| Responses::path(root, s).ok()) {
        return send(req, local, stored).await;
    }
    let mut path = url.path().to_string();
    if path == "/_next/image"
        && let Some((_, src)) = url.query_pairs().find(|(k, _)| k == "url")
    {
        if let Ok(remote) = url::Url::parse(&src)
            && matches!(remote.scheme(), "http" | "https")
        {
            return (StatusCode::FOUND, [("location", remote.as_str())]).into_response();
        }
        if src.starts_with('/') {
            let Ok(image) = url.join(&src) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if image.host_str() != url.host_str() {
                return StatusCode::BAD_REQUEST.into_response();
            }
            path = image.path().to_string()
        } else {
            return StatusCode::BAD_REQUEST.into_response();
        }
    }
    let Ok(mut local) = util::contained(root, &path) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if (url.query_pairs().any(|(k, _)| k == "_rsc")
        || req.headers().get("RSC").is_some_and(|h| h == "1"))
        && local.join("index.rsc").is_file()
    {
        local = local.join("index.rsc");
    } else if local.is_dir() {
        local = local.join("index.html")
    }
    // Recheck final components, including index files, for symlinks.
    if util::checked_path(root, &local).is_err() {
        return StatusCode::FORBIDDEN.into_response();
    }
    send(req, local, None).await
}

async fn send(mut req: Request, local: PathBuf, stored: Option<&Stored>) -> Response {
    *req.uri_mut() = Uri::from_static("/");
    match ServeFile::new(&local).oneshot(req).await {
        Ok(response) => {
            let (mut parts, body) = response.into_parts();
            let content_type = if local.extension().is_some_and(|s| s == "rsc") {
                Some("text/x-component")
            } else {
                stored.map(|s| s.content_type.as_str())
            };
            if let Some(value) = content_type
                && !value.is_empty()
                && parts.status.is_success()
                && let Ok(value) = value.parse()
            {
                parts.headers.insert("content-type", value);
            }
            Response::from_parts(parts, Body::new(body))
        }
        Err(e) => match e {},
    }
}
pub fn router(root: PathBuf) -> Router {
    let responses = Responses::load(&root).unwrap_or_else(|error| {
        eprintln!("answers by query string are not served: {error:#}");
        Responses::default()
    });
    Router::new()
        .fallback(get(file))
        .with_state(Arc::new(Site { root, responses }))
}
/// A site served on this machine for as long as this value lives.
pub(crate) struct Background {
    pub url: url::Url,
    _runtime: tokio::runtime::Runtime,
}

pub(crate) fn background(site: &std::path::Path) -> anyhow::Result<Background> {
    let root = site.canonicalize()?;
    let runtime = tokio::runtime::Runtime::new()?;
    let address = (std::net::Ipv4Addr::LOCALHOST, 0);
    let listener = runtime.block_on(tokio::net::TcpListener::bind(address))?;
    let url = url::Url::parse(&format!("http://{}/", listener.local_addr()?))?;
    runtime.spawn(async move { axum::serve(listener, router(root)).await });
    Ok(Background {
        url,
        _runtime: runtime,
    })
}

pub async fn serve(path: PathBuf, port: u16) -> anyhow::Result<()> {
    let root = util::site_dir(&path).canonicalize()?;
    let mut listener = None;
    for p in port..=port.saturating_add(19) {
        if let Ok(l) = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, p)).await {
            listener = Some(l);
            break;
        }
    }
    let listener = listener.ok_or_else(|| anyhow::anyhow!("no free preview port"))?;
    println!(
        "Serving {} at http://{}",
        root.display(),
        listener.local_addr()?
    );
    axum::serve(listener, router(root))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
