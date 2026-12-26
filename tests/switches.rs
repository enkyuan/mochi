//! Controls of a captured page: the open, selected and pressed looks its stylesheets describe
//! become variants on the attributes the rebuilt controls carry, proven equal to the original's
//! cascade in both states. Runs against a real Tailwind when one is found (see `styles.rs`).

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
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("reconstruction/pages");
    std::fs::create_dir_all(&out).unwrap();
    let name = |p: &Page<'_>| format!("page-00000-{}x{}.json", p.viewport.0, p.viewport.1);
    for page in pages {
        std::fs::write(out.join(name(page)), page.json().to_string()).unwrap();
    }
    let options = StyleOptions {
        switches,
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
        has(&p, panel, &["data-open:[grid-template-rows:1fr]"]);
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
        &[
            "hidden",
            "p-2",
            "[margin-top:4px]",
            "data-open:grid",
            "data-open:p-3",
        ],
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
    assert_eq!(p.classes[&3], "opacity-100");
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
    let recipes = &p.files["src/styles/recipes.css"];
    assert!(
        recipes.contains(".handle[data-panel-open]::after {\n  content: \"-\""),
        "{recipes}"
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
        has(&p, 3, &["[color:black]", "data-panel-open:[color:blue]"]);
        has(&p, 4, &["hidden", "data-open:[display:revert]"]);
        let recipes = &p.files["src/styles/recipes.css"];
        assert!(
            recipes.contains("[data-panel-open]::after {\n  transform: rotate(-180deg)"),
            "{recipes}"
        );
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
        (7, "[color:gray]"),
        (8, "[color:red]"),
        (11, "[color:green]"),
        (12, "[color:black]"),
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
        has(
            &p,
            node,
            &[
                "[background-color:gray]",
                "data-pressed:[background-color:white]",
            ],
        );
        lacks(
            &p,
            node,
            &["data-pressed:rounded", "data-pressed:-ml", "revert"],
        );
    }
    has(&p, 3, &["rounded-tl-lg", "rounded-bl-lg"]);
    lacks(&p, 3, &["-ml-"]);
    has(&p, 5, &["-ml-"]);
    has(&p, 7, &["rounded-tr-lg", "-ml-"]);
    let recipes = &p.files["src/styles/recipes.css"];
    assert!(!recipes.contains("[data-pressed]"), "{recipes}");
    for letter in ["R", "C", "U"] {
        assert!(recipes.contains(&format!("content: \"{letter}\"")));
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
        has(&p, node, &[&format!("[background-color:{color}]")]);
        lacks(&p, node, &["data-pressed:[background-color"]);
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
        has(&p, 2, &["data-checked:[background-color:green]"]);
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
    has(&p, 2, &["data-checked:[background-color:green]"]);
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
    has(&p, 7, &["data-panel-open:[color:blue]"]);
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
    has(&p, 8, &["opacity-100"]);
    lacks(&p, 8, &["opacity-0"]);
    has(&p, 7, &["opacity-20", "data-open:opacity-100"]);
    let text = &p.report.untranslated.text_visibility;
    assert_eq!(text.hidden_by_opacity, 0, "{text:?}");
}

/// What a container query says about the open panel is not known. The closed panel stays closed
/// all the same, and the open one gets what holds without the query.
#[test]
fn an_undecidable_open_rule_leaves_the_closed_look_alone() {
    let nodes: &[El<'_>] = &[
        (Some(1), "div", &[("class", "item")]),
        (Some(2), "button", &[("aria-expanded", "false")]),
        (Some(2), "div", &[("class", "panel")]),
    ];
    for undecidable in [
        "@container (min-width: 400px) { .item.is-open .panel { max-height: 320px } }",
        ".item.is-open .panel:lang(de) { max-height: 320px }",
    ] {
        let rules = &[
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
