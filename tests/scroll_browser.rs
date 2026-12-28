//! Pages are scrolled in a real browser: what that shows, moves and draws is stored, and the
//! generated project says it as named motions. Only a loopback server, no remote services.
use axum::Router;
use mochi::{
    crawl,
    evidence::{
        self, Content, Viewport,
        motion::{Motion, Track},
    },
    operate,
    semantic::project::{Framework, Options, Project, StyleSource, assemble},
};
use std::{collections::BTreeMap, path::Path};
use tower_http::services::ServeDir;

const SIZES: [&str; 2] = ["1440x900", "375x812"];

/// Serve the test site on a free port of this machine; the address ends with a slash.
async fn serve() -> String {
    let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site");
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

/// Clone the page `story` of the test site.
fn clone(url: &str, out: &Path) {
    let options = crawl::Options {
        max_pages: 1,
        extract: false,
        keep_trackers: false,
        ignore_robots: false,
    };
    let viewports: Vec<Viewport> = SIZES.iter().map(|v| v.parse().unwrap()).collect();
    let report = crawl::clone_with_controls(
        &format!("{url}scroll/story/"),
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
    let url = serve().await;
    let done = tokio::task::spawn_blocking(move || check(&url));
    done.await.unwrap();
}

fn check(url: &str) {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("story");
    clone(url, &out);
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
