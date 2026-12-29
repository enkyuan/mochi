use crate::{
    analysis,
    documents::Documents,
    edit, evidence, external, mirror, operate,
    pace::{self, Seen},
    references, trackers,
};
use anyhow::{Context, Result, bail, ensure};
use headless_chrome::{Browser, LaunchOptions};
use regex::Regex;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;

/// How long a browser may have nothing to do.
const IDLE: Duration = Duration::from_secs(180);
/// How many files are asked for because captured pages name them, besides those a browser loaded.
/// The files themselves name more, up to the limit of the mirror.
const MAX_NAMED: usize = 50_000;

// Library wait_until_navigated waits for networkAlmostIdle; long-polling pages
// need only their own document's DOMContentLoaded event before extraction.
// Returns what the server answered for the document, if it was asked.
pub(crate) fn navigate_dom(tab: &headless_chrome::Tab, url: &Url) -> Result<Option<Seen>> {
    use headless_chrome::protocol::cdp::{Network, Page, types::Event};
    tab.call_method(Network::Enable {
        // The document is read once the page has settled, after all of its pictures.
        max_total_buffer_size: Some(256 * 1024 * 1024),
        max_resource_buffer_size: Some(mirror::MAX_BODY as u32),
        max_post_data_size: None,
        report_direct_socket_traffic: None,
        enable_durable_messages: None,
    })?;
    let frame = tab
        .call_method(Page::GetFrameTree(None))?
        .frame_tree
        .frame
        .id;
    let (sender, receiver) = std::sync::mpsc::sync_channel(32);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let received = Arc::clone(&answers);
    let listener = tab.add_event_listener(Arc::new(move |event: &Event| match event {
        Event::PageLifecycleEvent(event)
            if event.params.frame_id == frame && event.params.name == "DOMContentLoaded" =>
        {
            let _ = sender.try_send(event.params.loader_id.clone());
        }
        Event::NetworkResponseReceived(event)
            if event.params.Type == Network::ResourceType::Document
                && event.params.frame_id.as_ref() == Some(&frame) =>
        {
            if let Ok(mut answers) = received.lock() {
                let seen = Seen::visit(&event.params.response);
                answers.push((event.params.loader_id.clone(), seen));
            }
        }
        _ => {}
    }))?;
    let answer_to = |loader: &str| -> Result<Option<Seen>> {
        let answers = answers
            .lock()
            .map_err(|_| anyhow::anyhow!("document response lock"))?;
        let own = answers.iter().rev().find(|(id, _)| id == loader);
        Ok(own.map(|(_, seen)| seen.clone()))
    };
    let result = (|| -> Result<Option<Seen>> {
        let navigation = tab.call_method(Page::Navigate {
            url: url.to_string(),
            referrer: None,
            transition_Type: None,
            frame_id: None,
            referrer_policy: None,
        })?;
        if let Some(error) = navigation.error_text {
            // An error status without a body is a failed navigation to Chrome. The event with what
            // the server answered can come a moment after.
            let end = Instant::now() + Duration::from_millis(500);
            while let Some(loader) = &navigation.loader_id
                && Instant::now() < end
            {
                match answer_to(loader)? {
                    Some(seen) if seen.status >= 400 => return Ok(Some(seen)),
                    _ => std::thread::sleep(Duration::from_millis(20)),
                }
            }
            bail!("navigation failed: {error}");
        }
        ensure!(
            navigation.is_download != Some(true),
            "navigation returned a download"
        );
        let Some(loader) = navigation.loader_id else {
            return Ok(None);
        };
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let loaded = receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .context("document readiness deadline exceeded")?;
            if loaded == loader {
                break;
            }
        }
        answer_to(&loader)
    })();
    tab.remove_event_listener(&listener)?;
    result
}

/// Load a page at the pace its site asks for and return the HTTP status, 0 when unknown. An answer
/// that asks to come back later or checks for a bot is not the page; neither is ever captured.
/// `go`: how to get there; it returns what the server answered for the document, if it was asked.
pub(crate) fn visit(url: &Url, mut go: impl FnMut(&Url) -> Result<Option<Seen>>) -> Result<u16> {
    for _ in 0..pace::TRIES {
        let sent = pace::shared().turn(url)?;
        let seen = go(url)?.unwrap_or_default();
        if !pace::shared().refused(url, sent, &seen)? {
            return Ok(seen.status);
        }
    }
    pace::shared().gave_up(url)
}

fn needs_webgl(url: &Url) -> Result<bool> {
    let mut launch = LaunchOptions::default_builder();
    launch
        .window_size(Some((1440, 900)))
        // Longer than a site can ask to wait.
        .idle_browser_timeout(IDLE);
    if let Some(path) = std::env::var_os("MOCHI_CHROME") {
        launch.path(Some(path.into()));
    }
    let browser = Browser::new(launch.build().map_err(|e| anyhow::anyhow!(e))?)?;
    let tab = browser.new_tab()?;
    tab.call_method(headless_chrome::protocol::cdp::Page::AddScriptToEvaluateOnNewDocument{source:"(()=>{const get=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=function(kind,options){if(/^webgl2?$|^experimental-webgl$/.test(kind))window.__mochiUsesWebgl=true;return get.call(this,kind,options)}})()".into(),world_name:None,include_command_line_api:None,run_immediately:None})?;
    visit(url, |url| navigate_dom(&tab, url))?;
    tab.evaluate("new Promise(resolve=>setTimeout(resolve,1500))", true)?;
    Ok(tab.evaluate("window.__mochiUsesWebgl===true", false)?.value == Some(json!(true)))
}

/// With a mouse, wherever this runs: on a server Chromium finds none, says so to `(hover: hover)`,
/// and a site plays for a visitor who can only touch.
const MOUSE: &str = "--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4";

/// A browser that shows pages as the snapshots are taken.
pub(crate) fn launch(software_gpu: bool, hide_scrollbars: bool) -> Result<Browser> {
    let mut launch = LaunchOptions::default_builder();
    launch
        .window_size(Some((1440, 900)))
        .idle_browser_timeout(IDLE)
        .ignore_certificate_errors(false)
        .enable_gpu(software_gpu)
        .args(if software_gpu {
            vec![
                std::ffi::OsStr::new(MOUSE),
                std::ffi::OsStr::new("--hide-scrollbars"),
                std::ffi::OsStr::new("--use-gl=angle"),
                std::ffi::OsStr::new("--use-angle=swiftshader"),
                std::ffi::OsStr::new("--enable-unsafe-swiftshader"),
            ]
        } else if hide_scrollbars {
            [MOUSE, "--hide-scrollbars"]
                .map(std::ffi::OsStr::new)
                .into()
        } else {
            vec![std::ffi::OsStr::new(MOUSE)]
        });
    if let Some(path) = std::env::var_os("MOCHI_CHROME") {
        launch.path(Some(path.into()));
    }
    Browser::new(launch.build().map_err(|e| anyhow::anyhow!(e))?)
        .context("launch Chromium; install Chrome or set MOCHI_CHROME")
}

/// Whether a page and the files it names were loaded within three seconds.
fn wait_until_complete(tab: &headless_chrome::Tab) -> bool {
    (0..10).any(|_| {
        std::thread::sleep(Duration::from_millis(300));
        let state = tab.evaluate("document.readyState==='complete'", false);
        state.ok().and_then(|r| r.value) == Some(json!(true))
    })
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
    clone_internal(start, out, options, pipeline, None, None)
}

/// Add richer source evidence without changing existing clone option structs.
pub fn clone_with_evidence(
    start: &str,
    out: &Path,
    options: &Options,
    pipeline: &PipelineOptions,
    source: &evidence::CaptureOptions,
) -> Result<mirror::MirrorReport> {
    clone_internal(start, out, options, pipeline, Some(source), None)
}

/// Add what the controls of every captured page do when they are operated (`evidence::operated`).
pub fn clone_with_controls(
    start: &str,
    out: &Path,
    options: &Options,
    pipeline: &PipelineOptions,
    source: &evidence::CaptureOptions,
    controls: &operate::Options,
) -> Result<mirror::MirrorReport> {
    clone_internal(start, out, options, pipeline, Some(source), Some(controls))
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
    controls: Option<&operate::Options>,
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
    let robots = match pace::shared().send(&robots_url, || client.get(robots_url.clone())) {
        Ok(r) if r.status().is_success() => {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(r, mirror::MAX_BODY), &mut bytes)?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        Ok(r) if r.status().is_client_error() => String::new(),
        _ if options.ignore_robots => String::new(),
        result => {
            let why = match result {
                Ok(response) => format!("HTTP {}", response.status()),
                Err(error) => format!("{error:#}"),
            };
            bail!("robots.txt unavailable ({why}); retry or use --ignore-robots")
        }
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
    let rules = pace::rules_of(&robots);
    let may_probe = options.ignore_robots
        || robotstxt::DefaultMatcher::default().one_agent_allowed_by_robots(
            &rules,
            "mochi",
            base.as_str(),
        );
    let software_gpu =
        source.is_some() && may_probe && needs_webgl(&base).context("detect rendering backend")?;
    let browser = launch(software_gpu, source.is_some())?;
    let tab = browser.new_tab()?;
    tab.set_default_timeout(Duration::from_secs(45));
    if source.is_some() {
        tab.call_method(headless_chrome::protocol::cdp::Page::AddScriptToEvaluateOnNewDocument {
            source:"(()=>{const raf=window.requestAnimationFrame.bind(window);window.__mochiPaint=()=>new Promise(resolve=>raf(()=>raf(resolve)));window.requestAnimationFrame=callback=>raf(time=>{if(!window.__mochiFramesFrozen)callback(time)});const get=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=function(kind,options){return get.call(this,kind,/^webgl2?$|^experimental-webgl$/.test(kind)?{...options,preserveDrawingBuffer:true}:kind==='2d'?{...options,willReadFrequently:true}:options)};const roots=new WeakMap();Object.defineProperty(window,'__mochiShadowRoots',{value:roots});const attach=Element.prototype.attachShadow;Element.prototype.attachShadow=function(options){const root=attach.call(this,options);roots.set(this,root);return root}})()".into(),world_name:None,include_command_line_api:None,run_immediately:None,
        })?;
    }
    let documents = Arc::new(Documents::default());
    if source.is_some() {
        documents.answer_in(&tab)?;
    }
    let assets = Arc::new(Mutex::new(BTreeSet::new()));
    let external = Arc::new(Mutex::new(BTreeSet::new()));
    // What a page loads, to be mirrored; of other hosts only the names.
    let saw = {
        let (a, e, b) = (assets.clone(), external.clone(), base.clone());
        Arc::new(move |address: &str| {
            if let Ok(u) = Url::parse(address) {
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
        })
    };
    let tell = Arc::clone(&saw);
    tab.register_response_handling(
        "capture",
        Box::new(move |event, _| tell(&event.response.url)),
    )?;
    let mut pages = Vec::new();
    let mut metadata = Vec::new();
    let mut skipped = Vec::new();
    let mut capture_number = 0;
    let delay = if options.ignore_robots {
        Duration::ZERO
    } else {
        pace::crawl_delay(&robots)
    };
    let mut last_page = None;
    // Why the site is left alone, once it keeps refusing: the pages it was not asked for are listed.
    let mut stopped: Option<String> = None;
    let mut untried = 0;
    let mut refused = BTreeSet::new();
    while let Some(u) = queue.pop_front() {
        if pages.len() >= options.max_pages {
            break;
        }
        if !options.ignore_robots
            && !robotstxt::DefaultMatcher::default().one_agent_allowed_by_robots(
                &rules,
                "mochi",
                u.as_str(),
            )
        {
            skipped.push(json!({"url":u,"reason":"robots.txt"}));
            continue;
        }
        if let Some(why) = &stopped {
            skipped.push(json!({"url":u,"reason":format!("not tried: {why}")}));
            untried += 1;
            if pages.len() + untried >= options.max_pages {
                break;
            }
            continue;
        }
        if let Some(last) = last_page {
            std::thread::sleep(delay.saturating_sub(Instant::elapsed(&last)));
        }
        last_page = Some(Instant::now());
        println!("  [{}] {u}", pages.len() + 1);
        let evidence_number = capture_number;
        capture_number += 1;
        let result = (|| -> Result<()> {
            let mut stable = false;
            for _ in 0..2 {
                let status =
                    visit(&u, |u| navigate_dom(&tab, u)).context("navigate source document")?;
                ensure!(status < 400, "HTTP {status}");
                stable = wait_until_complete(&tab);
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
            let mut structure = None;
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
                structure = Some(raw.to_owned());
            }
            let source_paths = if let Some(source) = source {
                // A page that cannot be kept is asked for again at every size.
                if let Err(error) = documents.keep(&tab, &u) {
                    println!("  Every size is a visit of its own: {error:#}");
                }
                evidence::capture_page(&tab, out, evidence_number, source, &base)
                    .context("capture source viewport")?
            } else {
                Vec::new()
            };
            // Not before: the page can still be given up at one of the captured sizes.
            if let Some(structure) = structure {
                let path = out
                    .join("analysis/pages")
                    .join(format!("page-{:05}.json", pages.len()));
                crate::util::write(out, &path, structure.as_bytes())?;
            }
            metadata
                .push(json!({"url":u,"final_url":final_url,"status":status,"title":data["title"],"source_evidence":source_paths}));
            pages.push(u.clone());
            Ok(())
        })();
        if let Err(err) = result {
            skipped.push(json!({"url":u,"reason":format!("{err:#}")}));
            stopped = pace::shared().closed(&u);
            if pace::shared().refuses(&u) {
                refused.insert(u);
            }
        }
    }
    let snapshots_of = |page: &Value| -> Vec<String> {
        let paths = page["source_evidence"].as_array().into_iter().flatten();
        paths.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    // Provenance for collectors that run after the clone (scripts/tokens/collect-scrolled-state.mjs):
    // the engine that took the snapshots and when the last page was captured, in Unix milliseconds.
    let browser_version = browser.get_version().ok().map(|v| v.product);
    let captured_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    if let Some(controls) = controls
        && stopped.is_none()
    {
        println!("  Operating the controls of {} pages", pages.len());
        let operator = operate::Operator {
            browser: browser.get_ws_url(),
            root: out,
            options: controls,
            place: operate::Place::Live(operate::Pause::of(&base, delay)),
            documents: &documents,
            saw: &*saw,
        };
        let captured: Vec<Vec<String>> = metadata.iter().map(snapshots_of).collect();
        // The pages are captured, whatever becomes of their controls.
        if let Err(error) = operator.run(&captured) {
            println!("  The controls were not operated: {error:#}");
        }
        // A host that has had enough of it is still asked for the files of the pages.
        pace::shared().reopen();
    }
    if let Some(why) = stopped {
        println!("Stopped: {why}; {untried} pages were not tried (see manifest.json)");
        // Refused as pages; the files of the pages that did load are asked for once more.
        pace::shared().reopen();
    }
    tab.deregister_response_handling_all()?;
    drop(tab);
    drop(browser);
    ensure!(!pages.is_empty(), "no pages loaded: {skipped:?}");
    let mut assets = assets
        .lock()
        .map_err(|_| anyhow::anyhow!("capture lock poisoned"))?
        .clone();
    // A page that was refused is not a file of another one.
    assets.retain(|url| !refused.contains(url));
    // What the captured pages show, or would at another width: scripts may have written it.
    let mut elsewhere = BTreeSet::new();
    let mut bases = BTreeSet::new();
    let most = assets.len() + MAX_NAMED;
    let mut left_out = BTreeSet::new();
    for snapshot in metadata.iter().flat_map(snapshots_of) {
        let snapshot = Path::new(&snapshot);
        let capture = evidence::load(out, snapshot)?;
        let operated = evidence::operated::load(out, snapshot)?;
        if let (Ok(page), Ok(base)) = (
            Url::parse(&capture.url),
            Url::parse(&capture.metadata.base_url),
        ) {
            bases.insert((page, base));
        }
        let shown = operated.map(|o| references::in_states(&capture, &o));
        for url in references::in_capture(&capture)
            .into_iter()
            .chain(shown.into_iter().flatten())
        {
            if !mirror::same_site(&url, &base) {
                elsewhere.insert(url);
            } else if assets.len() < most || assets.contains(&url) {
                assets.insert(url);
            } else {
                left_out.insert(url);
            }
        }
    }
    let site = out.join("site");
    let downloads = mirror::DownloadOptions {
        jobs: pipeline.jobs,
        cache_dir: pipeline.cache_dir.clone(),
    };
    let sources = source.map(|_| &*documents);
    let mut report = mirror::mirror_captured(&client, &pages, assets, &site, &downloads, sources)?;
    for url in left_out {
        let error = "not asked for: the captured pages name too many files";
        report.failures.push(json!({"url": url, "error": error}));
    }
    for (page, page_base) in &bases {
        let icons = references::icons(out, page, page_base).into_iter();
        elsewhere.extend(icons.filter(|url| !mirror::same_site(url, &base)));
    }
    if !elsewhere.is_empty() {
        external::copy(&base, &site, elsewhere, pipeline.jobs, &mut report)?;
    }
    edit::localize(&site, &base)?;
    if !options.keep_trackers {
        trackers::strip(&site)?;
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(
            &json!({"source":base,"render_backend":if software_gpu{"swiftshader"}else{"default"},"hide_scrollbars":source.is_some(),"browser":browser_version,"capturedAt":captured_at,"pages":metadata,"assets_fetched":report.assets_fetched,"external_fetched":report.external_fetched,"cache_revalidations":report.cache_revalidations,"failures":report.failures,"skipped":skipped,"external_hosts":*external.lock().map_err(|_|anyhow::anyhow!("capture lock poisoned"))?}),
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
