use mochi::{cache::fingerprint, evidence};
use serde_json::{Value, json};
use std::path::Path;

fn element(parent: Value, tag: &str) -> Value {
    json!({"parent":parent,"kind":"element","tag":tag,"namespace":"http://www.w3.org/1999/xhtml",
        "attributes":[],"style":0,"pseudo":{},"control":null,"bounds":{"x":0,"y":0,"width":200,"height":20}})
}
fn fixture() -> Value {
    json!({"schema_version":1,"url":"https://example.test/?variant=one",
        "metadata":{"title":"A page","base_url":"https://example.test/","lang":"en","doctype":"html","canonical":null,"meta":[]},
        "viewport":{"width":200,"height":200},"color_scheme":"light","state":"initial","scope":"light-dom-cssom-before-after",
        "nodes":[element(Value::Null,"html"),element(json!(0),"body"),
            {"parent":1,"kind":"text","value":"before ".repeat(200)},element(json!(1),"em"),
            {"parent":3,"kind":"text","value":"inside 🙂"},{"parent":1,"kind":"text","value":" after 🙂"}],
        "styles":[{"display":"block","font-size":"20px","--brand":"#123456"}],
        "stylesheets":[{"href":null,"base_url":"https://example.test/","disabled":false,"media":"","rules":["@media (max-width: 500px) { body { color: red; } }"],"readable":true}],
        "fonts":[{"stylesheet":0,"descriptors":{"font-family":"Fixture","font-display":"swap","src":"url(/font.woff2)"}}],
        "resources":[],"screenshot":{"path":"reconstruction/screens/fixture.png","sha256":fingerprint(include_bytes!("fixtures/source-reference.png"))},
        "complete":true,"issues":[]})
}
fn save(root: &Path, value: &Value) {
    std::fs::create_dir_all(root.join("reconstruction/pages")).unwrap();
    std::fs::create_dir_all(root.join("reconstruction/screens")).unwrap();
    std::fs::create_dir_all(root.join("reconstruction/manifests")).unwrap();
    std::fs::write(root.join("reconstruction/manifests/one.json"), serde_json::to_vec(&json!({"schema_version":1,"url":value["url"],"viewports":[value["viewport"].clone()],"snapshots":["reconstruction/pages/one.json"]})).unwrap()).unwrap();
    std::fs::write(
        root.join("reconstruction/pages/one.json"),
        serde_json::to_vec(value).unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("reconstruction/screens/fixture.png"),
        include_bytes!("fixtures/source-reference.png"),
    )
    .unwrap();
}

#[test]
fn full_content_survives_and_legacy_projection_preserves_mixed_text_positions() {
    let root = tempfile::tempdir().unwrap();
    let mut value = fixture();
    for i in 0..50 {
        value["nodes"][1]["attributes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":format!("data-{i}"),"namespace":null,"value":"custom"}));
    }
    save(root.path(), &value);
    let capture = evidence::load(root.path(), Path::new("reconstruction/pages/one.json")).unwrap();
    capture.require_complete().unwrap();
    assert!(matches!(&capture.nodes[2].content,evidence::Content::Text{value} if value.len()>512));
    let projected = capture.to_analysis_snapshot().unwrap();
    assert_eq!(projected.nodes[0].text_slots, Some(vec![0, 1]));
    assert_eq!(projected.nodes[1].parent, Some(0));
    assert!(projected.nodes[0].attributes.is_empty());
    assert!(projected.nodes[0].text.encode_utf16().count() <= 512);
    let analysis = root.path().join("analysis/pages");
    std::fs::create_dir_all(&analysis).unwrap();
    std::fs::write(
        analysis.join("one.json"),
        serde_json::to_vec(&projected).unwrap(),
    )
    .unwrap();
    assert_eq!(
        mochi::analysis::analyze(root.path())
            .unwrap()
            .templates
            .len(),
        1
    );
    assert_eq!(capture.styles[0]["--brand"], "#123456");
    assert!(capture.stylesheets[0].rules[0].contains("@media"));
    assert_eq!(capture.fonts[0].descriptors["font-display"], "swap");
    let first = evidence::inspect(root.path()).unwrap();
    assert_eq!(first.complete, 1);
    let report = std::fs::read(root.path().join("reconstruction/report.json")).unwrap();
    std::fs::remove_file(root.path().join("reconstruction/pages/one.json")).unwrap();
    assert!(evidence::inspect(root.path()).is_err());
    assert_eq!(
        report,
        std::fs::read(root.path().join("reconstruction/report.json")).unwrap()
    );
    save(root.path(), &value);
    std::fs::write(root.path().join("reconstruction/pages/orphan.json"), b"{}").unwrap();
    assert!(
        evidence::inspect(root.path())
            .unwrap_err()
            .to_string()
            .contains("no manifest")
    );
    std::fs::remove_file(root.path().join("reconstruction/pages/orphan.json")).unwrap();
    std::fs::write(root.path().join("manifest.json"), serde_json::to_vec(&json!({"pages":[{"source_evidence":["reconstruction/pages/one.json","reconstruction/pages/missing-page.json"]}]})).unwrap()).unwrap();
    assert!(
        evidence::inspect(root.path())
            .unwrap_err()
            .to_string()
            .contains("inventory")
    );
    std::fs::remove_file(root.path().join("manifest.json")).unwrap();
    evidence::inspect(root.path()).unwrap();
    assert_eq!(
        report,
        std::fs::read(root.path().join("reconstruction/report.json")).unwrap()
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_mochi"))
        .arg("check-evidence")
        .arg(root.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn invalid_evidence_and_changed_screenshots_preserve_the_previous_report() {
    let root = tempfile::tempdir().unwrap();
    save(root.path(), &fixture());
    evidence::inspect(root.path()).unwrap();
    let report = std::fs::read(root.path().join("reconstruction/report.json")).unwrap();
    for case in 0..12 {
        let mut bad = fixture();
        match case {
            0 => bad["schema_version"] = json!(2),
            1 => bad["nodes"][1]["parent"] = json!(1),
            2 => bad["nodes"][3]["parent"] = json!(2),
            3 => bad["nodes"][1]["style"] = json!(99),
            4 => bad["nodes"][1]["pseudo"] = json!({"::before":99}),
            5 => bad["fonts"][0]["stylesheet"] = json!(9),
            6 => bad["issues"] = json!([{"code":"node_limit","detail":"partial","node":null}]),
            7 => bad["screenshot"]["path"] = json!("reconstruction/screens/../outside.png"),
            8 => bad["url"] = json!("file:///private/input"),
            9 => bad["nodes"][1]["bounds"]["width"] = json!(-1),
            10 => bad["viewport"]["width"] = json!(375),
            _ => {
                bad["resources"] =
                    json!([{"url":"/image.png","initiator":"img","response_status":1000}])
            }
        }
        save(root.path(), &bad);
        assert!(evidence::inspect(root.path()).is_err(), "case {case}");
        assert_eq!(
            report,
            std::fs::read(root.path().join("reconstruction/report.json")).unwrap()
        );
    }
    save(root.path(), &fixture());
    std::fs::write(
        root.path().join("reconstruction/screens/fixture.png"),
        b"changed",
    )
    .unwrap();
    assert!(
        evidence::inspect(root.path())
            .unwrap_err()
            .to_string()
            .contains("digest")
    );
    std::fs::write(
        root.path().join("reconstruction/pages/one.json"),
        vec![b' '; evidence::MAX_BYTES as usize + 1],
    )
    .unwrap();
    assert!(
        evidence::inspect(root.path())
            .unwrap_err()
            .to_string()
            .contains("byte limit")
    );
    assert_eq!(
        report,
        std::fs::read(root.path().join("reconstruction/report.json")).unwrap()
    );
}

#[test]
fn incomplete_evidence_is_inspectable_but_never_ready_for_projection_or_cli_validation() {
    let root = tempfile::tempdir().unwrap();
    let mut value = fixture();
    value["complete"] = json!(false);
    value["issues"] =
        json!([{"code":"stylesheet_unavailable","detail":"Remote CSSOM unavailable","node":null}]);
    value["stylesheets"][0]["readable"] = json!(false);
    save(root.path(), &value);
    assert_eq!(evidence::inspect(root.path()).unwrap().complete, 0);
    let capture = evidence::load(root.path(), Path::new("reconstruction/pages/one.json")).unwrap();
    assert!(capture.to_analysis_snapshot().is_err());
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_mochi"))
        .arg("check-evidence")
        .arg(root.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("incomplete"));
}

#[test]
fn source_options_fail_before_network_or_output_and_legacy_inputs_are_not_source_evidence() {
    use mochi::crawl;
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("clone");
    let viewport = evidence::Viewport {
        width: 375,
        height: 812,
    };
    for viewports in [
        vec![],
        vec![viewport.clone(); 2],
        vec![evidence::Viewport {
            width: 0,
            height: 812,
        }],
    ] {
        assert!(
            crawl::clone_with_evidence(
                "http://127.0.0.1:1",
                &out,
                &crawl::Options {
                    max_pages: 1,
                    extract: false,
                    keep_trackers: false,
                    ignore_robots: false
                },
                &crawl::PipelineOptions::default(),
                &evidence::CaptureOptions { viewports }
            )
            .is_err()
        );
        assert!(!out.exists());
    }
    for args in [
        vec!["--source-viewports", "375x812"],
        vec!["--source-evidence", "--source-viewports", "0x812"],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_mochi"))
            .args(["clone", "http://127.0.0.1:1"])
            .args(args)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(!out.exists());
    }
    std::fs::create_dir_all(root.path().join("analysis/pages")).unwrap();
    assert!(
        evidence::inspect(root.path())
            .unwrap_err()
            .to_string()
            .contains("--source-evidence")
    );
}

#[cfg(unix)]
#[test]
fn symlinked_evidence_or_screenshot_cannot_escape_the_clone() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    save(root.path(), &fixture());
    std::fs::write(outside.path().join("keep"), "untouched").unwrap();
    let png = root.path().join("reconstruction/screens/fixture.png");
    std::fs::remove_file(&png).unwrap();
    std::os::unix::fs::symlink(outside.path().join("keep"), &png).unwrap();
    assert!(evidence::inspect(root.path()).is_err());
    assert_eq!(
        std::fs::read_to_string(outside.path().join("keep")).unwrap(),
        "untouched"
    );
    std::fs::remove_file(&png).unwrap();
    save(root.path(), &fixture());
    let input = root.path().join("reconstruction/pages/one.json");
    std::fs::remove_file(&input).unwrap();
    std::os::unix::fs::symlink(outside.path().join("keep"), &input).unwrap();
    assert!(evidence::inspect(root.path()).is_err());
}

#[test]
fn surface_pixels_are_required_bound_and_integrity_checked() {
    let root = tempfile::tempdir().unwrap();
    let mut value = fixture();
    value["nodes"][3]["tag"] = json!("canvas");
    let surface = json!({"kind":"raster","mode":"open","css":[],"base_url":"https://example.test/","children":[],"image":null,"bounds":{"x":0,"y":0,"width":200,"height":200}});
    value["surfaces"] = json!({"3":surface});
    let capture: evidence::Capture = serde_json::from_value(value.clone()).unwrap();
    assert!(
        capture
            .require_complete()
            .unwrap_err()
            .to_string()
            .contains("pixels")
    );
    let png = include_bytes!("fixtures/source-reference.png");
    value["surfaces"]["3"]["image"] =
        json!({"path":"reconstruction/surfaces/scene.png","sha256":fingerprint(png)});
    save(root.path(), &value);
    std::fs::create_dir(root.path().join("reconstruction/surfaces")).unwrap();
    std::fs::write(root.path().join("reconstruction/surfaces/scene.png"), png).unwrap();
    evidence::load(root.path(), Path::new("reconstruction/pages/one.json"))
        .unwrap()
        .require_complete()
        .unwrap();
    std::fs::write(
        root.path().join("reconstruction/surfaces/scene.png"),
        b"changed",
    )
    .unwrap();
    assert!(evidence::load(root.path(), Path::new("reconstruction/pages/one.json")).is_err());
    value["surfaces"]["3"]["children"] = json!([999]);
    assert!(
        serde_json::from_value::<evidence::Capture>(value)
            .unwrap()
            .validate()
            .is_err()
    );
}

#[test]
fn a_capture_without_scroll_offsets_loads_and_recorded_offsets_are_distances() {
    let root = tempfile::tempdir().unwrap();
    let mut value = fixture();
    save(root.path(), &value);
    let capture = evidence::load(root.path(), Path::new("reconstruction/pages/one.json")).unwrap();
    assert!(capture.nodes.iter().all(|n| matches!(
        &n.content,
        evidence::Content::Text { .. } | evidence::Content::Element { scroll: None, .. }
    )));
    value["nodes"][3]["scroll"] = json!({"left": 120.0, "top": 0.0});
    save(root.path(), &value);
    let capture = evidence::load(root.path(), Path::new("reconstruction/pages/one.json")).unwrap();
    assert!(matches!(
        &capture.nodes[3].content,
        evidence::Content::Element { scroll: Some(s), .. } if s.left == 120.0 && s.top == 0.0
    ));
    // A raw right-to-left `scrollLeft` (negative) is not a distance from the start.
    value["nodes"][3]["scroll"] = json!({"left": -120.0, "top": 0.0});
    save(root.path(), &value);
    assert!(
        evidence::load(root.path(), Path::new("reconstruction/pages/one.json"))
            .unwrap_err()
            .to_string()
            .contains("scroll offset")
    );
}

/// In Chromium, on tests/fixtures/site/scroll/panes/: every pane is scrolled at load and the
/// capture script records how far each is from its scroll start, where a right-to-left row and a
/// reversed column report a negative raw `scrollLeft`/`scrollTop`; an unscrolled pane has none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires installed Chrome; run cargo test --test evidence -- --ignored"]
async fn captured_scroll_offsets_are_distances_from_the_scroll_start() {
    let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site");
    let app = axum::Router::new().fallback_service(tower_http::services::ServeDir::new(site));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/scroll/panes/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let scrolls = tokio::task::spawn_blocking(move || {
        let mut options = headless_chrome::LaunchOptions::default_builder();
        options.window_size(Some((1440, 900)));
        if let Some(path) = std::env::var_os("MOCHI_CHROME") {
            options.path(Some(path.into()));
        }
        let browser = headless_chrome::Browser::new(options.build().unwrap()).unwrap();
        let tab = browser.new_tab().unwrap();
        tab.navigate_to(&url).unwrap().wait_until_navigated().unwrap();
        let limits = json!({"bytes": evidence::MAX_BYTES, "nodes": evidence::MAX_NODES, "depth": 256,
            "styles": 4096, "rules": 20000, "value_bytes": 1048576});
        let script = format!("({})({limits})", evidence::CAPTURE_SCRIPT);
        let raw = tab.evaluate(&script, true).unwrap().value.unwrap();
        let capture: evidence::Capture = serde_json::from_str(raw.as_str().unwrap()).unwrap();
        capture.validate().unwrap();
        let scrolls: Vec<_> = capture
            .nodes
            .iter()
            .filter_map(|n| match &n.content {
                evidence::Content::Element {
                    attributes, scroll, ..
                } => Some((
                    attributes.iter().find(|a| a.name == "id")?.value.clone(),
                    scroll.as_ref().map(|s| (s.left, s.top)),
                )),
                _ => None,
            })
            .collect();
        scrolls
    })
    .await
    .unwrap();
    server.abort();
    let expected: Vec<(String, Option<(f64, f64)>)> = vec![
        ("down".into(), Some((0.0, 50.0))),
        ("rtl".into(), Some((30.0, 0.0))),
        ("reverse".into(), Some((0.0, 40.0))),
        ("rest".into(), None),
    ];
    assert_eq!(scrolls, expected);
}

/// A scrolled-state file for the 200x200 snapshot `reconstruction/pages/one.json` of `root`,
/// measured for that snapshot and the capture's `manifest.json` (both must exist when `source`
/// is given): live at the snapshot's origin, replay at a loopback `mochi serve`.
fn scrolled(root: &Path, source: Option<&str>, truncated: bool) -> Value {
    let mut state = json!({"version": 3, "viewport": "200x200", "scroll_height": 900, "elements": 4,
        "changed": [["1", "em", "", {"opacity": ["0", "1"]}]], "shown": ["1"]});
    if let Some(kind) = source {
        let digest = |path: &str| fingerprint(&std::fs::read(root.join(path)).unwrap());
        let page: Value = serde_json::from_slice(
            &std::fs::read(root.join("reconstruction/pages/one.json")).unwrap(),
        )
        .unwrap();
        let live = url::Url::parse(page["url"].as_str().unwrap())
            .unwrap()
            .origin()
            .ascii_serialization();
        state["source"] = json!({"kind": kind, "origin": if kind == "replay" { "http://127.0.0.1:47000".into() } else { live },
            "captureManifestSha256": digest("manifest.json"), "snapshotSha256": digest("reconstruction/pages/one.json"),
            "collectedAt": "2026-11-29T00:00:00.000Z", "gapSeconds": 4});
        state["completeness"] = json!({"reachedScrollY": if truncated { 300 } else { 700 }, "scrollHeight": 900,
            "steps": 18, "truncated": truncated});
        state["trace"] = json!({"wheel": 80, "entries": [{"path": "1", "first": 160, "kind": "once",
            "flips": [[160, "down", true]], "classes": [["in", "+", 160, "down"]], "attributes": [],
            "inline": {}, "writers": ["transition:opacity"], "owner": ["1", "class"]},
            {"path": "0", "first": null, "kind": "animated", "flips": [[0, "load", true]], "classes": [],
            "attributes": [], "inline": {}, "writers": ["waapi"], "owner": null}]});
    }
    state
}

/// The clone manifest of a capture whose only page has the snapshot `one.json`.
fn clone_manifest(root: &Path, extra: &str) {
    std::fs::write(
        root.join("manifest.json"),
        format!(r#"{{"pages":[{{"source_evidence":["reconstruction/pages/one.json"]}}]{extra}}}"#),
    )
    .unwrap();
}

#[test]
fn check_evidence_validates_scrolled_states_against_their_snapshots() {
    let root = tempfile::tempdir().unwrap();
    save(root.path(), &fixture());
    clone_manifest(root.path(), "");
    let live = root.path().join("reconstruction/scrolled");
    let replay = live.join("replay");
    std::fs::create_dir_all(&replay).unwrap();
    let write = |dir: &Path, name: &str, value: &Value| {
        std::fs::write(dir.join(name), serde_json::to_vec(value).unwrap()).unwrap()
    };
    let error = |root: &Path| evidence::inspect(root).unwrap_err().to_string();
    let state = |kind: Option<&str>| scrolled(root.path(), kind, false);
    // A file written before the collector recorded its source loads as source "unknown".
    write(&live, "one.json", &state(None));
    let report = evidence::inspect(root.path()).unwrap();
    assert_eq!(report.scrolled.len(), 1);
    assert_eq!(report.scrolled[0].source, evidence::ScrolledOrigin::Unknown);
    assert_eq!(report.scrolled[0].trace_entries, None);
    write(&live, "one.json", &state(Some("live")));
    write(&replay, "one.json", &state(Some("replay")));
    let report = evidence::inspect(root.path()).unwrap();
    let sources: Vec<_> = report
        .scrolled
        .iter()
        .map(|s| (s.file.as_str(), s.source))
        .collect();
    assert_eq!(
        sources,
        [
            (
                "reconstruction/scrolled/one.json",
                evidence::ScrolledOrigin::Live
            ),
            (
                "reconstruction/scrolled/replay/one.json",
                evidence::ScrolledOrigin::Replay
            )
        ]
    );
    assert_eq!(report.scrolled[0].trace_entries, Some(2));
    // Each refused file, alone in the live place, with the reason check-evidence gives.
    let refused = |value: &Value, reason: &str| {
        write(&live, "one.json", value);
        let message = error(root.path());
        assert!(message.contains(reason), "{reason}: {message}");
    };
    std::fs::remove_file(replay.join("one.json")).unwrap();
    refused(
        &scrolled(root.path(), Some("live"), true),
        "truncated scroll",
    );
    refused(&state(Some("replay")), "stored as live");
    let edit = |change: &dyn Fn(&mut Value), reason: &str| {
        let mut value = state(Some("live"));
        change(&mut value);
        refused(&value, reason);
    };
    edit(&|v| v["version"] = json!(2), "format version 2");
    edit(&|v| v["viewport"] = json!("1440x900"), "viewport disagrees");
    edit(
        &|v| v["elements"] = json!(evidence::MAX_NODES + 1),
        "element limit",
    );
    edit(&|v| v["elements"] = json!(1), "element limit");
    // More changed or shown entries than elements, with the trace within the bound.
    for list in ["changed", "shown"] {
        edit(
            &|v| {
                v.as_object_mut().unwrap().remove("trace");
                let first = v[list][0].clone();
                v[list] = json!([first.clone(), first]);
                v["elements"] = json!(1);
            },
            "element limit",
        );
    }
    edit(
        &|v| {
            v.as_object_mut().unwrap().remove("completeness");
        },
        "without completeness",
    );
    // Provenance: another capture manifest (a recapture since), another snapshot, none named
    // (a URL-mode run), a live file measured elsewhere, a replay one that is not loopback.
    edit(
        &|v| v["source"]["captureManifestSha256"] = json!("00"),
        "another capture manifest",
    );
    edit(
        &|v| v["source"]["snapshotSha256"] = json!("00"),
        "another snapshot",
    );
    edit(
        &|v| {
            v["source"]["captureManifestSha256"] = Value::Null;
            v["source"]["snapshotSha256"] = Value::Null;
        },
        "does not name the capture manifest",
    );
    edit(
        &|v| v["source"]["origin"] = json!("https://elsewhere.example"),
        "not at its snapshot's origin",
    );
    // Completeness must reach the bottom it records, of the file's own scroll height.
    edit(
        &|v| v["completeness"]["reachedScrollY"] = json!(600),
        "misses its bottom",
    );
    edit(
        &|v| v["completeness"]["scrollHeight"] = json!(1),
        "misses its bottom",
    );
    edit(
        &|v| v["completeness"]["steps"] = json!(0),
        "misses its bottom",
    );
    // A negative scrollY is not a position, even on a page short enough for it to look complete.
    edit(
        &|v| {
            v["scroll_height"] = json!(100);
            v["completeness"]["scrollHeight"] = json!(100);
            v["completeness"]["reachedScrollY"] = json!(-50);
        },
        "misses its bottom",
    );
    write(&live, "one.json", &state(Some("live")));
    for origin in ["http://example.test", "https://127.0.0.1:47000"] {
        let mut far = state(Some("replay"));
        far["source"]["origin"] = json!(origin);
        write(&replay, "one.json", &far);
        assert!(error(root.path()).contains("not at a loopback"), "{origin}");
    }
    // Only replay output may sit in the replay place: not live, nor a file of unknown source.
    for kind in [Some("live"), None] {
        write(&replay, "one.json", &state(kind));
        assert!(error(root.path()).contains("stored as replay"), "{kind:?}");
    }
    std::fs::remove_file(replay.join("one.json")).unwrap();
    write(&live, "two.json", &state(Some("live")));
    assert!(error(root.path()).contains("has no snapshot"));
    std::fs::remove_file(live.join("two.json")).unwrap();
    let mut big = state(Some("live"));
    big["pad"] = json!("x".repeat(evidence::MAX_SCROLLED_BYTES as usize));
    write(&live, "one.json", &big);
    assert!(format!("{:#}", evidence::inspect(root.path()).unwrap_err()).contains("byte limit"));
    // A recapture rewrites manifest.json: the file measured for the old one is refused.
    write(&live, "one.json", &state(Some("live")));
    evidence::inspect(root.path()).unwrap();
    clone_manifest(root.path(), r#","recaptured":true"#);
    assert!(error(root.path()).contains("another capture manifest"));
}

#[test]
fn style_translation_reads_the_live_scrolled_state_before_the_replay_one() {
    use mochi::semantic::tokens::capture::Corpus;
    let root = tempfile::tempdir().unwrap();
    let pages = root.path().join("reconstruction/pages");
    let live = root.path().join("reconstruction/scrolled");
    let replay = live.join("replay");
    std::fs::create_dir_all(&pages).unwrap();
    std::fs::create_dir_all(&replay).unwrap();
    clone_manifest(root.path(), "");
    let node = |parent: Value, tag: &str| json!({"parent": parent, "kind": "element", "tag": tag, "style": 0});
    let page = json!({"url": "https://example.test/", "viewport": {"width": 200, "height": 200},
        "color_scheme": "light", "nodes": [node(Value::Null, "html"), node(json!(0), "body"), node(json!(1), "em")],
        "styles": {"strings": [], "maps": [[]]}, "stylesheets": []});
    std::fs::write(pages.join("one.json"), page.to_string()).unwrap();
    let state = |kind: &str, end: &str| {
        let mut s = scrolled(root.path(), Some(kind), false);
        s["changed"] = json!([["0", "em", "", {"opacity": ["0", end]}]]);
        s["shown"] = json!(["0"]);
        s
    };
    let end = |corpus: &Corpus| {
        let s = &corpus.snapshots[0];
        (s.scrolled[&2][0].2.clone(), s.scrolled_source.unwrap())
    };
    let write =
        |path: std::path::PathBuf, value: &Value| std::fs::write(path, value.to_string()).unwrap();
    let refused = |reason: &str| {
        let message = format!("{:#}", Corpus::load(root.path()).unwrap_err());
        assert!(message.contains(reason), "{reason}: {message}");
    };
    write(replay.join("one.json"), &state("replay", "0.5"));
    assert_eq!(
        end(&Corpus::load(root.path()).unwrap()),
        ("0.5".into(), evidence::ScrolledOrigin::Replay)
    );
    write(live.join("one.json"), &state("live", "1"));
    assert_eq!(
        end(&Corpus::load(root.path()).unwrap()),
        ("1".into(), evidence::ScrolledOrigin::Live)
    );
    let mut old = state("live", "1");
    for field in ["source", "completeness", "trace"] {
        old.as_object_mut().unwrap().remove(field);
    }
    write(live.join("one.json"), &old);
    assert_eq!(
        end(&Corpus::load(root.path()).unwrap()),
        ("1".into(), evidence::ScrolledOrigin::Unknown)
    );
    // The reader refuses what check-evidence refuses (`ScrolledState::read`): a truncated
    // scroll, replay output in the live place, a file measured for another capture.
    let mut cut = state("live", "1");
    cut["completeness"]["truncated"] = json!(true);
    write(live.join("one.json"), &cut);
    refused("did not reach the end");
    write(live.join("one.json"), &state("replay", "1"));
    refused("stored as live");
    // A file of an older format is named by its version, not by the first field it lacks.
    write(
        live.join("one.json"),
        &json!({"version": 2, "elements": 1, "changed": []}),
    );
    refused("format version 2");
    // The element bounds are check-evidence's: the reader matches what it can and counts the rest.
    let mut over = state("live", "1");
    over["elements"] = json!(0);
    write(live.join("one.json"), &over);
    Corpus::load(root.path()).unwrap();
    write(live.join("one.json"), &state("live", "1"));
    clone_manifest(root.path(), r#","recaptured":true"#);
    refused("another capture manifest");
}
