//! What the IR could and could not map, per route: elements rendered by compositions or
//! repeated-structure components versus plain markup, controls by primitive and unrecognized,
//! landmarks left as plain markup, and the graphics, forms and scripts that belong to later
//! milestones. Counts only; nothing here is a fidelity claim.
use crate::semantic::PageAnalysis;
use crate::semantic::emit::Emitted;
use crate::semantic::ir::Doc;
use crate::semantic::js::{JsFacts, Level};
use crate::semantic::patterns::Primitive;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Counts {
    pub total: usize,
    pub mapped: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RouteInventory {
    pub route: String,
    pub viewport: Option<(u32, u32)>,
    /// Elements in `<body>`.
    pub body_elements: usize,
    /// Elements rendered by a Base UI composition or a repeated-structure component.
    pub component_elements: usize,
    /// Elements left as plain markup.
    pub plain_elements: usize,
    pub controls: usize,
    pub controls_by_primitive: BTreeMap<Primitive, usize>,
    pub native_links: usize,
    pub unrecognized_controls: usize,
    /// Landmark and section elements: `total` and how many sit inside a component (`mapped`).
    pub landmarks: BTreeMap<String, Counts>,
    /// Graphics and embeds whose conversion belongs to the canvas/shader/asset milestones.
    pub graphics: BTreeMap<String, usize>,
    pub forms: BTreeMap<String, usize>,
    pub scripts_omitted: usize,
    /// Elements deliberately not emitted, by reason (scripts, framework runtime, `javascript:` embeds).
    pub elements_dropped: BTreeMap<String, usize>,
    /// Elements of the body that carry an inline `style` attribute in the capture: carried in the class translation or a typed style object, see the route gap.
    pub inline_style_attributes_in_capture: usize,
    /// Of those, elements that carry at least one declaration into the emitted style object.
    pub inline_style_carried: usize,
    /// Transient declarations (animation state) left out, by property.
    pub inline_style_transient_dropped: std::collections::BTreeMap<String, usize>,
    /// Same-origin links whose target path is not an assembled route (404 in the project).
    pub links_to_uncaptured_routes: Vec<String>,
    pub custom_elements: Vec<String>,
    pub patterns_recognized: BTreeMap<Primitive, usize>,
    pub patterns_without_composition: usize,
    pub patterns_not_placed: Vec<(usize, String)>,
    pub repeated_groups: usize,
    /// Component files made for blocks that repeat and for parts of the page.
    pub repeated_groups_extracted: usize,
    pub near_duplicate_pairs: usize,
    /// Each body `canvas` and `video`, with the loaded chunk that draws it where one is found.
    pub surfaces: Vec<Surface>,
    /// Libraries evidenced on the route, each at its highest level (decision D24).
    pub libraries: Vec<LibraryUse>,
    /// Script motion facts in the chunks the route loads: kind -> chunk -> count.
    pub script_motion: BTreeMap<String, BTreeMap<String, usize>>,
    /// Technique API uses in the loaded chunks: `canvas-context:<kind>`, `glsl-es3`, `custom-element`.
    pub techniques: BTreeMap<String, usize>,
    /// Custom element names a loaded chunk defines, with that chunk.
    pub custom_elements_defined: BTreeMap<String, String>,
    /// Body elements whose captured computed style names a CSS animation.
    pub css_animated_elements: usize,
    /// Body elements whose captured computed style has a non-zero transition duration.
    pub css_transition_elements: usize,
}

/// A `canvas` or `video` in the captured body.
#[derive(Debug, Clone, Serialize)]
pub struct Surface {
    pub node: usize,
    pub tag: String,
    /// The loaded chunk that creates or draws it; `None` when no rule finds one (`found_by` says
    /// why). A `found_by` starting `presumed:` names no rule that ties the element to the chunk.
    pub creator: Option<String>,
    pub found_by: String,
    /// The library the element itself names (`three r183` from `data-engine`).
    pub library: Option<String>,
    /// Libraries whose own code is in the creating chunk.
    pub creator_libraries: Vec<String>,
    /// Context kinds the creating chunk, or a chunk it imports, requests (`getContext`) with a
    /// literal; the chunk may request more than this element uses.
    pub creator_contexts: Vec<String>,
}

/// One library on one route, at the highest level its evidence reaches.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryUse {
    pub library: &'static str,
    pub level: Level,
    pub version: Option<String>,
    pub bundled_in: Vec<String>,
    /// `chunk@byte-offset` of call sites in loaded chunks. Below [`Level::Rendered`] these are
    /// unverified call sites: reachable perhaps through an interaction the capture never ran.
    pub call_sites: Vec<String>,
    /// What on the captured route shows the library's output.
    pub rendered: Vec<String>,
}

const LANDMARKS: &[&str] = &[
    "header", "nav", "main", "footer", "aside", "section", "article",
];
const GRAPHICS: &[&str] = &[
    "canvas", "video", "audio", "iframe", "object", "embed", "picture", "svg",
];
const FORMS: &[&str] = &["form", "input", "textarea", "select", "button"];

pub fn route(route: &str, a: &PageAnalysis, emitted: &Emitted) -> RouteInventory {
    let doc = &a.doc;
    let page = emitted.page.clone().unwrap_or_default();
    let body = doc.nodes.iter().find(|n| n.tag == "body").map(|n| n.id);
    let in_body: Vec<_> = body
        .map(|b| {
            doc.descendants(b)
                .into_iter()
                .filter(|d| doc.node(*d).is_element())
                .collect()
        })
        .unwrap_or_default();
    let mut inv = RouteInventory {
        route: route.to_owned(),
        viewport: doc.viewport,
        body_elements: page.elements,
        component_elements: page.covered_elements,
        plain_elements: page.raw_elements,
        controls: a.recognition.controls,
        controls_by_primitive: a.recognition.controls_by_primitive.clone(),
        native_links: a.recognition.native,
        unrecognized_controls: a.recognition.unrecognized.len(),
        scripts_omitted: page.scripts_omitted,
        elements_dropped: page.elements_dropped.clone(),
        custom_elements: emitted.custom_elements.iter().cloned().collect(),
        patterns_not_placed: page.unplaced.clone(),
        repeated_groups: a.components.groups.len(),
        repeated_groups_extracted: emitted.group_components.len(),
        near_duplicate_pairs: a.components.variants.len(),
        ..Default::default()
    };
    for &d in &in_body {
        let node = doc.node(d);
        let tag = node.tag.as_str();
        if LANDMARKS.contains(&tag) {
            let c = inv.landmarks.entry(tag.to_owned()).or_default();
            c.total += 1;
            if page.covered_nodes.contains(&d) {
                c.mapped += 1;
            }
        }
        if GRAPHICS.contains(&tag) && !in_svg(doc, d) {
            *inv.graphics.entry(tag.to_owned()).or_default() += 1;
        }
        if FORMS.contains(&tag) {
            *inv.forms.entry(tag.to_owned()).or_default() += 1;
        }
    }
    for m in &a.recognition.matches {
        if m.primitive != Primitive::Button {
            *inv.patterns_recognized.entry(m.primitive).or_default() += 1;
        }
    }
    for d in doc.descendants(body.unwrap_or(0)) {
        let Some(style) = doc.node(d).attr("style") else {
            continue;
        };
        inv.inline_style_attributes_in_capture += 1;
        let (kept, dropped) = crate::semantic::emit::inline_style_props(style);
        if !kept.is_empty() {
            inv.inline_style_carried += 1;
        }
        for name in dropped {
            *inv.inline_style_transient_dropped.entry(name).or_default() += 1;
        }
    }
    inv.patterns_without_composition = emitted
        .skipped
        .iter()
        .filter(|s| s.primitive != Primitive::Button)
        .count();
    motion_and_graphics(&mut inv, doc, &in_body, &a.js);
    inv
}

/// Inside an `<svg>`: counted with the svg, not as a graphic or surface of its own.
fn in_svg(doc: &Doc, d: usize) -> bool {
    doc.ancestors(d).any(|x| doc.node(x).tag == "svg")
}

/// Signature names that are techniques, not libraries.
const TECHNIQUES: &[&str] = &["custom-element", "canvas-context", "glsl-es3"];

/// The motion and graphics part of the inventory, from the captured DOM and the script facts
/// of the chunks the route loads. Deterministic: files in load order, nodes in document order.
/// `in_body` is the body's elements in document order, as [`route`] collects them.
fn motion_and_graphics(inv: &mut RouteInventory, doc: &Doc, in_body: &[usize], js: &[JsFacts]) {
    for &d in in_body {
        let n = doc.node(d);
        if n.style("animation-name")
            .is_some_and(|v| v.split(',').any(|a| a.trim() != "none"))
        {
            inv.css_animated_elements += 1;
        }
        if n.style("transition-duration").is_some_and(|v| {
            v.split(',')
                .any(|t| !matches!(t.trim(), "0s" | "0ms" | "0"))
        }) {
            inv.css_transition_elements += 1;
        }
    }
    for f in js {
        for e in &f.effects {
            if let Some(kind) = e.fact.motion_kind() {
                *inv.script_motion
                    .entry(kind.to_owned())
                    .or_default()
                    .entry(f.file.clone())
                    .or_default() += 1;
            }
        }
        for s in &f.signatures {
            match s.name {
                "canvas-context" => {
                    let kind = s.detail.as_deref().unwrap_or("(not a literal)");
                    *inv.techniques
                        .entry(format!("canvas-context:{kind}"))
                        .or_default() += 1;
                }
                "custom-element" => {
                    *inv.techniques.entry(s.name.to_owned()).or_default() += 1;
                    if let Some(name) = &s.detail {
                        inv.custom_elements_defined
                            .entry(name.clone())
                            .or_insert_with(|| f.file.clone());
                    }
                }
                "glsl-es3" => *inv.techniques.entry(s.name.to_owned()).or_default() += 1,
                _ => {}
            }
        }
    }
    let bundles = |file: &str, library: &str| {
        js.iter().any(|f| {
            f.file == file
                && f.signatures
                    .iter()
                    .any(|s| s.name == library && s.level == Level::Bundled)
        })
    };

    // Surfaces.
    let file_of_url = |raw: &str| -> Option<String> {
        let base = url::Url::parse(&doc.url).ok()?;
        let path = base
            .join(raw)
            .ok()?
            .path()
            .trim_start_matches('/')
            .to_owned();
        js.iter().any(|f| f.file == path).then_some(path)
    };
    let contexts_of = |file: &str| -> Vec<String> {
        let dir = file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let mut files = vec![file.to_owned()];
        if let Some(f) = js.iter().find(|f| f.file == file) {
            for spec in &f.imports {
                if let Ok(base) = url::Url::parse(&format!("https://chunk.invalid/{dir}/"))
                    && let Ok(u) = base.join(spec)
                {
                    files.push(u.path().trim_start_matches('/').to_owned());
                }
            }
        }
        let mut kinds: Vec<String> = js
            .iter()
            .filter(|f| files.contains(&f.file))
            .flat_map(|f| f.signatures.iter())
            .filter(|s| s.name == "canvas-context")
            .filter_map(|s| s.detail.clone())
            .collect();
        kinds.sort();
        kinds.dedup();
        kinds
    };
    let context_chunks: Vec<&str> = js
        .iter()
        .filter(|f| f.signatures.iter().any(|s| s.name == "canvas-context"))
        .map(|f| f.file.as_str())
        .collect();
    let three_chunk = js
        .iter()
        .find(|f| bundles(&f.file, "three"))
        .map(|f| f.file.clone());
    let mut three_canvases: Vec<(usize, Option<String>)> = Vec::new();
    for &d in in_body {
        let n = doc.node(d);
        if n.tag != "canvas" && n.tag != "video" {
            continue;
        }
        if in_svg(doc, d) {
            continue;
        }
        let mut s = Surface {
            node: d,
            tag: n.tag.clone(),
            creator: None,
            found_by: String::new(),
            library: None,
            creator_libraries: Vec::new(),
            creator_contexts: Vec::new(),
        };
        if n.tag == "video" {
            s.found_by = "video element: plays its own source, drawn by no script".into();
            inv.surfaces.push(s);
            continue;
        }
        let engine = n
            .attr("data-engine")
            .and_then(|v| v.strip_prefix("three.js r"));
        if let Some(revision) = engine {
            s.library = Some(format!("three r{revision}"));
            s.creator = three_chunk.clone();
            s.found_by = match &three_chunk {
                Some(_) => {
                    "data-engine attribute (three.js); the loaded chunk bundling three".into()
                }
                None => "data-engine attribute (three.js); no loaded chunk bundles three".into(),
            };
            three_canvases.push((d, three_chunk.clone()));
        } else if let Some((anc, file)) = doc.ancestors(d).find_map(|x| {
            let node = doc.node(x);
            node.attrs
                .values()
                .find_map(|v| file_of_url(v))
                .map(|f| (x, f))
        }) {
            s.found_by = format!(
                "ancestor <{}> (node {anc}) names the loaded chunk in an attribute",
                doc.node(anc).tag
            );
            s.creator = Some(file);
        } else if let Some((name, file)) = doc.ancestors(d).find_map(|x| {
            let tag = &doc.node(x).tag;
            inv.custom_elements_defined
                .get(tag)
                .map(|f| (tag.clone(), f.clone()))
        }) {
            s.found_by = format!("inside <{name}>, which that chunk defines");
            s.creator = Some(file);
        } else if let Some((file, line)) = js.iter().find_map(|f| {
            f.sites
                .iter()
                .find(|site| {
                    site.intrinsic
                        && site.tag == "canvas"
                        && !site.class_tokens.is_empty()
                        && site.class_tokens.iter().all(|c| n.has_class(c))
                })
                .map(|site| (f.file.clone(), site.line))
        }) {
            s.found_by =
                format!("jsx(\"canvas\") call site with the element's classes, line {line}");
            s.creator = Some(file);
        } else if let [only] = context_chunks.as_slice() {
            // A presumption, not an attribution: scripts from other hosts are not in `js`.
            s.found_by = "presumed: no rule names this element; the only loaded same-host chunk that requests a canvas context".into();
            s.creator = Some((*only).to_owned());
        } else {
            s.found_by = format!(
                "not found: {} loaded chunk(s) request a canvas context and none names this element",
                context_chunks.len()
            );
        }
        if let Some(file) = &s.creator {
            s.creator_contexts = contexts_of(file);
            let mut libs: Vec<String> = js
                .iter()
                .filter(|f| &f.file == file)
                .flat_map(|f| f.signatures.iter())
                .filter(|sig| sig.level == Level::Bundled && !TECHNIQUES.contains(&sig.name))
                .map(|sig| sig.name.to_owned())
                .collect();
            libs.sort();
            libs.dedup();
            s.creator_libraries = libs;
        }
        inv.surfaces.push(s);
    }

    // Libraries, by the highest level reached.
    let mut by_name: BTreeMap<&'static str, LibraryUse> = BTreeMap::new();
    let new = |library: &'static str, level: Level| LibraryUse {
        library,
        level,
        version: None,
        bundled_in: Vec::new(),
        call_sites: Vec::new(),
        rendered: Vec::new(),
    };
    for f in js {
        for s in f
            .signatures
            .iter()
            .filter(|s| !TECHNIQUES.contains(&s.name))
        {
            let lib = by_name
                .entry(s.name)
                .or_insert_with(|| new(s.name, s.level));
            lib.level = lib.level.max(s.level);
            match s.level {
                Level::Bundled => {
                    if !lib.bundled_in.contains(&f.file) {
                        lib.bundled_in.push(f.file.clone());
                    }
                    if lib.version.is_none() {
                        lib.version = s.detail.clone();
                    }
                }
                _ => lib.call_sites.push(format!("{}@{}", f.file, s.offset)),
            }
        }
    }
    let mut rendered = |name: &'static str, evidence: String, version: Option<String>| {
        let lib = by_name
            .entry(name)
            .or_insert_with(|| new(name, Level::Rendered));
        lib.level = Level::Rendered;
        if lib.version.is_none() {
            lib.version = version;
        }
        lib.rendered.push(evidence);
    };
    for (node, chunk) in &three_canvases {
        let revision = doc
            .node(*node)
            .attr("data-engine")
            .and_then(|v| v.strip_prefix("three.js r"))
            .map(str::to_owned);
        rendered("three", format!("canvas node {node} data-engine"), revision);
        if let Some(chunk) = chunk
            && bundles(chunk, "r3f")
        {
            rendered(
                "r3f",
                format!("canvas node {node}, drawn by three from the chunk that bundles r3f"),
                None,
            );
        }
    }
    // lenis 1.3.29 dist/lenis.mjs:1162-1174 adds `lenis` to the root element's classes.
    if let Some(html) = doc.nodes.iter().find(|n| n.tag == "html")
        && html.has_class("lenis")
    {
        rendered("lenis", format!("html node {} class lenis", html.id), None);
    }
    for &d in in_body {
        if doc.node(d).has_attr("data-paper-shader") {
            rendered("paper-shaders", format!("node {d} data-paper-shader"), None);
        }
    }
    inv.libraries = by_name.into_values().collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::emit::{EmitOptions, emit};
    use crate::semantic::js::extract;

    fn page(html: &str, url: &str) -> Doc {
        let mut doc = Doc::from_html(html);
        doc.url = url.to_owned();
        doc
    }

    /// The inventory the project report gets for a page: analysis, page emit, [`route`].
    fn survey_doc(doc: Doc, files: &[(&str, &str)]) -> RouteInventory {
        survey_facts(doc, files.iter().map(|(f, s)| extract(f, s)).collect())
    }

    fn survey_facts(doc: Doc, js: Vec<JsFacts>) -> RouteInventory {
        let a = PageAnalysis::from_parts("page", doc, js);
        let emitted = emit(
            &a,
            &EmitOptions {
                page: true,
                ..EmitOptions::default()
            },
        );
        route("/page", &a, &emitted)
    }

    fn survey(html: &str, url: &str, files: &[(&str, &str)]) -> RouteInventory {
        survey_doc(page(html, url), files)
    }

    fn surfaces(inv: &RouteInventory) -> Vec<(&str, Option<&str>, &str)> {
        inv.surfaces
            .iter()
            .map(|s| (s.tag.as_str(), s.creator.as_deref(), s.found_by.as_str()))
            .collect()
    }

    #[test]
    fn the_fixture_motion_page_has_two_canvases_from_its_only_drawing_chunk() {
        let inv = survey(
            include_str!("../../../tests/fixtures/site/motion/index.html"),
            "https://fixture.test/motion/",
            &[(
                "motion/motion.js",
                include_str!("../../../tests/fixtures/site/motion/motion.js"),
            )],
        );
        let creators: Vec<(&str, Option<&str>, &[String])> = inv
            .surfaces
            .iter()
            .map(|s| {
                (
                    s.tag.as_str(),
                    s.creator.as_deref(),
                    s.creator_contexts.as_slice(),
                )
            })
            .collect();
        let both = ["2d".to_owned(), "webgl2".to_owned()];
        assert_eq!(
            creators,
            [
                ("canvas", Some("motion/motion.js"), &both[..]),
                ("canvas", Some("motion/motion.js"), &both[..]),
            ]
        );
        let kinds: BTreeMap<&str, usize> = inv
            .script_motion
            .iter()
            .map(|(k, by_file)| (k.as_str(), by_file.values().sum()))
            .collect();
        assert_eq!(
            kinds,
            BTreeMap::from([
                ("animate", 1),
                ("frame_loop", 1),
                ("in_view_observer", 1),
                ("inline_style_write", 2),
            ])
        );
        assert_eq!(
            inv.techniques,
            BTreeMap::from([
                ("canvas-context:2d".to_owned(), 1),
                ("canvas-context:webgl2".to_owned(), 1),
                ("custom-element".to_owned(), 1),
                ("glsl-es3".to_owned(), 1),
            ])
        );
        assert_eq!(
            inv.custom_elements_defined,
            BTreeMap::from([("fixture-badge".to_owned(), "motion/motion.js".to_owned())])
        );
        assert!(inv.libraries.is_empty());
    }

    #[test]
    fn the_fixture_decoy_page_has_no_surface_library_or_technique() {
        let inv = survey(
            include_str!("../../../tests/fixtures/site/decoy/index.html"),
            "https://fixture.test/decoy/",
            &[(
                "decoy/decoy.js",
                include_str!("../../../tests/fixtures/site/decoy/decoy.js"),
            )],
        );
        assert!(inv.surfaces.is_empty(), "{:?}", inv.surfaces);
        assert!(inv.libraries.is_empty(), "{:?}", inv.libraries);
        assert!(inv.techniques.is_empty(), "{:?}", inv.techniques);
        assert!(inv.script_motion.is_empty(), "{:?}", inv.script_motion);
    }

    /// Decision D24: three levels per library, and only what the captured route shows is
    /// rendered. A call site the capture never ran stays an unverified call site.
    #[test]
    fn libraries_reach_rendered_only_through_what_the_route_shows() {
        let html = r#"<html class="lenis"><body>
            <div><canvas data-engine="three.js r183"></canvas></div>
            <video src="/clip.webm"></video>
            <x-chart data-src="/charts/globe.js"><div><canvas></canvas></div></x-chart>
            <canvas></canvas>
            <div data-paper-shader></div>
        </body></html>"#;
        // Load order matters to two rules: a call site loaded before the chunk that bundles
        // the library still leaves the library at the higher level, and three's canvas is the
        // chunk that bundles three, not the first chunk loaded.
        let inv = survey(
            html,
            "https://site.test/",
            &[
                ("uhf.js", "(function ($) { $('.menu'); })(jQuery);"),
                (
                    "jq.js",
                    "var v = '3.7.1'; jQuery.fn = jQuery.prototype = { jquery: v, constructor: jQuery };",
                ),
                (
                    "scene.js",
                    "window.__THREE__ = '183'; function a(o) { return o.__r3f; } function d(c) { c.getContext('webgl2'); }",
                ),
                (
                    "lenis.js",
                    "function L() { window.lenisVersion = '1.3.11'; }",
                ),
                (
                    "entry.js",
                    "const id = 'framerAppearId'; function C(M) { return jsx(M.div, { whileInView: {} }); }",
                ),
                (
                    "charts/globe.js",
                    "export function render(c) { return c.getContext('2d'); } function G(M) { return jsx(M.div, { whileHover: {} }); }",
                ),
            ],
        );
        let levels: Vec<(&str, Level, Option<&str>)> = inv
            .libraries
            .iter()
            .map(|l| (l.library, l.level, l.version.as_deref()))
            .collect();
        assert_eq!(
            levels,
            [
                ("jquery", Level::CallSite, Some("3.7.1")),
                ("lenis", Level::Rendered, Some("1.3.11")),
                ("motion", Level::CallSite, None),
                ("paper-shaders", Level::Rendered, None),
                ("r3f", Level::Rendered, None),
                ("three", Level::Rendered, Some("183")),
            ]
        );
        let jquery = &inv.libraries[0];
        assert!(jquery.rendered.is_empty());
        assert_eq!(jquery.call_sites.len(), 1);
        assert!(jquery.call_sites[0].starts_with("uhf.js@"));
        let surfaces: Vec<(&str, Option<&str>, Option<&str>)> = inv
            .surfaces
            .iter()
            .map(|s| (s.tag.as_str(), s.creator.as_deref(), s.library.as_deref()))
            .collect();
        assert_eq!(
            surfaces,
            [
                ("canvas", Some("scene.js"), Some("three r183")),
                ("video", None, None),
                ("canvas", Some("charts/globe.js"), None),
                // Two chunks request a context and none names this one: not found, with the reason.
                ("canvas", None, None),
            ]
        );
        assert!(
            inv.surfaces[3]
                .found_by
                .starts_with("not found: 2 loaded chunk(s)")
        );
        assert_eq!(inv.surfaces[0].creator_libraries, ["r3f", "three"]);
        // The chart chunk holds a Motion call site but bundles no library.
        assert!(
            inv.surfaces[2].creator_libraries.is_empty(),
            "{:?}",
            inv.surfaces[2].creator_libraries
        );
    }

    /// An element is CSS-animated when one of its comma-separated computed `animation-name`
    /// entries is not `none`; a transition counts when one of its durations is not zero.
    #[test]
    fn css_animated_and_transition_elements_read_the_captured_computed_style() {
        let mut doc = page(
            r#"<html><body>
            <p id="a1">a</p><p id="a2">a</p><p id="d1">b</p><p id="d5">b</p>
            <p id="t1">c</p><p id="t2">d</p><p id="d2">e</p><p id="d3">f</p><p id="d4">g</p>
        </body></html>"#,
            "https://site.test/",
        );
        for (id, key, value) in [
            ("a1", "animation-name", "fade-in"),
            ("a2", "animation-name", "none, fade-in"),
            ("d1", "animation-name", "none"),
            ("d5", "animation-name", "none, none"),
            ("t1", "transition-duration", "0s, 300ms"),
            ("t2", "transition-duration", "150ms"),
            ("d2", "transition-duration", "0s"),
            ("d3", "transition-duration", "0ms, 0s"),
        ] {
            let n = doc
                .nodes
                .iter()
                .position(|n| n.attr("id") == Some(id))
                .unwrap();
            doc.nodes[n].style.insert(key.to_owned(), value.to_owned());
        }
        let inv = survey_doc(doc, &[]);
        assert_eq!(inv.css_animated_elements, 2);
        assert_eq!(inv.css_transition_elements, 2);
    }

    /// Each attribution rule names its own chunk, a classless `jsx("canvas")` names no element,
    /// and a canvas inside an svg is the svg's, as in the graphics count.
    #[test]
    fn surfaces_are_attributed_by_the_rule_that_names_their_chunk() {
        let canvas_site = "function C() { return jsx('canvas', {}); }";
        let mut hero = extract("hero.js", canvas_site);
        // The class prop's own extraction is the js module's test; here the site carries
        // the tokens it would give.
        hero.sites[0].class_tokens = vec!["hero-gl".into(), "wide".into()];
        // A div site with the same classes, loaded first: only a canvas site names a canvas.
        let mut panel = extract("panel.js", "function P() { return jsx('div', {}); }");
        panel.sites[0].class_tokens = hero.sites[0].class_tokens.clone();
        let js = vec![
            // The element's chunk imports the chunk that requests its context.
            extract(
                "blocks/gl.js",
                "import './draw.js'; function g() { customElements.define('x-gl', class extends HTMLElement {}); }",
            ),
            extract(
                "blocks/draw.js",
                "export function d(c) { return c.getContext('webgl2'); }",
            ),
            extract("plain.js", canvas_site),
            panel,
            hero,
            extract("a.js", "function a(c) { return c.getContext('2d'); }"),
            extract("b.js", "function b(c) { return c.getContext('webgl'); }"),
        ];
        let inv = survey_facts(
            page(
                r#"<html><body>
            <x-gl><div><canvas></canvas></div></x-gl>
            <canvas class="hero-gl wide"></canvas>
            <canvas></canvas>
            <svg><foreignObject><canvas></canvas></foreignObject></svg>
        </body></html>"#,
                "https://site.test/",
            ),
            js,
        );
        let found = surfaces(&inv);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].1, Some("blocks/gl.js"));
        assert!(found[0].2.starts_with("inside <x-gl>"), "{}", found[0].2);
        assert_eq!(inv.surfaces[0].creator_contexts, ["webgl2"]);
        assert_eq!(found[1].1, Some("hero.js"));
        assert!(found[1].2.starts_with("jsx(\"canvas\")"), "{}", found[1].2);
        assert_eq!(found[2].1, None);
        assert!(
            found[2].2.starts_with("not found: 3 loaded chunk(s)"),
            "{}",
            found[2].2
        );
        assert_eq!(inv.graphics.get("canvas"), Some(&3));
    }

    /// A video plays its own source: it is never attributed to a drawing chunk, not even the
    /// only one. A canvas that no rule names is only presumed to be that chunk's, and says so:
    /// a script from another host is not among the loaded chunks.
    #[test]
    fn a_video_is_not_a_canvas_even_when_one_chunk_draws() {
        let inv = survey(
            r#"<html><body><video src="/clip.webm"></video><canvas></canvas></body></html>"#,
            "https://site.test/",
            &[("a.js", "function a(c) { return c.getContext('2d'); }")],
        );
        let found = surfaces(&inv);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, "video");
        assert_eq!(found[0].1, None);
        assert!(found[0].2.starts_with("video element"), "{}", found[0].2);
        assert!(inv.surfaces[0].creator_contexts.is_empty());
        assert_eq!(found[1].1, Some("a.js"));
        assert!(found[1].2.starts_with("presumed: "), "{}", found[1].2);
    }

    /// Decision D24 decoys: r3f is rendered only when the chunk that draws three's canvas also
    /// bundles r3f, and Lenis only from its own `lenis` class on `<html>`, not a `lenis-*` one.
    #[test]
    fn rendered_evidence_belongs_to_the_library_that_shows_it() {
        let inv = survey(
            r#"<html class="lenis-smooth lenis-stopped"><body>
            <canvas data-engine="three.js r183"></canvas>
        </body></html>"#,
            "https://site.test/",
            &[
                ("scene.js", "window.__THREE__ = '183';"),
                ("fiber.js", "function a(o) { return o.__r3f; }"),
                (
                    "lenis.js",
                    "function L() { window.lenisVersion = '1.3.11'; }",
                ),
            ],
        );
        let levels: Vec<(&str, Level)> =
            inv.libraries.iter().map(|l| (l.library, l.level)).collect();
        assert_eq!(
            levels,
            [
                ("lenis", Level::Bundled),
                ("r3f", Level::Bundled),
                ("three", Level::Rendered),
            ]
        );
    }
}
