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

/// A scrolled-state file for the fixture's 200x200 snapshot `one.json`.
fn scrolled(source: Option<&str>, truncated: bool) -> Value {
    let mut state = json!({"version": 3, "viewport": "200x200", "scroll_height": 900, "elements": 4,
        "changed": [["1", "em", "", {"opacity": ["0", "1"]}]], "shown": ["1"]});
    if let Some(kind) = source {
        state["source"] = json!({"kind": kind, "origin": "http://127.0.0.1:47000", "captureManifestSha256": "00",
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

#[test]
fn check_evidence_validates_scrolled_states_against_their_snapshots() {
    let root = tempfile::tempdir().unwrap();
    save(root.path(), &fixture());
    let live = root.path().join("reconstruction/scrolled");
    let replay = live.join("replay");
    std::fs::create_dir_all(&replay).unwrap();
    let write = |dir: &Path, name: &str, value: &Value| {
        std::fs::write(dir.join(name), serde_json::to_vec(value).unwrap()).unwrap()
    };
    let error = |root: &Path| evidence::inspect(root).unwrap_err().to_string();
    // A file written before the collector recorded its source loads as source "unknown".
    write(&live, "one.json", &scrolled(None, false));
    let report = evidence::inspect(root.path()).unwrap();
    assert_eq!(report.scrolled.len(), 1);
    assert_eq!(report.scrolled[0].source, evidence::ScrolledOrigin::Unknown);
    assert_eq!(report.scrolled[0].trace_entries, None);
    write(&live, "one.json", &scrolled(Some("live"), false));
    write(&replay, "one.json", &scrolled(Some("replay"), false));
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
    // Refused: a truncated scroll, replay output in the live place (and the reverse), a viewport
    // or a name that matches no snapshot, a source without completeness, an oversized file.
    write(&live, "one.json", &scrolled(Some("live"), true));
    assert!(error(root.path()).contains("truncated scroll"));
    write(&live, "one.json", &scrolled(Some("replay"), false));
    assert!(error(root.path()).contains("stored as live"));
    write(&live, "one.json", &scrolled(Some("live"), false));
    write(&replay, "one.json", &scrolled(Some("live"), false));
    assert!(error(root.path()).contains("stored as replay"));
    std::fs::remove_file(replay.join("one.json")).unwrap();
    let mut wrong = scrolled(Some("live"), false);
    wrong["viewport"] = json!("1440x900");
    write(&live, "one.json", &wrong);
    assert!(error(root.path()).contains("viewport disagrees"));
    let mut half = scrolled(Some("live"), false);
    half.as_object_mut().unwrap().remove("completeness");
    write(&live, "one.json", &half);
    assert!(error(root.path()).contains("without completeness"));
    write(&live, "one.json", &scrolled(Some("live"), false));
    write(&live, "two.json", &scrolled(Some("live"), false));
    assert!(error(root.path()).contains("has no snapshot"));
    std::fs::remove_file(live.join("two.json")).unwrap();
    let mut big = scrolled(Some("live"), false);
    big["pad"] = json!("x".repeat(evidence::MAX_SCROLLED_BYTES as usize));
    write(&live, "one.json", &big);
    assert!(format!("{:#}", evidence::inspect(root.path()).unwrap_err()).contains("byte limit"));
    write(&live, "one.json", &scrolled(Some("live"), false));
    evidence::inspect(root.path()).unwrap();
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
    let node = |parent: Value, tag: &str| json!({"parent": parent, "kind": "element", "tag": tag, "style": 0});
    let page = json!({"url": "https://example.test/", "viewport": {"width": 200, "height": 200},
        "color_scheme": "light", "nodes": [node(Value::Null, "html"), node(json!(0), "body"), node(json!(1), "em")],
        "styles": {"strings": [], "maps": [[]]}, "stylesheets": []});
    std::fs::write(pages.join("one.json"), page.to_string()).unwrap();
    let state = |kind: &str, end: &str| {
        let mut s = scrolled(Some(kind), false);
        s["changed"] = json!([["0", "em", "", {"opacity": ["0", end]}]]);
        s["shown"] = json!(["0"]);
        s
    };
    let end = |corpus: &Corpus| {
        let s = &corpus.snapshots[0];
        (
            s.scrolled[&2][0].2.clone(),
            s.scrolled_source.clone().unwrap(),
        )
    };
    let write =
        |path: std::path::PathBuf, value: &Value| std::fs::write(path, value.to_string()).unwrap();
    write(replay.join("one.json"), &state("replay", "0.5"));
    assert_eq!(
        end(&Corpus::load(root.path()).unwrap()),
        ("0.5".into(), "replay".into())
    );
    write(live.join("one.json"), &state("live", "1"));
    assert_eq!(
        end(&Corpus::load(root.path()).unwrap()),
        ("1".into(), "live".into())
    );
    let mut old = state("live", "1");
    for field in ["source", "completeness", "trace"] {
        old.as_object_mut().unwrap().remove(field);
    }
    write(live.join("one.json"), &old);
    assert_eq!(
        end(&Corpus::load(root.path()).unwrap()),
        ("1".into(), "unknown".into())
    );
    let mut cut = state("live", "1");
    cut["completeness"]["truncated"] = json!(true);
    write(live.join("one.json"), &cut);
    assert!(
        format!("{:#}", Corpus::load(root.path()).unwrap_err()).contains("did not reach the end")
    );
}
