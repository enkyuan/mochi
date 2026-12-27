//! Semantic IR, script facts, Base UI pattern recognition, repeated-component
//! extraction and the emitters, on small fixtures plus (when present) the saved
//! captures of the three example sites.
use mochi::semantic::PageAnalysis;
use mochi::semantic::components::{self, tree_edit_distance};
use mochi::semantic::emit::{self, EmitOptions};
use mochi::semantic::ir::Doc;
use mochi::semantic::js::{self, EffectFact, Ex, KeyRef, Lit, StateEffect};
use mochi::semantic::patterns::{Primitive, RULES, StateModel, recognize};
use std::path::Path;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new("tests/fixtures/semantic").join(name)).unwrap()
}

fn primitives(doc: &Doc) -> Vec<Primitive> {
    recognize(doc, &[])
        .matches
        .iter()
        .map(|m| m.primitive)
        .collect()
}

// ---- IR ---------------------------------------------------------------------

#[test]
fn roles_names_and_states_resolve() {
    let doc = Doc::from_html(&fixture("controls.html"));
    let by_name = |n: &str| {
        doc.nodes
            .iter()
            .find(|x| x.name.as_deref() == Some(n))
            .unwrap()
    };
    assert_eq!(by_name("Dark mode").role(), Some("switch"));
    assert_eq!(by_name("Country").role(), Some("combobox")); // native <select>
    // A wrapping <label> names its checkbox.
    let agree = doc
        .nodes
        .iter()
        .find(|n| n.attr("name") == Some("agree"))
        .unwrap();
    assert_eq!(agree.name.as_deref(), Some("Agree"));
    assert_eq!(by_name("Save").role(), Some("button"));
    let dialog = Doc::from_html(&fixture("dialog.html"));
    let sheet = dialog
        .nodes
        .iter()
        .find(|n| n.role() == Some("dialog"))
        .unwrap();
    assert!(dialog.inert(sheet.id));
    assert_eq!(sheet.name.as_deref(), Some("Navigation"));
}

#[test]
fn labelledby_beats_aria_label_and_content() {
    let doc = Doc::from_html(
        r#"<h2 id="h">Real name</h2><button aria-labelledby="h" aria-label="no">Text</button>"#,
    );
    let b = doc.nodes.iter().find(|n| n.tag == "button").unwrap();
    assert_eq!(b.name.as_deref(), Some("Real name"));
}

// ---- rule table / matcher -----------------------------------------------------

#[test]
fn every_rule_primitive_is_recognized_on_its_fixture() {
    let doc = Doc::from_html(&fixture("controls.html"));
    let p = primitives(&doc);
    for want in [
        Primitive::ToggleGroup,
        Primitive::Switch,
        Primitive::Checkbox,
        Primitive::RadioGroup,
        Primitive::Combobox,
        Primitive::Select,
        Primitive::Menu,
        Primitive::Tooltip,
        Primitive::Field,
        Primitive::Button,
    ] {
        assert!(p.contains(&want), "{want:?} missing from {p:?}");
    }
}

#[test]
fn unrecognized_controls_are_listed_with_a_reason() {
    let doc = Doc::from_html(&fixture("controls.html"));
    let r = recognize(&doc, &[]);
    let slider = r
        .unrecognized
        .iter()
        .find(|u| u.role.as_deref() == Some("slider"))
        .expect("slider is not mapped");
    assert!(
        slider.reason.contains("no rule accepted"),
        "{}",
        slider.reason
    );
    assert_eq!(
        r.unrecognized.len(),
        1,
        "only the slider: {:?}",
        r.unrecognized
    );
    assert_eq!(r.native, 1, "one plain link");
}

#[test]
fn tabs_link_panels_by_aria_and_keys_come_from_names() {
    let doc = Doc::from_html(&fixture("tabs-aria.html"));
    let r = recognize(&doc, &[]);
    let m = r
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Tabs)
        .unwrap();
    let tabs: Vec<_> = m.parts.iter().filter(|p| p.part == "Tab").collect();
    assert_eq!(
        tabs.iter()
            .map(|t| t.key.clone().unwrap())
            .collect::<Vec<_>>(),
        ["alpha", "beta", "gamma"]
    );
    assert_eq!(m.parts.iter().filter(|p| p.part == "Panel").count(), 3);
    assert!(
        tabs.iter().all(|t| t.render_as.as_deref() == Some("a")),
        "link tabs render as <a>"
    );
    assert_eq!(
        m.props.get("defaultValue").map(String::as_str),
        Some("alpha")
    );
    assert!(m.gaps.is_empty(), "{:?}", m.gaps);
    assert!(m.confidence >= 0.8, "{}", m.confidence);
    assert!(
        m.state
            == StateModel::Uncontrolled {
                default: Some("alpha".into()),
                observed_from: "the tab with aria-selected=true in the capture".into()
            }
    );
}

#[test]
fn accordion_items_headers_and_defaults() {
    let doc = Doc::from_html(&fixture("accordion.html"));
    let r = recognize(&doc, &[]);
    let m = r
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Accordion)
        .unwrap();
    assert_eq!(m.parts.iter().filter(|p| p.part == "Item").count(), 3);
    assert_eq!(m.props.get("keepMounted").map(String::as_str), Some("true"));
    assert_eq!(
        m.props.get("defaultValue").map(String::as_str),
        Some("[\"billing\"]")
    );
    // Single vs multiple is not observable without a script: an explicit gap.
    assert!(
        m.gaps.iter().any(|g| g.contains("single vs multiple")),
        "{:?}",
        m.gaps
    );
    let item = m.parts.iter().find(|p| p.part == "Item").unwrap();
    assert_eq!(item.render_as.as_deref(), Some("li"));
}

#[test]
fn popup_trigger_with_haspopup_is_not_an_accordion() {
    let doc = Doc::from_html(
        r#"<button aria-haspopup="true" aria-expanded="false" aria-controls="p">Menu</button><div id="p"><a href="/a">A</a></div>"#,
    );
    assert!(!primitives(&doc).contains(&Primitive::Accordion));
}

// ---- script facts ---------------------------------------------------------------

#[test]
fn updater_functions_become_toggle_and_toggle_key() {
    let src = r#"function A(){const[a,o]=x.useState(!1),[l,c]=x.useState(null);const h=()=>{o(u=>(u&&c(null),!u))};const g=u=>{c(v=>v===u?null:u)};return n.jsx("button",{onClick:h,"aria-expanded":a,onKeyDown:()=>g("k")})}"#;
    let f = js::extract("a.js", src);
    assert_eq!(f.states.len(), 2);
    let site = &f.sites[0];
    let click = &site.handlers[0].effects;
    assert!(
        click.contains(&StateEffect::Toggle { state: 0 }),
        "{click:?}"
    );
    assert!(
        click.contains(&StateEffect::Set {
            state: 1,
            value: Ex::Lit { value: Lit::Null }
        }),
        "{click:?}"
    );
    assert_eq!(
        site.handlers[1].effects,
        [StateEffect::ToggleKey {
            state: 1,
            key: KeyRef::Literal {
                value: Lit::Str("k".into())
            }
        }]
    );
    assert_eq!(
        site.bindings[0],
        ("aria-expanded".to_owned(), Ex::State { state: 0 })
    );
}

#[test]
fn loop_keys_and_index_bindings_are_resolved_through_symbols() {
    let src = r#"const L=["products","features"];function A(){const[l,c]=x.useState(null);return n.jsx("div",{children:L.map((u,i)=>{const S=l===u;return n.jsx("button",{"aria-expanded":S,onClick:()=>c(u)},u)})})}"#;
    let f = js::extract("a.js", src);
    let b = f.sites.iter().find(|s| s.tag == "button").unwrap();
    assert_eq!(
        f.loops[0].items.as_deref(),
        Some(&["products".to_owned(), "features".to_owned()][..])
    );
    let Ex::Eq { left, right } = &b.bindings[0].1 else {
        panic!("{:?}", b.bindings)
    };
    assert!(
        matches!(**left, Ex::State { .. })
            && matches!(
                **right,
                Ex::Key {
                    key: KeyRef::LoopItem { .. }
                }
            )
    );
    assert!(matches!(
        b.handlers[0].effects[0],
        StateEffect::SetKey { .. }
    ));
    assert_eq!(b.loops, [0]);
}

#[test]
fn class_template_tokens_glued_to_expressions_are_only_kept_when_complete() {
    let src = r#"function A({v}){const[a]=x.useState(!1);return n.jsx("div",{className:`sheet${a?" sheet--open":""} card--${v} plain`})}"#;
    let f = js::extract("a.js", src);
    let s = &f.sites[0];
    assert!(
        s.class_tokens.contains(&"sheet".to_owned()),
        "{:?}",
        s.class_tokens
    );
    assert!(s.class_tokens.contains(&"plain".to_owned()));
    assert!(
        !s.class_tokens.iter().any(|t| t.starts_with("card--")),
        "a prefix glued to ${{v}} is not a token"
    );
    assert_eq!(s.class_conditional[0].0, "sheet--open");
}

#[test]
fn hoisted_children_give_parent_child_relations() {
    let src = r#"function A(){let a,b;a=n.jsx("span",{className:"leaf"});b=n.jsxs("div",{className:"wrap",onMouseEnter:()=>{},children:[a]});return b}"#;
    let f = js::extract("a.js", src);
    let leaf = f.sites.iter().position(|s| s.tag == "span").unwrap();
    let wrap = f.sites.iter().position(|s| s.tag == "div").unwrap();
    assert_eq!(f.sites[leaf].parent, Some(wrap));
    assert_eq!(f.sites[wrap].children, [leaf]);
}

#[test]
fn unparsable_bundles_yield_no_facts_and_say_so() {
    let f = js::extract("bad.js", "function (((");
    assert!(f.parse_errors > 0 && f.sites.is_empty());
}

// ---- DOM <-> script, end to end ---------------------------------------------------

fn dialog_analysis() -> PageAnalysis {
    let doc = Doc::from_html(&fixture("dialog.html"));
    let facts = js::extract("dialog-react.js", &fixture("dialog-react.js"));
    PageAnalysis::from_parts("dialog.html", doc, vec![facts])
}

#[test]
fn dialog_state_machine_trigger_and_split_of_behaviors() {
    let a = dialog_analysis();
    let m = a
        .recognition
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Dialog)
        .unwrap();
    let trigger = m
        .parts
        .iter()
        .find(|p| p.part == "Trigger")
        .expect("trigger recovered from the handler that toggles the state");
    assert_eq!(a.doc.node(trigger.node).tag, "button");
    let js = m.js.as_ref().unwrap();
    assert!(
        js.provided_by_primitive
            .iter()
            .any(|p| p.contains("Escape")),
        "{:?}",
        js.provided_by_primitive
    );
    assert!(
        js.provided_by_primitive
            .iter()
            .any(|p| p.contains("scroll lock")),
        "{:?}",
        js.provided_by_primitive
    );
    assert_eq!(js.app_code.len(), 1, "{:?}", js.app_code);
    assert!(js.app_code[0].contains("(max-width: 900px)"));
    let fact = a.js[0].effects.iter().find_map(|e| match &e.fact {
        EffectFact::MediaQuery { when_matches, .. } => Some(*when_matches),
        _ => None,
    });
    assert_eq!(
        fact,
        Some(Some(false)),
        "the guard `e.matches || close()` closes only once the query stops matching"
    );
    assert!(matches!(m.state, StateModel::Controlled { .. }));
}

#[test]
fn a_dialog_the_capture_holds_inert_is_mounted_inert_not_hidden() {
    let doc =
        Doc::from_html(&fixture("dialog.html").replace("role=\"dialog\"", "role=\"dialog\" inert"));
    let facts = js::extract("dialog-react.js", &fixture("dialog-react.js"));
    let a = PageAnalysis::from_parts("dialog.html", doc, vec![facts]);
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Dialog)
        .unwrap();
    let src = &e.files[&c.file];
    assert!(
        src.contains("hidden={false}") && src.contains("inert={!open}"),
        "{src}"
    );
    // The captured bare `inert` is not repeated: duplicate JSX attributes do not compile.
    assert_eq!(src.matches("inert").count(), 1, "{src}");
}

#[test]
fn dialog_is_emitted_controlled_with_the_media_query_guard_and_the_trigger_label() {
    let a = dialog_analysis();
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Dialog)
        .unwrap();
    assert_eq!(c.name, "NavSheet");
    let src = &e.files[&c.file];
    assert!(
        src.contains("const [open, setOpen] = useState(false)"),
        "{src}"
    );
    assert!(
        src.contains("if (!event.matches) { setOpen(false) }"),
        "{src}"
    );
    assert!(
        src.contains("aria-label={open ? 'Close menu' : 'Open menu'}"),
        "{src}"
    );
    // Escape and the scroll lock are the primitive's job.
    assert!(
        !src.contains("Escape") && !src.contains("overflow"),
        "{src}"
    );
    assert!(src.contains("<DialogPortal keepMounted>"));
}

// ---- emitters ---------------------------------------------------------------------

#[test]
fn base_ui_is_imported_only_from_components_ui_and_names_are_semantic() {
    for (name, doc) in [
        ("tabs", Doc::from_html(&fixture("tabs-aria.html"))),
        ("accordion", Doc::from_html(&fixture("accordion.html"))),
    ] {
        let a = PageAnalysis::from_parts(name, doc, Vec::new());
        let e = emit::emit(&a, &EmitOptions::default());
        assert!(
            !e.components.is_empty(),
            "{name}: nothing emitted, skipped: {:?}",
            e.skipped
        );
        for (path, text) in &e.files {
            let imports_base_ui = text.contains("@base-ui/react");
            assert_eq!(
                imports_base_ui,
                path.starts_with("src/components/ui/"),
                "{path}"
            );
            for bad in ["Component1", "Component2", "prop_1", "prop1:", "Item1"] {
                assert!(!text.contains(bad), "{path} contains {bad}");
            }
        }
    }
}

#[test]
fn tabs_composition_carries_typed_data_and_the_default() {
    let a = PageAnalysis::from_parts(
        "tabs",
        Doc::from_html(&fixture("tabs-aria.html")),
        Vec::new(),
    );
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Tabs)
        .unwrap();
    assert_eq!(c.name, "LatestModelsTabs");
    let src = &e.files[&c.file];
    assert!(src.contains("defaultValue = 'alpha'"), "{src}");
    assert!(src.contains("render={<a href={tab.href} />}"), "{src}");
    let data = &e.files[c.data_file.as_ref().unwrap()];
    assert!(
        data.contains("{ value: 'beta', label: 'Beta', href: '/b' }"),
        "{data}"
    );
    assert!(data.contains("export type LatestModelsTabsValue"));
    // Tabs.Root wraps the list and the panels are the caller's children only when absent.
    assert!(src.contains("<TabsRoot"), "{src}");
    assert!(
        e.files["src/components/ui/tabs.tsx"]
            .contains("import { Tabs as Primitive } from '@base-ui/react/tabs'")
    );
}

#[test]
fn unnamed_patterns_are_skipped_with_a_reason_not_given_a_generated_name() {
    // No data-component, no usable class, no accessible name on the root, and tabs of numbers.
    let doc = Doc::from_html(
        r#"<div role="tablist"><button role="tab" aria-selected="true">1</button><button role="tab" aria-selected="false">2</button></div>"#,
    );
    let a = PageAnalysis::from_parts("x", doc, Vec::new());
    let e = emit::emit(&a, &EmitOptions::default());
    assert!(e.components.is_empty());
    assert!(
        e.skipped
            .iter()
            .any(|s| s.reason.contains("no semantic name")),
        "{:?}",
        e.skipped
    );
}

#[test]
fn controls_that_share_a_name_or_have_none_are_named_after_their_section() {
    let tabs = |heading: &str, list: &str, n: u8| {
        format!(
            r#"<section><h2>{heading}</h2><div role="tablist" {list}>
            <button role="tab" id="a{n}" aria-selected="true">First {n}</button>
            <button role="tab" id="b{n}" aria-selected="false">Second {n}</button></div>
            <div role="tabpanel" aria-labelledby="a{n}">One</div>
            <div role="tabpanel" aria-labelledby="b{n}" hidden>Two</div></section>"#
        )
    };
    let shared = r#"class="no-scrollbar" aria-label="Examples""#;
    let page = [
        tabs("Zero lock-in", shared, 1),
        tabs("Themes", shared, 2),
        tabs("A heading that is a whole sentence", shared, 3),
        tabs("Integrations", "", 4),
    ];
    let doc = Doc::from_html(&page.concat());
    let a = PageAnalysis::from_parts("x", doc, Vec::new());
    let e = emit::emit(&a, &EmitOptions::default());
    let names: Vec<_> = e.components.iter().map(|c| c.name.as_str()).collect();
    // A long heading is no name; what the control says first is one.
    let expected = [
        "ExamplesTabs",
        "ThemesTabs",
        "ExamplesFirst3Tabs",
        "IntegrationsTabs",
    ];
    assert_eq!(names, expected);
    assert!(e.skipped.is_empty(), "{:?}", e.skipped);
}

#[test]
fn controls_with_the_same_words_and_other_content_are_two_components() {
    let plan = |name: &str, month: &str, year: &str| {
        format!(
            r#"<section><h3>{name}</h3><div role="group" aria-label="Billing" class="billing">
            <button aria-pressed="true">Monthly</button><button aria-pressed="false">Yearly</button></div>
            <p class="price">{month}</p><p class="price" hidden>{year}</p></section>"#
        )
    };
    let page = [
        plan("Basic", "$10", "$100"),
        plan("Pro", "$20", "$200"),
        plan("Basic", "$10", "$100"),
    ];
    let a = PageAnalysis::from_parts("x", Doc::from_html(&page.concat()), Vec::new());
    let e = emit::emit(
        &a,
        &EmitOptions {
            style: &Translated,
            page: true,
            ..Default::default()
        },
    );
    let names: Vec<_> = e.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["BillingToggleGroup", "ProToggleGroup"]);
    // Only the plan that is there twice is written once.
    assert_eq!(e.components[0].also_matches, [2]);
    assert!(e.components[1].also_matches.is_empty());
    let page = &e.page.as_ref().unwrap().jsx;
    assert_eq!(page.matches("<BillingToggleGroup />").count(), 2, "{page}");
    assert_eq!(page.matches("<ProToggleGroup />").count(), 1, "{page}");
    assert!(e.files[&e.components[1].file].contains("$200"));
}

#[test]
fn two_components_never_share_a_file() {
    let faq = |n: u8, question: &str| {
        format!(
            r#"<div class="faq"><div><button aria-expanded="false" aria-controls="a{n}">{question}</button><div id="a{n}" hidden>x</div></div>
            <div><button aria-expanded="false" aria-controls="b{n}">Who pays for it in the end?</button><div id="b{n}" hidden>y</div></div></div>"#
        )
    };
    let page = format!(
        "<section><h2>FAQ</h2>{}<p>More</p>{}</section>",
        faq(1, "What is it?"),
        faq(2, "Can I leave?")
    );
    let (e, _) = emit_html(&page);
    let files: Vec<_> = e.components.iter().map(|c| c.file.as_str()).collect();
    // `FAQAccordion`, after the heading, would be written over `FaqAccordion`.
    let expected = [
        "src/components/faq-accordion.tsx",
        "src/components/can-i-leave-accordion.tsx",
    ];
    assert_eq!(files, expected);
}

/// Classes by where an element stands, as the translated ones are.
struct ByPlace;
impl emit::StyleBridge for ByPlace {
    fn class_name(&self, doc: &Doc, node: usize, _original: &[String]) -> String {
        let dark = doc.ancestors(node).any(|a| doc.node(a).tag == "header");
        (if dark { "text-white" } else { "text-black" }).to_owned()
    }
    fn translates_states(&self) -> bool {
        true
    }
}

#[test]
fn the_same_control_in_another_look_is_a_component_of_its_own() {
    let toggle = r#"<div><button class="theme" aria-pressed="false">Dark</button></div>"#;
    let emit = |page: String| {
        let a = PageAnalysis::from_parts("x", Doc::from_html(&page), Vec::new());
        let options = EmitOptions {
            style: &ByPlace,
            page: true,
            ..Default::default()
        };
        emit::emit(&a, &options)
    };
    let e = emit(format!(
        "<header>{toggle}</header><main><h2>Reading</h2>{toggle}{toggle}</main>"
    ));
    let names: Vec<_> = e.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["ThemeToggle", "ReadingToggle"], "{:?}", e.skipped);
    assert_eq!(e.components[1].also_matches.len(), 1);
    assert_eq!(e.placed_matches.len(), 3);
    // Where no heading is above it, it goes by what it stands in.
    let e = emit(format!("<header>{toggle}</header><main>{toggle}</main>"));
    let names: Vec<_> = e.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["ThemeToggle", "MainThemeToggle"], "{:?}", e.skipped);
    // Without a name for it the first one stands for it, and the report says so.
    let e = emit(format!("<header>{toggle}</header><div>{toggle}</div>"));
    let gaps = &e.components[0].gaps;
    assert!(
        gaps.iter().any(|g| g.contains("it also stands for")),
        "{gaps:?}"
    );
}

// ---- repeated components ------------------------------------------------------------

const CARDS: &str = r#"<section data-component="Team">
<a class="card" data-component="PersonCard" href="/ana"><img src="/ana.png" alt="Ana"><h3>Ana</h3><p>CEO</p></a>
<a class="card" data-component="PersonCard" href="/bo"><img src="/bo.png" alt="Bo"><h3>Bo</h3><p>CTO</p></a>
<a class="card" data-component="PersonCard" href="/cy"><img src="/cy.png" alt="Cy"><h3>Cy</h3><p>COO</p></a></section>"#;

#[test]
fn repeated_cards_become_a_named_component_with_semantic_props() {
    let doc = Doc::from_html(CARDS);
    let comps = components::extract(&doc);
    let g = comps
        .groups
        .iter()
        .find(|g| g.component_name.as_deref() == Some("PersonCard"))
        .expect("PersonCard");
    assert_eq!(g.instances.len(), 3);
    assert!(g.extractable, "{:?}", g.gaps);
    let mut names: Vec<_> = g.slots.iter().map(|s| s.name.clone().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["alt", "description", "href", "src", "title"]);
}

#[test]
fn group_components_replace_instances_and_typecheck_shape() {
    let a = PageAnalysis::from_parts("cards", Doc::from_html(CARDS), Vec::new());
    let e = emit::emit(&a, &EmitOptions::default());
    let g = e
        .group_components
        .iter()
        .find(|g| g.name == "PersonCard")
        .unwrap();
    let src = &e.files[&g.file];
    assert!(src.contains("export interface PersonCardProps"), "{src}");
    assert!(
        src.contains("{title}") && src.contains("href={href}"),
        "{src}"
    );
}

#[test]
fn repeated_components_keep_the_id_a_link_jumps_to() {
    let section = |id: &str, title: &str, text: &str| {
        format!(
            r#"<section class="chapter" aria-labelledby="{id}"><h3 id="{id}">{title}</h3><p>{text}</p></section>"#
        )
    };
    let html = format!(
        r##"<body><nav><a href="#two">Two</a></nav><main>{}{}{}</main></body>"##,
        section("one", "One", "First"),
        section("two", "Two", "Second"),
        section("three", "Three", "Third")
    );
    let a = PageAnalysis::from_parts("x", Doc::from_html(&html), Vec::new());
    let options = EmitOptions {
        page: true,
        ..Default::default()
    };
    let e = emit::emit(&a, &options);
    let g = &e.group_components[0];
    assert_eq!(g.props, ["id", "title", "description"]);
    let src = &e.files[&g.file];
    assert!(
        src.contains("aria-labelledby={id}") && src.contains("<h3 id={id}>"),
        "{src}"
    );
    let page = &e.page.unwrap().jsx;
    let call = "<Chapter id=\"two\" title=\"Two\" description=\"Second\" />";
    assert!(page.contains(call), "{page}");
}

#[test]
fn anonymous_repeats_are_reported_but_not_extracted() {
    let doc = Doc::from_html(
        r#"<div><div><span>a</span><b>1</b></div><div><span>b</span><b>2</b></div><div><span>c</span><b>3</b></div></div>"#,
    );
    let comps = components::extract(&doc);
    assert!(!comps.groups.is_empty());
    assert!(
        comps
            .groups
            .iter()
            .all(|g| !g.extractable && g.component_name.is_none())
    );
}

#[test]
fn utility_classes_never_name_a_component() {
    for c in [
        "flex",
        "w-24",
        "space-y-4",
        "md:grid",
        "m-py29fx",
        "appearance-none",
        "inline-block",
    ] {
        assert!(components::is_utility_class(c), "{c}");
    }
    for c in ["mobile-nav-sheet", "card__title", "ig-bloom-index"] {
        assert!(!components::is_utility_class(c), "{c}");
    }
}

#[test]
fn tree_edit_distance_is_exact_on_small_trees() {
    let doc = Doc::from_html(
        r#"<div id=a><p>x</p><p>y</p></div><div id=b><p>x</p></div><div id=c><p>x</p><p>y</p></div><div id=d><section><p>x</p><p>y</p></section></div>"#,
    );
    let id = |n: &str| {
        doc.nodes
            .iter()
            .find(|x| x.attr("id") == Some(n))
            .unwrap()
            .id
    };
    assert_eq!(tree_edit_distance(&doc, id("a"), id("c")).0, 0);
    assert_eq!(
        tree_edit_distance(&doc, id("a"), id("b")).0,
        2,
        "a <p> and its text node deleted"
    );
    assert_eq!(
        tree_edit_distance(&doc, id("a"), id("d")).0,
        1,
        "one wrapper inserted"
    );
}

// ---- regressions from the adversarial review --------------------------------------------

fn analysis(html: &str, js_files: &[&str]) -> PageAnalysis {
    let facts = js_files
        .iter()
        .map(|f| js::extract(f, &fixture(f)))
        .collect();
    PageAnalysis::from_parts("fixture", Doc::from_html(&fixture(html)), facts)
}

#[test]
fn hover_navigation_keeps_the_links_beside_its_items() {
    let a = analysis("nav-hover.html", &["nav-hover.js"]);
    let m = a
        .recognition
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::NavigationMenu)
        .expect("hover menu");
    assert_eq!(m.parts.iter().filter(|p| p.part == "Item").count(), 2);
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::NavigationMenu)
        .unwrap_or_else(|| panic!("{:?}", e.skipped));
    let src = &e.files[&c.file];
    assert!(
        src.contains("href=\"/pricing\""),
        "the Pricing link must survive: {src}"
    );
    assert!(
        src.contains("NavigationMenuItem value=\"products\""),
        "{src}"
    );
    assert!(
        src.contains("Key = (typeof"),
        "the key type must not share a ui wrapper's name: {src}"
    );
}

#[test]
fn controlled_accordion_still_defaults_to_the_item_the_capture_shows_open() {
    let a = analysis("accordion-index.html", &["accordion-index.js"]);
    let m = a
        .recognition
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Accordion)
        .expect("accordion");
    let StateModel::Controlled {
        initial, observed, ..
    } = &m.state
    else {
        panic!("{:?}", m.state)
    };
    assert_eq!(
        initial.as_deref(),
        Some("0"),
        "the bundle's literal as written (an index); the key the capture shows open is separate"
    );
    assert_eq!(observed.as_deref(), Some("one"));
    assert!(
        m.gaps.iter().any(|g| g.contains("never closes")),
        "{:?}",
        m.gaps
    );
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Accordion)
        .unwrap_or_else(|| panic!("{:?}", e.skipped));
    let src = &e.files[&c.file];
    assert!(
        src.contains("defaultValue = ['one']"),
        "a controlled accordion still needs its initial value: {src}"
    );
}

#[test]
fn a_disclosure_whose_panel_is_far_away_does_not_wrap_the_trigger_in_root() {
    let filler = "<div><span>x</span></div>".repeat(220);
    let html = format!(
        r#"<header><button class="burger" aria-label="Open Menu" aria-expanded="false" aria-controls="menu">m</button></header>{filler}<div id="menu" class="menu-panel"><a href="/a">A</a></div>"#
    );
    let a = PageAnalysis::from_parts("far", Doc::from_html(&html), Vec::new());
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Collapsible)
        .unwrap_or_else(|| panic!("{:?}", e.skipped));
    let src = &e.files[&c.file];
    let root_line = src
        .lines()
        .find(|l| l.contains("<CollapsibleRoot"))
        .unwrap();
    assert!(
        !root_line.contains("burger"),
        "Root must not borrow the trigger's classes: {src}"
    );
    assert!(
        c.gaps.iter().any(|g| g.contains("distant ancestor")),
        "{:?}",
        c.gaps
    );
}

#[test]
fn link_tabs_are_not_native_buttons_and_panels_are_emitted() {
    let a = PageAnalysis::from_parts(
        "tabs",
        Doc::from_html(&fixture("tabs-aria.html")),
        Vec::new(),
    );
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Tabs)
        .unwrap();
    let src = &e.files[&c.file];
    assert!(src.contains("nativeButton={false}"), "{src}");
    assert!(
        src.contains("<TabsPanel") && src.contains("value=\"beta\""),
        "{src}"
    );
    assert!(
        src.contains("keepMounted"),
        "panels the capture keeps while unselected stay mounted: {src}"
    );
    assert!(
        !src.contains("{children}"),
        "every tab has its panel, no children slot: {src}"
    );
}

#[test]
fn state_attributes_survive_on_content_that_is_not_a_part() {
    // A tab set nested in an accordion panel is composed by name, and an inert panel elsewhere keeps `inert`.
    let html = r#"<ul class="outer"><li><button type="button" aria-expanded="true" aria-controls="o1">Open</button><section id="o1" aria-label="Open">
<div class="models"><div role="tablist" aria-label="Models"><button role="tab" aria-selected="true" aria-controls="m0">A</button><button role="tab" aria-selected="false" aria-controls="m1">B</button></div>
<div role="tabpanel" id="m0"><p>a</p></div><div role="tabpanel" id="m1" inert><p>b</p></div></div></section></li>
<li><button type="button" aria-expanded="false" aria-controls="o2">Closed</button><section id="o2" aria-label="Closed" inert><p aria-selected="false" hidden>kept</p></section></li></ul>"#;
    let a = PageAnalysis::from_parts("nest", Doc::from_html(html), Vec::new());
    let e = emit::emit(&a, &EmitOptions::default());
    let acc = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Accordion)
        .unwrap_or_else(|| panic!("{:?}", e.skipped));
    let src = &e.files[&acc.file];
    assert!(
        src.contains("<ModelsTabs />") || src.contains("<ModelsTabs"),
        "the nested tab set is rendered by name: {src}"
    );
    assert!(!src.contains("role=\"tablist\""), "{src}");
    assert!(
        src.contains("aria-selected=\"false\"") && src.contains("hidden"),
        "generic content keeps its state attributes: {src}"
    );
    assert!(src.contains("import { ModelsTabs }"), "{src}");
}

#[test]
fn a_menu_owns_its_trigger_and_is_not_also_a_popover() {
    let doc = Doc::from_html(&fixture("controls.html"));
    let r = recognize(&doc, &[]);
    let menu = r
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Menu)
        .unwrap();
    assert!(
        menu.parts.iter().any(|p| p.part == "Trigger"),
        "{:?}",
        menu.parts
    );
    assert!(
        !r.matches.iter().any(|m| m.primitive == Primitive::Popover),
        "same popup bound twice"
    );
}

#[test]
fn names_that_would_not_compile_are_never_emitted() {
    // Reserved word as prop, and a leading-zero number that would not round-trip.
    let html = r#"<section data-component="Plans">
<div data-component="Step"><span class="switch">a</span><b class="number">01</b><i class="price">9.90</i></div>
<div data-component="Step"><span class="switch">b</span><b class="number">02</b><i class="price">9.95</i></div></section>"#;
    let comps = components::extract(&Doc::from_html(html));
    let g = comps
        .groups
        .iter()
        .find(|g| g.component_name.as_deref() == Some("Step"))
        .unwrap();
    assert!(
        g.slots.iter().all(|s| s.name.as_deref() != Some("switch")),
        "{:?}",
        g.slots
    );
    assert!(
        !g.extractable,
        "an unnamed slot blocks extraction: {:?}",
        g.gaps
    );
    let number = g.slots.iter().find(|s| s.values == ["01", "02"]).unwrap();
    assert_eq!(number.ts_type, "string", "01 does not print back as 01");
    let price = g
        .slots
        .iter()
        .find(|s| s.values == ["9.90", "9.95"])
        .unwrap();
    assert_eq!(price.ts_type, "string", "9.90 prints back as 9.9");
}

#[test]
fn a_component_never_takes_the_name_of_a_ui_wrapper() {
    let html = r#"<div class="toggle-group"><button aria-pressed="true">A</button><button aria-pressed="false">B</button></div>"#;
    let a = PageAnalysis::from_parts("x", Doc::from_html(html), Vec::new());
    let e = emit::emit(&a, &EmitOptions::default());
    let names: Vec<_> = e.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["ABToggleGroup"]);
    assert_eq!(e.components[0].name_source, "what it says first, `A B`");
}

#[test]
fn dependency_effects_need_a_resolved_name_and_an_unconditional_body() {
    let src = r#"function N(e){const[o,s]=x.useState(!1);x.useEffect(()=>{if(e)s(!1)},[e]);const{pathname:p}=useLoc();x.useEffect(()=>{s(!1)},[p]);return n.jsx("div",{})}"#;
    let f = js::extract("n.js", src);
    let deps: Vec<_> = f
        .effects
        .iter()
        .filter_map(|e| match &e.fact {
            EffectFact::DepsChange {
                deps,
                unconditional,
                ..
            } => Some((deps.clone(), *unconditional)),
            _ => None,
        })
        .collect();
    assert!(
        deps.contains(&(vec!["(unresolved)".to_owned()], false)),
        "a minified parameter is not a name, and the body is conditional: {deps:?}"
    );
    assert!(
        deps.contains(&(vec!["pathname".to_owned()], true)),
        "{deps:?}"
    );
}

#[test]
fn glued_conditional_class_suffixes_are_not_classes() {
    let src = r#"function A(){const[o]=x.useState(!1);return n.jsx("div",{className:`menu--${o?"open":"closed"} a${o?" a--on":""}`})}"#;
    let f = js::extract("a.js", src);
    let toks: Vec<&str> = f.sites[0]
        .class_conditional
        .iter()
        .map(|(t, _)| t.as_str())
        .collect();
    assert_eq!(
        toks,
        ["a--on"],
        "`open`/`closed` are suffixes of menu--: {toks:?}"
    );
}

#[test]
fn toggling_between_a_literal_and_null_is_a_toggle_key() {
    let f = js::extract(
        "a.js",
        r#"function A(){const[v,s]=x.useState(null);return n.jsx("button",{onClick:()=>s(c=>c==="a"?null:"a")})}"#,
    );
    assert!(
        matches!(
            f.sites[0].handlers[0].effects[0],
            StateEffect::ToggleKey { .. }
        ),
        "{:?}",
        f.sites[0].handlers
    );
}

#[test]
fn scroll_lock_only_counts_when_the_open_state_hides_overflow() {
    let hide = js::extract(
        "a.js",
        r#"function A(){const[o]=x.useState(!1);x.useEffect(()=>{document.body.style.overflow=o?"hidden":""},[o])}"#,
    );
    let inverted = js::extract(
        "a.js",
        r#"function A(){const[o]=x.useState(!1);x.useEffect(()=>{document.body.style.overflow=o?"":"hidden"},[o])}"#,
    );
    let locks = |f: &mochi::semantic::js::JsFacts| {
        f.effects
            .iter()
            .filter(|e| matches!(e.fact, EffectFact::ScrollLock { .. }))
            .count()
    };
    assert_eq!((locks(&hide), locks(&inverted)), (1, 0));
}

#[test]
fn near_duplicate_search_stays_bounded_on_a_long_list_of_distinct_siblings() {
    let items: String = (0..120)
        .map(|i| {
            format!(
                "<div class=\"row{i}\">{}</div>",
                (0..30)
                    .map(|j| format!("<p class=\"c{i}x{j}\">t</p>"))
                    .collect::<String>()
            )
        })
        .collect();
    let started = std::time::Instant::now();
    let comps = components::extract(&Doc::from_html(&format!("<main>{items}</main>")));
    assert!(comps.variants.len() <= 4000);
    assert!(
        started.elapsed().as_secs() < 20,
        "took {:?}",
        started.elapsed()
    );
}

// ---- regressions from the second review ----------------------------------------------------

fn emit_html(html: &str) -> (emit::Emitted, PageAnalysis) {
    let a = PageAnalysis::from_parts("x", Doc::from_html(html), Vec::new());
    (emit::emit(&a, &EmitOptions::default()), a)
}

fn component(e: &emit::Emitted, p: Primitive) -> &str {
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == p)
        .unwrap_or_else(|| panic!("{p:?} not emitted: {:?}", e.skipped));
    &e.files[&c.file]
}

#[test]
fn accordion_items_keep_the_content_beside_their_trigger_and_panel() {
    let html = r#"<ul class="nav"><li><div class="row"><a href="/models">Models</a><button type="button" aria-expanded="false" aria-controls="x0">More</button></div><div id="x0" aria-label="Models" inert><p>Latest</p></div></li>
<li><div class="row"><a href="/blog">Blog</a><button type="button" aria-expanded="false" aria-controls="x1">More</button></div><div id="x1" aria-label="Blog" inert><p>Posts</p></div></li></ul>"#;
    let (e, _) = emit_html(html);
    let src = component(&e, Primitive::Accordion);
    assert!(
        src.contains("href=\"/models\"") && src.contains("href=\"/blog\""),
        "{src}"
    );
    assert!(
        src.contains("className=\"row\""),
        "the wrapper div stays: {src}"
    );
    // The captured list and items are kept as `ul`/`li`, not replaced by the part's `div`.
    assert!(src.contains("render={<ul />}"), "{src}");
    assert!(src.contains("render={<li />}"), "{src}");
}

#[test]
fn parts_keep_the_captured_tag_and_tabs_with_icons_keep_their_markup() {
    let nav = emit::emit(
        &PageAnalysis::from_parts(
            "nav",
            Doc::from_html(&fixture("nav-hover.html")),
            vec![js::extract("nav-hover.js", &fixture("nav-hover.js"))],
        ),
        &EmitOptions::default(),
    );
    let c = nav
        .components
        .iter()
        .find(|c| c.primitive == Primitive::NavigationMenu)
        .unwrap_or_else(|| panic!("hover menu not emitted: {:?}", nav.skipped));
    let src = &nav.files[&c.file];
    assert!(src.contains("render={<"), "{src}");
    assert!(
        !src.contains("<NavigationMenuItem>\n"),
        "no Item wrapper for bare links: {src}"
    );
    let tabs = r#"<div role="tablist" class="t" aria-label="Install method"><button role="tab" id="a" aria-selected="true" aria-controls="pa"><svg width="1"><path d="M0"/></svg><span>One</span></button><button role="tab" id="b" aria-selected="false" aria-controls="pb"><svg width="1"><path d="M1"/></svg><span>Two</span></button></div><div role="tabpanel" id="pa" aria-labelledby="a">A</div><div role="tabpanel" id="pb" aria-labelledby="b" hidden>B</div>"#;
    let (e, _) = emit_html(tabs);
    let src = component(&e, Primitive::Tabs);
    assert!(
        src.contains("<svg") && src.contains("<span>One</span>"),
        "{src}"
    );
    assert!(!src.contains(".map("), "{src}");
}

/// The menu button of a small page and the drawer it opens share nothing but the page: with the
/// question beside the button they are no list of questions.
#[test]
fn a_menu_button_far_from_its_drawer_is_no_question_of_a_list() {
    let html = r#"<body><div id="drawer" hidden>Drawer</div><main>
<button aria-expanded="false" aria-controls="drawer" aria-label="Open drawer">=</button>
<section><button aria-expanded="false" aria-controls="tips">Show tips</button><div id="tips" hidden>Tips</div></section>
</main></body>"#;
    let (e, a) = emit_html(html);
    let primitives: Vec<Primitive> = a.recognition.matches.iter().map(|m| m.primitive).collect();
    assert_eq!(
        primitives,
        [Primitive::Collapsible, Primitive::Collapsible],
        "{:?}",
        e.skipped
    );
}

/// The panel of an accordion can itself be the element around the tabs or questions in it: the
/// accordion writes it, and the others are what is in it.
#[test]
fn a_control_right_in_the_panel_of_another_is_written_inside_it() {
    let question = |id: &str, body: &str| {
        format!(
            r#"<div class="qa"><h3><button aria-expanded="false" aria-controls="{id}">Ask {id}</button></h3><div class="answer" id="{id}" hidden>{body}</div></div>"#
        )
    };
    let tabs = r#"<div role="tablist" aria-label="Tool"><button role="tab" aria-selected="true" aria-controls="npm">With npm</button><button role="tab" aria-selected="false" aria-controls="bun">With bun</button></div><div role="tabpanel" id="npm">npm i</div><div role="tabpanel" id="bun" hidden>bun add</div>"#;
    let more = question("one", "First") + &question("two", "Second");
    let html = format!(
        "<body><main><div class=\"faq\">{}{}</div></main></body>",
        question("install", tabs),
        question("more", &more),
    );
    let a = PageAnalysis::from_parts("x", Doc::from_html(&html), Vec::new());
    let options = EmitOptions {
        page: true,
        ..Default::default()
    };
    let e = emit::emit(&a, &options);
    assert_eq!(e.placed_matches.len(), 3, "{:?}", e.skipped);
    let named = |name: &str| {
        let mut all = e.components.iter().filter(|c| c.name.contains(name));
        let c = all
            .next()
            .unwrap_or_else(|| panic!("no {name}: {:?}", e.skipped));
        (format!("<{} />", c.name), e.files[&c.file].as_str())
    };
    let (tabs, source) = named("Tabs");
    assert!(
        source.contains("<TabsRoot className=\"contents\""),
        "{source}"
    );
    // One element for the panel, and the answers next to it as they were.
    assert!(!source.contains("answer"), "{source}");
    let outer = e
        .components
        .iter()
        .find(|c| e.files[&c.file].contains(&tabs));
    let outer = &e.files[&outer.expect("the tabs stand in the accordion").file];
    assert_eq!(
        outer
            .matches("<AccordionPanel className=\"answer\"")
            .count(),
        2
    );
    let inner = e
        .components
        .iter()
        .filter(|c| c.primitive == Primitive::Accordion);
    let mut inner = inner.map(|c| (format!("<{} />", c.name), &e.files[&c.file]));
    let (call, source) = inner.find(|(_, s)| s.contains("First")).unwrap();
    assert!(outer.contains(&call), "{outer}");
    assert!(
        source.contains("<AccordionRoot\n      className=\"contents\""),
        "{source}"
    );
}

#[test]
fn a_collapsible_keeps_everything_else_inside_its_root() {
    let html = r#"<div class="plans"><h2>Plans overview</h2><button type="button" aria-expanded="false" aria-controls="pp">Plans</button><div id="pp" inert><p>Pro plan</p></div><p>Footer note</p></div>"#;
    let (e, _) = emit_html(html);
    let src = component(&e, Primitive::Collapsible);
    for text in ["Plans overview", "Pro plan", "Footer note"] {
        assert!(src.contains(text), "{text} was dropped: {src}");
    }
}

#[test]
fn two_disclosures_sharing_a_root_are_never_silently_merged() {
    let html = r#"<div class="faq"><button type="button" aria-expanded="false" aria-controls="a">Billing</button><div id="a" inert>x</div><button type="button" aria-expanded="false" aria-controls="b">Security</button><div id="b" inert>y</div></div>"#;
    let (e, _) = emit_html(html);
    assert!(
        e.components.iter().all(|c| c.also_matches.is_empty()),
        "different content must not share a component: {:?}",
        e.components
    );
    // One list of two, each with its own answer.
    let src = component(&e, Primitive::Accordion);
    for text in ["Billing", "Security", "x", "y"] {
        assert!(
            src.contains(&format!("  {text}\n")),
            "{text} is missing: {src}"
        );
    }
}

#[test]
fn a_toggle_group_with_several_pressed_buttons_is_multiple() {
    let html = r#"<div data-component="Filters"><button aria-pressed="true">Red</button><button aria-pressed="true">Blue</button><button aria-pressed="false">Green</button></div>"#;
    let (e, _) = emit_html(html);
    let src = component(&e, Primitive::ToggleGroup);
    assert!(src.contains("multiple={true}"), "{src}");
    assert!(
        src.contains("defaultValue = ['red', 'blue']"),
        "every pressed key is a default: {src}"
    );
    assert!(src.contains("Multiple selection"), "{src}");
}

#[test]
fn dependency_effects_do_not_invent_names_from_aliases_props_or_guarded_bodies() {
    let alias = js::extract(
        "a.js",
        r#"function N(e){const[o,s]=x.useState(!1);const r=e;x.useEffect(()=>{s(!1)},[r]);return n.jsx("div",{})}"#,
    );
    let prop = js::extract(
        "a.js",
        r#"function N(e){const[o,s]=x.useState(!1);const{count:r}=e;x.useEffect(()=>{s(!1)},[r]);return n.jsx("div",{})}"#,
    );
    let guard = js::extract(
        "a.js",
        r#"function N(){const[o,s]=x.useState(!1);const{pathname:r}=useLoc();x.useEffect(()=>{if(o)return;s(!1)},[r]);return n.jsx("div",{})}"#,
    );
    let get = |f: &mochi::semantic::js::JsFacts| {
        f.effects.iter().find_map(|e| match &e.fact {
            EffectFact::DepsChange {
                deps,
                unconditional,
                ..
            } => Some((deps.clone(), *unconditional)),
            _ => None,
        })
    };
    assert_eq!(
        get(&alias).unwrap().0,
        ["(unresolved)"],
        "an alias of a prop"
    );
    assert_eq!(
        get(&prop).unwrap().0,
        ["(unresolved)"],
        "a member of a prop is not a hook call"
    );
    assert_eq!(
        get(&guard).unwrap(),
        (vec!["pathname".to_owned()], false),
        "after an early-return guard the reset is conditional"
    );
}

#[test]
fn bundle_sites_that_close_the_dialog_without_a_captured_element_are_gaps() {
    // The closing `<a>` is in the dialog's own component but is absent from the captured DOM.
    let own = fixture("dialog-react.js").replace(
        "children:\"x\"})",
        "children:n.jsx(\"a\",{className:\"ghost-link\",onClick:()=>{setOpen(!1)}})})",
    );
    let facts2 = js::extract("d.js", &own);
    let a = PageAnalysis::from_parts("d", Doc::from_html(&fixture("dialog.html")), vec![facts2]);
    let e = emit::emit(&a, &EmitOptions::default());
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Dialog)
        .unwrap_or_else(|| panic!("{:?}", e.skipped));
    assert!(
        c.gaps
            .iter()
            .any(|g| g.contains("no captured element is linked")),
        "{:?}",
        c.gaps
    );
}

#[test]
fn tab_labels_use_visible_text_not_image_alt_text() {
    let html = r#"<div class="m"><div role="tablist" aria-label="Models"><a role="tab" href="/a" aria-selected="true"><img src="/a.png" alt="Shield icon"><span>Cyber</span></a><a role="tab" href="/b" aria-selected="false"><img src="/b.png" alt="Code icon"><span>Code</span></a></div></div>"#;
    let (e, _) = emit_html(html);
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Tabs)
        .unwrap();
    let data = &e.files[c.data_file.as_ref().unwrap()];
    assert!(
        data.contains("label: 'Cyber'") && !data.contains("Shield"),
        "{data}"
    );
}

#[test]
fn framework_and_utility_classes_are_kept_and_state_modifiers_are_dropped_only_on_parts() {
    let html = r#"<ul class="nav"><li class="item--open is-open"><button type="button" aria-expanded="false" aria-controls="x0">A</button><div id="x0" inert><div class="is-layout-flex has-text-color is-active:opacity-100 is-open">c</div></div></li>
<li><button type="button" aria-expanded="false" aria-controls="x1">B</button><div id="x1" inert><p>d</p></div></li></ul>"#;
    let (e, _) = emit_html(html);
    let src = component(&e, Primitive::Accordion);
    // Content inside a panel is plain markup: every captured class stays, state-like or not.
    assert!(
        src.contains("is-layout-flex")
            && src.contains("has-text-color")
            && src.contains("is-active:opacity-100"),
        "{src}"
    );
    assert!(
        src.contains("is-open"),
        "plain markup keeps its captured state class: {src}"
    );
    // The accordion item is a part of the composition: the primitive owns its open state.
    let item = src.lines().find(|l| l.contains("<AccordionItem")).unwrap();
    assert!(
        !item.contains("item--open") && !item.contains("is-open"),
        "{item}"
    );
    assert!(
        e.state_classes_dropped.contains("item--open"),
        "{:?}",
        e.state_classes_dropped
    );
}

#[test]
fn a_structural_menu_popup_is_not_also_a_popover() {
    let doc = Doc::from_html(
        r#"<button aria-haspopup="true" aria-expanded="false">Actions</button><div role="menu" aria-label="Actions"><button role="menuitem">Edit</button></div>"#,
    );
    let p = primitives(&doc);
    assert!(
        p.contains(&Primitive::Menu) && !p.contains(&Primitive::Popover),
        "{p:?}"
    );
}

// ---- whole-project assembly -----------------------------------------------------------------

#[test]
fn assembling_natural_gives_a_complete_project_without_a_recovered_bundle() {
    let root = Path::new(".mochi/evidence/trials/20261108-normalized/natural/capture");
    if !root.join("manifest.json").exists() {
        eprintln!("skipping: {} not present", root.display());
        return;
    }
    let project = mochi::semantic::project::assemble(
        root,
        &mochi::semantic::project::Options {
            framework: mochi::semantic::project::Framework::TanstackStart,
            viewport: Some("1440x900"),
            routes: None,
            tokens: false,
            styles: mochi::semantic::project::StyleSource::CapturedSheets,
        },
    )
    .unwrap();
    let files = &project.files;
    let text = |p: &str| String::from_utf8(files[p].clone()).unwrap();
    assert_eq!(project.report.routes.len(), 3);
    for p in [
        "src/routes/index.tsx",
        "src/routes/pay.tsx",
        "src/routes/request.tsx",
        "src/routes/__root.tsx",
        "src/router.tsx",
        "src/pages/home.tsx",
        "package.json",
        "bun.lock",
        "vite.config.ts",
        "tsconfig.json",
        "scripts/generate-route-tree.ts",
        ".mochi/provenance/assets.json",
        ".mochi/semantic/project.report.md",
    ] {
        assert!(files.contains_key(p), "{p} missing");
    }
    assert_eq!(
        text("package.json"),
        include_str!("../src/export_template/package.json")
    );
    assert!(text("src/routes/pay.tsx").contains("createFileRoute('/pay')"));
    // Base UI only in components/ui; no hash or numbered names; no scripts in the markup.
    for (path, bytes) in files {
        let Ok(src) = std::str::from_utf8(bytes) else {
            continue;
        };
        if path.starts_with("src/") && src.contains("@base-ui/react") {
            assert!(path.starts_with("src/components/ui/"), "{path}");
        }
        if path.starts_with("src/pages/") || path.starts_with("src/components/") {
            assert!(
                !src.contains("<script") && !src.contains("dangerouslySetInnerHTML"),
                "{path}"
            );
            for bad in ["Component1", "Component2", "prop_1"] {
                assert!(!src.contains(bad), "{path} contains {bad}");
            }
        }
    }
    // Every copied asset matches its provenance row byte for byte; no script or stylesheet bundle is copied.
    let provenance: serde_json::Value =
        serde_json::from_str(&text(".mochi/provenance/assets.json")).unwrap();
    let rows = provenance["assets"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        let public = format!(
            "public{}",
            percent_decode(row["public_path"].as_str().unwrap())
        );
        let bytes = files
            .get(&public)
            .unwrap_or_else(|| panic!("{public} not copied"));
        use sha2::{Digest, Sha256};
        let hex = |b: &[u8]| -> String {
            Sha256::digest(b)
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect()
        };
        // The copy, the provenance row and the mirrored original (read independently) agree.
        let original = std::fs::read(root.join(row["source"].as_str().unwrap())).unwrap();
        assert_eq!(hex(bytes), row["sha256"].as_str().unwrap(), "{public}");
        assert_eq!(
            hex(&original),
            row["sha256"].as_str().unwrap(),
            "{public} differs from the mirror"
        );
        assert!(
            !public.ends_with(".js") && !public.ends_with(".mjs") && !public.ends_with(".css"),
            "{public}"
        );
    }
    // Every image the emitted markup names is under public/ (the repeated product cards once
    // named files that were never copied while the report said nothing was missing).
    let dangling: Vec<_> = project
        .report
        .assets
        .skipped
        .iter()
        .filter(|s| s.reason.contains("no file is present under public/"))
        .collect();
    assert!(dangling.is_empty(), "{dangling:?}");
    for image in [
        "pay-graphic-1.jpg",
        "pay-graphic-3.jpg",
        "request-graphic-1.jpg",
        "request-graphic-3.jpg",
    ] {
        let public = format!("public/assets/images/products/{image}");
        assert!(files.contains_key(&public), "{public} not copied");
        assert!(
            files.iter().any(|(p, b)| p.starts_with("src/")
                && std::str::from_utf8(b).is_ok_and(|t| t.contains(&public[6..]))),
            "{image} is not referenced by any emitted file"
        );
    }
    // The report keeps the gaps it cannot close.
    let gaps = project.report.gaps.join("\n");
    for needle in ["motion", "graphics", "behavior", "styles"] {
        assert!(gaps.contains(needle), "gap about {needle} missing: {gaps}");
    }
    let inv = &project.report.inventory[0];
    assert!(inv.component_elements > 0 && inv.plain_elements > 0 && inv.controls > 0);
    assert_eq!(
        inv.component_elements + inv.plain_elements,
        inv.body_elements
    );
}

#[test]
fn props_of_a_repeated_component_go_through_the_asset_mapping() {
    // The values a repeated-structure component receives are URLs the project must serve: a
    // slot value that bypasses the mapping leaves the page requesting a file that was never copied.
    let a = PageAnalysis::from_parts("cards", Doc::from_html(CARDS), Vec::new());
    let map = |u: &str| u.strip_suffix(".png").map(|s| format!("/local{s}.webp"));
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            urls: Some(&map),
            ..EmitOptions::default()
        },
    );
    let jsx = e.page.unwrap().jsx;
    for who in ["bo", "cy"] {
        assert!(jsx.contains(&format!("/local/{who}.webp")), "{jsx}");
        assert!(!jsx.contains(&format!("\"/{who}.png\"")), "{jsx}");
    }
}

/// A bridge that answers for every element, as a style translation does.
struct EveryElement(&'static str);
impl emit::StyleBridge for EveryElement {
    fn class_name(&self, _doc: &Doc, _node: usize, _original: &[String]) -> String {
        self.0.to_owned()
    }
}

#[test]
fn the_style_bridge_is_asked_for_classless_elements_and_script_hooks_survive() {
    let html = r#"<body class="js-body page"><main><p>text</p><button class="js-toggle btn">go</button></main></body>"#;
    let a = PageAnalysis::from_parts("x", Doc::from_html(html), Vec::new());
    let bridge = EveryElement("flex gap-2");
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            style: &bridge,
            ..EmitOptions::default()
        },
    );
    let jsx = e.page.unwrap().jsx;
    // The class-less <main> and <p> get the translation; the hook stays beside it; the
    // captured name of a styled class does not.
    assert!(jsx.contains("<main className=\"flex gap-2\">"), "{jsx}");
    assert!(jsx.contains("<p className=\"flex gap-2\">"), "{jsx}");
    assert!(jsx.contains("className=\"flex gap-2 js-toggle\""), "{jsx}");
    assert!(!jsx.contains("btn"), "{jsx}");
    // <html>/<body> attributes take the same route.
    let doc = Doc::from_html(html);
    let body = doc.nodes.iter().find(|n| n.tag == "body").unwrap().id;
    let (props, _) = emit::element_props(&doc, body, &bridge);
    assert!(
        props.contains(&("className".to_owned(), "flex gap-2 js-body".to_owned())),
        "{props:?}"
    );
}

#[test]
fn tab_classes_with_quotes_are_valid_jsx_and_the_selected_tab_is_not_the_template() {
    struct ByNode;
    impl emit::StyleBridge for ByNode {
        fn class_name(&self, doc: &Doc, node: usize, _o: &[String]) -> String {
            // The selected tab looks different in the capture; the others carry a quote.
            if doc.node(node).aria_bool("aria-selected") == Some(true) {
                "selected-look".to_owned()
            } else {
                "[content:\"x\"] idle".to_owned()
            }
        }
    }
    let a = PageAnalysis::from_parts(
        "tabs",
        Doc::from_html(&fixture("tabs-aria.html")),
        Vec::new(),
    );
    let e = emit::emit(
        &a,
        &EmitOptions {
            style: &ByNode,
            ..EmitOptions::default()
        },
    );
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Tabs)
        .unwrap();
    let src = &e.files[&c.file];
    assert!(!src.contains("\\\""), "Debug-style escapes in JSX: {src}");
    assert!(src.contains("className={'[content:\"x\"] idle'}"), "{src}");
    assert!(!src.contains("selected-look"), "{src}");
}

#[test]
fn inline_styles_whitespace_and_misnested_paragraphs_are_emitted_faithfully() {
    let html = r#"<body><div class="slot" style="left: 246px; top: 68.5px; --gap: 3px; transform: scale(0.04, 0.07); opacity: 0; clip-path: none"></div><div style="opacity: 0"></div>
<h1><span>1</span> <span>Natural</span><span> is</span></h1><div> </div><div>b</div><p><span>x</span></p></body>"#;
    let mut doc = Doc::from_html(html);
    // Script-built DOM may nest blocks in a <p>: rewrite the parsed span into a div.
    let span = doc
        .nodes
        .iter()
        .position(|n| {
            n.tag == "span"
                && n.children
                    .iter()
                    .any(|c| doc.nodes[*c].text.as_deref() == Some("x"))
        })
        .unwrap();
    doc.nodes[span].tag = "div".to_owned();
    let a = PageAnalysis::from_parts("x", doc, Vec::new());
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            ..EmitOptions::default()
        },
    );
    let jsx = e.page.unwrap().jsx;
    // Positions and custom properties are carried as a typed object; animation state is not.
    assert!(
        jsx.contains(
            "style={{ left: '246px', top: '68.5px', '--gap': '3px' } as React.CSSProperties}"
        ),
        "{jsx}"
    );
    assert!(
        !jsx.contains("transform") && !jsx.contains("opacity") && !jsx.contains("clipPath"),
        "{jsx}"
    );
    // A space between two inline siblings is kept; between blocks it is not.
    assert!(
        jsx.contains("<span>1</span>\n") && jsx.contains("{' '}"),
        "{jsx}"
    );
    assert_eq!(
        jsx.matches("{' '}").count(),
        1 + 1,
        "one space between the spans, one leading ' is': {jsx}"
    );
    // A paragraph that holds a block is a div with the paragraph role.
    assert!(jsx.contains("<div role=\"paragraph\">"), "{jsx}");
    assert!(!jsx.contains("<p>") && !jsx.contains("<p "), "{jsx}");
}

/// The page body of an HTML source whose elements carry computed values: `(id, property, value)`.
fn page_with_styles(html: &str, styles: &[(&str, &str, &str)]) -> String {
    let mut doc = Doc::from_html(html);
    for (id, property, value) in styles {
        let node = doc.by_id[*id];
        doc.nodes[node]
            .style
            .insert((*property).into(), (*value).into());
    }
    let a = PageAnalysis::from_parts("x", doc, Vec::new());
    emit::emit(
        &a,
        &EmitOptions {
            page: true,
            ..EmitOptions::default()
        },
    )
    .page
    .unwrap()
    .jsx
}

#[test]
fn text_keeps_the_spaces_and_line_breaks_its_white_space_keeps() {
    let jsx = page_with_styles(
        "<body><code id=\"code\"><span>import</span><span> </span><span>{ a }</span>\n<span>  from</span></code>\
         <h1 id=\"title\">Soil,  seeds \n and weather.</h1>\
         <pre id=\"plain\">one\n  two</pre></body>",
        &[
            ("code", "white-space-collapse", "preserve"),
            ("title", "white-space-collapse", "preserve-breaks"),
            ("plain", "white-space-collapse", "collapse"),
        ],
    );
    for (why, want) in [
        (
            "a span of one space is part of a code sample",
            "<span>{' '}</span>",
        ),
        (
            "kept text without anything to lose is plain text",
            "<span>import</span>",
        ),
        ("a line break between tokens", "{'\\n'}"),
        ("an indent", "<span>{'  from'}</span>"),
        (
            "`pre-line` keeps the break and collapses the rest",
            "<h1 id=\"title\">{'Soil, seeds\\nand weather.'}</h1>",
        ),
        (
            "a <pre> that the page lets collapse",
            "<pre id=\"plain\">one two</pre>",
        ),
    ] {
        assert!(jsx.contains(want), "{why}: {jsx}");
    }

    // Some elements never show the blank text between their children.
    let jsx = page_with_styles(
        "<body><table id=\"t\"><tbody><tr><td>1</td>\n<td> 2</td></tr></tbody></table>\
         <p id=\"f\"><b>a</b> <b>b</b></p></body>",
        &[
            ("t", "white-space-collapse", "preserve"),
            ("f", "white-space-collapse", "preserve"),
            ("f", "display", "flex"),
        ],
    );
    assert!(jsx.contains("<td>{' 2'}</td>"), "{jsx}");
    assert_eq!(jsx.matches("{'").count(), 1, "{jsx}");

    // Where whitespace collapses, a span of one space still separates words, and only words.
    let jsx = page_with_styles(
        "<body><p>a<span> </span>b</p><div><span> </span></div></body>",
        &[],
    );
    assert_eq!(jsx.matches("<span>{' '}</span>").count(), 1, "{jsx}");
    // Spaces that never collapse are written so that no compiler trims them.
    let jsx = page_with_styles(
        "<body><a href=\"/\">2026&nbsp;</a><p>&nbsp;</p><p>10\u{2009}km &amp;nbsp;</p></body>",
        &[],
    );
    for want in [
        ">2026&nbsp;</a>",
        "<p>&nbsp;</p>",
        "<p>10&#x2009;km {'&'}nbsp;</p>",
    ] {
        assert!(jsx.contains(want), "{want}: {jsx}");
    }
    // Before computed styles, `pre` keeps whitespace and nothing else does.
    let jsx = page_with_styles("<body><pre>one\n  two</pre><p>one\n  two</p></body>", &[]);
    assert!(
        jsx.contains("<pre>{'one\\n  two'}</pre>") && jsx.contains("<p>one two</p>"),
        "{jsx}"
    );
}

#[test]
fn a_text_in_several_pieces_is_written_as_one() {
    // A framework's server output: a comment between a word and the value it was joined with.
    let jsx = page_with_styles(
        "<body><p>$<!-- -->10<!-- -->.50</p><p>Page <!-- -->1<!-- --> of <!-- -->5</p>\
         <p>a<script>x</script>b <b>c</b> d<!-- -->e</p></body>",
        &[],
    );
    for want in [
        "<p>$10.50</p>",
        "<p>Page 1 of 5</p>",
        "        ab{' '}\n        <b>c</b>\n        {' '}de\n",
    ] {
        assert!(jsx.contains(want), "{want}: {jsx}");
    }
}

#[test]
fn a_text_field_starts_with_every_character_it_held() {
    let jsx = page_with_styles(
        "<body><textarea id=\"t\">&lt;a&gt;\n  &lt;/a&gt; </textarea></body>",
        &[("t", "white-space-collapse", "collapse")],
    );
    assert!(
        jsx.contains("<textarea id=\"t\" defaultValue={'<a>\\n  </a> '} />"),
        "{jsx}"
    );
}

#[test]
fn attributes_are_written_as_react_knows_them() {
    let jsx = page_with_styles(
        r#"<body><form enctype="text/plain" accept-charset="utf-8" onsubmit="go()"></form>
        <a disabled referrerpolicy="odd" title="a &amp;amp; b">x</a><video controlslist="nodownload" disablepictureinpicture></video></body>"#,
        &[],
    );
    for want in [
        "<form acceptCharset=\"utf-8\" encType=\"text/plain\" />",
        // Empty means on; React leaves out an attribute of its own that is empty.
        "{...({ disabled: 'true', referrerPolicy: 'odd' } as Record<string, string>)}",
        "title={'a &amp; b'}",
        "<video controlsList=\"nodownload\" disablePictureInPicture />",
    ] {
        assert!(jsx.contains(want), "{want}: {jsx}");
    }
}

#[test]
fn a_component_text_keeps_its_whole_run_and_the_spaces_around_it() {
    // A framework writes `{count} items` as two text nodes: the comment keeps them apart.
    let card = |name: &str, count: &str, noun: &str| {
        format!(
            "<a class=\"card\" data-component=\"ShelfCard\" href=\"/{name}\"><h3>{name}</h3>\
             <p><b>In stock</b> {count}<!-- --> {noun}\n</p><img src=\"/{name}.png\" alt=\"\"></a>"
        )
    };
    let html = format!(
        "<body><section>{}{}</section></body>",
        card("jars", "3", "items"),
        card("tins", "1", "item")
    );
    let a = PageAnalysis::from_parts("shelf", Doc::from_html(&html), Vec::new());
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            ..EmitOptions::default()
        },
    );
    let g = e
        .group_components
        .iter()
        .find(|g| g.name == "ShelfCard")
        .unwrap_or_else(|| panic!("{:?}", e.skipped_groups));
    let source = &e.files[&g.file];
    assert!(
        source.contains("{' '}{description}\n"),
        "the space after the bold text, none at the end of the block: {source}"
    );
    assert!(
        !source.contains("item"),
        "no text of one instance: {source}"
    );
    let page = e.page.unwrap().jsx;
    for want in ["description=\"3 items\"", "description=\"1 item\""] {
        assert!(page.contains(want), "{want}: {page}");
    }
}

#[test]
fn a_root_around_a_single_captured_element_generates_no_box() {
    let tabs = r#"<div role="tablist" class="t" aria-label="Install method"><button role="tab" id="a" aria-selected="true" aria-controls="pa">One</button><button role="tab" id="b" aria-selected="false" aria-controls="pb">Two</button></div>"#;
    let (e, _) = emit_html(tabs);
    let src = component(&e, Primitive::Tabs);
    assert!(src.contains("className=\"contents\""), "{src}");
    let nav = emit::emit(
        &PageAnalysis::from_parts(
            "nav",
            Doc::from_html(&fixture("nav-hover.html")),
            vec![js::extract("nav-hover.js", &fixture("nav-hover.js"))],
        ),
        &EmitOptions::default(),
    );
    let c = nav
        .components
        .iter()
        .find(|c| c.primitive == Primitive::NavigationMenu)
        .unwrap();
    let src = &nav.files[&c.file];
    // Either List keeps the captured element, or Root and List are the captured pair: never a
    // classed Root around an unclassed List (the items would stack in a block).
    if src.contains("className=\"contents\"") {
        assert!(src.contains("render={<div />}"), "{src}");
    }
}

#[test]
fn repeated_style_keys_whitespace_in_cells_and_non_uniform_groups() {
    let html = r#"<body><div style="display:-webkit-box;display:flex;-webkit-transition: all 1s; stroke-dasharray: 5"></div><table><tbody><tr><td><span>a</span> <span>b</span></td></tr></tbody></table><ul> <li>x</li> <li>y</li></ul></body>"#;
    let a = PageAnalysis::from_parts("x", Doc::from_html(html), Vec::new());
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            ..EmitOptions::default()
        },
    );
    let jsx = e.page.unwrap().jsx;
    assert!(
        jsx.contains("style={{ display: 'flex' } as React.CSSProperties}"),
        "{jsx}"
    );
    assert_eq!(
        jsx.matches("{' '}").count(),
        1,
        "only the cell's space: {jsx}"
    );

    // Instances that differ in an inline style are not a component: it would render every one
    // from the first.
    let mut n = 0;
    let cards = CARDS
        .split("<a class=\"card\"")
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                part.to_owned()
            } else {
                n += 4;
                format!("<a style=\"left: {n}px\" class=\"card\"{part}")
            }
        })
        .collect::<String>();
    let a = PageAnalysis::from_parts("cards", Doc::from_html(&cards), Vec::new());
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            ..EmitOptions::default()
        },
    );
    assert!(
        e.group_components.is_empty(),
        "{:?}",
        e.group_components
            .iter()
            .map(|g| &g.name)
            .collect::<Vec<_>>()
    );
    assert!(
        e.skipped_groups.iter().any(|s| s.contains("inline styles")),
        "{:?}",
        e.skipped_groups
    );
    let jsx = e.page.unwrap().jsx;
    // A blank text that only one instance has does not end the comparison.
    let uneven = CARDS
        .replacen("<img", " <img", 1)
        .replacen("<p>CTO", "<p style=\"top: 1px\">CTO", 1)
        .replacen("<p>CEO", "<p style=\"top: 2px\">CEO", 1)
        .replacen("<p>COO", "<p style=\"top: 3px\">COO", 1);
    let a = PageAnalysis::from_parts("cards", Doc::from_html(&uneven), Vec::new());
    let skipped = emit::emit(&a, &EmitOptions::default()).skipped_groups;
    assert!(
        skipped.iter().any(|s| s.contains("inline styles")),
        "{skipped:?}"
    );
    assert!(
        jsx.contains("left: '4px'") && jsx.contains("left: '8px'") && jsx.contains("left: '12px'"),
        "{jsx}"
    );
}

#[test]
fn page_markup_keeps_text_and_drops_what_must_not_run() {
    let html = r#"<body>
<img srcset="data:image/svg+xml;base64,PHN2Zz4=, /a.png 2x, /w_1,h_1/b.png 3x, /gone.png 4x" src="/a.png">
<iframe src="javascript:alert(1)"></iframe><next-route-announcer><div role="alert"></div></next-route-announcer>
<pre>a
  b</pre><p>R&amp;D &amp;amp; 10&nbsp;000</p><details open><summary>s</summary></details>
<table border="0" cellpadding="0"></table><input value="x" tabindex=""><div :class="x" @click="y"></div>
<iframe src="/frame"><html><body>inner</body></html></iframe><div class="state--active is-layout-flex"></div>
<div aria-valuenow="0.50" aria-valuemax="" aria-hidden="true"></div><button aria-haspopup="" type="Button">b</button></body>"#;
    let a = PageAnalysis::from_parts("x", Doc::from_html(html), Vec::new());
    let map = |u: &str| match u {
        "/a.png" => Some("/local/a.png".to_owned()),
        "/w_1,h_1/b.png" => Some(u.to_owned()),
        _ => None,
    };
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            urls: Some(&map),
            ..EmitOptions::default()
        },
    );
    let page = e.page.unwrap();
    let jsx = &page.jsx;
    assert!(
        !jsx.contains("javascript:") && !jsx.contains("next-route-announcer"),
        "{jsx}"
    );
    assert!(
        page.elements_dropped
            .keys()
            .any(|k| k.contains("javascript:")),
        "{:?}",
        page.elements_dropped
    );
    // srcset: a data URI keeps its comma, a URL with commas is intact, a size without a file goes.
    assert!(jsx.contains("data:image/svg+xml;base64,PHN2Zz4="), "{jsx}");
    assert!(
        jsx.contains("/local/a.png 2x, /w_1,h_1/b.png 3x\""),
        "{jsx}"
    );
    // Text: &nbsp; stays what it is, a literal "&amp;" is escaped, pre keeps its lines.
    assert!(jsx.contains("10&nbsp;000"), "{jsx}");
    assert!(jsx.contains("{'&'}amp;"), "{jsx}");
    assert!(jsx.contains("{'a\\n  b'}"), "{jsx}");
    // Attribute typing: booleans bare, unwritable names and untyped props through a string record.
    assert!(
        jsx.contains("<details open>") || jsx.contains("<details\n"),
        "{jsx}"
    );
    assert!(jsx.contains("as Record<string, string>"), "{jsx}");
    assert!(
        jsx.contains("':class': 'x'") && jsx.contains("'@click': 'y'"),
        "{jsx}"
    );
    assert!(
        jsx.contains("defaultValue=\"x\""),
        "an input's captured value is its default: {jsx}"
    );
    assert!(
        !jsx.contains("tabIndex="),
        "an empty tabindex is not a number: {jsx}"
    );
    // A value React's types refuse goes through the record; one they accept is written as typed.
    assert!(
        jsx.contains("aria-hidden=\"true\"")
            && jsx.contains("aria-valuenow={0.5}")
            && jsx.contains("'aria-valuemax': ''")
            && jsx.contains("'aria-haspopup': '', type: 'Button'"),
        "{jsx}"
    );
    // No iframe content document; state-like classes stay on plain markup.
    assert!(!jsx.contains("inner"), "{jsx}");
    assert!(
        jsx.contains("state--active") && jsx.contains("is-layout-flex"),
        "{jsx}"
    );
}

#[test]
fn assembling_garden_and_microsoft_keeps_child_routes_apart_and_runs_nothing_from_the_originals() {
    for (dir, child_file, route_count) in [
        (
            "20261108-normalized/infinitegarden/capture",
            "articles_.commercial-intelligence-with-infinite-memory",
            3,
        ),
        (
            "20261108-microsoft-ai/capture-modules",
            "models_.mai-cyber-1-1-flash",
            3,
        ),
    ] {
        let root = Path::new(".mochi/evidence/trials").join(dir);
        if !root.join("manifest.json").exists() {
            eprintln!("skipping: {} not present", root.display());
            continue;
        }
        let project = mochi::semantic::project::assemble(
            &root,
            &mochi::semantic::project::Options {
                framework: mochi::semantic::project::Framework::TanstackStart,
                viewport: None,
                routes: None,
                tokens: false,
                styles: mochi::semantic::project::StyleSource::CapturedSheets,
            },
        )
        .unwrap();
        assert_eq!(project.report.routes.len(), route_count, "{dir}");
        assert!(
            project
                .files
                .contains_key(&format!("src/routes/{child_file}.tsx")),
            "{dir}: a captured child of a captured route must not nest under it: {:?}",
            project
                .files
                .keys()
                .filter(|k| k.starts_with("src/routes/"))
                .collect::<Vec<_>>()
        );
        for (path, bytes) in &project.files {
            let Ok(src) = std::str::from_utf8(bytes) else {
                continue;
            };
            if path.starts_with("src/pages/") || path.starts_with("src/components/") {
                assert!(
                    !src.contains("javascript:") && !src.contains("<script"),
                    "{dir} {path}"
                );
                assert!(!src.contains("next-route-announcer"), "{dir} {path}");
            }
            if path.starts_with("src/routes/") {
                assert!(
                    !src.contains("http-equiv") && !src.contains("httpEquiv"),
                    "{dir} {path}"
                );
                assert!(!src.contains("next-size-adjust"), "{dir} {path}");
            }
        }
        let gaps = project.report.gaps.join("\n");
        assert!(
            gaps.contains("inline `style`"),
            "{dir}: dropped inline styles must be a gap"
        );
    }
}

fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

// ---- real captures (skipped when the workspace evidence is absent) ----------------------

fn capture(dir: &str) -> Option<PageAnalysis> {
    let root = Path::new(".mochi/evidence/trials").join(dir);
    if !root.join("manifest.json").exists() {
        eprintln!("skipping: {} not present", root.display());
        return None;
    }
    Some(
        mochi::semantic::analyze_page(
            &root,
            Path::new("reconstruction/pages/page-00000-1440x900.json"),
            true,
        )
        .unwrap(),
    )
}

#[test]
fn natural_home_recognizes_its_dialog_tabs_toggle_group_accordion_and_hover_menu() {
    let Some(a) = capture("20261108-normalized/natural/capture") else {
        return;
    };
    let count = |p| {
        a.recognition
            .matches
            .iter()
            .filter(|m| m.primitive == p)
            .count()
    };
    assert_eq!(count(Primitive::Dialog), 1);
    assert_eq!(count(Primitive::Tabs), 2);
    assert_eq!(count(Primitive::ToggleGroup), 1);
    assert_eq!(count(Primitive::Accordion), 1);
    assert_eq!(count(Primitive::NavigationMenu), 1);
    let dialog = a
        .recognition
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Dialog)
        .unwrap();
    let js = dialog
        .js
        .as_ref()
        .expect("the nav state machine is recovered from the route chunk");
    assert!(
        js.app_code.iter().any(|c| c.contains("max-width: 1024px")),
        "{:?}",
        js.app_code
    );
    assert!(
        a.recognition.unrecognized.is_empty(),
        "{:?}",
        a.recognition.unrecognized
    );
}

#[test]
fn garden_and_microsoft_controls_are_recognized() {
    if let Some(a) = capture("20261108-normalized/infinitegarden/capture") {
        let acc = a
            .recognition
            .matches
            .iter()
            .find(|m| m.primitive == Primitive::Accordion)
            .unwrap();
        assert_eq!(acc.parts.iter().filter(|p| p.part == "Item").count(), 3);
        assert!(
            acc.gaps.iter().any(|g| g.contains("never closes")),
            "{:?}",
            acc.gaps
        );
    }
    if let Some(a) = capture("20261108-microsoft-ai/capture-modules") {
        let p: Vec<_> = a.recognition.matches.iter().map(|m| m.primitive).collect();
        for want in [
            Primitive::Tabs,
            Primitive::Switch,
            Primitive::Combobox,
            Primitive::Collapsible,
        ] {
            assert!(p.contains(&want), "{want:?} in {p:?}");
        }
    }
}

// ---- golden output --------------------------------------------------------------------------
//
// Byte goldens of today's TanStack output, under tests/golden/tanstack/. Nothing here skips: a
// missing golden is a failure. `MOCHI_GOLDEN_WRITE=1 cargo test --test semantic golden` rewrites
// them; commit the result only after reviewing its diff. The assembled set holds the template's
// `.gitignore`, which git applies there: `git status --ignored tests/golden` shows what a plain
// `git add` leaves out.

#[allow(
    dead_code,
    reason = "the catalog `fixture` is for tests/export.rs and tests/interpret.rs"
)]
#[path = "support/source_fixture.rs"]
mod source_fixture;

#[path = "support/operated.rs"]
mod operated;

use std::collections::{BTreeMap, BTreeSet};

type Files = BTreeMap<String, Vec<u8>>;

const GOLDEN: &str = "tests/golden/tanstack";

fn golden_write() -> bool {
    std::env::var_os("MOCHI_GOLDEN_WRITE").is_some()
}

/// Compare `files` with the directory `tests/golden/tanstack/<set>`: the same paths, the same
/// bytes. Every path that differs is named.
fn golden(set: &str, files: &Files) {
    golden_dir(Path::new(GOLDEN).join(set), files);
}

/// [`golden`] for any directory of committed files.
fn golden_dir(dir: std::path::PathBuf, files: &Files) {
    let set = dir.display().to_string();
    if golden_write() {
        let _ = std::fs::remove_dir_all(&dir);
        for (path, bytes) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
    }
    let mut committed = Files::new();
    for entry in walkdir::WalkDir::new(&dir) {
        let entry = entry.unwrap_or_else(|e| panic!("golden set {set}: {e}"));
        if entry.file_type().is_file() {
            let path = entry.path().strip_prefix(&dir).unwrap();
            committed.insert(
                path.to_str().unwrap().to_owned(),
                std::fs::read(entry.path()).unwrap(),
            );
        }
    }
    let mut differing = Vec::new();
    for path in committed
        .keys()
        .chain(files.keys())
        .collect::<BTreeSet<_>>()
    {
        match (committed.get(path), files.get(path)) {
            (Some(want), Some(got)) if want == got => {}
            (Some(want), Some(got)) => {
                let (want, got) = (String::from_utf8_lossy(want), String::from_utf8_lossy(got));
                let line = want
                    .lines()
                    .zip(got.lines())
                    .position(|(w, g)| w != g)
                    .unwrap_or(want.lines().count().min(got.lines().count()));
                differing.push(format!(
                    "{path}: line {}\n  golden:  {:?}\n  emitted: {:?}",
                    line + 1,
                    want.lines().nth(line).unwrap_or("<end of file>"),
                    got.lines().nth(line).unwrap_or("<end of file>")
                ));
            }
            (Some(_), None) => differing.push(format!("{path}: in the golden set, not emitted")),
            (None, _) => differing.push(format!("{path}: emitted, not in the golden set")),
        }
    }
    assert!(
        differing.is_empty(),
        "{} file(s) differ from {}:\n{}",
        differing.len(),
        dir.display(),
        differing.join("\n")
    );
}

/// A bridge shaped like the style translation: it answers for every element and takes over what
/// the inline `style` attribute declares. Unlike `EveryElement` and its one class, the answer
/// names the element and its captured classes, so a golden shows what the bridge was asked.
struct Translated;
impl emit::StyleBridge for Translated {
    fn class_name(&self, doc: &Doc, node: usize, original: &[String]) -> String {
        std::iter::once(&doc.node(node).tag)
            .chain(original)
            .map(|name| format!("tw-{name}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn translates_inline_styles(&self) -> bool {
        true
    }
    fn translates_states(&self) -> bool {
        true
    }
}

/// The same where a look depends on which member of every control is on.
struct Asking;
impl emit::StyleBridge for Asking {
    fn class_name(&self, doc: &Doc, node: usize, original: &[String]) -> String {
        Translated.class_name(doc, node, original)
    }
    fn translates_inline_styles(&self) -> bool {
        true
    }
    fn translates_states(&self) -> bool {
        true
    }
    fn asks_which(&self, _node: usize) -> bool {
        true
    }
}

/// What the fixture files do not hold: a lone toggle, a disclosure, inline styles (kept and
/// transient), spaces between inline siblings, an svg, a custom element with its own attribute,
/// an image with a `srcset`, and the `<p>` that [`golden_markup`] makes hold a `<div>`.
const GOLDEN_MARKUP: &str = r#"<body class="js-body page"><main>
<div class="sound"><button type="button" aria-pressed="false" aria-label="Mute">m</button></div>
<div class="plans"><h2>Plans overview</h2><button type="button" aria-expanded="false" aria-controls="pp">Plans</button><div id="pp" inert><p>Pro plan</p></div><p>Footer note</p></div>
<div class="slot" style="left: 246px; top: 68.5px; --gap: 3px; transform: scale(0.04, 0.07); opacity: 0"></div><div style="opacity: 0"></div>
<h1><span>1</span> <span>Natural</span><span> is</span></h1>
<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 4h16v16H4z" stroke-width="2"></path></svg>
<core-tabs active-tab="one"><span slot="tab">One</span></core-tabs>
<img src="/image.png?size=small" alt="Small" srcset="/image.png?size=small 1x, /image.png?size=large 2x">
<p class="lede"><span class="block">x</span></p>
</main></body>"#;

/// [`GOLDEN_MARKUP`] followed by the repeated [`CARDS`].
fn golden_markup() -> Doc {
    let mut doc = Doc::from_html(&format!("{GOLDEN_MARKUP}{CARDS}"));
    // A DOM built by script may nest a block in a <p>; the HTML parser cannot produce that.
    let block = doc.nodes.iter().position(|n| n.has_class("block")).unwrap();
    doc.nodes[block].tag = "div".to_owned();
    doc
}

/// The dialog bundle with one more effect: the route change that closes the dialog.
fn golden_route_dialog() -> String {
    let source = fixture("dialog-react.js");
    let at = source.find("return n.jsxs").unwrap();
    format!(
        "{}const{{pathname:p}}=useLoc();x.useEffect(()=>{{setOpen(!1)}},[p]);{}",
        &source[..at],
        &source[at..]
    )
}

/// The fixtures as the tests above pair them, and the two cases they do not hold.
fn golden_cases() -> Vec<(&'static str, PageAnalysis)> {
    let route_dialog = js::extract("dialog-route.js", &golden_route_dialog());
    vec![
        ("accordion", analysis("accordion.html", &[])),
        (
            "accordion-index",
            analysis("accordion-index.html", &["accordion-index.js"]),
        ),
        ("controls", analysis("controls.html", &[])),
        ("dialog", dialog_analysis()),
        (
            "dialog-route",
            PageAnalysis::from_parts(
                "dialog.html",
                Doc::from_html(&fixture("dialog.html")),
                vec![route_dialog],
            ),
        ),
        ("linked", analysis("linked.html", &[])),
        (
            "markup",
            PageAnalysis::from_parts("markup", golden_markup(), Vec::new()),
        ),
        ("nav-hover", analysis("nav-hover.html", &["nav-hover.js"])),
        (
            "operated",
            PageAnalysis::from_parts("operated.html", golden_operated(), Vec::new()),
        ),
        ("tabs-aria", analysis("tabs-aria.html", &[])),
        (
            "windows",
            PageAnalysis::from_parts("windows.html", golden_windows(), Vec::new()),
        ),
    ]
}

/// What a page has from the start and only shows: a list, a dialog with what lies behind it, a
/// tip, and the windows that the browser has itself.
fn golden_windows() -> Doc {
    use operated::{click, hover, operated};
    operated(
        &fixture("windows.html"),
        &[
            click("language")
                .sets("language", "aria-expanded", "true")
                .sets("languages", "class", "languages languages--open"),
            click("join")
                .sets("page", "style", "overflow: hidden")
                .sets("shade", "class", "shade shade--on")
                .sets("news", "class", "news news--open")
                .drops("news", "inert")
                .ends("escape"),
            click("news-close").within(1).closes(),
            click("settings")
                .sets("settings-box", "open", "")
                .sets("settings-box", ":modal", "")
                .ends("escape"),
            click("settings-close").within(3).closes(),
            click("terms")
                .sets("terms-box", "open", "")
                .sets("terms-box", ":modal", "")
                .ends("escape"),
            click("terms-close").within(5).closes(),
            click("noting").sets("note", ":popover-open", ""),
            hover("iban").sets("iban-tip", "class", "tip tip--on"),
            click("more")
                .removes("teaser")
                .adds_before(
                    "summary",
                    "more",
                    r#"<p class="story">It works in every browser there is.</p>"#,
                )
                .sets("more", "aria-expanded", "true"),
        ],
    )
}

/// Every kind of control with what operating it showed: most popups are added by the script of
/// the page, the menu "Filter" and the dialog "Newsletter" are there from the start.
fn golden_operated() -> Doc {
    use operated::{click, hover, operated};
    let list = |name: &str, options: &str| {
        let all = options.split(' ').enumerate().map(|(at, option)| {
            format!(
                r#"<li role="option" class="option" aria-selected="{}">{option}</li>"#,
                at == 0
            )
        });
        let all: String = all.collect();
        format!(
            r#"<ul role="listbox" class="options" aria-label="{name}" css="position: absolute">{all}</ul>"#
        )
    };
    let menu = |items: &str| {
        let all = items.split(' ').map(|item| match item {
            "-" => r#"<div role="separator" class="line"></div>"#.to_owned(),
            _ => format!(r#"<button type="button" role="menuitem" class="item">{item}</button>"#),
        });
        let all: String = all.collect();
        format!(r#"<div role="menu" class="menu" css="position: absolute">{all}</div>"#)
    };
    let window = |role: &str, title: &str, buttons: &str| {
        format!(
            r#"<div class="cover" css="position: fixed" box="0 0 1000 800"></div><div role="{role}" aria-modal="true" aria-labelledby="{role}-title" class="window" css="position: fixed" box="300 200 400 200"><h2 id="{role}-title">{title}</h2>{buttons}</div>"#
        )
    };
    let sorts = list("Sort by", "Latest Oldest");
    let actions = menu("Rename Duplicate - Archive");
    let (file, edit) = (menu("New Print"), menu("Undo Redo"));
    // Another library puts its popup at the end of the page and measures where it goes.
    let tip = r#"<div data-radix-popper-content-wrapper="" style="position: fixed; left: 0px; top: 0px; transform: translate(100px, 248px); min-width: max-content" css="position: fixed; transform: matrix(1, 0, 0, 1, 100, 248)" box="100 248 200 90"><div class="note" data-side="bottom" data-align="start" data-state="open"><p>A page made for tests.</p><a href="/more">More</a></div></div>"#;
    let countries = list("Countries", "Austria Belgium");
    let profile = window(
        "dialog",
        "Your profile",
        r#"<button type="button">Close</button>"#,
    );
    let delete = window(
        "alertdialog",
        "Delete the account?",
        r#"<button type="button">Cancel</button><button type="button" id="yes">Delete</button>"#,
    );
    let submenu = |links: &str| format!(r#"<div class="submenu" id="submenu">{links}</div>"#);
    let products = submenu(r#"<a href="/cards">Cards</a><a href="/accounts">Accounts</a>"#);
    let company = submenu(r#"<a href="/about">About us</a>"#);
    operated(
        &fixture("operated.html"),
        &[
            hover("products")
                .adds("inner", &products)
                .sets("panel", "class", "panel panel--open")
                .sets("panel", "style", "height: 40px"),
            hover("company")
                .adds("inner", &company)
                .sets("panel", "class", "panel panel--open")
                .sets("panel", "style", "height: 40px"),
            click("sort")
                .adds("sort-box", &sorts)
                .sets("sort", "aria-expanded", "true")
                .sets("sort-box", "data-state", "open"),
            click("tiles")
                .sets("tiles", "aria-checked", "true")
                .sets("list", "class", "list list--tiles")
                .ends("never"),
            click("actions")
                .adds_before("row", "holder", &actions)
                .sets("actions", "aria-expanded", "true")
                .ends("outside"),
            click("filter")
                .sets("filter", "aria-expanded", "true")
                .drops("filter-menu", "hidden"),
            click("what")
                .adds("page", tip)
                .sets("what", "aria-expanded", "true"),
            hover("help").adds(
                "row",
                r#"<span role="tooltip" class="tip">Ask us anything</span>"#,
            ),
            click("file")
                .adds("file-box", &file)
                .sets("file", "aria-expanded", "true"),
            click("edit")
                .adds("edit-box", &edit)
                .sets("edit", "aria-expanded", "true"),
            click("vue")
                .sets("vue", "aria-selected", "true")
                .sets("react", "aria-selected", "false")
                .says("from", "'./Button.vue'")
                .ends("never"),
            click("solid")
                .sets("solid", "aria-selected", "true")
                .sets("react", "aria-selected", "false")
                .says("from", "'./Button.tsx'")
                .ends("never"),
            click("copy")
                .sets("copy", "title", "Copied!")
                .sets("copied", "data-visible", "true")
                .sets("copied", "aria-hidden", "false")
                .copies("import Button from './Button.jsx'")
                .for_a_while(1000),
            click("country").adds("country-box", &countries).sets(
                "country",
                "aria-expanded",
                "true",
            ),
            click("terms").sets("terms", "aria-checked", "true"),
            click("profile").adds("page", &profile).ends("escape"),
            click("delete").adds("page", &delete).ends("escape"),
            click("yes").within(16).closes(),
            click("join").drops("news", "inert").ends("escape"),
        ],
    )
}

/// Everything `emit::emit` returns for a page, as files: the sources at their project paths, the
/// page body as `page.jsx`, and the rest (names, gaps, skips, counts) as `emitted.json`.
fn golden_emit(a: &PageAnalysis, style: &dyn emit::StyleBridge) -> (emit::Emitted, Files) {
    let e = emit::emit(
        a,
        &EmitOptions {
            style,
            namespace: "fx",
            page: true,
            urls: None,
            marks: None,
        },
    );
    let mut files: Files = e
        .files
        .iter()
        .map(|(path, text)| (path.clone(), text.clone().into_bytes()))
        .collect();
    let mut rest = serde_json::to_value(&e).unwrap();
    rest.as_object_mut().unwrap().remove("files");
    let jsx = rest["page"].as_object_mut().unwrap().remove("jsx").unwrap();
    files.insert("page.jsx".into(), jsx.as_str().unwrap().into());
    files.insert(
        "emitted.json".into(),
        serde_json::to_vec_pretty(&rest).unwrap(),
    );
    (e, files)
}

#[test]
fn golden_emit_output_of_every_fixture() {
    let bridges: [(&str, &dyn emit::StyleBridge); 2] = [
        ("captured", &emit::OriginalClasses),
        ("translated", &Translated),
    ];
    let mut all = Files::new();
    for (case, a) in golden_cases() {
        for (styles, bridge) in bridges {
            let bridge = match (case, styles) {
                ("operated", "translated") => &Asking,
                _ => bridge,
            };
            let (_, files) = golden_emit(&a, bridge);
            assert!(
                files == golden_emit(&a, bridge).1,
                "{case}: two runs differ"
            );
            for (path, bytes) in files {
                all.insert(format!("{case}/{styles}/{path}"), bytes);
            }
        }
    }
    golden("emit", &all);
}

/// A parsed document as capture nodes: the IR keeps capture order, so node ids carry over.
fn capture_nodes(doc: &Doc) -> serde_json::Value {
    let node = |n: &mochi::semantic::ir::Node| match &n.text {
        Some(text) => source_fixture::text(n.parent.unwrap(), text),
        None => {
            let attrs: Vec<_> = n
                .attrs
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            source_fixture::element(n.parent, &n.tag, &attrs)
        }
    };
    doc.nodes.iter().map(node).collect()
}

/// The same fixtures as a three-route capture: `/` (the dialog with both of its effects, tabs,
/// hover navigation, head facts in the snapshot and in the mirrored response), `/models/` (a
/// trailing slash and the parent of the next route; the controls and the controlled accordion)
/// and `/models/x` (the markup case).
fn golden_capture(root: &Path) {
    let page = |path: &str, title: &str, doc: Doc, site: &[(&str, String)]| source_fixture::Page {
        url: format!("https://example.test{path}"),
        title: title.to_owned(),
        nodes: capture_nodes(&doc),
        head: serde_json::json!({}),
        site: site
            .iter()
            .map(|(path, contents)| ((*path).to_owned(), contents.clone()))
            .collect(),
    };
    let home = format!(
        "{}{}{}",
        fixture("dialog.html"),
        fixture("tabs-aria.html"),
        fixture("nav-hover.html")
    );
    let models = format!(
        "<body class=\"models\">{}{}</body>",
        fixture("controls.html"),
        fixture("accordion-index.html")
    );
    let response = r#"<html><head><link rel="stylesheet" href="/a.css"><link rel="icon" href="/brand.svg" type="image/svg+xml">
<script type="application/ld+json">{"@type":"WebSite","name":"Fixture","description":"closes <\/script> early"}</script></head></html>"#;
    let mut pages = [
        page(
            "/",
            "Fixture home",
            Doc::from_html(&home),
            &[
                ("index.html", response.to_owned()),
                ("dialog-route.js", golden_route_dialog()),
                ("nav-hover.js", fixture("nav-hover.js")),
            ],
        ),
        page(
            "/models/",
            "Models",
            Doc::from_html(&models),
            &[("accordion-index.js", fixture("accordion-index.js"))],
        ),
        page("/models/x", "Model X", golden_markup(), &[]),
    ];
    pages[0].head = serde_json::json!({
        "canonical": "https://example.test/",
        "meta": [
            {"name": "description", "content": "A fixture"},
            {"name": "viewport", "content": "width=device-width, initial-scale=1"},
            {"property": "og:title", "content": "Fixture home"},
            {"http_equiv": "refresh", "content": "30"},
            {"name": "next-size-adjust", "content": ""},
        ],
    });
    source_fixture::capture(root, &pages, 1, true);
}

/// Gives the one page of a fixture capture a stylesheet.
fn write_rules(root: &Path, href: &str, rules: serde_json::Value) {
    let snapshot = root.join("reconstruction/pages/0-0.json");
    let mut capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&snapshot).unwrap()).unwrap();
    capture["styles"] = serde_json::json!({"strings": ["font-size", "16px"], "maps": [[[0, 1]]]});
    let sheet = &mut capture["stylesheets"][0];
    sheet["href"] = href.into();
    sheet["base_url"] = href.into();
    sheet["rules"] = rules;
    std::fs::write(&snapshot, capture.to_string()).unwrap();
}

fn assembled(
    root: &Path,
    styles: mochi::semantic::project::StyleSource,
) -> mochi::semantic::project::Project {
    use mochi::semantic::project::{Framework, Options, assemble};
    let options = Options {
        framework: Framework::TanstackStart,
        viewport: None,
        routes: None,
        tokens: true,
        styles,
    };
    assemble(root, &options).unwrap()
}

/// Tailwind 4 needs the `--tw-*` names of an older one. They change in the rules and in the markup
/// alike; the names of classes and files that hold them do not.
#[test]
fn the_names_of_an_older_tailwind_make_way_in_rules_and_markup() {
    use mochi::semantic::project::StyleSource;
    use source_fixture::{Page, element, text};
    let dir = tempfile::tempdir().unwrap();
    let ring = ("class", "ring-2 [--tw-ring-color:red]");
    let page = Page {
        url: "https://example.test/".into(),
        title: "Older".into(),
        nodes: serde_json::json!([
            element(None, "html", &[]),
            element(Some(0), "body", &[]),
            element(
                Some(1),
                "p",
                &[
                    ring,
                    ("style", "--tw-gradient-from: blue; color: var(--tw-x)")
                ]
            ),
            text(2, "Ring"),
        ]),
        head: serde_json::json!({}),
        site: vec![("img/a--tw-wide.png".into(), "wide".into())],
    };
    source_fixture::capture(dir.path(), &[page], 1, true);
    let rules = serde_json::json!([
        ".ring-2 { background: url(\"img/a--tw-wide.png\"); outline: 2px solid var(--tw-ring-color) }",
        ".\\[--tw-ring-color\\:red\\] { --tw-ring-color: red }",
    ]);
    write_rules(dir.path(), "https://example.test/", rules);
    for styles in [StyleSource::CapturedSheets, StyleSource::Translated] {
        let project = assembled(dir.path(), styles);
        assert!(
            project.files.contains_key("public/img/a--tw-wide.png"),
            "{styles:?} {:?}",
            project.report.gaps
        );
        let source: String = project
            .files
            .iter()
            .filter(|(path, _)| path.starts_with("src/"))
            .map(|(_, bytes)| String::from_utf8_lossy(bytes))
            .collect();
        assert!(!source.contains("(--tw-ring"), "{source}");
        assert!(source.contains("(--tw-site-ring-color)"), "{source}");
        if styles == StyleSource::CapturedSheets {
            for text in [
                "className=\"ring-2 [--tw-ring-color:red]\"",
                "'--tw-site-gradient-from': 'blue', color: 'var(--tw-site-x)'",
                ".\\[--tw-ring-color\\:red\\] {\n  --tw-site-ring-color: red;",
            ] {
                assert!(source.contains(text), "{text} in {source}");
            }
        }
    }
}

/// Whatever an address is relative to, and however the site names its answers, the project has the
/// file and points at it.
#[test]
fn a_project_serves_the_files_its_pages_and_styles_name() {
    use mochi::semantic::project::StyleSource;
    use source_fixture::{Page, element, text};
    let dir = tempfile::tempdir().unwrap();
    let photo = "/_image?href=%2Fa.png&w=900";
    let sizes = format!("{photo} 1x, /_image?href=%2Fa.png&w=1800 2x");
    let answers = [
        (photo, "_image-01.webp", "a at 900"),
        ("/img/bg.png?v=2", "img/bg.png", "background"),
        (
            "https://cdn.test/u/7?s=64",
            ".mochi-responses/cdn.test/u/7-02.png",
            "seven",
        ),
    ];
    let responses: serde_json::Map<_, _> = answers
        .iter()
        .map(|(url, file, _)| {
            let stored = serde_json::json!({"file": file, "content_type": "", "sha256": ""});
            (url.to_string(), stored)
        })
        .collect();
    let index = serde_json::json!({"schema_version": 1, "responses": responses});
    let mut site: Vec<_> = answers
        .iter()
        .map(|(_, file, body)| (file.to_string(), body.to_string()))
        .collect();
    site.push((".mochi-responses/index.json".into(), index.to_string()));
    for (file, body) in [
        ("css/shape_1.svg", "shape"),
        ("css/x.woff2", "font"),
        ("base/pattern_1.svg", "pattern"),
    ] {
        site.push((file.into(), body.into()));
    }
    let page = Page {
        url: "https://example.test/".into(),
        title: "Files".into(),
        nodes: serde_json::json!([
            element(None, "html", &[]),
            element(Some(0), "body", &[]),
            element(
                Some(1),
                "img",
                &[("src", photo), ("srcset", &sizes), ("alt", "A")]
            ),
            element(
                Some(1),
                "img",
                &[("src", "https://cdn.test/u/7?s=64"), ("alt", "B")]
            ),
            element(Some(1), "div", &[("class", "hero")]),
            text(4, "Styled by a rule"),
            element(
                Some(1),
                "div",
                &[("style", "background-image: url(pattern_1.svg)")]
            ),
            text(6, "Styled by itself"),
        ]),
        // As with `<base href="/base/">`.
        head: serde_json::json!({"base_url": "https://example.test/base/"}),
        site,
    };
    source_fixture::capture(dir.path(), &[page], 1, true);
    let rules = serde_json::json!([
        "@font-face { font-family: X; src: url(\"x.woff2\") format(\"woff2\"); }",
        ".hero { background-image: url(\"../img/bg.png?v=2\"); mask-image: url(\"shape_1.svg#m\"); border-image-source: url(\"../img/gone.png\"); }",
    ]);
    write_rules(dir.path(), "https://www.example.test/css/main.css", rules);
    for styles in [StyleSource::CapturedSheets, StyleSource::Translated] {
        let project = assembled(dir.path(), styles);
        for (path, body) in [
            ("a-900w.webp", "a at 900"),
            ("external/cdn.test/u/7-64w.png", "seven"),
            ("img/bg.png", "background"),
            ("css/shape_1.svg", "shape"),
            ("css/x.woff2", "font"),
            ("base/pattern_1.svg", "pattern"),
        ] {
            let bytes = project.files.get(&format!("public/{path}"));
            assert_eq!(
                bytes.map(Vec::as_slice),
                Some(body.as_bytes()),
                "{styles:?} {path}"
            );
        }
        let source: String = project
            .files
            .iter()
            .filter(|(path, _)| path.starts_with("src/"))
            .map(|(_, bytes)| {
                String::from_utf8_lossy(bytes)
                    .replace("\\\\_", "_")
                    .replace("\\_", "_")
            })
            .collect();
        assert!(
            source.contains("srcSet=\"/a-900w.webp 1x\""),
            "{styles:?} {source}"
        );
        for address in [
            "/img/bg.png",
            "/css/shape_1.svg#m",
            "/css/x.woff2",
            "/base/pattern_1.svg",
        ] {
            let written = ["'", "\"", ""].map(|q| format!("url({q}{address}{q})"));
            assert!(
                written.iter().any(|w| source.contains(w)),
                "{styles:?} {address}: {source}"
            );
        }
        // What the capture does not hold is named, at the address it would have.
        let gone = |list: &[String]| list.iter().any(|g| g.contains("/img/gone.png"));
        assert!(
            gone(&project.report.gaps),
            "{styles:?} {:?}",
            project.report.gaps
        );
        assert!(!source.contains("../img"), "{styles:?} {source}");
    }
}

/// The assembled project of [`golden_capture`], with captured class names and no tokens run.
fn golden_project() -> Files {
    use mochi::semantic::project::{Framework, Options, StyleSource, assemble};
    let dir = tempfile::tempdir().unwrap();
    golden_capture(dir.path());
    let options = Options {
        framework: Framework::TanstackStart,
        viewport: None,
        routes: None,
        tokens: false,
        styles: StyleSource::CapturedSheets,
    };
    let project = assemble(dir.path(), &options).unwrap();
    // The report and the README name the capture directory, here a temporary one.
    let at = dir.path().display().to_string();
    let stable = |bytes: Vec<u8>| match String::from_utf8(bytes) {
        Ok(text) => text.replace(&at, "<capture>").into_bytes(),
        Err(binary) => binary.into_bytes(),
    };
    project
        .files
        .into_iter()
        .map(|(path, bytes)| (path, stable(bytes)))
        .collect()
}

#[test]
fn golden_assembled_project_of_the_fixture_capture() {
    let files = golden_project();
    assert!(files == golden_project(), "two assemblies differ");
    golden("assemble", &files);
}

/// The project report names its framework, how to start it and where its rendered HTML is.
/// (That these keys were the only change from the schema-1 report was checked by hash at b97a45a;
/// the motion inventory has since added keys, so the bytes are pinned by the assemble golden.)
#[test]
fn golden_project_report_names_the_framework() {
    let files = golden_project();
    let json = String::from_utf8(files[".mochi/semantic/project.report.json"].clone()).unwrap();
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["schema_version"], 2);
    assert_eq!(report["framework"], "tanstack-start");
    assert_eq!(report["start"], "bun run start");
    assert_eq!(report["rendered_html"], ".output/server/_ssr/ssr.mjs");
}

#[test]
fn golden_sets_hold_every_emitter_both_effects_and_the_two_markup_rewrites() {
    // One that no rule recognizes never reaches the emitter, so no golden of it can exist.
    let recognized: BTreeSet<Primitive> = RULES.iter().map(|rule| rule.primitive).collect();
    // Emitted sources only: the reports and `emitted.json` describe a rewrite in prose.
    let text = |files: &Files| -> String {
        files
            .iter()
            .filter(|(path, _)| path.starts_with("src/") || *path == "page.jsx")
            .map(|(_, bytes)| String::from_utf8_lossy(bytes))
            .collect()
    };
    let mut emitted = BTreeSet::new();
    let mut captured = text(&golden_project());
    let mut translated = String::new();
    for (_, a) in golden_cases() {
        let (e, files) = golden_emit(&a, &emit::OriginalClasses);
        emitted.extend(e.components.iter().map(|c| c.primitive));
        captured.push_str(&text(&files));
        translated.push_str(&text(&golden_emit(&a, &Translated).1));
    }
    for p in recognized {
        assert!(emitted.contains(&p), "no golden holds a {p:?} composition");
    }
    for (what, needle) in [
        ("the media-query effect", "window.matchMedia("),
        ("the dependency effect", "}, [pathname])"),
        ("a <p> that held a block", "role=\"paragraph\""),
        ("an inline style carried as an object", "style={{"),
    ] {
        assert!(captured.contains(needle), "no golden holds {what}");
    }
    // The inline-style skip: the element is there, translated, and its style attribute is not.
    assert!(
        translated.contains("tw-slot") && !translated.contains("style="),
        "no golden holds an element whose inline style the translation takes over"
    );
}

/// Names of the output framework. Where `src/semantic` spells them is what a second target has
/// to untangle; `js/` is left out because it reads the original site's React bundle (input).
const FRAMEWORK_LITERALS: [&str; 11] = [
    "@base-ui/react",
    "@tanstack/",
    "className",
    "useState",
    "useEffect",
    "ReactNode",
    "tailwindcss",
    "createFileRoute",
    "'use client'",
    "motion/react",
    "from 'react'",
];

// ---- the looks of a control's states ----------------------------------------------------------
//
// With a bridge that translates states a part starts from its captured look and Base UI's own
// attributes switch it, so nothing the capture says about a state may be written beside them.

/// The source of the only component of a page, emitted for translated styles. `display` holds
/// computed values by `id`: an HTML source has none.
fn with_states(html: &str, display: &[(&str, &str)]) -> (emit::EmittedComponent, String) {
    let mut doc = Doc::from_html(html);
    for (id, value) in display {
        let node = doc.by_id[*id];
        doc.nodes[node]
            .style
            .insert("display".into(), (*value).into());
    }
    let a = PageAnalysis::from_parts("states", doc, Vec::new());
    let mut e = emit::emit(
        &a,
        &EmitOptions {
            style: &Translated,
            page: true,
            ..Default::default()
        },
    );
    assert_eq!(e.components.len(), 1, "{:?}", e.skipped);
    let c = e.components.remove(0);
    let source = e.files.remove(&c.file).unwrap();
    (c, source)
}

#[test]
fn captured_state_attributes_never_sit_beside_the_ones_base_ui_sets() {
    let html = r#"<div class="faq"><div class="item" data-open data-row="1"><h4 class="head" data-state="open"><button aria-expanded="true" aria-controls="a" data-state="open">One</button></h4><div id="a" data-state="open" aria-hidden="false">x</div></div>
<div class="item" data-row="2"><h4 class="head" data-state="closed"><button aria-expanded="false" aria-controls="b" data-state="closed">Two</button></h4><div id="b" data-state="closed" aria-hidden="true">y</div></div></div>"#;
    let (_, src) = with_states(html, &[]);
    for gone in ["data-state", "data-open", "aria-hidden"] {
        assert!(!src.contains(gone), "{gone}: {src}");
    }
    assert!(
        src.contains("data-row=\"2\""),
        "other attributes stay: {src}"
    );
    assert!(
        src.contains("<AccordionHeader render={<h4 />} className=\"tw-h4 tw-head\">"),
        "a header keeps its look, or the browser's own heading margins show: {src}"
    );
}

#[test]
fn a_closed_panel_that_keeps_its_box_opens_by_its_styles() {
    let html = r#"<ul class="faq"><li><button aria-expanded="false" aria-controls="a">One</button><div id="a" class="answer" inert>x</div></li><li><button aria-expanded="false" aria-controls="b">Two</button><div id="b" class="answer" inert>y</div></li></ul>"#;
    let (_, src) = with_states(html, &[("a", "grid"), ("b", "grid")]);
    assert_eq!(
        src.matches("render={(panel, { open }) => <div {...panel} inert={!open} />}")
            .count(),
        2,
        "{src}"
    );
    assert!(src.contains("hidden={false}"), "{src}");
    // One the original hides altogether is left to Base UI.
    let (_, src) = with_states(html, &[("a", "none"), ("b", "none")]);
    assert!(
        !src.contains("hidden={false}") && !src.contains("inert"),
        "{src}"
    );
    assert!(src.contains("keepMounted"), "{src}");
}

#[test]
fn a_closed_dialog_that_keeps_its_box_is_out_of_reach_until_it_opens() {
    let mut a = dialog_analysis();
    let popup = a.recognition.matches[0].parts.iter();
    let popup = popup.clone().find(|p| p.part == "Popup").unwrap().node;
    // Off the screen, not `inert`: nothing but its place says that it is closed.
    let node = &mut a.doc.nodes[popup];
    node.attrs.remove("inert");
    node.attrs.insert("aria-hidden".into(), "true".into());
    node.style.insert("display".into(), "flex".into());
    let e = emit::emit(
        &a,
        &EmitOptions {
            style: &Translated,
            ..Default::default()
        },
    );
    let src = &e.files["src/components/nav-sheet.tsx"];
    assert!(
        src.contains("hidden={false}") && src.contains("inert={!open}"),
        "{src}"
    );
    assert!(!src.contains("aria-hidden"), "{src}");
}

#[test]
fn a_control_that_is_not_a_button_keeps_its_element() {
    let html = r#"<div class="plans"><span role="button" tabindex="0" class="more" aria-expanded="false" aria-controls="p">Plans</span><div id="p" hidden>Pro</div></div>"#;
    let (_, src) = with_states(html, &[]);
    assert!(
        src.contains("nativeButton={false}") && src.contains("render={<span />}"),
        "{src}"
    );
}

#[test]
fn a_part_is_the_captured_element_with_the_attributes_only_it_takes() {
    let html = r#"<section class="feature"><ul role="tablist" aria-label="Feature"><li role="tab" aria-selected="true">Plan</li><li role="tab" aria-selected="false">Build</li></ul>
        <div><a class="cta" href="/plan" target="_blank" id="go">See plan</a><a class="cta" href="/build" id="on" hidden>See build</a></div><a href="/x#on">Build</a></section>"#;
    let (_, src) = with_states(html, &[]);
    for want in [
        "<TabsRoot\n      render={<section />}",
        "<TabsList render={<ul />} className=\"tw-ul\" aria-label=\"Feature\">",
        "nativeButton={false}\n              render={<li />}",
        "render={<a href=\"/plan\" target=\"_blank\" />}\n          className=\"tw-a tw-cta\"\n          keepMounted",
        // A link of the page leads there.
        "render={<a href=\"/build\" />}\n          className=\"tw-a tw-cta\"\n          id=\"on\"",
    ] {
        assert!(src.contains(want), "{want}: {src}");
    }
}

#[test]
fn a_custom_element_is_declared_also_when_only_a_part_renders_it() {
    let html = r#"<div class="plans"><sl-button role="button" aria-expanded="false" aria-controls="p">Plans</sl-button><div id="p" hidden>Pro</div></div>"#;
    let (e, _) = emit_html(html);
    let src = component(&e, Primitive::Collapsible);
    assert!(src.contains("render={<sl-button />}"), "{src}");
    let types = &e.files["src/types/custom-elements.d.ts"];
    assert!(types.contains("'sl-button'"), "{types}");
}

#[test]
fn a_label_still_names_its_switch_and_a_picture_in_one_is_no_knob() {
    let html = r#"<p><button role="switch" aria-checked="true" class="airplane" id="air" name="air" value="on"><svg><path d="M0"/></svg></button><label for="air">Airplane mode</label></p>"#;
    let (_, src) = with_states(html, &[]);
    for want in ["<button />", "id=\"air\"", "name=\"air\"", "<svg"] {
        assert!(src.contains(want), "{want}: {src}");
    }
    assert!(!src.contains("SwitchThumb"), "{src}");
}

#[test]
fn a_control_named_by_the_page_keeps_its_name() {
    let html = r#"<section><h2 id="docs">Docs</h2><div class="guides"><div role="tablist" aria-labelledby="docs"><button role="tab" id="t1" aria-selected="true" aria-controls="p1">Guide</button><button role="tab" id="t2" aria-selected="false" aria-controls="p2">API</button></div>
        <div role="tabpanel" id="p1" aria-labelledby="t1">x</div><div role="tabpanel" id="p2" aria-labelledby="t2" hidden>y</div></div></section>"#;
    let (_, src) = with_states(html, &[]);
    assert!(
        src.contains("<TabsList className=\"tw-div\" aria-labelledby=\"docs\">"),
        "{src}"
    );
    // Base UI names a panel after its tab.
    assert_eq!(src.matches("aria-labelledby").count(), 1, "{src}");
    // Two that differ only in who names them are two components.
    let toggle = |id: &str| {
        format!(
            r#"<div><h3 id="{id}">{id}</h3><button aria-pressed="false" aria-labelledby="{id}">+</button></div>"#
        )
    };
    let (e, _) = emit_html(&format!("{}{}", toggle("News"), toggle("Blog")));
    let names: Vec<_> = e.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["NewsToggle", "BlogToggle"], "{:?}", e.skipped);
}

#[test]
fn a_panel_keeps_a_role_that_base_ui_does_not_give() {
    let html = r#"<div class="language"><button aria-expanded="false" aria-controls="l">English</button><ul id="l" role="list" aria-label="Languages" hidden><li>Deutsch</li></ul></div>"#;
    let (e, _) = emit_html(html);
    let src = component(&e, Primitive::Collapsible);
    let panel = "render={<ul />}\n        aria-label=\"Languages\"\n        role=\"list\"\n";
    assert!(src.contains(panel), "{src}");
}

#[test]
fn a_panel_kept_for_the_search_of_the_browser_stays_that_way() {
    let html = r#"<div class="faq"><div><button aria-expanded="false" aria-controls="a">One</button><div id="a" hidden="until-found">x</div></div><div><button aria-expanded="true" aria-controls="b">Two</button><div id="b">y</div></div></div>"#;
    let (_, src) = with_states(html, &[("a", "block"), ("b", "block")]);
    assert_eq!(src.matches("hiddenUntilFound").count(), 2, "{src}");
    assert!(
        !src.contains("hidden={false}") && !src.contains("keepMounted"),
        "{src}"
    );
}

#[test]
fn a_closed_panel_the_page_hides_from_screen_readers_is_out_of_reach() {
    let html = r#"<div class="faq"><section><button aria-expanded="false" aria-controls="a">One</button><section id="a" aria-hidden="true">x</section></section><section><button aria-expanded="true" aria-controls="b">Two</button><section id="b" aria-hidden="false">y</section></section></div>"#;
    let (_, src) = with_states(html, &[("a", "grid"), ("b", "grid")]);
    let render = "render={(panel, { open }) => <section {...panel} inert={!open} />}";
    assert_eq!(src.matches(render).count(), 2, "{src}");
}

#[test]
fn a_menu_trigger_that_is_a_link_keeps_its_page() {
    let button = r#"<button class="nav-link" type="button">Products</button>"#;
    let link = r#"<a class="nav-link" href="/products">Products</a>"#;
    let html = fixture("nav-hover.html").replace(button, link);
    let facts = vec![js::extract("nav-hover.js", &fixture("nav-hover.js"))];
    let a = PageAnalysis::from_parts("x", Doc::from_html(&html), facts);
    let e = emit::emit(&a, &EmitOptions::default());
    let src = component(&e, Primitive::NavigationMenu);
    let trigger = "<NavigationMenuTrigger\n            className=\"nav-link\"\n            nativeButton={false}\n            render={<a href=\"/products\" />}\n          >\n            Products\n";
    assert!(src.contains(trigger), "{src}");
}

#[test]
fn a_disclosure_nobody_named_takes_the_name_of_its_panel() {
    let page = |id: &str| {
        format!(
            r#"<div><button aria-expanded="false" aria-controls="{id}">m</button><div id="{id}" style="display: none"><a href="/a">A</a></div></div>"#
        )
    };
    let (c, _) = with_states(&page("site-header-drawer"), &[]);
    assert_eq!(c.name, "SiteHeaderDrawer");
    assert_eq!(c.name_source, "panel id `site-header-drawer`");
    // An id a framework made up says nothing, the button does.
    for id in ["radix-:r1:", "panel-2", "x"] {
        let a = PageAnalysis::from_parts("ids", Doc::from_html(&page(id)), Vec::new());
        let e = emit::emit(&a, &EmitOptions::default());
        assert_eq!(e.components[0].name_source, "what it says first, `m`");
    }
}

#[test]
fn a_link_target_on_the_element_around_a_control_survives() {
    let html = r#"<section class="faq" id="questions"><div id="q1"><button aria-expanded="false" aria-controls="a">One</button><p id="a" hidden>x</p></div><div id="q2"><button aria-expanded="false" aria-controls="b">Two</button><p id="b" hidden>y</p></div></section>"#;
    let (_, src) = with_states(html, &[]);
    for id in ["questions", "q1", "q2"] {
        assert!(src.contains(&format!("id=\"{id}\"")), "{id}: {src}");
    }
    // Base UI ties triggers and panels together with ids of its own.
    assert!(
        !src.contains("id=\"a\"") && !src.contains("aria-controls"),
        "{src}"
    );
}

#[test]
fn content_tied_to_buttons_by_position_needs_styles_that_can_show_it() {
    let a = analysis("linked.html", &[]);
    let render = |style: &dyn emit::StyleBridge| {
        let e = emit::emit(
            &a,
            &EmitOptions {
                style,
                page: true,
                ..Default::default()
            },
        );
        let page = e.page.as_ref().unwrap().jsx.clone();
        let files: String = e.files.values().cloned().collect();
        (page, files)
    };
    let (page, files) = render(&Translated);
    assert!(files.contains("data-active={value === 'move-money' ? '' : undefined}"));
    assert_eq!(files.matches("<TabsPanel\n").count(), 2, "{files}");
    assert!(
        !page.contains("bun add"),
        "the component renders both pieces: {page}"
    );
    // With the captured class names every piece but one would stay hidden for good.
    let (page, files) = render(&emit::OriginalClasses);
    assert!(page.contains("bun add"), "{page}");
    assert!(!files.contains("data-active"), "{files}");
}

/// A list that is not shown and a mark that lies over the text stand between two links without
/// parting them; a block does.
#[test]
fn the_space_around_what_takes_no_room_is_kept() {
    let spaces = |css: &str| {
        let page = format!(
            r#"<main><p><a css="display: inline" href="/a">One</a> <span css="{css}">x</span> <a css="display: inline" href="/b">Two</a></p></main>"#
        );
        let a = PageAnalysis::from_parts("x", operated::operated(&page, &[]), Vec::new());
        let options = EmitOptions {
            page: true,
            ..EmitOptions::default()
        };
        let e = emit::emit(&a, &options);
        e.page.unwrap().jsx.matches("{' '}").count()
    };
    assert_eq!(spaces("display: none"), 2);
    assert_eq!(spaces("position: absolute"), 2);
    assert_eq!(spaces("display: inline"), 2);
    assert_eq!(spaces("display: block"), 0);
}

/// Nobody operated the control. What the page has in sight although its button says that it is
/// closed would be gone with a component, so it stays; what is out of sight goes into one.
#[test]
fn what_the_page_shows_all_the_time_is_not_put_into_a_popup() {
    let menu = |css: &str, size: &str| {
        let page = format!(
            r#"<main><button aria-haspopup="menu" aria-expanded="false" aria-controls="m">Actions</button><div css="{css}" box="0 40 {size}"><div role="menu" id="m" aria-label="Actions" box="0 40 100 80"><button role="menuitem">Edit</button></div></div></main>"#
        );
        let a = PageAnalysis::from_parts("x", operated::operated(&page, &[]), Vec::new());
        emit::emit(&a, &EmitOptions::default())
    };
    for (css, size) in [
        ("display: none", "100 80"),
        ("opacity: 0", "100 80"),
        ("overflow-y: hidden", "100 0"),
    ] {
        let e = menu(css, size);
        assert_eq!(e.components[0].primitive, Primitive::Menu, "{css}");
    }
    let e = menu("", "100 80");
    assert!(e.components.is_empty(), "{:?}", e.components);
    let why = "nobody operated it, and the page shows what it opens all the time";
    assert!(e.skipped.iter().any(|s| s.reason == why), "{:?}", e.skipped);
}

/// A ratchet beside the goldens: per file, the number of framework literals may fall but not
/// rise above `tests/golden/tanstack/coupling.json`. It counts text (comments and tests too),
/// so it shows a trend and proves nothing about a literal built by concatenation.
#[test]
fn golden_coupling_counts_do_not_rise() {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in walkdir::WalkDir::new("src/semantic") {
        let entry = entry.unwrap();
        let file = entry.path().to_str().unwrap();
        if !file.ends_with(".rs") || file.starts_with("src/semantic/js/") {
            continue;
        }
        let source = std::fs::read_to_string(entry.path()).unwrap();
        let count: usize = FRAMEWORK_LITERALS
            .iter()
            .map(|literal| source.matches(literal).count())
            .sum();
        if count > 0 {
            counts.insert(file.to_owned(), count);
        }
    }
    let ledger = Path::new(GOLDEN).join("coupling.json");
    let mut committed: BTreeMap<String, usize> =
        serde_json::from_slice(&std::fs::read(&ledger).unwrap()).unwrap();
    if golden_write() {
        // Regeneration only lowers the ledger; a rise is a hand edit of coupling.json.
        committed = committed
            .into_iter()
            .map(|(file, before)| {
                let now = counts.get(&file).copied().unwrap_or(0);
                (file, now.min(before))
            })
            .filter(|(_, count)| *count > 0)
            .collect();
        let json = serde_json::to_string_pretty(&committed).unwrap();
        std::fs::write(&ledger, json + "\n").unwrap();
    }
    let risen: Vec<String> = counts
        .iter()
        .map(|(file, count)| (file, committed.get(file).copied().unwrap_or(0), count))
        .filter(|(_, before, count)| *count > before)
        .map(|(file, before, count)| format!("{file}: {before} -> {count}"))
        .collect();
    assert!(
        risen.is_empty(),
        "framework literals rose above {}:\n{}",
        ledger.display(),
        risen.join("\n")
    );
}

// ---- page placements --------------------------------------------------------------------------

/// A tab set whose selected tab is a state variable of the bundle (a controlled tab set), its
/// capture showing the second tab selected.
const INSTALL_TABS_HTML: &str = r#"<body><div class="install"><div role="tablist" class="install-tabs" aria-label="Install method">
<button role="tab" class="install-tab" aria-selected="false">npm</button>
<button role="tab" class="install-tab" aria-selected="true">bun</button></div>
<pre class="install-code">bun add x</pre></div></body>"#;
const INSTALL_TABS_JS: &str = r#"function Install(){const[m,s]=x.useState("npm");return n.jsxs("div",{className:"install",children:[n.jsx("div",{role:"tablist",className:"install-tabs","aria-label":"Install method",children:["npm","bun"].map(k=>n.jsx("button",{role:"tab",className:"install-tab","aria-selected":m===k,onClick:()=>s(k),children:k},k))}),n.jsx("pre",{className:"install-code",children:m})]})}"#;

fn install_tabs_analysis() -> PageAnalysis {
    PageAnalysis::from_parts(
        "install-tabs.html",
        Doc::from_html(INSTALL_TABS_HTML),
        vec![js::extract("install-tabs.js", INSTALL_TABS_JS)],
    )
}

/// A dialog that holds an accordion in the same bundle function, whose links close the dialog
/// and collapse the open group: the dialog hands the accordion `onNavigate`, its links call it.
const NAV_GROUPS_HTML: &str = r#"<body><header><button type="button" class="nav-trigger" aria-label="Open menu"></button></header>
<div class="nav-sheet" role="dialog" aria-modal="true" aria-label="Navigation" inert><ul class="nav-groups">
<li class="nav-group"><button type="button" class="nav-head" aria-expanded="false" aria-controls="g0">Docs</button><section class="nav-panel" id="g0" aria-label="Docs" inert><a class="nav-link" href="/docs">Guide</a></section></li>
<li class="nav-group"><button type="button" class="nav-head" aria-expanded="false" aria-controls="g1">Blog</button><section class="nav-panel" id="g1" aria-label="Blog" inert><a class="nav-link" href="/blog">Posts</a></section></li>
</ul></div></body>"#;
const NAV_GROUPS_JS: &str = r#"function Nav(){const[open,setOpen]=x.useState(!1);const[g,setG]=x.useState(null);const toggle=()=>{setOpen(u=>!u)};const close=()=>{setOpen(!1);setG(null)};return n.jsxs("div",{children:[n.jsx("button",{type:"button",className:"nav-trigger",onClick:toggle,"aria-label":open?"Close menu":"Open menu"}),n.jsx("div",{className:"nav-sheet",role:"dialog","aria-modal":"true","aria-label":"Navigation",...!open&&{inert:!0},children:n.jsx("ul",{className:"nav-groups",children:["Docs","Blog"].map((k,i)=>{const a=i===g;return n.jsxs("li",{className:"nav-group",children:[n.jsx("button",{type:"button",className:"nav-head","aria-expanded":a,"aria-controls":"g"+i,onClick:()=>setG(i),children:k}),n.jsx("section",{className:"nav-panel",id:"g"+i,inert:!a,children:n.jsx("a",{className:"nav-link",href:"/x",onClick:close,children:"x"})})]},k)})})})]})}"#;

/// The golden cases plus the pages the placement and `interactive` tests need: the controlled
/// tab set, the dialog holding an accordion, the route dialog whose reset depends on a member
/// the page cannot supply, two route dialogs side by side, one nested in the other's popup,
/// and a static page.
fn page_cases() -> Vec<(&'static str, PageAnalysis)> {
    let html = fixture("dialog.html");
    let route = golden_route_dialog();
    // The fixture dialog under other names: a second, distinct composition.
    let second = |s: &str| {
        s.replace("Nav(", "Search(")
            .replace("nav-", "search-")
            .replace("Navigation", "Search")
            .replace(" menu", " search")
    };
    let second_html = second(&html);
    let inner = second_html
        .trim_start_matches("<body>")
        .trim_end()
        .trim_end_matches("</body>");
    let both = format!("{route}{}", second(&route));
    let page = |html: &str, source: &str| {
        PageAnalysis::from_parts(
            "dialog.html",
            Doc::from_html(html),
            vec![js::extract("dialog.js", source)],
        )
    };
    let mut cases = golden_cases();
    cases.extend([
        ("install-tabs", install_tabs_analysis()),
        ("nav-groups", page(NAV_GROUPS_HTML, NAV_GROUPS_JS)),
        (
            "dialog-search",
            page(&html, &route.replace("pathname:p", "search:p")),
        ),
        (
            "two-dialogs",
            page(&html.replace("</body>", &format!("{inner}</body>")), &both),
        ),
        (
            "nested-dialogs",
            page(&html.replace("<p>Links</p>", inner), &both),
        ),
        (
            "static",
            PageAnalysis::from_parts(
                "static",
                Doc::from_html("<body><main><h1>Plain</h1><p>Text</p></main></body>"),
                Vec::new(),
            ),
        ),
    ]);
    cases
}

/// D12: a controlled tab set keeps its state in the composition. Tabs.Root starts at the tab the
/// capture shows selected, the page holds no state cell for it and calls it with no props, and
/// the composition still spreads Root's props after `defaultValue`, so a parent can own
/// `value`/`onValueChange` without a change to the component.
#[test]
fn a_controlled_tab_set_owns_its_state_and_starts_at_the_captured_tab() {
    let a = install_tabs_analysis();
    let m = a
        .recognition
        .matches
        .iter()
        .find(|m| m.primitive == Primitive::Tabs)
        .unwrap();
    assert!(
        matches!(&m.state, StateModel::Controlled { observed, .. } if observed.as_deref() == Some("bun")),
        "the fixture must be a controlled tab set: {:?}",
        m.state
    );
    let e = emit::emit(
        &a,
        &EmitOptions {
            page: true,
            ..Default::default()
        },
    );
    let c = e
        .components
        .iter()
        .find(|c| c.primitive == Primitive::Tabs)
        .unwrap_or_else(|| panic!("{:?}", e.skipped));
    let src = &e.files[&c.file];
    assert!(
        src.contains("defaultValue = 'bun', children, ...props }"),
        "{src}"
    );
    assert!(
        src.contains("defaultValue={defaultValue} {...props}>"),
        "{src}"
    );
    assert!(!src.contains("onValueChange"), "{src}");
    let page = e.page.unwrap();
    assert!(page.hooks.is_empty(), "{:?}", page.hooks);
    assert!(page.jsx.contains("<InstallTabs />"), "{}", page.jsx);
    assert!(page.unplaced.is_empty(), "{:?}", page.unplaced);
    assert_eq!(
        page.imports,
        ["import { InstallTabs } from '@/components/install-tabs'"]
    );
}

/// The page's placements are the calls that take arguments, and only those: each placed dialog
/// (with the route pathname as an intrinsic when it closes on a route change) and hover
/// navigation (a literal). A dialog the page cannot supply, one inside another component's
/// content, a seeded composition (the controlled tab set included, D12) and a static page have
/// none. The page binds each distinct intrinsic once. The goldens hold the TanStack spelling
/// derived from these records byte for byte.
#[test]
fn page_placements_are_the_calls_that_take_page_props() {
    use emit::{Intrinsic, Placement, PropValue};
    let pathname = || {
        vec![(
            "pathname".to_owned(),
            PropValue::Intrinsic(Intrinsic::RoutePathname),
        )]
    };
    for (case, a) in page_cases() {
        let (e, _) = golden_emit(&a, &emit::OriginalClasses);
        let page = e.page.as_ref().unwrap();
        let part = |match_id: usize, name: &str| -> Vec<usize> {
            a.recognition.matches[match_id]
                .parts
                .iter()
                .filter(|p| p.part == name)
                .map(|p| p.node)
                .collect()
        };
        // The k-th dialog composition, called at its trigger with its popup left out.
        let dialog = |k: usize, component: &str, props: Vec<(String, PropValue)>| {
            let c = e
                .components
                .iter()
                .filter(|c| c.primitive == Primitive::Dialog)
                .nth(k)
                .unwrap();
            Placement {
                match_id: c.match_id,
                component: component.into(),
                node: part(c.match_id, "Trigger")[0],
                props,
                removes: part(c.match_id, "Popup"),
            }
        };
        let want: Vec<Placement> = match case {
            "dialog-route" | "nested-dialogs" => vec![dialog(0, "NavSheet", pathname())],
            "dialog" | "nav-groups" => vec![dialog(0, "NavSheet", Vec::new())],
            "two-dialogs" => vec![
                dialog(0, "NavSheet", pathname()),
                dialog(1, "SearchSheet", pathname()),
            ],
            "nav-hover" => {
                let m = e
                    .components
                    .iter()
                    .find(|c| c.primitive == Primitive::NavigationMenu)
                    .unwrap();
                vec![Placement {
                    match_id: m.match_id,
                    component: m.name.clone(),
                    node: part(m.match_id, "Root")[0],
                    props: vec![(
                        "dropdowns".into(),
                        PropValue::Literal("{ products: null, features: null }".into()),
                    )],
                    removes: Vec::new(),
                }]
            }
            _ => Vec::new(),
        };
        assert_eq!(page.placements, want, "{case}");
        let reasons: Vec<&str> = page.unplaced.iter().map(|(_, r)| r.as_str()).collect();
        match case {
            "dialog-search" => assert_eq!(
                reasons,
                ["`NavSheet` requires prop `search`, which the page cannot supply"]
            ),
            "nested-dialogs" => assert_eq!(
                reasons,
                ["`SearchSheet` sits inside another component's content, which renders it"]
            ),
            _ => {}
        }
        // Every placed call is in the body, and the page has one hook per distinct intrinsic.
        for p in &page.placements {
            assert!(page.placed.contains(&p.component), "{case}: {p:?}");
            assert!(page.jsx.contains(&format!("<{}", p.component)), "{case}");
        }
        let mut intrinsics: Vec<Intrinsic> = Vec::new();
        for (_, value) in page.placements.iter().flat_map(|p| &p.props) {
            if let PropValue::Intrinsic(i) = value
                && !intrinsics.contains(i)
            {
                intrinsics.push(*i);
            }
        }
        assert_eq!(
            page.hooks.len(),
            intrinsics.len(),
            "{case}: {:?}",
            page.hooks
        );
    }
}

/// `interactive` is true for exactly the compositions whose emitted source calls a hook or sets
/// an event handler, found by scanning the source with comments left out. Runs on every page
/// case (the accordion inside a dialog covers the disclosure's `onNavigate` links without the
/// corpus) and, when present, the first page of each saved capture.
#[test]
fn interactive_marks_exactly_the_compositions_with_a_hook_or_a_handler() {
    let hook = regex::Regex::new(r"\buse[A-Z]\w*\s*[(<]").unwrap();
    let handler = regex::Regex::new(r"\son[A-Z]\w*=\{").unwrap();
    let mut cases = page_cases();
    for dir in [
        "20261108-normalized/natural/capture",
        "20261108-normalized/infinitegarden/capture",
        "20261108-microsoft-ai/capture-modules",
    ] {
        if let Some(a) = capture(dir) {
            cases.push(("capture", a));
        }
    }
    let (mut interactive, mut total, mut disclosures) = (0, 0, 0);
    for (case, a) in cases {
        let (e, _) = golden_emit(&a, &emit::OriginalClasses);
        for c in &e.components {
            let code: String = e.files[&c.file]
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            let scanned = hook.is_match(&code) || handler.is_match(&code);
            assert_eq!(c.interactive, scanned, "{case}: {}\n{code}", c.name);
            if case == "nav-groups" && c.primitive == Primitive::Accordion {
                assert!(code.contains("onClick={onNavigate}"), "{code}");
                disclosures += 1;
            }
            interactive += usize::from(scanned);
            total += 1;
        }
    }
    eprintln!("interactive compositions: {interactive} of {total}");
    // The fixture must keep reaching the disclosure's handler branch: if nav-groups stops
    // producing that accordion, the flag on the branch goes unchecked.
    assert_eq!(
        disclosures, 1,
        "nav-groups must emit one accordion whose links call onNavigate"
    );
    assert!(
        interactive > 0 && interactive < total,
        "the scan must see both kinds"
    );
}

// ---- page model -----------------------------------------------------------------------------
//
// `mochi semantic --page-model` over a capture built from the fixtures: route 0 is controls.html
// plus a password field, each further route one `hidden-*.html` fixture, every route at two
// viewports. HTML has no computed style, so an element's inline `style` declarations are written
// as its computed style: that is how each hidden-state fixture carries the fact it is about.

/// A value that must never leave the capture.
const PASSWORD: &str = "pw-canary-7f3a";

/// The hidden-state fixtures and the raw fact each one's `#case` element carries:
/// (`attrs` or `style`, key, captured value).
const HIDDEN_FACTS: [(&str, &str, &str, &str); 9] = [
    ("hidden-attribute.html", "attrs", "hidden", ""),
    ("hidden-display.html", "style", "display", "none"),
    ("hidden-opacity.html", "style", "opacity", "0"),
    ("hidden-visibility.html", "style", "visibility", "hidden"),
    ("hidden-inert.html", "attrs", "inert", ""),
    ("hidden-clip-path.html", "style", "clip-path", "inset(50%)"),
    (
        "hidden-transform.html",
        "style",
        "transform",
        "matrix(1, 0, 0, 1, 0, 0)",
    ),
    ("hidden-aria.html", "attrs", "aria-hidden", "true"),
    (
        "hidden-pointer-events.html",
        "style",
        "pointer-events",
        "none",
    ),
];

/// Capture nodes of `html` whose `style` index names the element's inline declarations in the
/// returned table (index 0: none).
fn styled_capture_nodes(html: &str) -> (serde_json::Value, Vec<BTreeMap<String, String>>) {
    let doc = Doc::from_html(html);
    let mut nodes = capture_nodes(&doc);
    let mut styles = vec![BTreeMap::new()];
    for n in &doc.nodes {
        let Some(inline) = n.attr("style") else {
            continue;
        };
        let declared = inline
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .collect();
        nodes[n.id]["style"] = styles.len().into();
        styles.push(declared);
    }
    (nodes, styles)
}

fn page_model_capture(root: &Path) {
    let password = format!(
        r#"<form><label>Password <input type="password" name="pw" value="{PASSWORD}"></label></form>"#
    );
    let mut htmls = vec![(
        "/controls".to_owned(),
        format!("{}{password}", fixture("controls.html")),
    )];
    for (file, ..) in HIDDEN_FACTS {
        htmls.push((
            format!("/{}", file.trim_end_matches(".html")),
            fixture(file),
        ));
    }
    let mut tables = Vec::new();
    let pages: Vec<source_fixture::Page> = htmls
        .iter()
        .map(|(path, html)| {
            let (nodes, styles) = styled_capture_nodes(html);
            tables.push(styles);
            source_fixture::Page {
                url: format!("https://example.test{path}"),
                title: path.clone(),
                nodes,
                head: serde_json::json!({}),
                site: Vec::new(),
            }
        })
        .collect();
    source_fixture::capture(root, &pages, 2, true);
    for (route, styles) in tables.iter().enumerate() {
        for view in 0..2 {
            let file = root.join(format!("reconstruction/pages/{route}-{view}.json"));
            let mut snapshot: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            snapshot["styles"] = serde_json::to_value(styles).unwrap();
            std::fs::write(&file, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        }
    }
}

/// Every file `mochi semantic --page-model` writes for [`page_model_capture`], by path.
fn page_model_files(capture: &Path, out: &Path) -> Files {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_mochi"))
        .arg("semantic")
        .arg(capture)
        .arg("--page-model")
        .arg("-o")
        .arg(out)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    walkdir::WalkDir::new(out)
        .into_iter()
        .map(Result::unwrap)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            let path = e.path().strip_prefix(out).unwrap().to_str().unwrap();
            (path.to_owned(), std::fs::read(e.path()).unwrap())
        })
        .collect()
}

fn page_models() -> Files {
    let dir = tempfile::tempdir().unwrap();
    page_model_capture(&dir.path().join("capture"));
    page_model_files(&dir.path().join("capture"), &dir.path().join("out"))
}

fn page_model(files: &Files, route: usize, view: usize) -> serde_json::Value {
    serde_json::from_slice(&files[&format!("pages/{route}-{view}.json")]).unwrap()
}

#[test]
fn page_model_two_runs_are_byte_identical_and_the_index_names_every_page_and_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("capture");
    page_model_capture(&capture);
    let first = page_model_files(&capture, &dir.path().join("first"));
    let second = page_model_files(&capture, &dir.path().join("second"));
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        second.keys().collect::<Vec<_>>()
    );
    for (path, bytes) in &first {
        assert!(*bytes == second[path], "{path} differs between two runs");
    }
    let index: serde_json::Value = serde_json::from_slice(&first["index.json"]).unwrap();
    assert_eq!(index["schema"], "mochi.page-model/1");
    let entries = index["pages"].as_array().unwrap();
    assert_eq!(entries.len(), (1 + HIDDEN_FACTS.len()) * 2);
    for entry in entries {
        let file = entry["file"].as_str().unwrap();
        let model: serde_json::Value = serde_json::from_slice(&first[file]).unwrap();
        assert_eq!(model["schema"], "mochi.page-model/1");
        assert_eq!(model["url"], entry["url"], "{file}");
        assert_eq!(model["viewport"], entry["viewport"], "{file}");
    }
    assert_eq!(
        first.len(),
        entries.len() + 1,
        "one file per entry and the index"
    );
}

#[test]
fn page_model_hidden_state_fixtures_each_carry_their_raw_fact_and_their_text() {
    let files = page_models();
    for (route, (file, field, key, value)) in HIDDEN_FACTS.iter().enumerate() {
        for view in 0..2 {
            let model = page_model(&files, route + 1, view);
            let nodes = model["nodes"].as_array().unwrap();
            let case = nodes
                .iter()
                .find(|n| n["attrs"]["id"] == "case")
                .unwrap_or_else(|| panic!("{file}: no #case"));
            assert_eq!(case[field][key], *value, "{file} at view {view}: {case}");
            // The model judges nothing: the hidden text is there, for a rule to exclude later.
            let under = |n: &serde_json::Value| {
                let mut at = n["parent"].as_u64();
                while let Some(p) = at {
                    if Some(p) == case["id"].as_u64() {
                        return true;
                    }
                    at = nodes[p as usize]["parent"].as_u64();
                }
                false
            };
            assert!(
                nodes.iter().any(|n| n["kind"] == "text"
                    && !n["text"].as_str().unwrap().trim().is_empty()
                    && under(n)),
                "{file}: the text under #case is missing"
            );
            let verdicts = ["hidden", "visible", "inert"];
            assert!(
                nodes
                    .iter()
                    .all(|n| verdicts.iter().all(|v| n.get(*v).is_none())),
                "{file}: a node carries a visibility verdict"
            );
        }
    }
    // The fixed box keeps its position and its transformed ancestor; together they are the fact.
    let model = page_model(&files, 7, 0);
    let nodes = model["nodes"].as_array().unwrap();
    let fixed = nodes
        .iter()
        .find(|n| n["style"]["position"] == "fixed")
        .unwrap();
    let parent = &nodes[fixed["parent"].as_u64().unwrap() as usize];
    assert_eq!(parent["attrs"]["id"], "case");
    assert_eq!(parent["style"]["overflow-x"], "hidden");
}

/// Roles, names and their sources on the controls page, written by hand from controls.html and
/// the HTML-AAM / accname rules `semantic::ir` documents, in document order: (tag, role, role
/// source, name, name source).
type RoleRow = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);
const CONTROLS_ROLES: [RoleRow; 31] = [
    ("main", "main", "implicit", None, None),
    ("div", "group", "explicit", Some("View"), Some("aria_label")),
    (
        "button",
        "button",
        "implicit",
        Some("Grid"),
        Some("content"),
    ),
    (
        "button",
        "button",
        "implicit",
        Some("List"),
        Some("content"),
    ),
    (
        "input",
        "switch",
        "explicit",
        Some("Dark mode"),
        Some("aria_label"),
    ),
    (
        "input",
        "checkbox",
        "implicit",
        Some("Agree"),
        Some("native_label"),
    ),
    (
        "div",
        "radiogroup",
        "explicit",
        Some("Plan"),
        Some("aria_label"),
    ),
    ("div", "radio", "explicit", Some("Free"), Some("content")),
    ("div", "radio", "explicit", Some("Pro"), Some("content")),
    (
        "input",
        "combobox",
        "explicit",
        Some("Search"),
        Some("aria_label"),
    ),
    (
        "ul",
        "listbox",
        "explicit",
        Some("Results"),
        Some("aria_label"),
    ),
    ("li", "option", "explicit", Some("One"), Some("content")),
    (
        "select",
        "combobox",
        "implicit",
        Some("Country"),
        Some("aria_label"),
    ),
    ("option", "option", "implicit", Some("NL"), Some("content")),
    ("option", "option", "implicit", Some("US"), Some("content")),
    (
        "button",
        "button",
        "implicit",
        Some("Actions"),
        Some("content"),
    ),
    (
        "div",
        "menu",
        "explicit",
        Some("Actions"),
        Some("aria_label"),
    ),
    (
        "button",
        "menuitem",
        "explicit",
        Some("Edit"),
        Some("content"),
    ),
    (
        "button",
        "menuitem",
        "explicit",
        Some("Delete"),
        Some("content"),
    ),
    (
        "button",
        "button",
        "implicit",
        Some("Info"),
        Some("content"),
    ),
    ("div", "tooltip", "explicit", Some("More"), Some("content")),
    (
        "div",
        "slider",
        "explicit",
        Some("Volume"),
        Some("aria_label"),
    ),
    (
        "input",
        "textbox",
        "implicit",
        Some("Name"),
        Some("aria_label"),
    ),
    (
        "textarea",
        "textbox",
        "implicit",
        Some("Bio"),
        Some("aria_label"),
    ),
    (
        "button",
        "button",
        "implicit",
        Some("Save"),
        Some("content"),
    ),
    ("a", "link", "implicit", Some("Link"), Some("content")),
    (
        "button",
        "switch",
        "explicit",
        Some("Notify me"),
        Some("aria_label"),
    ),
    ("form", "form", "implicit", None, None),
    (
        "input",
        "textbox",
        "implicit",
        Some("Password"),
        Some("native_label"),
    ),
    // hidden-inert.html (route 5): the button keeps its role and name; inert is a fact beside them.
    ("main", "main", "implicit", None, None),
    (
        "button",
        "button",
        "implicit",
        Some("Behind the open dialog"),
        Some("content"),
    ),
];

#[test]
fn page_model_roles_and_names_equal_the_hand_written_table() {
    let files = page_models();
    let rows = |route: usize| {
        page_model(&files, route, 0)["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| !n["role"].is_null())
            .map(|n| {
                (
                    n["tag"].as_str().unwrap().to_owned(),
                    n["role"].as_str().unwrap().to_owned(),
                    n["role_source"].as_str().unwrap().to_owned(),
                    n["name"].as_str().map(str::to_owned),
                    n["name_source"].as_str().map(str::to_owned),
                )
            })
            .collect::<Vec<_>>()
    };
    let want: Vec<_> = CONTROLS_ROLES
        .iter()
        .map(|(tag, role, source, name, name_source)| {
            (
                (*tag).to_owned(),
                (*role).to_owned(),
                (*source).to_owned(),
                name.map(str::to_owned),
                name_source.map(str::to_owned),
            )
        })
        .collect();
    let mut got = rows(0);
    got.extend(rows(5));
    assert_eq!(got, want);
}

#[test]
fn page_model_never_holds_a_password_value() {
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("capture");
    page_model_capture(&capture);
    // The capture does hold it, so its absence below is the projection's doing.
    let snapshot = std::fs::read_to_string(capture.join("reconstruction/pages/0-0.json")).unwrap();
    assert!(snapshot.contains(PASSWORD));
    let files = page_model_files(&capture, &dir.path().join("out"));
    for (path, bytes) in &files {
        assert!(
            !String::from_utf8_lossy(bytes).contains(PASSWORD),
            "{path} holds the password"
        );
    }
    let model = page_model(&files, 0, 0);
    let field = model["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["attrs"]["type"] == "password")
        .unwrap();
    assert_eq!(field["attrs"]["name"], "pw", "the field itself is kept");
    assert!(field["attrs"].get("value").is_none());
}

/// The page model is the versioned agent contract, so one page of it is a byte golden under
/// tests/golden/page-model/: renaming, dropping or adding a field fails here until
/// PAGE_MODEL_SCHEMA moves on. Each element has bounds of its own, so the model must carry the
/// captured rectangle; the title and viewport are the capture's.
#[test]
fn golden_page_model_of_one_synthetic_page() {
    let html = r#"<main style="display: block; font-size: 16px"><h1 style="color: rgb(1, 2, 3)">Plans</h1><button aria-label="Close" style="pointer-events: none">x</button><input type="text" placeholder="Email" style="opacity: 0.5"></main>"#;
    let (mut nodes, styles) = styled_capture_nodes(html);
    let mut want_bounds = BTreeMap::new();
    for (id, node) in nodes.as_array_mut().unwrap().iter_mut().enumerate() {
        if node["kind"] == "element" {
            let i = id as f64;
            let bounds = serde_json::json!({
                "x": 3.0 * i + 0.5, "y": 7.0 * i, "width": 100.0 + i, "height": 10.0 + 2.0 * i
            });
            node["bounds"] = bounds.clone();
            want_bounds.insert(id as u64, bounds);
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("capture");
    let page = source_fixture::Page {
        url: "https://example.test/plans".to_owned(),
        title: "Plans fixture".to_owned(),
        nodes,
        head: serde_json::json!({}),
        site: Vec::new(),
    };
    source_fixture::capture(&capture, &[page], 1, true);
    let file = capture.join("reconstruction/pages/0-0.json");
    let mut snapshot: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    snapshot["styles"] = serde_json::to_value(&styles).unwrap();
    std::fs::write(&file, serde_json::to_vec(&snapshot).unwrap()).unwrap();
    let files = page_model_files(&capture, &dir.path().join("out"));

    // The raw facts, stated here too, so a rewritten golden cannot quietly lose them.
    let model = page_model(&files, 0, 0);
    assert_eq!(model["title"], "Plans fixture");
    assert_eq!(
        model["viewport"],
        serde_json::json!({"width": 200, "height": 200})
    );
    let got_bounds: BTreeMap<u64, serde_json::Value> = model["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "element")
        .map(|n| (n["id"].as_u64().unwrap(), n["bounds"].clone()))
        .collect();
    assert_eq!(got_bounds, want_bounds);
    golden_dir("tests/golden/page-model".into(), &files);
}
