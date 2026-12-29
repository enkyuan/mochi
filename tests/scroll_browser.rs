//! Pages are scrolled in a real browser: what that shows, moves and draws is stored, and the
//! generated project says it as named motions. Only a loopback server, no remote services.
use axum::Router;
use mochi::{
    crawl,
    evidence::{
        self, Content, Viewport,
        motion::{Motion, Moving, Track},
    },
    operate,
    semantic::project::{Framework, Options, Project, StyleSource, assemble},
};
use std::{collections::BTreeMap, path::Path};
use tower_http::services::ServeDir;

const SIZES: [&str; 2] = ["1440x900", "375x812"];

/// The test site.
fn site() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site")
}

/// Serve a folder on a free port of this machine; the address ends with a slash.
async fn serve(site: std::path::PathBuf) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new().fallback_service(ServeDir::new(site));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

fn project(out: &Path) -> Project {
    let options = Options {
        framework: Framework::TanstackStart,
        viewport: None,
        routes: None,
        tokens: true,
        styles: StyleSource::Translated,
    };
    assemble(out, &options).unwrap()
}

/// Clone one page.
fn clone(url: &str, out: &Path) {
    let options = crawl::Options {
        max_pages: 1,
        extract: false,
        keep_trackers: false,
        ignore_robots: false,
    };
    let viewports: Vec<Viewport> = SIZES.iter().map(|v| v.parse().unwrap()).collect();
    let report = crawl::clone_with_controls(
        url,
        out,
        &options,
        &crawl::PipelineOptions::default(),
        &evidence::CaptureOptions { viewports },
        &operate::Options::of(0, true),
    )
    .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
}

struct Page {
    capture: evidence::Capture,
    motion: Motion,
}

impl Page {
    fn load(out: &Path, size: &str) -> Page {
        let snapshot = format!("reconstruction/pages/page-00000-{size}.json");
        let capture = evidence::load(out, Path::new(&snapshot)).unwrap();
        let motion = Motion::load(out, Path::new(&snapshot), &capture).unwrap();
        Page {
            motion: motion.unwrap(),
            capture,
        }
    }
    /// The class of an element, or its tag.
    fn called(&self, node: usize) -> &str {
        let Content::Element {
            tag, attributes, ..
        } = &self.capture.nodes[node].content
        else {
            panic!("a text moves");
        };
        let class = attributes.iter().find(|a| a.name == "class");
        class.map_or(tag, |c| c.value.split(' ').next().unwrap())
    }
    fn tracks(&self, called: &str, property: &str) -> Vec<&Track> {
        let own = |t: &&Track| t.property == property && self.called(t.node) == called;
        self.motion.tracks.iter().filter(own).collect()
    }
}

#[tokio::test]
#[ignore = "requires Chromium"]
async fn scrolling_a_page_is_recorded_and_written_as_motions() {
    let url = serve(site()).await;
    let done = tokio::task::spawn_blocking(move || check(&url));
    done.await.unwrap();
}

fn check(url: &str) {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("story");
    clone(&format!("{url}scroll/story/"), &out);
    let report = evidence::inspect(&out).unwrap();
    assert_eq!(report.motion.len(), 2, "{:?}", report.motion);
    for size in SIZES {
        let page = Page::load(&out, size);
        assert!(page.motion.whole && page.motion.back, "{size}");
        let window = f64::from(page.motion.viewport.height);
        // Every place is where the element comes to four fifths of the window.
        for title in page.tracks("chapter__title", "opacity") {
            let place = page.motion.boxes.iter().find(|b| b.node == title.node);
            let at = place.unwrap().top - 0.8 * window;
            let [(_, before), (y, after)] = title.down.as_slice() else {
                panic!("{size}: {title:?}");
            };
            assert_eq!((before.as_str(), after.as_str()), ("0", "1"));
            assert!((*y - at).abs() <= 80.0, "{size}: {y} instead of {at}");
            assert!(!title.up.is_empty(), "{size}: it goes back");
        }
        assert_eq!(page.tracks("chapter__title", "opacity").len(), 3);
        let note = page.tracks("chapter__note", "opacity");
        assert!(note[0].up.is_empty(), "{size}: what was shown stays");
        let delays: Vec<u32> = page
            .tracks("li", "opacity")
            .iter()
            .map(|t| t.delay)
            .collect();
        assert!(delays[0] < 200 && delays[2] >= 500, "{size}: {delays:?}");
        // It appears at a place, disappears further up, and fades with the scrolling later on.
        let caption = &page.tracks("chapter__caption", "opacity")[0];
        assert!(caption.down.len() > 4, "{size}: {caption:?}");
        // The line follows the page, so there are many values of it.
        assert!(page.tracks("path", "stroke-dashoffset")[0].down.len() > 5);
        let [canvas] = page.motion.canvases.as_slice() else {
            panic!("{size}: one canvas");
        };
        assert!(canvas.picture.is_none() && !canvas.alive, "{size}");
        assert!(canvas.frames.iter().all(|f| f.shapes.len() == 6), "{size}");
        assert!(
            canvas.frames.len() < 6,
            "{size}: rings that grow evenly need few frames"
        );
    }

    let written = project(&out);
    let text = |path: &str| -> String {
        let file = written.files.get(path);
        String::from_utf8(file.unwrap_or_else(|| panic!("no {path}")).clone()).unwrap()
    };
    let motions = text("src/motion/scroll-story.ts");
    println!("{motions}");
    let pages: BTreeMap<&String, String> = (written.files.iter())
        .filter(|(path, _)| path.ends_with(".tsx"))
        .map(|(path, bytes)| (path, String::from_utf8_lossy(bytes).into_owned()))
        .collect();
    let markup: String = pages.values().cloned().collect();
    // Titles do the same wherever they stand, so they have one motion and it is said once.
    assert_eq!(
        motions
            .matches("from: { opacity: 0, translate: '0px 16px' }")
            .count(),
        1
    );
    assert!(markup.contains("data-motion=\"rise\""), "{markup}");
    assert!(markup.contains("data-motion-delay"), "{markup}");
    assert!(motions.contains("once: true"));
    assert!(
        motions.contains("scene: 'page'"),
        "the header changes at once"
    );
    // What appears and fades later has a motion for each.
    let caption = markup.split("Three seeds").next().unwrap();
    let caption = &caption[caption.rfind("data-motion=\"").unwrap() + 13..];
    let own: Vec<&str> = caption.split('"').next().unwrap().split(' ').collect();
    assert_eq!(own.len(), 2, "{own:?}");
    let of = |name: &str| {
        let written = [format!("  {name}: {{\n"), format!("  '{name}': {{\n")];
        let mut all = written.iter().filter_map(|w| motions.split_once(w));
        all.next().unwrap().1.split("\n  },").next().unwrap()
    };
    let (steps, follows): (Vec<_>, Vec<_>) = own
        .iter()
        .map(|n| of(n))
        .partition(|m| m.contains("steps:"));
    assert!(steps[0].contains("back:"), "{steps:?}");
    assert!(
        follows[0].contains("goesOn: true") && follows[0].contains("scrub:"),
        "{follows:?}"
    );
    assert!(markup.contains("data-drawing=\"rings\""));
    for path in [
        "src/lib/motion.ts",
        "src/lib/drawing.ts",
        "src/lib/scroll.ts",
        "src/lib/shapes.ts",
    ] {
        text(path);
    }
    let drawing: serde_json::Value =
        serde_json::from_str(&text("public/drawings/scroll-story-rings-375.json")).unwrap();
    assert_eq!(
        drawing["frames"][0]["shapes"][0]["dots"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let page = text("src/pages/scroll-story.tsx");
    assert!(page.contains("useMotion(motions)") && page.contains("useShapes(shapes)"));
    // The line is another one on a phone, and starts as long as it is there.
    let shapes: serde_json::Value =
        serde_json::from_str(&text("src/data/scroll-story-shapes.json")).unwrap();
    let small = &shapes["root"]["0"]["path 1"];
    assert_eq!(small["d"], "M10 10 C 60 10 60 120 290 120", "{shapes}");
    assert!(small["stroke-dasharray"].is_string(), "{shapes}");
    assert!(markup.contains("strokeDasharray"), "{markup}");

    // What the page of a phone does not have is not shown there.
    let aside = markup.split("Only on wide screens").next().unwrap();
    let aside = &aside[aside.rfind("<p").unwrap()..];
    assert!(
        aside.contains("hidden") && aside.contains("min-[600px]:"),
        "{aside}"
    );

    // Another file for a phone.
    let leaf = markup.split("<source").nth(1).expect("a source");
    let leaf = leaf.split("/>").next().unwrap();
    assert!(
        leaf.contains("media=\"(max-width: 599px)\"") && leaf.contains("srcSet=\"data:image/svg"),
        "{leaf}"
    );
    // The browser has a mouse, so what the page does without one is not there.
    let picture = markup.split("<source").next().unwrap();
    let picture = &picture[picture.rfind("<picture").expect("a picture")..];
    assert!(!picture.contains("data-motion"), "{picture}");
    // How far a line is drawn is said once, in its style.
    assert!(!markup.contains("stroke-dash"), "{markup}");

    // Without the recording the project says so.
    std::fs::remove_dir_all(out.join("reconstruction/motion")).unwrap();
    let still = project(&out);
    assert!(!still.files.contains_key("src/lib/motion.ts"));
    assert!(
        still
            .report
            .gaps
            .iter()
            .any(|g| g.contains("were not scrolled"))
    );
}

/// A page whose scripts have names and habits of their own.
const ODD: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width"><title>Odd</title><link rel="icon" href="data:,"><style>
*{box-sizing:border-box}body{margin:0;font:16px/1.5 sans-serif}
.top{position:fixed;inset:0 0 auto;height:60px;background:#fff;transition:transform .2s}
.top.away{transform:translateY(-60px)}
.bar{position:fixed;top:0;left:0;height:4px;width:0;background:#c30}
.slides{padding-top:80px}.slide{height:20px;opacity:.3}.slide.on{opacity:1}
section{height:900px;padding:60px}
.card{opacity:0;transform:translateY(40px);transition:opacity .3s,transform .3s}
.card.in{opacity:1;transform:none}.note{opacity:0}
</style><script>class Map{} function scrollTo(name){document.querySelector(name).focus()}</script></head><body>
<header class="top">Odd</header><div class="bar"></div>
<div class="slides"><p class="slide on">One</p><p class="slide">Two</p><p class="slide">Three</p></div>
<canvas id="ring" width="200" height="100"></canvas>
<section><p class="card">First</p></section><section><p class="card">Second</p></section>
<section><p class="card">Third</p><h2 class="note">Note</h2></section>
<details><summary>More</summary><p class="card">Fourth</p></details>
<script>
const all = (s) => [...document.querySelectorAll(s)];
document.body.className = innerWidth < 800 ? 'small' : 'large';
const seen = new IntersectionObserver((es) => es.forEach((e) => e.isIntersecting && e.target.classList.add('in')));
all('.card').forEach((e) => seen.observe(e));
new IntersectionObserver(([e], all) => {
  if (!e.isIntersecting) return;
  e.target.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 400, fill: 'forwards' });
  e.target.style.transform = 'translateY(0px)';
  all.disconnect();
}).observe(document.querySelector('.note'));
let last = 0;
addEventListener('scroll', () => {
  document.querySelector('.top').classList.toggle('away', scrollY > last && scrollY > 100);
  last = scrollY;
  document.querySelector('.bar').style.width = 100 * scrollY / (document.documentElement.scrollHeight - innerHeight) + '%';
});
let at = 0;
setInterval(() => { at = (at + 1) % 3; all('.slide').forEach((e, i) => e.classList.toggle('on', i === at)); }, 2500);
const g = document.getElementById('ring').getContext('2d');
g.lineTo(NaN, 3); g.arc(50, 50, 40, 0, 7); g.arc(50, 50, 20, 0, 7); g.fill('evenodd');
</script></body></html>"##;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires Chromium; explicit opt-in never downloads"]
async fn an_odd_page_is_scrolled_as_well() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("index.html"), ODD).unwrap();
    let url = serve(folder.path().to_owned()).await;
    let done = tokio::task::spawn_blocking(move || check_odd(&url));
    done.await.unwrap();
}

fn check_odd(url: &str) {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("odd");
    clone(url, &out);
    for size in SIZES {
        let page = Page::load(&out, size);
        assert!(page.motion.issues.is_empty(), "{:?}", page.motion.issues);
        assert!(page.motion.whole && page.motion.back, "{size}");
        // Nobody scrolls for the slides to change.
        assert!(page.tracks("slide", "opacity").is_empty(), "{size}");
        assert!(page.tracks("card", "opacity").len() >= 2, "{size}");
        // What a rule says is less than an animation that stays.
        assert!(page.tracks("note", "opacity")[0].kept, "{size}");
        assert!(page.tracks("card", "opacity").iter().all(|t| !t.kept));
        let canvas = &page.motion.canvases[0];
        assert_eq!(canvas.why.as_deref(), Some("evenodd"));
        assert!(canvas.picture.is_some(), "{size}");
    }
    let written = project(&out);
    let text = |path: &str| String::from_utf8_lossy(&written.files[path]).into_owned();
    let motions = text("src/motion/home.ts");
    println!("{motions}");
    // The header comes back wherever the page is scrolled up, the bar is about all of the page.
    assert!(motions.contains("back: 'up'"));
    assert!(motions.contains("scene: 'whole-page'"));
    assert_eq!(motions.matches("holds: true").count(), 1);
    // A transform that does nothing is one: it moves a text by less than a pixel.
    assert!(motions.contains("{ opacity: 1, transform: 'translateY(0px)' }"));
    assert!(motions.contains("scrub: [[0, 0], [1, 1]]"));
    let markup: String = (written.files.iter())
        .filter(|(path, _)| path.ends_with(".tsx"))
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
        .collect();
    // The class of the page is another one on a phone, and still it is there.
    assert!(!markup.contains("max-[800px]:hidden"), "{markup}");
    // Nobody saw the last card, in its closed panel: it appears like the others.
    let before = markup.split("Fourth").next().unwrap();
    let tag = &before[before.rfind('<').unwrap()..];
    let card = markup.split("function CardText").nth(1).unwrap();
    let card = card.split("\n}").next().unwrap();
    let has = [tag, card].map(|text| text.contains("motion=\"rise"));
    assert!(has.contains(&true), "{tag} {card}");
}

/// Rays that turn with a dot on each, dots that run along lines, and one that never comes back.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires Chromium; explicit opt-in never downloads"]
async fn drawings_that_go_on_moving_are_recorded_until_they_repeat() {
    let url = serve(site()).await;
    let done = tokio::task::spawn_blocking(move || check_moving(&url));
    done.await.unwrap();
}

/// Some frames take a quarter of a second, and the script counts only a part of that. What is
/// recorded has to be what it does on a page that keeps up.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires Chromium; explicit opt-in never downloads"]
async fn a_long_frame_does_not_upset_what_goes_on_moving() {
    let url = serve(site()).await;
    let done = tokio::task::spawn_blocking(move || {
        let root = tempfile::tempdir().unwrap();
        let out = root.path().join("busy");
        clone(&format!("{url}scroll/busy/"), &out);
        for size in SIZES {
            check_hand(&Page::load(&out, size), size);
        }
    });
    done.await.unwrap();
}

fn check_hand(page: &Page, size: &str) {
    const ROUND: f64 = 2400.0;
    assert_eq!(page.motion.moving.len(), 1, "{size}");
    let hand = &page.motion.moving[0].parts[0];
    assert!(
        (hand.every - ROUND).abs() <= 0.01 * ROUND,
        "{size}: {}",
        hand.every
    );
    // How far it is ahead of a hand that turns evenly, in milliseconds.
    let ahead = |(at, values): &(f64, Vec<String>)| {
        let numbers = values[0].split(' ').filter_map(|n| n.parse::<f64>().ok());
        let numbers: Vec<f64> = numbers.collect();
        let angle = (numbers[3] - 150.0).atan2(numbers[2] - 150.0);
        (angle / std::f64::consts::TAU * ROUND - at).rem_euclid(ROUND)
    };
    // The second frame waits for the time to pass, which then has passed for the page as well.
    let later = hand.frames.iter().filter(|(at, _)| *at > 500.0);
    let all: Vec<f64> = later.map(ahead).collect();
    assert!(all.len() > 10, "{size}: {}", all.len());
    let off = |a: f64| (a - all[0] + ROUND / 2.0).rem_euclid(ROUND) - ROUND / 2.0;
    let most = all.iter().map(|a| off(*a).abs()).fold(0.0, f64::max);
    println!("{size}: every {}, off by {most} ms", hand.every);
    assert!(most <= 5.0, "{size}: {most} ms off");
}

fn check_moving(url: &str) {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("moving");
    clone(&format!("{url}scroll/moving/"), &out);
    let near = |value: f64, wanted: f64| (value - wanted).abs() <= 0.03 * wanted;
    for size in SIZES {
        let page = Page::load(&out, size);
        assert!(page.motion.issues.is_empty(), "{:?}", page.motion.issues);
        // None of it is an effect of scrolling.
        assert_eq!(page.motion.tracks.len(), 0, "{size}");
        let of = |class: &str| {
            let own = |m: &&Moving| page.called(m.node.unwrap()) == class;
            let mut all = page.motion.moving.iter().filter(own);
            let one = all.next().unwrap_or_else(|| panic!("{size}: {class}"));
            assert!(all.next().is_none(), "{size}: {class} twice");
            &one.parts
        };
        // A turn takes 16 seconds, but two of eight rays later it looks the same.
        let (lines, dots): (Vec<_>, Vec<_>) =
            of("rays").iter().partition(|part| part.node.is_some());
        assert!(lines.len() >= 8 && dots.len() >= 5, "{size}");
        let turn = lines[0].every;
        assert!(near(turn, 2000.0), "{size}: {turn}");
        assert!(lines.iter().all(|part| part.every == turn));
        // A dot would come again after 2.5 seconds, when its ray is somewhere else.
        for dot in dots {
            assert_eq!(dot.every, 2.0 * turn, "{size}");
            let own = dot.own.as_ref().unwrap();
            assert_eq!(
                (own.tag.as_str(), own.look["r"].as_str()),
                ("circle", "2px")
            );
            assert_eq!(own.look["fill"], "rgb(194, 65, 12)");
            assert!(!own.look.contains_key("opacity"), "it is moved");
        }
        // Each of these comes again when its own line is done.
        let mut every: Vec<f64> = of("lines").iter().map(|part| part.every).collect();
        every.sort_by(f64::total_cmp);
        assert!(
            near(every[0], 2000.0) && near(every[1], 3200.0),
            "{every:?}"
        );
        assert!(of("wanders").is_empty(), "{size}");
    }
    let written = project(&out);
    let text = |path: &str| String::from_utf8_lossy(&written.files[path]).into_owned();
    let motions = text("src/motion/scroll-moving.ts");
    println!("{motions}");
    assert!(motions.contains("export const moving: Record<string, Moving>"));
    assert!(!motions.contains("wanders"), "{motions}");
    assert!(text("src/pages/scroll-moving.tsx").contains("useMoving(moving)"));
    assert!(written.files.contains_key("src/lib/moving.ts"));
    let rays: serde_json::Value =
        serde_json::from_str(&text("public/drawings/scroll-moving-rays-moving-375.json")).unwrap();
    let parts = rays.as_array().unwrap();
    assert!(parts.iter().any(|p| p["shape"] == "path 1"), "{rays}");
    assert!(
        parts.iter().any(|p| p["added"]["inside"] == "svg"),
        "{rays}"
    );
    let gaps = &written.report.gaps;
    let still = |g: &&String| g.contains("go on moving without coming back");
    assert_eq!(gaps.iter().filter(still).count(), 2, "{gaps:?}");
}
