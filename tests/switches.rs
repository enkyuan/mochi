//! Controls of a captured page: the open, selected and pressed looks its stylesheets describe
//! become variants on the attributes the rebuilt controls carry, proven equal to the original's
//! cascade in both states. And container queries, alone and together with controls. Runs against a real Tailwind when one is found (see `styles.rs`).

use mochi::evidence::operated::{Recorded, Rest};
use mochi::semantic::tokens::styles::run::{StyleOptions, StylePlan, translate};
use mochi::semantic::tokens::styles::switches::{Holder, Role, Switch, SwitchKind};
use serde_json::{Value, json};
use std::path::Path;

/// One element: parent, tag, attributes.
type El<'a> = (Option<usize>, &'a str, &'a [(&'a str, &'a str)]);

struct Page<'a> {
    viewport: (u32, u32),
    /// html is node 0 and body node 1; these follow.
    nodes: &'a [El<'a>],
    computed: &'a [(&'a str, &'a str)],
    /// Computed values of single nodes that differ from `computed`, and `bounds`: `[x,y,w,h]`.
    own: &'a [(usize, &'a str, &'a str)],
    rules: &'a [&'a str],
}

impl Page<'_> {
    fn json(&self) -> Value {
        let mut strings: Vec<String> = Vec::new();
        let mut maps: Vec<Vec<[usize; 2]>> = Vec::new();
        let total = self.nodes.len() + 2;
        for node in 0..total {
            let mut map = Vec::new();
            for (k, v) in self.computed.iter().copied().chain([("font-size", "16px")]) {
                let v = self
                    .own
                    .iter()
                    .find(|(n, p, _)| *n == node && *p == k)
                    .map_or(v, |(.., v)| *v);
                strings.extend([k.to_string(), v.to_string()]);
                map.push([strings.len() - 2, strings.len() - 1]);
            }
            maps.push(map);
        }
        let base: [El<'_>; 2] = [(None, "html", &[]), (Some(0), "body", &[])];
        let nodes: Vec<Value> = base
            .iter()
            .chain(self.nodes)
            .enumerate()
            .map(|(i, (parent, tag, attributes))| {
                let attributes: Vec<Value> = attributes
                    .iter()
                    .map(|(name, value)| json!({"name": name, "value": value}))
                    .collect();
                let own = |p: &str| self.own.iter().find(|(n, k, _)| *n == i && *k == p);
                let bounds = own("bounds").map(|(.., v)| {
                    let [x, y, w, h]: [f64; 4] = serde_json::from_str(v).unwrap();
                    json!({"x": x, "y": y, "width": w, "height": h})
                });
                json!({"parent": parent, "kind": "element", "tag": tag, "bounds": bounds,
                       "attributes": attributes, "style": i, "pseudo": {}})
            })
            .collect();
        json!({
            "url": "https://t.test/", "color_scheme": "light",
            "viewport": {"width": self.viewport.0, "height": self.viewport.1},
            "nodes": nodes,
            "styles": {"strings": strings, "maps": maps},
            "stylesheets": [{"href": null, "rules": self.rules}],
        })
    }
}

/// Translate the first page; the others are captures of it at other widths.
fn plan(pages: &[Page<'_>], switches: Vec<Switch>) -> StylePlan {
    plan_operated(pages, switches, Recorded::none(pages[0].nodes.len() + 2))
}

/// The same, with what operating the controls of the first page showed.
fn plan_operated(pages: &[Page<'_>], switches: Vec<Switch>, recorded: Recorded) -> StylePlan {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("reconstruction/pages");
    std::fs::create_dir_all(&out).unwrap();
    let name = |p: &Page<'_>| format!("page-00000-{}x{}.json", p.viewport.0, p.viewport.1);
    for page in pages {
        std::fs::write(out.join(name(page)), page.json().to_string()).unwrap();
    }
    let options = StyleOptions {
        controls: switches.into(),
        recorded: recorded.into(),
        ..StyleOptions::standard()
    };
    let page = Path::new("reconstruction/pages").join(name(&pages[0]));
    translate(dir.path(), &page, &options).unwrap()
}

fn proven(plan: &StylePlan) {
    let r = &plan.report;
    assert_eq!(r.check.different, 0, "{:#?}", r.check.samples);
    assert!(r.check.compared > 0);
}

fn holder(node: usize, role: Role, attr: &'static str) -> Holder {
    Holder {
        node,
        role,
        attr,
        inverted: false,
        portal: false,
        noun: "part",
    }
}

fn item(control: usize, on: bool, root: usize, trigger: usize, panel: usize) -> Switch {
    Switch {
        label: format!("Accordion item {root}"),
        kind: SwitchKind::Open,
        control,
        key: None,
        on,
        holders: vec![
            holder(root, Role::Root, "data-open"),
            holder(trigger, Role::Control, "data-panel-open"),
            holder(panel, Role::Content, "data-open"),
        ],
        state: None,
        sign: None,
        called: None,
    }
}

/// The class string of a node, with the recipe it names written out.
fn look(plan: &StylePlan, node: usize) -> String {
    let own = &plan.classes[&node];
    let recipes = &plan.files["src/styles/recipes.css"];
    let mut out = own.clone();
    for name in own.split(' ') {
        if let Some(at) = recipes.find(&format!(".{name} {{")) {
            let rule = &recipes[at..];
            out.push('\n');
            out.push_str(&rule[..rule.find("\n}").map_or(rule.len(), |e| e + 2)]);
        }
    }
    out
}

#[track_caller]
fn has(plan: &StylePlan, node: usize, classes: &[&str]) {
    let text = look(plan, node);
    for c in classes {
        let found = text
            .split(|ch: char| ch.is_whitespace() || ch == ';')
            .any(|t| t == *c || (c.ends_with([':', '-']) && t.starts_with(c)));
        assert!(found, "node {node} has no `{c}`: {text}");
    }
}

#[track_caller]
fn lacks(plan: &StylePlan, node: usize, parts: &[&str]) {
    let text = look(plan, node);
    for p in parts {
        assert!(!text.contains(p), "node {node} has `{p}`: {text}");
    }
}

/// One page of 1000 x 800 without computed values.
fn page<'a>(nodes: &'a [El<'a>], rules: &'a [&'a str]) -> Page<'a> {
    Page {
        viewport: (1000, 800),
        nodes,
        computed: &[],
        own: &[],
        rules,
    }
}

const FAQ: &[&str] = &[
    ".faq-item { border-bottom: 1px solid gray }",
    ".faq-trigger { display: flex; color: black; cursor: pointer }",
    ".faq-icon { transform: rotate(0deg); transition: transform 0.2s }",
    ".faq-content { display: grid; grid-template-rows: 0fr; transition: grid-template-rows 0.2s }",
    ".faq-inner { overflow: hidden; opacity: 0; transform: translateY(-4px) }",
    ".faq-item[data-open] .faq-content { grid-template-rows: 1fr }",
    ".faq-item[data-open] .faq-inner { opacity: 1; transform: none }",
    ".faq-item[data-open] .faq-icon { transform: rotate(45deg) }",
    "@media (min-width: 800px) { .faq-item[data-open] .faq-inner { padding-bottom: 24px } }",
    ".faq-list:has(.faq-item[data-open]) .faq-item:not([data-open]) .faq-trigger { color: gray }",
];

/// Two closed items: list 2, items 3 and 8, each trigger > icon, panel > inner.
const FAQ_NODES: &[El<'_>] = &[
    (Some(1), "div", &[("class", "faq-list")]),
    (Some(2), "div", &[("class", "faq-item")]),
    (
        Some(3),
        "button",
        &[("class", "faq-trigger"), ("aria-expanded", "false")],
    ),
    (Some(4), "svg", &[("class", "faq-icon")]),
    (Some(3), "div", &[("class", "faq-content"), ("inert", "")]),
    (Some(6), "div", &[("class", "faq-inner")]),
    (Some(2), "div", &[("class", "faq-item")]),
    (
        Some(8),
        "button",
        &[("class", "faq-trigger"), ("aria-expanded", "false")],
    ),
    (Some(9), "svg", &[("class", "faq-icon")]),
    (Some(8), "div", &[("class", "faq-content"), ("inert", "")]),
    (Some(11), "div", &[("class", "faq-inner")]),
];

/// `.faq-item[data-open] .faq-content`: nothing in the capture is open, only the stylesheet knows.
#[test]
fn the_open_look_of_a_closed_accordion_comes_from_the_stylesheet() {
    let page = Page {
        viewport: (1000, 800),
        nodes: FAQ_NODES,
        computed: &[],
        own: &[],
        rules: FAQ,
    };
    let p = plan(
        &[page],
        vec![item(0, false, 3, 4, 6), item(0, false, 8, 9, 11)],
    );
    proven(&p);
    for (item, icon, panel, inner) in [(3, 5, 6, 7), (8, 10, 11, 12)] {
        has(&p, item, &["group/faq-item"]);
        has(&p, panel, &["data-open:grid-rows-[1fr]"]);
        has(
            &p,
            inner,
            &[
                "group-data-open/faq-item:opacity-100",
                "min-[800px]:group-data-open/faq-item:pb-6",
            ],
        );
        has(&p, icon, &["group-data-open/faq-item:"]);
    }
    let stats = &p.report.switches;
    assert_eq!((stats.members, stats.captured_on), (2, 0));
    assert!(stats.shown_by_assumption.is_empty(), "{stats:?}");
    assert!(stats.without_a_second_look.is_empty(), "{stats:?}");
}

/// The first item is captured open: its closed look, and the open look of the others, come from
/// the difference between the members.
#[test]
fn members_captured_open_and_closed_explain_each_other() {
    let mut nodes = FAQ_NODES.to_vec();
    nodes[1].2 = &[("class", "faq-item"), ("data-open", "")];
    nodes[2].2 = &[("class", "faq-trigger"), ("aria-expanded", "true")];
    nodes[4].2 = &[("class", "faq-content")];
    let page = Page {
        viewport: (1000, 800),
        nodes: &nodes,
        computed: &[],
        own: &[],
        rules: FAQ,
    };
    let p = plan(
        &[page],
        vec![item(0, true, 3, 4, 6), item(0, false, 8, 9, 11)],
    );
    proven(&p);
    // Both members end up with the same classes.
    for (a, b) in [(3, 8), (4, 9), (5, 10), (6, 11), (7, 12)] {
        assert_eq!(p.classes[&a], p.classes[&b], "nodes {a} and {b}");
    }
    has(
        &p,
        7,
        &["opacity-0", "group-data-open/faq-item:opacity-100"],
    );
    // The dimmed trigger of the closed item belongs to the open one, not to a state of its own.
    assert_eq!(p.report.switches.changed_by_another_member, 1);
    assert!(!look(&p, 9).contains("gray"), "{}", look(&p, 9));
}

fn toggle(on: bool, node: usize, content: Option<usize>, key: &str) -> Switch {
    let mut holders = vec![holder(node, Role::Control, "data-pressed")];
    holders.extend(content.map(|c| holder(c, Role::Content, "data-active")));
    Switch {
        label: format!("Toggle `{key}`"),
        kind: SwitchKind::Select,
        control: 0,
        key: Some(key.into()),
        on,
        holders,
        state: None,
        sign: None,
        called: None,
    }
}

/// Class tokens a script swaps (`tab--active`, `tab--inactive`), the label inside that only one
/// of them styles, and the picture each toggle shows.
#[test]
fn a_toggle_shows_its_own_text_and_the_picture_it_selects() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "div", &[("class", "flows")]),
            (
                Some(2),
                "button",
                &[("class", "tab tab--active"), ("aria-pressed", "true")],
            ),
            (Some(3), "span", &[("class", "tab-text")]),
            (
                Some(2),
                "button",
                &[("class", "tab tab--inactive"), ("aria-pressed", "false")],
            ),
            (Some(5), "span", &[("class", "tab-text")]),
            (
                Some(2),
                "button",
                &[("class", "tab tab--inactive"), ("aria-pressed", "false")],
            ),
            (Some(7), "span", &[("class", "tab-text")]),
            (
                Some(1),
                "div",
                &[("class", "picture picture--active"), ("data-flow", "send")],
            ),
            (
                Some(1),
                "div",
                &[("class", "picture"), ("data-flow", "receive")],
            ),
            (
                Some(1),
                "div",
                &[("class", "picture"), ("data-flow", "hold")],
            ),
        ],
        computed: &[],
        own: &[],
        rules: &[
            ".tab { padding: 8px; color: black }",
            ".tab--inactive { cursor: pointer }",
            ".tab--inactive .tab-text { display: none }",
            ".tab--inactive:hover { color: blue }",
            ".tab--active { border-top: 2px solid blue }",
            ".picture { opacity: 0; transform: translateY(8px); pointer-events: none }",
            ".picture--active { opacity: 1; transform: translateY(0); pointer-events: auto }",
        ],
    };
    let p = plan(
        &[page],
        vec![
            toggle(true, 3, Some(9), "send"),
            toggle(false, 5, Some(10), "receive"),
            toggle(false, 7, Some(11), "hold"),
        ],
    );
    proven(&p);
    for (a, b) in [(3, 5), (5, 7), (4, 6), (6, 8), (9, 10), (10, 11)] {
        assert_eq!(p.classes[&a], p.classes[&b], "nodes {a} and {b}");
    }
    has(
        &p,
        4,
        &["hidden", "group-data-pressed/tab:[display:revert]"],
    );
    has(&p, 9, &["opacity-0", "data-active:opacity-100"]);
    // Hovering the pressed one does not turn it blue.
    has(&p, 3, &["hover:", "data-pressed:hover:"]);
}

/// The browser opens a `<details>`: nothing has to be recognised for its rules to survive.
#[test]
fn details_keep_the_rules_of_their_open_attribute() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "details", &[("class", "group relative")]),
            (Some(2), "summary", &[("class", "menu-title")]),
            (Some(3), "svg", &[("class", "group-open:rotate")]),
            (Some(2), "ul", &[("class", "group-open:visible")]),
            (Some(5), "li", &[("class", "entry")]),
        ],
        computed: &[],
        own: &[],
        rules: &[
            ".relative { position: relative }",
            ".group-open\\:visible { visibility: hidden; opacity: 0 }",
            ".group[open] .group-open\\:visible { visibility: visible; opacity: 1 }",
            ".group[open] .group-open\\:rotate { rotate: 180deg }",
            "details[open] > summary { color: red }",
        ],
    };
    let p = plan(&[page], Vec::new());
    proven(&p);
    has(&p, 2, &["group/details", "relative"]);
    has(&p, 3, &["group-open/details:"]);
    has(&p, 4, &["group-open/details:"]);
    has(
        &p,
        5,
        &[
            "invisible",
            "group-open/details:visible",
            "group-open/details:opacity-100",
        ],
    );
    assert_eq!(p.classes[&6], "", "nothing on the entry changes");
}

/// Panels a script sizes or shows with inline styles: no rule says what open looks like, so what
/// hides them is dropped, and the report says so.
#[test]
fn a_panel_nothing_explains_is_shown_by_dropping_what_hides_it() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "div", &[("class", "section")]),
            (
                Some(2),
                "button",
                &[("class", "handle"), ("aria-expanded", "false")],
            ),
            (Some(2), "div", &[("class", "drawer")]),
            (Some(4), "p", &[("class", "text")]),
            (Some(1), "div", &[("class", "section")]),
            (
                Some(6),
                "button",
                &[("class", "handle"), ("aria-expanded", "false")],
            ),
            (
                Some(6),
                "div",
                &[("class", "menu"), ("style", "display: none; color: red")],
            ),
        ],
        computed: &[],
        own: &[],
        rules: &[
            ".drawer { height: 0; overflow: hidden; transition: height 0.2s }",
            ".menu { display: flex }",
        ],
    };
    let p = plan(
        &[page],
        vec![item(0, false, 2, 3, 4), item(1, false, 6, 7, 8)],
    );
    proven(&p);
    has(&p, 4, &["h-0", "data-open:h-auto"]);
    has(&p, 8, &["hidden", "data-open:flex"]);
    let assumed = &p.report.switches.shown_by_assumption;
    assert_eq!(assumed.len(), 1, "{assumed:?}");
    assert!(assumed[0].contains("height"), "{assumed:?}");
    assert!(
        p.report
            .gaps
            .iter()
            .any(|g| g.contains("are shown when the control opens")),
        "{:?}",
        p.report.gaps
    );
}

fn tab(on: bool, node: usize, panel: usize, key: &str) -> Switch {
    Switch {
        label: format!("Tabs `{key}`"),
        kind: SwitchKind::Select,
        control: 0,
        key: Some(key.into()),
        on,
        holders: vec![
            holder(node, Role::Control, "data-active"),
            Holder {
                inverted: true,
                ..holder(panel, Role::Content, "data-hidden")
            },
        ],
        state: None,
        sign: None,
        called: None,
    }
}

/// A tab panel carries `data-hidden` while it is not shown: what is unconditional is the shown
/// look.
#[test]
fn a_tab_panel_is_written_as_shown_and_hidden_by_its_attribute() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "div", &[("class", "tabs")]),
            (
                Some(2),
                "button",
                &[("class", "tab is-active"), ("aria-selected", "true")],
            ),
            (
                Some(2),
                "button",
                &[("class", "tab"), ("aria-selected", "false")],
            ),
            (Some(1), "div", &[("class", "panel is-active")]),
            (Some(5), "p", &[("class", "panel-text")]),
            (Some(1), "div", &[("class", "panel")]),
            (Some(7), "p", &[("class", "panel-text")]),
        ],
        computed: &[],
        own: &[],
        rules: &[
            ".tab { color: gray }",
            ".tabs .is-active { color: black }",
            ".panel { display: none; padding: 8px }",
            ".panel.is-active { display: block }",
            ".is-active .panel-text { opacity: 1 }",
            ".panel-text { opacity: 0.2 }",
        ],
    };
    let p = plan(&[page], vec![tab(true, 3, 5, "a"), tab(false, 4, 7, "b")]);
    proven(&p);
    assert_eq!(p.classes[&5], p.classes[&7]);
    has(&p, 5, &["block", "data-hidden:hidden"]);
    has(&p, 6, &["group-data-hidden/panel:"]);
    has(&p, 3, &["data-active:"]);
}

/// The phone capture of the same page has its own rules for the open look, and shows the item open
/// where the wide capture shows it closed.
#[test]
fn another_viewport_contributes_both_looks() {
    let nodes = |expanded, menu| -> Vec<El<'static>> {
        vec![
            (Some(1), "div", &[("class", "bar")]),
            (Some(2), "button", expanded),
            (Some(2), "nav", menu),
        ]
    };
    let wide = nodes(
        &[("class", "handle"), ("aria-expanded", "false")],
        &[("class", "menu")],
    );
    let phone = nodes(
        &[("class", "handle"), ("aria-expanded", "true")],
        &[("class", "menu is-open"), ("style", "margin-top: 4px")],
    );
    let pages: Vec<Page<'_>> = [((1000, 800), &wide), ((400, 800), &phone)]
        .into_iter()
        .map(|(viewport, nodes)| Page {
            viewport,
            nodes,
            computed: &[],
            own: &[],
            rules: &[
                ".menu { display: none; padding: 8px }",
                ".menu.is-open { display: grid; padding: 12px }",
                "@media (min-width: 600px) { .menu { color: red } }",
            ],
        })
        .collect();
    let p = plan(&pages, vec![item(0, false, 2, 3, 4)]);
    proven(&p);
    assert!(p.report.check.overlay_compared > 0);
    has(
        &p,
        4,
        &["hidden", "p-2", "mt-1", "data-open:grid", "data-open:p-3"],
    );
}

/// An element inside a control that a scroll script revealed stays revealed in both states; a
/// panel that a control hides is not mistaken for one.
#[test]
fn reveals_and_controls_do_not_mix() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "div", &[("class", "item")]),
            (
                Some(2),
                "button",
                &[("class", "handle fade-up"), ("aria-expanded", "false")],
            ),
            (Some(2), "div", &[("class", "panel reveal")]),
        ],
        computed: &[("opacity", "1")],
        own: &[(4, "opacity", "0")],
        rules: &[
            ".fade-up { opacity: 0 }",
            ".panel { opacity: 0 }",
            ".item.is-open .panel { opacity: 1 }",
        ],
    };
    let p = plan(&[page], vec![item(0, false, 2, 3, 4)]);
    proven(&p);
    assert_eq!(p.classes[&3], "");
    has(&p, 4, &["opacity-0", "data-open:opacity-100"]);
}

/// `::after` only exists while the item is open.
#[test]
fn a_pseudo_element_of_the_open_state_is_written() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "div", &[("class", "item")]),
            (
                Some(2),
                "button",
                &[("class", "handle"), ("aria-expanded", "false")],
            ),
            (Some(2), "div", &[("class", "panel")]),
        ],
        computed: &[],
        own: &[],
        rules: &[
            ".panel { display: none }",
            ".item.is-open .panel { display: block }",
            ".item.is-open .handle::after { content: \"-\"; color: red }",
        ],
    };
    let p = plan(&[page], vec![item(0, false, 2, 3, 4)]);
    proven(&p);
    assert!(p.report.check.pseudo_elements > 0);
    has(
        &p,
        3,
        &[
            "data-panel-open:after:content-['-']",
            "data-panel-open:after:text-[red]",
        ],
    );
}

/// An item inside an item: each reacts to its own state only.
#[test]
fn nested_controls_have_names_of_their_own() {
    let page = Page {
        viewport: (1000, 800),
        nodes: &[
            (Some(1), "div", &[("class", "item")]),
            (
                Some(2),
                "button",
                &[("class", "handle"), ("aria-expanded", "false")],
            ),
            (Some(2), "div", &[("class", "panel")]),
            (Some(4), "div", &[("class", "item")]),
            (
                Some(5),
                "button",
                &[("class", "handle"), ("aria-expanded", "false")],
            ),
            (Some(6), "svg", &[("class", "chevron")]),
            (Some(5), "div", &[("class", "panel")]),
        ],
        computed: &[],
        own: &[],
        rules: &[
            ".panel { display: none }",
            ".item.is-open > .panel { display: block }",
            ".item.is-open > .handle > .chevron { rotate: 180deg }",
        ],
    };
    let p = plan(
        &[page],
        vec![item(0, false, 2, 3, 4), item(1, false, 5, 6, 8)],
    );
    proven(&p);
    let chevron = look(&p, 7);
    assert!(chevron.contains("group-data-open/item-2:"), "{chevron}");
    assert!(!chevron.contains("group-data-open/item:"), "{chevron}");
    has(&p, 5, &["group/item-2"]);
}

/// `visually-hidden`, `overflow-hidden`, `icon-close` and `hidden md:block` end in words that say
/// "off" elsewhere. Here they say what the element is, so opening the item keeps them.
#[test]
fn a_word_in_a_class_name_is_no_state_of_the_control() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "item")]),
        (
            Some(2),
            "button",
            &[("class", "handle"), ("aria-expanded", "false")],
        ),
        (Some(3), "span", &[("class", "visually-hidden")]),
        (Some(3), "svg", &[("class", "icon icon-open")]),
        (Some(3), "svg", &[("class", "icon icon-close")]),
        (
            Some(2),
            "div",
            &[("class", "panel overflow-hidden"), ("hidden", "")],
        ),
        (Some(7), "div", &[("class", "hidden md:block")]),
    ];
    let rules = &[
        ".visually-hidden { position: absolute; width: 1px; clip: rect(0px, 0px, 0px, 0px) }",
        ".icon-close { display: none; color: red }",
        ".handle[aria-expanded=\"true\"] .icon-open { display: none }",
        ".handle[aria-expanded=\"true\"] .icon-close { display: block }",
        ".panel[hidden] { display: none }",
        ".overflow-hidden { overflow: hidden }",
        ".hidden { display: none }",
        "@media (min-width: 768px) { .md\\:block { display: block } }",
    ];
    let p = plan(&[page(nodes, rules)], vec![item(0, false, 2, 3, 7)]);
    proven(&p);
    has(&p, 4, &["absolute"]);
    has(&p, 5, &["group-data-open/item:hidden"]);
    has(&p, 6, &["hidden", "group-data-open/item:block"]);
    lacks(&p, 6, &["group-data-open/item:[color"]);
    has(&p, 7, &["hidden", "data-open:[display:revert]"]);
    has(&p, 7, &["overflow-hidden"]);
    lacks(&p, 7, &["overflow:revert"]);
    has(&p, 8, &["hidden", "min-[768px]:block"]);
    for node in [4, 8] {
        lacks(&p, node, &["group-data-open"]);
    }
}

/// Bootstrap writes the open look of a trigger as "not collapsed". The class goes when a closed
/// item opens, and comes when an open one closes, also where no other item shows it.
#[test]
fn a_collapsed_trigger_reads_its_open_look_from_a_negated_class() {
    let nodes = |button, panel| -> Vec<El<'static>> {
        vec![
            (Some(1), "div", &[("class", "accordion-item")]),
            (Some(2), "button", button),
            (Some(2), "div", panel),
        ]
    };
    let closed = nodes(
        &[
            ("class", "accordion-button collapsed"),
            ("aria-expanded", "false"),
        ],
        &[("class", "accordion-collapse collapse")],
    );
    let open = nodes(
        &[("class", "accordion-button"), ("aria-expanded", "true")],
        &[("class", "accordion-collapse collapse show")],
    );
    let rules = &[
        ".accordion-button { color: black }",
        ".accordion-button:not(.collapsed) { color: blue }",
        ".accordion-button::after { content: \"\" }",
        ".accordion-button:not(.collapsed)::after { transform: rotate(-180deg) }",
        ".collapse:not(.show) { display: none }",
    ];
    for (nodes, on) in [(&closed, false), (&open, true)] {
        let p = plan(&[page(nodes, rules)], vec![item(0, on, 2, 3, 4)]);
        proven(&p);
        has(&p, 3, &["text-black", "data-panel-open:text-[blue]"]);
        has(&p, 4, &["hidden", "data-open:[display:revert]"]);
        let turned = "data-panel-open:after:transform-[rotate(-180deg)]";
        has(&p, 3, &[turned]);
    }
}

/// The first plan lacks a feature the second one has, and the first link of the first panel is
/// the current page. That is what the panels hold, not what selecting a tab does.
#[test]
fn what_a_panel_holds_is_not_its_state() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "tabs")]),
        (
            Some(2),
            "button",
            &[("class", "tab"), ("aria-selected", "true")],
        ),
        (
            Some(2),
            "button",
            &[("class", "tab"), ("aria-selected", "false")],
        ),
        (Some(1), "div", &[("class", "panel")]),
        (Some(5), "ul", &[("class", "features")]),
        (Some(6), "li", &[("class", "feature feature--off")]),
        (
            Some(6),
            "li",
            &[("class", "feature"), ("aria-current", "page")],
        ),
        (Some(1), "div", &[("class", "panel"), ("hidden", "")]),
        (Some(9), "ul", &[("class", "features")]),
        (Some(10), "li", &[("class", "feature feature--on")]),
        (Some(10), "li", &[("class", "feature")]),
    ];
    let rules = &[
        ".panel[hidden] { display: none }",
        ".feature { color: black }",
        ".feature--off { color: gray }",
        ".feature--on { color: green }",
        ".feature[aria-current=\"page\"] { color: red }",
    ];
    let p = plan(
        &[page(nodes, rules)],
        vec![tab(true, 3, 5, "a"), tab(false, 4, 9, "b")],
    );
    proven(&p);
    for (node, class) in [
        (7, "text-[gray]"),
        (8, "text-[red]"),
        (11, "text-[green]"),
        (12, "text-black"),
    ] {
        assert_eq!(p.classes[&node], class, "node {node}");
    }
}

/// Three tabs, each with a picture of its own. The first has round corners on its side, the
/// others touch the one before. Only the background differs with the state.
#[test]
fn what_tells_a_member_apart_stays_with_it() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "tabs")]),
        (
            Some(2),
            "button",
            &[
                ("class", "tab rounded-l-lg bg-white"),
                ("aria-pressed", "true"),
            ],
        ),
        (Some(3), "i", &[("class", "icon icon-rocket")]),
        (
            Some(2),
            "button",
            &[("class", "tab -ml-px bg-gray"), ("aria-pressed", "false")],
        ),
        (Some(5), "i", &[("class", "icon icon-cog")]),
        (
            Some(2),
            "button",
            &[
                ("class", "tab -ml-px rounded-r-lg bg-gray"),
                ("aria-pressed", "false"),
            ],
        ),
        (Some(7), "i", &[("class", "icon icon-user")]),
    ];
    let rules = &[
        ".rounded-l-lg { border-top-left-radius: 8px; border-bottom-left-radius: 8px }",
        ".rounded-r-lg { border-top-right-radius: 8px; border-bottom-right-radius: 8px }",
        ".-ml-px { margin-left: -1px }",
        ".bg-white { background-color: white }",
        ".bg-gray { background-color: gray }",
        ".icon-rocket::before { content: \"R\" }",
        ".icon-cog::before { content: \"C\" }",
        ".icon-user::before { content: \"U\" }",
    ];
    let p = plan(
        &[page(nodes, rules)],
        vec![
            toggle(true, 3, None, "start"),
            toggle(false, 5, None, "settings"),
            toggle(false, 7, None, "account"),
        ],
    );
    proven(&p);
    for node in [3, 5, 7] {
        has(&p, node, &["bg-[gray]", "data-pressed:bg-white"]);
        lacks(
            &p,
            node,
            &["data-pressed:rounded", "data-pressed:-ml", "revert"],
        );
    }
    has(&p, 3, &["rounded-l-lg"]);
    lacks(&p, 3, &["-ml-"]);
    has(&p, 5, &["-ml-"]);
    has(&p, 7, &["rounded-r-lg", "-ml-"]);
    for (node, letter) in [(4, "R"), (6, "C"), (8, "U")] {
        let own = format!("before:content-['{letter}']");
        assert_eq!(p.classes[&node], own);
    }
}

/// One swatch against one: two colours tell the swatches apart, a shadow the pressed one.
#[test]
fn two_swatches_keep_their_colors() {
    let nodes: &[El<'_>] = &[
        (
            Some(1),
            "button",
            &[
                ("class", "swatch shadow-lg"),
                ("aria-pressed", "true"),
                ("style", "background-color: red; opacity: 1"),
            ],
        ),
        (
            Some(1),
            "button",
            &[
                ("class", "swatch"),
                ("aria-pressed", "false"),
                ("style", "background-color: blue; opacity: 0.5"),
            ],
        ),
    ];
    let rules = &[
        ".swatch { cursor: pointer }",
        ".shadow-lg { box-shadow: 0px 4px 8px black }",
    ];
    let p = plan(
        &[page(nodes, rules)],
        vec![toggle(true, 2, None, "red"), toggle(false, 3, None, "blue")],
    );
    proven(&p);
    for (node, color) in [(2, "red"), (3, "blue")] {
        has(&p, node, &["opacity-50", "data-pressed:opacity-100"]);
        has(&p, node, &["data-pressed:"]);
        // Each has its own from its `style` attribute, where it stays.
        assert_eq!(p.styles[&node], format!("background-color: {color}"));
        lacks(&p, node, &["data-pressed:bg-"]);
    }
    assert!(look(&p, 3).contains("shadow"), "{}", look(&p, 3));
}

/// Radix writes `data-state` on a switch and on the thumb inside it. Headless UI keeps its
/// attribute, empty, while the switch is off. Neither says "on" by being there.
#[test]
fn a_state_attribute_is_read_by_its_value() {
    let radix = |state, checked| -> Vec<El<'static>> {
        vec![(Some(1), "button", checked), (Some(2), "span", state)]
    };
    let off = radix(
        &[("class", "thumb"), ("data-state", "unchecked")],
        &[
            ("class", "switch"),
            ("aria-checked", "false"),
            ("data-state", "unchecked"),
        ],
    );
    let on = radix(
        &[("class", "thumb"), ("data-state", "checked")],
        &[
            ("class", "switch"),
            ("aria-checked", "true"),
            ("data-state", "checked"),
        ],
    );
    let rules = &[
        ".switch { background-color: gray }",
        ".switch[data-state=\"checked\"] { background-color: green }",
        ".thumb[data-state=\"checked\"] { transform: translateX(20px) }",
    ];
    let switch = |on: bool| {
        let mut s = toggle(on, 2, None, "notify");
        s.holders[0].attr = "data-checked";
        s
    };
    for (nodes, checked) in [(&off, false), (&on, true)] {
        let p = plan(&[page(nodes, rules)], vec![switch(checked)]);
        proven(&p);
        has(&p, 2, &["data-checked:bg-[green]"]);
        let thumb = look(&p, 3);
        assert!(thumb.contains("group-data-checked/switch:"), "{thumb}");
        assert!(!thumb.starts_with("[transform"), "{thumb}");
    }

    let headless: Vec<El<'_>> = vec![(
        Some(1),
        "button",
        &[
            ("class", "switch"),
            ("aria-checked", "false"),
            ("data-headlessui-state", ""),
        ],
    )];
    let rules = &[
        ".switch { background-color: gray }",
        ".switch[data-headlessui-state~=\"checked\"] { background-color: green }",
    ];
    let p = plan(&[page(&headless, rules)], vec![switch(false)]);
    proven(&p);
    has(&p, 2, &["data-checked:bg-[green]"]);
}

/// `.nav-link.active` marks the current page, and a button that `:active` styles is pressed.
/// Neither is how the trigger of a group looks while the group is open. `.question.active` is:
/// only triggers have that class.
#[test]
fn a_rule_for_the_current_page_is_not_the_look_of_an_open_trigger() {
    let nodes: &[El<'_>] = &[
        (
            Some(1),
            "a",
            &[("class", "nav-link active"), ("aria-current", "page")],
        ),
        (Some(1), "div", &[("class", "group-box")]),
        (
            Some(3),
            "button",
            &[("class", "nav-link more"), ("aria-expanded", "false")],
        ),
        (Some(3), "div", &[("class", "sub")]),
        (Some(1), "div", &[("class", "entry")]),
        (
            Some(6),
            "button",
            &[("class", "question"), ("aria-expanded", "false")],
        ),
        (Some(6), "div", &[("class", "answer")]),
    ];
    let rules = &[
        ".nav-link { color: black }",
        ".nav-link.active { color: white; background-color: blue }",
        ".more.show, .more:active { opacity: 0.5 }",
        ".question { color: black }",
        ".question.active { color: blue }",
        ".sub, .answer { display: none }",
        ".entry.active .answer { display: block }",
    ];
    let p = plan(
        &[page(nodes, rules)],
        vec![item(0, false, 3, 4, 5), item(1, false, 6, 7, 8)],
    );
    proven(&p);
    lacks(&p, 4, &["data-panel-open"]);
    has(&p, 7, &["data-panel-open:text-blue-550"]);
    has(&p, 8, &["hidden", "data-open:block"]);
}

/// A row of tabs above panels that stand in a clipped box: tabs 3 and 4 (and 5), panels in 6.
fn tabs(selected: usize, panels: usize) -> Vec<Switch> {
    (0..panels)
        .map(|i| tab(i == selected, 3 + i, 7 + i, "x"))
        .collect()
}

const BOXES: &[(&str, &str)] = &[
    ("display", "block"),
    ("position", "static"),
    ("overflow-x", "visible"),
    ("overflow-y", "visible"),
];

/// The rebuilt tabs leave out the `hidden` of Base UI as soon as a closed panel keeps its box, so
/// the classes have to hide the panel, also where the page does it in a way the rebuilt one does
/// not have: with an attribute, or by clipping a row of slides.
#[test]
fn a_closed_panel_is_out_of_sight_by_its_own_classes() {
    let panels = |attributes: [&'static [(&'static str, &'static str)]; 3]| -> Vec<El<'static>> {
        let mut nodes: Vec<El<'static>> = vec![
            (Some(1), "div", &[("role", "tablist")]),
            (Some(2), "button", &[("class", "x")]),
            (Some(2), "button", &[("class", "x")]),
            (Some(2), "button", &[("class", "x")]),
            (Some(1), "div", &[("class", "strip")]),
        ];
        nodes.extend(attributes.map(|a| (Some(6), "div", a)));
        nodes
    };
    let strip = [
        (6, "overflow-x", "hidden"),
        (6, "overflow-y", "hidden"),
        (6, "bounds", "[0,50,1000,300]"),
        (3, "bounds", "[0,0,50,20]"),
    ];
    let with = |nodes: &[El<'_>], own: &[(usize, &str, &str)], rules: &[&str], selected| {
        let own: Vec<_> = strip.iter().chain(own).copied().collect();
        let page = Page {
            viewport: (1000, 800),
            nodes,
            computed: BOXES,
            own: &own,
            rules,
        };
        let p = plan(&[page], tabs(selected, 3));
        proven(&p);
        p
    };
    let slide: &[(&str, &str)] = &[("class", "slide")];
    let slides = panels([slide; 3]);
    let rules = &[
        ".strip { overflow: hidden }",
        ".slide { float: left; width: 1000px }",
    ];
    let row = |first: &'static str, second: &'static str, third: &'static str| {
        [
            (7, "bounds", first),
            (8, "bounds", second),
            (9, "bounds", third),
        ]
    };

    // Only the strip clips the other slides.
    let at_first = row(
        "[0,50,1000,300]",
        "[1000,50,1000,300]",
        "[2000,50,1000,300]",
    );
    let p = with(&slides, &at_first, rules, 0);
    for slide in [7, 8, 9] {
        has(&p, slide, &["data-hidden:hidden"]);
    }
    assert_eq!(p.report.switches.closed_by_assumption.len(), 3);

    // The selected one stands behind the first: without that box it would move.
    let at_second = row(
        "[-1000,50,1000,300]",
        "[0,50,1000,300]",
        "[1000,50,1000,300]",
    );
    let p = with(&slides, &at_second, rules, 1);
    for slide in [7, 8, 9] {
        lacks(&p, slide, &["data-hidden"]);
    }
    assert_eq!(p.report.switches.closed_in_place, ["Tabs `x`"]);

    // Three columns, all in sight: nothing hides them on this page.
    let columns = row("[0,50,300,300]", "[350,50,300,300]", "[700,50,300,300]");
    let p = with(&slides, &columns, rules, 0);
    lacks(&p, 8, &["data-hidden"]);
    assert!(p.report.switches.closed_in_place.is_empty());

    // The attribute hides them. It leaves a padding, which stays where the capture has it.
    let found: &[(&str, &str)] = &[("class", "slide"), ("hidden", "until-found")];
    let nodes = panels([slide, found, found]);
    let p = with(&nodes, &[(7, "bounds", "[0,50,1000,300]")], rules, 0);
    has(&p, 7, &["data-hidden:hidden"]);
    has(&p, 8, &["data-hidden:hidden"]);
    let below = row("[0,50,1000,300]", "[0,350,1000,32]", "[0,382,1000,32]");
    let p = with(&nodes, &below, rules, 0);
    has(&p, 7, &["data-hidden:[content-visibility:hidden]"]);
    has(&p, 8, &["data-hidden:[content-visibility:hidden]"]);
}

/// A hashed class per item says nothing about the closed look of the one captured open. What
/// hides every other panel hides it too, unless its padding would stay in sight.
#[test]
fn an_open_panel_closes_like_the_others() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[]),
        (Some(2), "button", &[("aria-expanded", "true")]),
        (Some(2), "div", &[("class", "css-c1")]),
        (Some(1), "div", &[]),
        (Some(5), "button", &[("aria-expanded", "false")]),
        (Some(5), "div", &[("class", "css-c2")]),
        (Some(1), "div", &[]),
        (Some(8), "button", &[("aria-expanded", "false")]),
        (Some(8), "div", &[("class", "css-c3")]),
    ];
    let switches = || {
        vec![
            item(0, true, 2, 3, 4),
            item(0, false, 5, 6, 7),
            item(0, false, 8, 9, 10),
        ]
    };
    let with = |open: &str, nodes: &[El<'_>]| {
        let page = Page {
            viewport: (1000, 800),
            nodes,
            computed: BOXES,
            own: &[],
            rules: &[
                open,
                ".css-c2, .css-c3 { height: 0; overflow: hidden }",
                "@media (min-width: 1200px) { .css-c2, .css-c3 { height: auto } }",
            ],
        };
        let p = plan(&[page], switches());
        proven(&p);
        p
    };
    let p = with(".css-c1 { height: auto }", nodes);
    // Wide pages show every panel, open or not.
    has(
        &p,
        4,
        &[
            "h-0",
            "overflow-hidden",
            "data-open:h-auto",
            "min-[1200px]:h-auto",
        ],
    );
    let p = with(".css-c1 { height: auto; padding: 16px }", nodes);
    has(&p, 4, &["hidden", "data-open:[display:revert]"]);

    // `hidden="until-found"` stays with the parts that open: Base UI writes it itself.
    let mut found = nodes.to_vec();
    found[5].2 = &[("class", "panel"), ("hidden", "until-found")];
    found[8].2 = &[("class", "panel"), ("hidden", "until-found")];
    let p = with(".panel { color: red }", &found);
    for panel in [4, 7, 10] {
        lacks(&p, panel, &["hidden", "display"]);
    }
}

/// A price beside a switch follows it in the original. The rebuilt page cannot, so the price
/// stays as captured, also inside the panel of another control, and the report counts it.
#[test]
fn what_is_outside_a_control_looks_as_captured() {
    let nodes = |checked: &'static [(&'static str, &'static str)]| -> Vec<El<'static>> {
        vec![
            (Some(1), "button", &[("class", "tab")]),
            (Some(1), "div", &[("class", "panel")]),
            (Some(3), "button", checked),
            (Some(3), "div", &[("class", "plans")]),
            (Some(5), "p", &[("class", "month")]),
            (Some(5), "p", &[("class", "year")]),
        ]
    };
    let on = nodes(&[("class", "billing"), ("aria-checked", "true")]);
    let off = nodes(&[("class", "billing"), ("aria-checked", "false")]);
    let rules = &[
        ".year { display: none }",
        ".billing[aria-checked=\"true\"] ~ .plans .month { display: none }",
        ".billing[aria-checked=\"true\"] ~ .plans .year { display: block }",
        "@media (min-width: 600px) { .plans { color: red } }",
    ];
    let billing = || {
        let mut s = toggle(true, 4, None, "yearly");
        s.holders[0].attr = "data-checked";
        s
    };
    let mut around = tab(true, 2, 3, "plans");
    around.control = 1;
    for switches in [vec![billing()], vec![billing(), around]] {
        let p = plan(&[page(&on, rules)], switches.clone());
        proven(&p);
        assert_eq!(
            (look(&p, 6), look(&p, 7)),
            ("hidden".into(), "block".into())
        );
        assert_eq!(p.report.switches.changed_by_another_member, 2);

        // A narrow capture of the page shows the switch off.
        let narrow = Page {
            viewport: (400, 800),
            ..page(&off, rules)
        };
        let p = plan(&[page(&on, rules), narrow], switches);
        proven(&p);
        has(&p, 6, &["min-[600px]:hidden"]);
        has(&p, 7, &["hidden", "min-[600px]:block"]);
    }
}

/// A script faded the text in. Inside one open group that is the group's open look; inside two the
/// capture shows neither the one nor the other, and the text still ended up visible. The panel of
/// the inner group was shown by its own switch, whatever is around it.
#[test]
fn what_a_script_showed_inside_two_open_controls_stays_visible() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "group is-open")]),
        (Some(2), "button", &[("aria-expanded", "true")]),
        (Some(2), "div", &[("class", "list")]),
        (Some(4), "div", &[("class", "entry is-open")]),
        (Some(5), "button", &[("aria-expanded", "true")]),
        (Some(5), "div", &[("class", "answer")]),
        (Some(7), "p", &[("class", "fade")]),
        (Some(7), "p", &[]),
    ];
    let page = Page {
        viewport: (1000, 800),
        nodes,
        computed: &[("opacity", "1"), ("display", "block")],
        own: &[],
        rules: &[
            ".fade { opacity: 0; transition: opacity 0.4s }",
            ".answer { opacity: 0.2; transition: opacity 0.4s }",
        ],
    };
    let p = plan(
        &[page],
        vec![item(0, true, 2, 3, 4), item(1, true, 5, 6, 7)],
    );
    proven(&p);
    lacks(&p, 8, &["opacity-0"]);
    has(&p, 7, &["opacity-20", "data-open:opacity-100"]);
    let text = &p.report.untranslated.text_visibility;
    assert_eq!(text.hidden_by_opacity, 0, "{text:?}");
}

/// What a query on the height of a container says about the open panel is not known. The closed panel stays closed
/// all the same, and the open one gets what holds without the query.
#[test]
fn an_undecidable_open_rule_leaves_the_closed_look_alone() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "item")]),
        (Some(2), "button", &[("aria-expanded", "false")]),
        (Some(2), "div", &[("class", "panel")]),
    ];
    for undecidable in [
        "@container (min-height: 400px) { .item.is-open .panel { max-height: 320px } }",
        ".item.is-open .panel:lang(de) { max-height: 320px }",
    ] {
        let rules = &[
            "body { container-type: size }",
            ".panel { max-height: 0; overflow: hidden; color: gray }",
            ".item.is-open .panel { max-height: 200px; color: black }",
            undecidable,
        ];
        let p = plan(&[page(nodes, rules)], vec![item(0, false, 2, 3, 4)]);
        proven(&p);
        has(&p, 4, &["max-h-0", "overflow-hidden", "data-open:max-h-50"]);
        let undecidable = &p.report.untranslated.undecidable_properties;
        assert_eq!(undecidable["max-height"], 1, "{undecidable:?}");
    }
}

/// What the controls of a page did. `added`: parent, tag, attributes, height; the numbers go on
/// after the page's. `states` are as in the capture, without what is the same in all of them.
fn operated(page: &Page<'_>, added: &[(usize, &str, Value, f64)], states: &[Value]) -> Recorded {
    let count = page.nodes.len() + 2;
    let nodes = added.iter().map(|(parent, tag, attributes, height)| {
        let attributes: Vec<Value> = (attributes.as_object().unwrap().iter())
            .map(|(name, value)| json!({"name": name, "namespace": null, "value": value}))
            .collect();
        json!({"parent": parent, "kind": "element", "tag": tag, "namespace": "", "style": 0,
               "attributes": attributes, "pseudo": {}, "control": null,
               "bounds": {"x": 0.0, "y": 0.0, "width": 100.0, "height": height}})
    });
    let states = states.iter().map(|state| {
        let mut state = state.clone();
        state["action"] = json!("click");
        state["ends"] = json!("again");
        state["bounds"] = json!({"x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0});
        serde_json::from_value(state).unwrap()
    });
    let parents = [None, Some(0)].into_iter();
    let rest = Rest {
        parents: parents.chain(page.nodes.iter().map(|n| n.0)).collect(),
        styles: count,
    };
    let mut out = Recorded::none(count);
    let style = page.computed.iter();
    let style = style.map(|(k, v)| (k.to_string(), v.to_string())).collect();
    out.append(
        &rest,
        (
            nodes.map(|n| serde_json::from_value(n).unwrap()).collect(),
            vec![style],
            states.collect(),
        ),
        page.viewport.0,
    );
    out
}

/// The button of something that opens, with what it did.
fn opener(control: usize, node: usize, state: usize) -> Switch {
    Switch {
        label: format!("Menu {node}"),
        kind: SwitchKind::Open,
        control,
        key: None,
        on: false,
        holders: vec![holder(node, Role::Control, "data-popup-open")],
        state: Some(state),
        sign: None,
        called: None,
    }
}

/// Two buttons show their menus in one panel beside the list they stand in. What was added has
/// its styles as they are while it is there; the panel follows whichever button is open.
#[test]
fn what_a_control_adds_and_what_it_changes_around_itself_follow_it() {
    let page = page(
        &[
            (Some(1), "nav", &[("class", "nav")]),
            (Some(2), "div", &[("class", "list")]),
            (Some(3), "button", &[("class", "opens")]),
            (Some(3), "button", &[("class", "opens")]),
            (
                Some(2),
                "div",
                &[("class", "panel"), ("style", "height: 0px")],
            ),
            (Some(1), "main", &[("class", "main")]),
        ],
        &[
            ".panel { overflow: hidden; opacity: 0.2 }",
            ".panel--open { opacity: 1 }",
            ".panel:empty { border-top: 3px solid }",
            ".sub { padding: 8px }",
            ".entry { color: red }",
            ".panel--open .entry { color: blue }",
            ".nav:has(.sub) { background-color: white }",
            ".nav:has(.sub) + .main { opacity: 0.5 }",
        ],
    );
    let opens = |control: usize, sub: usize, height: &str| {
        json!({"control": control, "added": [{"node": sub, "before": null}], "changed": [
            {"node": 6, "attribute": "class", "before": "panel", "after": "panel panel--open"},
            {"node": 6, "attribute": "style", "before": "height: 0px", "after": height},
        ]})
    };
    let recorded = operated(
        &page,
        &[
            (6, "div", json!({"class": "sub"}), 200.0),
            (8, "p", json!({"class": "entry"}), 20.0),
            (6, "div", json!({"class": "sub"}), 90.0),
            (10, "p", json!({"class": "entry"}), 20.0),
        ],
        &[opens(4, 8, "height: 200px"), opens(5, 10, "height: 90px")],
    );
    let p = plan_operated(&[page], vec![opener(0, 4, 0), opener(1, 5, 1)], recorded);
    proven(&p);
    for (sub, entry) in [(8, 9), (10, 11)] {
        assert_eq!(p.classes[&sub], "p-2");
        assert_eq!(p.classes[&entry], "text-[blue]");
    }
    has(&p, 2, &["group/nav", "has-data-popup-open:bg-white"]);
    has(
        &p,
        6,
        &[
            "h-0",
            "opacity-20",
            "border-t-3",
            "group-has-data-popup-open/nav:h-auto",
            "group-has-data-popup-open/nav:opacity-100",
            "group-has-data-popup-open/nav:border-t-0",
        ],
    );
    // What is elsewhere asks the element around both.
    has(&p, 1, &["group/page"]);
    has(&p, 7, &["group-has-data-popup-open/page:opacity-50"]);
}

/// A choice that lays out a list elsewhere on the page. The list asks for the value the group
/// says, and the option that was on at rest needs no variant.
#[test]
fn a_choice_changes_what_stands_beside_it() {
    let page = page(
        &[
            (Some(1), "main", &[]),
            (Some(2), "div", &[("role", "radiogroup")]),
            (
                Some(3),
                "button",
                &[("role", "radio"), ("aria-checked", "true")],
            ),
            (
                Some(3),
                "button",
                &[("role", "radio"), ("aria-checked", "false")],
            ),
            (Some(2), "ol", &[("class", "list list--rows")]),
            (Some(6), "li", &[("class", "entry")]),
        ],
        &[
            "[aria-checked=\"true\"] { color: red }",
            ".list { display: grid }",
            ".list--rows .entry { padding: 4px }",
            ".list--tiles { gap: 16px }",
            ".list--tiles .entry { padding: 8px }",
        ],
    );
    let recorded = operated(
        &page,
        &[],
        &[json!({"control": 5, "changed": [
            {"node": 4, "attribute": "aria-checked", "before": "true", "after": "false"},
            {"node": 5, "attribute": "aria-checked", "before": "false", "after": "true"},
            {"node": 6, "attribute": "class", "before": "list list--rows", "after": "list list--tiles"},
        ]})],
    );
    let radio = |node: usize, key: &str, state: Option<usize>| Switch {
        kind: SwitchKind::Select,
        key: Some(key.into()),
        on: state.is_none(),
        holders: vec![holder(node, Role::Control, "data-checked")],
        state,
        sign: Some((3, format!("data-value={key}"))),
        ..opener(0, node, 0)
    };
    let radios = vec![radio(4, "rows", None), radio(5, "tiles", Some(0))];
    let p = plan_operated(&[page], radios, recorded);
    proven(&p);
    assert_eq!(p.classes[&4], p.classes[&5]);
    has(&p, 4, &["data-checked:text-[red]"]);
    has(&p, 2, &["group/main"]);
    has(&p, 6, &["grid", "group-has-data-[value=tiles]/main:gap-4"]);
    has(&p, 7, &["p-1", "group-has-data-[value=tiles]/main:p-2"]);
}

/// A menu with a part of its own that opens: both controls are needed to see what that one adds,
/// and a menu that nothing in the project opens is not written at all.
#[test]
fn what_opens_inside_an_opened_menu_is_styled_as_it_was_seen() {
    let page = page(
        &[
            (Some(1), "button", &[]),
            (Some(1), "div", &[("class", "holder")]),
            (Some(1), "button", &[]),
        ],
        &[
            ".menu { padding: 8px }",
            ".more { color: red }",
            ".more[aria-expanded=\"true\"] { color: blue }",
            ".menu--deep .inner { padding: 16px }",
        ],
    );
    let recorded = operated(
        &page,
        &[
            (3, "div", json!({"class": "menu"}), 100.0),
            (
                5,
                "button",
                json!({"class": "more", "aria-expanded": "false"}),
                20.0,
            ),
            (5, "div", json!({"class": "inner"}), 60.0),
            (1, "div", json!({"class": "menu"}), 100.0),
        ],
        &[
            json!({"control": 2, "added": [{"node": 5, "before": null}]}),
            json!({"control": 6, "within": 0, "added": [{"node": 7, "before": null}], "changed": [
                {"node": 5, "attribute": "class", "before": "menu", "after": "menu menu--deep"},
                {"node": 6, "attribute": "aria-expanded", "before": "false", "after": "true"},
            ]}),
            json!({"control": 4, "added": [{"node": 8, "before": null}]}),
        ],
    );
    let p = plan_operated(&[page], vec![opener(0, 2, 0), opener(1, 6, 1)], recorded);
    proven(&p);
    assert_eq!(p.classes[&5], "p-2");
    assert_eq!(p.classes[&7], "p-4");
    has(&p, 6, &["text-[red]", "data-popup-open:text-[blue]"]);
    assert!(!p.classes.contains_key(&8));
}

/// Two dialogs hold the page still, and each brings something of its own on it. What only one of
/// them does asks for that one by its name; what both do asks for either.
#[test]
fn what_one_of_several_controls_does_asks_for_that_one() {
    let page = page(
        &[
            (Some(1), "main", &[]),
            (Some(2), "button", &[("class", "opens")]),
            (Some(2), "button", &[("class", "opens")]),
            (Some(1), "div", &[("class", "shade")]),
            (Some(1), "p", &[("class", "note")]),
        ],
        &[
            ".locked { overflow: hidden }",
            ".shade { opacity: 0 }",
            ".shade--on { opacity: 1 }",
            ".note--on { color: red }",
        ],
    );
    let opens = |control: usize, node: usize, before: &str, after: &str| {
        json!({"control": control, "changed": [
            {"node": 1, "attribute": "class", "before": null, "after": "locked"},
            {"node": node, "attribute": "class", "before": before, "after": after},
        ]})
    };
    let states = [
        opens(3, 5, "shade", "shade shade--on"),
        opens(4, 6, "note", "note note--on"),
    ];
    let of = |names: [Option<&str>; 2]| {
        let [search, news] = names.map(|n| n.map(str::to_owned));
        let switches = vec![
            Switch {
                called: search,
                ..opener(0, 3, 0)
            },
            Switch {
                called: news,
                ..opener(1, 4, 1)
            },
        ];
        plan_operated(
            std::slice::from_ref(&page),
            switches,
            operated(&page, &[], &states),
        )
    };
    let p = of([Some("search-dialog"), Some("news-dialog")]);
    proven(&p);
    has(
        &p,
        1,
        &["group/page", "has-data-popup-open:overflow-hidden"],
    );
    has(&p, 3, &["search-dialog"]);
    has(&p, 4, &["news-dialog"]);
    let search = "group-has-[:where(.search-dialog)[data-popup-open]]/page:opacity-100";
    has(&p, 5, &["opacity-0", search]);
    let news = "group-has-[:where(.news-dialog)[data-popup-open]]/page:text-[red]";
    has(&p, 6, &[news]);
    assert!(p.report.switches.left_out_elsewhere.is_empty());
    // One component for both: neither can be asked for, and it is said that nothing does.
    let p = of([Some("search-dialog"), Some("search-dialog")]);
    proven(&p);
    has(&p, 1, &["has-data-popup-open:overflow-hidden"]);
    assert_eq!(p.classes[&5], "opacity-0");
    assert_eq!(p.report.switches.left_out_elsewhere.len(), 2);
}

/// Opening a question greys the others, and pointing at one of them brings it back. The open one
/// keeps its look, whichever it is and whichever the capture shows open.
#[test]
fn the_other_members_of_a_control_change_while_one_is_open() {
    let mut nodes = FAQ_NODES.to_vec();
    nodes.extend([
        (Some(2), "div", &[("class", "faq-item")][..]),
        (
            Some(13),
            "button",
            &[("class", "faq-trigger"), ("aria-expanded", "false")][..],
        ),
        (Some(14), "svg", &[("class", "faq-icon")][..]),
        (
            Some(13),
            "div",
            &[("class", "faq-content"), ("inert", "")][..],
        ),
        (Some(16), "div", &[("class", "faq-inner")][..]),
    ]);
    let mut rules = FAQ.to_vec();
    rules.extend([
        ".faq-list:has(.faq-item[data-open]) .faq-item:not([data-open]) .faq-trigger:hover { color: navy }",
        ".faq-list:has(.faq-item[data-open]) .faq-item:not([data-open]) .faq-icon { opacity: 0.5 }",
    ]);
    // What a click on a question changes: its item, its button and its answer.
    let click = |[item, button, answer]: [usize; 3], opens: bool| {
        let of = |off: Value, on: Value| if opens { (off, on) } else { (on, off) };
        let change = |node: usize, attribute: &str, (before, after): (Value, Value)| json!({"node": node, "attribute": attribute, "before": before, "after": after});
        json!({"control": button, "changed": [
            change(item, "data-open", of(Value::Null, json!(""))),
            change(button, "aria-expanded", of(json!("false"), json!("true"))),
            change(answer, "inert", of(json!(""), Value::Null)),
        ]})
    };
    let questions = [[3, 4, 6], [8, 9, 11], [13, 14, 16]];
    let grey = "group-has-data-panel-open/faq-list:not-data-panel-open:text-neutral-400";
    let back = "group-has-data-panel-open/faq-list:not-data-panel-open:hover:text-[navy]";
    let faint = "group-has-data-panel-open/faq-list:group-not-data-open/faq-item:opacity-50";
    // The third question was not operated: it does what the others do.
    for (open, seen) in [(false, 3), (true, 3), (false, 2)] {
        if open {
            nodes[1].2 = &[("class", "faq-item"), ("data-open", "")];
            nodes[2].2 = &[("class", "faq-trigger"), ("aria-expanded", "true")];
            nodes[4].2 = &[("class", "faq-content")];
        } else {
            nodes[..5].clone_from_slice(&FAQ_NODES[..5]);
        }
        let page = page(&nodes, &rules);
        let states: Vec<Value> = (questions[..seen].iter().enumerate())
            .map(|(at, question)| click(*question, !open || at > 0))
            .collect();
        let switches = questions.iter().enumerate().map(|(at, [i, b, a])| Switch {
            state: (at < seen).then_some(at),
            ..item(0, open && at == 0, *i, *b, *a)
        });
        let p = plan_operated(
            std::slice::from_ref(&page),
            switches.collect(),
            operated(&page, &[], &states),
        );
        proven(&p);
        has(&p, 2, &["group/faq-list"]);
        for [item, button, _] in questions {
            has(&p, item, &["group/faq-item"]);
            has(&p, button, &["text-black", grey, back]);
            has(&p, button + 1, &[faint]);
        }
        let stats = &p.report.switches;
        assert!(stats.left_out_elsewhere.is_empty(), "{stats:?}");
        assert_eq!(stats.changed_by_another_member, 0, "{open} {seen}");
    }
}

/// A switch that recolours the page reaches the menu that another control adds to it, and that
/// menu is still no matter of its own button.
#[test]
fn what_one_control_adds_follows_the_other_controls() {
    let page = page(
        &[
            (Some(1), "div", &[("class", "app")]),
            (Some(2), "button", &[("aria-pressed", "false")]),
            (Some(2), "button", &[("class", "opens")]),
        ],
        &[
            ".entry { color: black }",
            ".app--dark .entry { color: white }",
        ],
    );
    let recorded = operated(
        &page,
        &[(2, "p", json!({"class": "entry"}), 20.0)],
        &[
            json!({"control": 4, "added": [{"node": 5, "before": null}]}),
            json!({"control": 3, "changed": [
                {"node": 3, "attribute": "aria-pressed", "before": "false", "after": "true"},
                {"node": 2, "attribute": "class", "before": "app", "after": "app app--dark"},
            ]}),
        ],
    );
    let dark = Switch {
        state: Some(1),
        control: 1,
        ..toggle(false, 3, None, "dark")
    };
    let p = plan_operated(&[page], vec![opener(0, 4, 0), dark], recorded);
    proven(&p);
    let entry = &p.classes[&5];
    assert!(entry.contains("data-pressed"), "{entry}");
    assert!(!entry.contains("data-popup-open"), "{entry}");
}

/// Something in front of an element that only narrow screens show is written for them.
#[test]
fn a_pseudo_element_of_another_width_is_written_for_that_width() {
    let page = page(
        &[(Some(1), "div", &[("class", "cell"), ("data-label", "Plan")])],
        &["@media (max-width: 700px) { .cell::before { content: attr(data-label); color: red } }"],
    );
    let p = plan(&[page], Vec::new());
    proven(&p);
    let mut classes: Vec<&str> = p.classes[&2].split(' ').collect();
    classes.sort_unstable();
    assert_eq!(
        classes,
        [
            "before:content-[attr(data-label)]",
            "before:text-[red]",
            "min-[701px]:before:content-none",
        ]
    );
}

// ----- container queries -------------------------------------------------------------------

/// The class string of a node without a recipe, sorted.
fn classes(plan: &StylePlan, node: usize) -> String {
    let mut all: Vec<&str> = plan.classes[&node].split(' ').collect();
    all.sort_unstable();
    all.join(" ")
}

fn decided(plan: &StylePlan) {
    proven(plan);
    let undecidable = &plan.report.untranslated.undecidable_properties;
    assert!(undecidable.is_empty(), "{undecidable:?}");
    assert_eq!(plan.report.check.skipped_uncertain, 0);
}

const CARD: &[El<'_>] = &[
    (Some(1), "div", &[("class", "card")]),
    (Some(2), "div", &[("class", "row")]),
];

/// The narrowest container gives the plain classes, a wider one those behind `@min-[…]`, whatever
/// way the condition is written, and together with the width of the page and the pointer.
#[test]
fn a_container_query_becomes_a_container_variant() {
    let rules = &[
        ".card { container-type: inline-size }",
        ".row { display: flex; flex-direction: column; gap: 4px; color: gray }",
        ".row:hover { color: black }",
        "@container (width >= 28rem) { .row { flex-direction: row; color: red } }",
        "@container (max-width: 599px) { .row { gap: 8px } }",
        "@media (min-width: 900px) { @container (min-width: 448px) { .row { opacity: 0.5 } } }",
        "@container (min-width: 700px) { .row:hover { color: blue } }",
    ];
    let p = plan(&[page(CARD, rules)], vec![]);
    decided(&p);
    assert_eq!(classes(&p, 2), "@container");
    assert_eq!(
        classes(&p, 3),
        "@min-[448px]:flex-row @min-[448px]:min-[900px]:opacity-50 @min-[448px]:text-[red] \
         @min-[599.02px]:gap-1 @min-[700px]:hover:text-[blue] flex flex-col gap-2 \
         hover:text-black text-[gray]"
    );
}

/// `not (min-width)` in a named container; a nearer one without that name does not count.
#[test]
fn a_query_asks_the_container_with_its_name() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "flow")]),
        (Some(2), "div", &[("class", "card")]),
        (Some(3), "div", &[("class", "row")]),
        (Some(3), "div", &[("class", "other")]),
    ];
    let rules = &[
        ".flow { container: article-flow / inline-size }",
        ".card { container-type: inline-size }",
        ".row { display: flex }",
        "@container article-flow not (min-width: 633px) { .row { display: block } }",
        "@container (min-width: 100px) { .other { padding: 4px } }",
        "@container sidebar (min-width: 100px) { .other { padding: 8px } }",
    ];
    let p = plan(&[page(nodes, rules)], vec![]);
    decided(&p);
    assert_eq!(classes(&p, 2), "@container/article-flow");
    assert_eq!(classes(&p, 4), "@min-[633px]/article-flow:flex block");
    assert_eq!(classes(&p, 5), "@min-[100px]:p-1");
}

/// Without a container no condition on it holds, not even `not (…)`.
#[test]
fn nothing_holds_where_there_is_no_container() {
    let rules = &[
        "@media (min-width: 700px) { .card { container-type: inline-size } }",
        ".row { padding: 4px }",
        "@container not (min-width: 300px) { .row { padding: 8px } }",
        "@container (min-width: 300px) { .row { padding: 12px } }",
    ];
    let p = plan(&[page(CARD, rules)], vec![]);
    decided(&p);
    assert_eq!(classes(&p, 2), "min-[700px]:@container");
    assert_eq!(
        classes(&p, 3),
        "@min-[300px]:min-[700px]:p-3 min-[700px]:p-2 p-1"
    );
    let alone: &[El<'_>] = &[(Some(1), "div", &[("class", "row")])];
    let p = plan(&[page(alone, rules)], vec![]);
    decided(&p);
    assert_eq!(classes(&p, 2), "p-1");
}

fn undecided(plan: &StylePlan, property: &str) -> bool {
    let all = &plan.report.untranslated.undecidable_properties;
    all.keys().any(|p| p.contains(property))
}

/// `rem` in a condition follows the font size of the page, and so does the class. Beside pixels it
/// is only decided where that size does not depend on the window.
#[test]
fn a_threshold_in_rem_follows_the_font_size_of_the_page() {
    let of = |size: &str, other: &str| {
        let html = format!("html {{ font-size: {size} }}");
        let other = format!("@container (min-width: {other}) {{ .row {{ color: red }} }}");
        let rules = &[
            html.as_str(),
            ".card { container-type: inline-size }",
            "@container (min-width: 40rem) { .row { display: flex } }",
            other.as_str(),
        ];
        plan(&[page(CARD, rules)], vec![])
    };
    let fluid = "clamp(14px, 1.25vw, 20px)";
    for size in ["100%", fluid] {
        let p = of(size, "20.5rem");
        decided(&p);
        let expected = "@min-[20.5rem]:text-[red] @min-[40rem]:flex";
        assert_eq!(classes(&p, 3), expected);
    }
    let p = of("100%", "300px");
    decided(&p);
    assert!(classes(&p, 3).contains("px]:flex"));
    let p = of(fluid, "300px");
    assert!(undecided(&p, "display"));
    assert_eq!(classes(&p, 3), "@min-[300px]:text-[red]");
}

/// Of an element without a block of its own no condition holds, though it says it is a container.
#[test]
fn an_element_without_a_box_is_no_container() {
    let rules = &[
        ".card { container-type: inline-size }",
        "@media (min-width: 900px) { .card { display: contents } }",
        ".row { padding: 4px }",
        "@container (max-width: 5000px) { .row { padding: 8px } }",
    ];
    let p = plan(&[page(CARD, rules)], vec![]);
    decided(&p);
    assert!(
        classes(&p, 3).contains("min-[900px]:p-1"),
        "{}",
        classes(&p, 3)
    );
}

/// A container only there while a control is on: what is asked of it is not known.
#[test]
fn a_container_of_one_state_is_not_decided() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "item")]),
        (Some(2), "button", &[("aria-expanded", "false")]),
        (Some(2), "div", &[("class", "panel")]),
        (Some(4), "p", &[("class", "text")]),
    ];
    let rules = &[
        ".item.is-open .panel { container-type: inline-size; padding: 8px }",
        ".text { padding: 2px }",
        "@container (min-width: 200px) { .text { padding: 14px } }",
    ];
    let p = plan(&[page(nodes, rules)], vec![item(0, false, 2, 3, 4)]);
    assert!(undecided(&p, "padding"), "{}", classes(&p, 5));
}

/// The open look of a panel in a container of either size, and its pseudo-element.
#[test]
fn a_container_and_a_control_go_together() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "item")]),
        (Some(2), "button", &[("aria-expanded", "false")]),
        (Some(2), "div", &[("class", "panel")]),
    ];
    let rules = &[
        "body { container-type: inline-size }",
        ".panel { max-height: 0; overflow: hidden; padding-top: 4px }",
        ".item.is-open .panel { max-height: 200px; padding-top: 8px }",
        "@container (min-width: 400px) { .panel { padding-top: 16px } }",
        "@container (min-width: 400px) { .item.is-open .panel { max-height: 320px } }",
        ".panel::before { content: ''; display: block; height: 4px }",
        "@container (min-width: 400px) { .panel::before { height: 8px } }",
    ];
    let p = plan(&[page(nodes, rules)], vec![item(0, false, 2, 3, 4)]);
    decided(&p);
    assert_eq!(
        classes(&p, 4),
        "@min-[400px]:before:h-2 @min-[400px]:data-open:max-h-80 @min-[400px]:pt-4 \
         before:block before:h-1 data-open:max-h-50 data-open:pt-2 max-h-0 overflow-hidden pt-1"
    );
}

/// What no class can say goes to a rule of its own, behind the same condition.
#[test]
fn a_recipe_asks_for_the_size_of_the_container() {
    let rules = &[
        ".card { container: card / inline-size }",
        ".row { mask: url(a]b.png); color: red }",
        "@container card (min-width: 400px) { .row { mask: url(c]d.png) } }",
        "@media (min-width: 800px) { @container card (min-width: 400px) { .row { color: blue } } }",
    ];
    let p = plan(&[page(CARD, rules)], vec![]);
    decided(&p);
    let css = &p.files["src/styles/recipes.css"];
    assert!(css.contains("@container card (width >= 400px) {"), "{css}");
    let nested = "@container card (width >= 400px) {\n  @media (width >= 800px) {";
    assert!(css.contains(nested), "{css}");
}

/// A capture at another width has its own classes: they too are written for every size of the
/// container, and what a script did to the element is read in the size the container has there.
#[test]
fn another_captured_width_has_every_size_of_the_container() {
    let rules = &[
        ".card { container-type: inline-size; padding: 0 10px }",
        ".row { padding: 4px; opacity: 0 }",
        ".row--narrow { padding: 8px }",
        "@container (min-width: 400px) { .row { gap: 4px } .row--narrow { padding: 12px } .row--narrow:hover { gap: 8px } }",
        "@media (min-width: 700px) { .row { color: red } }",
    ];
    let computed = &[
        ("opacity", "1"),
        ("padding-left", "10px"),
        ("padding-right", "10px"),
    ];
    let on_desk: &[El<'_>] = &[
        (Some(1), "div", &[("class", "card")]),
        (Some(2), "div", &[("id", "row"), ("class", "row")]),
    ];
    let wide = Page {
        computed,
        own: &[
            (2, "bounds", "[0,0,1000,100]"),
            (3, "bounds", "[0,0,900,10]"),
        ],
        ..page(on_desk, rules)
    };
    let of_phone: &[El<'_>] = &[
        (Some(1), "div", &[("class", "card")]),
        (
            Some(2),
            "div",
            &[("id", "row"), ("class", "row row--narrow")],
        ),
    ];
    let phone = Page {
        viewport: (375, 800),
        nodes: of_phone,
        computed,
        own: &[
            (2, "bounds", "[0,0,375,100]"),
            (3, "bounds", "[0,0,300,10]"),
        ],
        rules,
    };
    let p = plan(&[wide, phone], vec![]);
    decided(&p);
    // Shown by a script at both widths.
    assert_eq!(
        classes(&p, 3),
        "@min-[400px]:gap-1 @min-[400px]:max-[700px]:hover:gap-2 @min-[400px]:max-[700px]:p-3 min-[700px]:p-1 min-[700px]:text-[red] \
         p-2"
    );
}
