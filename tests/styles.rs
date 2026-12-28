//! Style translation end to end on a synthetic capture (no Tailwind needed: the equality
//! check then runs against this crate's own model of the utilities; with a Tailwind package
//! found by `MOCHI_TAILWIND_DIR` or below `.mochi/generated/exports` it runs against the real one).

use mochi::semantic::tokens::cli;
use mochi::semantic::tokens::styles::run::{StyleOptions, translate};
use serde_json::json;
use std::path::Path;

fn write_capture(dir: &Path) {
    let pages = dir.join("reconstruction").join("pages");
    std::fs::create_dir_all(&pages).unwrap();
    let el = |parent: Option<usize>, tag: &str, class: &str, style: &str| {
        let mut attrs = vec![json!({"name": "class", "value": class})];
        if !style.is_empty() {
            attrs.push(json!({"name": "style", "value": style}));
        }
        json!({"parent": parent, "kind": "element", "tag": tag, "attributes": attrs, "style": 0, "pseudo": {}})
    };
    let page = json!({
        "url": "https://t.test/", "viewport": {"width": 1000, "height": 800}, "color_scheme": "dark",
        "nodes": [
            el(None, "html", "", ""),
            el(Some(0), "body", "", ""),
            el(Some(1), "nav", "nav", ""),
            el(Some(2), "a", "nav__link", ""),
            el(Some(2), "a", "nav__link", ""),
            el(Some(2), "a", "nav__link", "margin-left: 3px"),
        ],
        "styles": {"strings": ["font-size", "16px"], "maps": [[[0, 1]]]},
        "stylesheets": [{"href": null, "rules": [
            ".nav { display: flex; gap: 8px; padding: 16px 24px; background: #111 }",
            ".nav__link { color: #fff; padding: 4px 8px; text-decoration: none; border-radius: 4px }",
            ".nav__link:hover { color: #0af }",
            "@media (max-width: 599px) { .nav { flex-direction: column; padding: 8px } }",
        ]}],
    });
    std::fs::write(pages.join("page-00000-1000x800.json"), page.to_string()).unwrap();
}

#[test]
fn translation_is_proven_equal_and_written_by_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("capture");
    write_capture(&capture);
    let page = Path::new("reconstruction/pages/page-00000-1000x800.json");
    let plan = translate(&capture, page, &StyleOptions::standard()).unwrap();
    let r = &plan.report;
    assert_eq!(r.check.different, 0, "{:?}", r.check.samples);
    assert!(r.check.compared > 100, "{}", r.check.compared);
    assert_eq!(r.status, "static_checks_only_not_browser_verified");
    // Equal utility sets share the component's class; the inline-styled link stays inline.
    assert_eq!(plan.classes[&3], plan.classes[&4]);
    assert_ne!(plan.classes[&3], plan.classes[&5]);
    assert!(
        plan.classes[&2].contains("min-[600px]:"),
        "mobile-first width variants: {:?}",
        plan.classes[&2]
    );
    assert!(plan.files["styles.report.md"].contains("Explicit gaps"));

    let out = dir.path().join("out");
    cli::run(cli::Args {
        capture: capture.clone(),
        out: out.clone(),
        min_uses: 2,
        no_merge_rem_px: false,
        allow_differences: false,
        styles: Some(page.to_path_buf()),
        tailwind_dir: None,
    })
    .unwrap();
    assert!(out.join("src/styles/recipes.css").is_file());
    assert!(out.join("src/styles/tokens.css").is_file());
    assert!(out.join("styles.report.json").is_file());
}

// ----- regressions from the adversarial reviews ---------------------------------------------

use mochi::semantic::tokens::styles::run::StylePlan;
use mochi::semantic::tokens::styles::tailwind;

/// Elements `(parent, tag, class)` with one shared computed style, and the given rules.
fn translate_page(
    nodes: &[(Option<usize>, &str, &str)],
    computed: &[(&str, &str)],
    rules: &[&str],
) -> StylePlan {
    translate_with(nodes, computed, rules, &StyleOptions::standard())
}

fn translate_with(
    nodes: &[(Option<usize>, &str, &str)],
    computed: &[(&str, &str)],
    rules: &[&str],
    options: &StyleOptions,
) -> StylePlan {
    let dir = tempfile::tempdir().unwrap();
    let pages = dir.path().join("reconstruction").join("pages");
    std::fs::create_dir_all(&pages).unwrap();
    let mut strings: Vec<String> = Vec::new();
    let mut map: Vec<[usize; 2]> = Vec::new();
    for (k, v) in computed {
        strings.push((*k).to_string());
        strings.push((*v).to_string());
        map.push([strings.len() - 2, strings.len() - 1]);
    }
    let nodes: Vec<serde_json::Value> = nodes
        .iter()
        .map(|(parent, tag, class)| {
            json!({"parent": parent, "kind": "element", "tag": tag,
                   "attributes": [{"name": "class", "value": class}], "style": 0, "pseudo": {}})
        })
        .collect();
    let page = json!({
        "url": "https://t.test/", "viewport": {"width": 1000, "height": 800}, "color_scheme": "dark",
        "nodes": nodes,
        "styles": {"strings": strings, "maps": [map]},
        "stylesheets": [{"href": null, "rules": rules}],
    });
    std::fs::write(pages.join("page-00000-1000x800.json"), page.to_string()).unwrap();
    translate(
        dir.path(),
        Path::new("reconstruction/pages/page-00000-1000x800.json"),
        options,
    )
    .unwrap()
}

const FONT: &[(&str, &str)] = &[("font-size", "16px")];
const BASE: &[(Option<usize>, &str, &str)] = &[(None, "html", ""), (Some(0), "body", "")];

fn with(extra: &[(Option<usize>, &str, &str)]) -> Vec<(Option<usize>, String, String)> {
    BASE.iter()
        .chain(extra)
        .map(|(p, t, c)| (*p, (*t).to_string(), (*c).to_string()))
        .collect()
}

fn run(
    extra: &[(Option<usize>, &str, &str)],
    computed: &[(&str, &str)],
    rules: &[&str],
) -> StylePlan {
    let owned = with(extra);
    let nodes: Vec<(Option<usize>, &str, &str)> = owned
        .iter()
        .map(|(p, t, c)| (*p, t.as_str(), c.as_str()))
        .collect();
    translate_page(&nodes, computed, rules)
}

fn verified(plan: &StylePlan) {
    let r = &plan.report;
    assert_eq!(r.check.different, 0, "{:?}", r.check.samples);
    assert_eq!(
        r.status, "static_checks_only_not_browser_verified",
        "{:?}",
        r.untranslated.unresolved_variables
    );
    assert!(r.check.compared > 0);
}

#[test]
fn theme_host_selector_is_not_undecidable_and_variables_are_defined() {
    let p = run(
        &[(Some(1), "div", "a")],
        FONT,
        &[
            "@layer theme { :root, :host { --c: red } }",
            "body.x { --c: blue }",
            ".a { color: var(--c) }",
        ],
    );
    verified(&p);
    assert!(
        p.report.untranslated.undecidable_properties.is_empty(),
        "{:?}",
        p.report.untranslated
    );
    assert!(p.report.untranslated.unresolved_variables.is_empty());
    assert!(
        p.files["src/styles/base.css"].contains("--c: red;"),
        "{}",
        p.files["src/styles/base.css"]
    );
    assert_eq!(p.report.check.skipped_uncertain, 0);
}

#[test]
fn all_and_shorthand_aliases_go_to_plain_css_not_utilities() {
    let p = run(
        &[(Some(1), "button", "btn"), (Some(1), "div", "e")],
        FONT,
        &[
            ".btn { all: unset; color: red; cursor: pointer; padding: 4px; display: inline-flex }",
            ".e { align-items: center; place-items: end }",
        ],
    );
    verified(&p);
    let css = &p.files["src/styles/recipes.css"];
    assert!(css.contains("all: unset"), "{css}");
    assert!(p.classes[&3].contains("items-end"), "{}", p.classes[&3]);
    assert!(
        p.report.recipes.fallback_hooks == 1,
        "{:?}",
        p.report.recipes
    );
}

#[test]
fn a_rule_that_takes_all_author_styles_back_is_no_difference() {
    let p = run(
        &[(Some(1), "p", "x"), (Some(1), "a", "y")],
        FONT,
        &[
            "p { margin: 4px }",
            ".x { all: revert; box-sizing: border-box }",
            ".y { color: red }",
            ".y:hover { color: revert }",
        ],
    );
    verified(&p);
    assert!(!p.files["src/styles/recipes.css"].contains("4px"));
    let link = &p.classes[&3];
    assert!(link.contains("hover:[color:revert]"), "{link}");
}

#[test]
fn focus_within_and_focus_chains_are_translated_with_their_own_variants() {
    let p = run(
        &[(Some(1), "div", "box"), (Some(1), "a", "lnk")],
        FONT,
        &[
            ".box:focus-within { color: red }",
            ".lnk:focus { color: green }",
            "@media (min-width: 600px) { .lnk:focus { color: blue } }",
            "@media (max-width: 599px) { .lnk:focus-visible { color: blue } }",
        ],
    );
    verified(&p);
    let classes = &p.classes[&2];
    assert!(
        classes.contains("focus-within:text-[red]") && !classes.contains("focus:"),
        "{classes}"
    );
}

#[test]
fn hostile_tags_do_not_hang_or_break_recipe_names() {
    let started = std::time::Instant::now();
    let p = run(
        &[(Some(1), "x-a.b", ""), (Some(1), "svg:view", "")],
        FONT,
        &[
            "x-a\\.b { background: red; background-color: blue }",
            "svg\\:view { background: red; background-color: blue }",
        ],
    );
    assert!(started.elapsed().as_secs() < 30);
    verified(&p);
    for class in p.classes.values().filter(|c| !c.is_empty()) {
        assert!(
            class
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || " -_[]:()#,.'%".contains(c)),
            "{class}"
        );
    }
}

#[test]
fn recipe_names_that_tailwind_generates_css_for_are_not_used() {
    if tailwind::locate().is_none() || !tailwind::bun_available() {
        eprintln!("skipped: no Tailwind package");
        return;
    }
    let rule =
        ".collapse { display: block; color: red; padding: 4px; margin: 2px; position: relative }";
    let p = run(
        &[(Some(1), "div", "collapse"), (Some(1), "div", "collapse")],
        FONT,
        &[rule],
    );
    verified(&p);
    assert_ne!(
        p.classes[&2], "collapse",
        "Tailwind's `collapse` is visibility: collapse"
    );
}

/// Tailwind reads a bracket that starts with a colour as the colour of another shadow.
#[test]
fn a_shadow_that_names_its_colour_first_is_a_shadow() {
    let p = run(
        &[(Some(1), "div", "a"), (Some(1), "div", "b")],
        FONT,
        &[
            ".a { box-shadow: rgba(29, 43, 58, .25) 0 4px 16px }",
            ".b { box-shadow: rgb(1, 2, 3) 0 0 0 1px inset, #00000073 0 2px 6px }",
        ],
    );
    verified(&p);
    assert!(p.classes[&2].contains("shadow-[0_"), "{}", p.classes[&2]);
    assert!(p.classes[&3].contains("shadow-[0_"), "{}", p.classes[&3]);
}

/// A style without a width draws a line of a medium one, unless the site resets its borders.
#[test]
fn a_dotted_line_on_one_side_draws_none_on_the_others() {
    let p = run(
        &[
            (Some(1), "div", "a"),
            (Some(1), "div", "b"),
            (Some(1), "div", "c"),
        ],
        FONT,
        &[
            ".a { border-bottom: 1px dotted transparent }",
            ".b { border-bottom: 1px dashed red; border-top: 2px dashed red }",
            ".b:hover { border-bottom-width: 3px }",
            ".c { border: 1px dotted red }",
        ],
    );
    verified(&p);
    for (n, extra) in [(2, true), (3, true), (4, false)] {
        let own = p.classes[&n].split(' ').any(|c| c == "border-0");
        assert_eq!(own, extra, "{}", p.classes[&n]);
    }
}

/// A rule for every element of a widget gives each of them the same custom properties: they are
/// written once, on the outermost.
#[test]
fn custom_properties_that_an_element_has_from_around_it_are_written_once() {
    let p = run(
        &[
            (Some(1), "div", "w-box"),
            (Some(2), "p", "plain"),
            (Some(3), "span", "w-in"),
            // Between the two the variable behind it is another one.
            (Some(2), "p", "other"),
            (Some(5), "span", "w-in"),
            // It says something else itself, at some widths or while the pointer is on it.
            (Some(2), "span", "w-in wide"),
            (Some(2), "span", "w-in hot"),
            (Some(7), "span", "w-in"),
        ],
        FONT,
        &[
            ":root { --ink: red; --gone: 1px }",
            "[class*=w-] { --w-ink: var(--ink); --w-size: 4px; --w-own: 2px; --w-moves: 1; color: var(--w-ink); padding: var(--w-size); margin: var(--w-own); opacity: var(--w-moves) }",
            ".other { --ink: blue }",
            "@media (min-width: 700px) { .wide { --w-size: 9px } }",
            ".hot:hover { --w-ink: green }",
            "@property --w-own { syntax: '<length>'; inherits: false; initial-value: 0px }",
            "@keyframes move { from { --w-moves: 0 } to { --w-moves: 1 } }",
        ],
    );
    verified(&p);
    let says = |node: usize, name: &str| {
        let mut all = p.classes[&node].split(' ');
        all.any(|c| c.contains(&format!("[{name}:")))
    };
    let both = |node: usize| (says(node, "--w-ink"), says(node, "--w-size"));
    assert_eq!(both(2), (true, true));
    assert_eq!(both(4), (false, false));
    assert_eq!(both(6), (true, false));
    assert_eq!(both(7), (false, true));
    assert_eq!(both(8), (true, false));
    assert_eq!(both(9), (false, true));
    // What is not simply handed down stays everywhere.
    for node in [2, 4, 6, 7, 8, 9] {
        assert!(says(node, "--w-own") && says(node, "--w-moves"), "{node}");
    }
}

/// What two pages show the same way has one name, or they could not share the component.
#[test]
fn a_page_uses_the_recipes_of_another_one_that_say_the_same() {
    let nodes = [
        (None, "html", ""),
        (Some(0), "body", ""),
        (Some(1), "div", "mark"),
        (Some(1), "div", "other"),
    ];
    let mark = ".mark { background: url(\"a b.png\") no-repeat }";
    let one = translate_page(&nodes, FONT, &[mark]);
    let options = StyleOptions {
        reserved_names: one.recipe_names.clone(),
        known_recipes: one.recipes.clone(),
        ..StyleOptions::standard()
    };
    let other = ".other { background: url(\"c d.png\") no-repeat }";
    let two = translate_with(&nodes, FONT, &[mark, other], &options);
    verified(&two);
    assert_eq!(one.classes[&2], two.classes[&2]);
    assert_ne!(two.classes[&2], two.classes[&3]);
    // Without knowing that recipe the page takes another name, as the first one is in use.
    let unknown = StyleOptions {
        known_recipes: Default::default(),
        ..options
    };
    let three = translate_with(&nodes, FONT, &[mark], &unknown);
    assert_ne!(one.classes[&2], three.classes[&2]);
}

#[test]
fn unsafe_values_become_plain_css_instead_of_broken_classes() {
    let p = run(
        &[(Some(1), "div", "a")],
        FONT,
        &[
            ".a { background: url(\"a b.png\") no-repeat; color: red; font-family: \"Foo's Sans\", serif; --x: ; padding: 4px }",
        ],
    );
    verified(&p);
    let classes = &p.classes[&2];
    assert!(
        !classes.contains("url(") && !classes.contains("Foo"),
        "{classes}"
    );
    let css = &p.files["src/styles/recipes.css"];
    assert!(css.contains("url(\"a b.png\")"), "{css}");
}

#[test]
fn empty_longhands_from_a_var_shorthand_are_recovered_from_computed_style() {
    let p = run(
        &[(Some(1), "div", "pe")],
        &[
            ("font-size", "16px"),
            ("animation-duration", "0.6s"),
            ("animation-name", "enter"),
        ],
        &[
            ".pe { opacity: 0; animation-duration: ; animation-name: ; animation-delay: var(--d, 0s) }",
        ],
    );
    verified(&p);
    let css = &p.files["src/styles/recipes.css"];
    let all = format!("{} {css}", p.classes[&2]);
    assert!(all.contains("animate-[enter_0.6s_var(--d,0s)"), "{all}");
    assert!(all.contains("enter"), "{all}");
    assert!(
        p.report
            .untranslated
            .recovered_from_computed
            .contains_key("animation-duration")
    );
    // No output stylesheet contains an empty-valued standard declaration.
    for (path, content) in &p.files {
        if path.ends_with(".css") {
            for line in content.lines() {
                let t = line.trim();
                if let Some((name, value)) = t.split_once(':')
                    && !name.starts_with("--")
                    && !name.contains(' ')
                    && !name.contains('{')
                {
                    assert!(
                        !value.trim().trim_end_matches(';').trim().is_empty(),
                        "{path}: {t}"
                    );
                }
            }
        }
    }
}

#[test]
fn registered_properties_with_an_initial_value_are_defined() {
    let p = run(
        &[(Some(1), "div", "a")],
        FONT,
        &[
            "@property --p { syntax: \"<number>\"; inherits: false; initial-value: 1 }",
            ".a { opacity: calc(var(--p) * 0.5) }",
        ],
    );
    verified(&p);
    assert!(p.report.untranslated.unresolved_variables.is_empty());
}

#[test]
fn names_of_an_older_tailwind_make_way_for_the_registered_ones() {
    let gradient = [
        ".g { --tw-gradient-from-position: ; --tw-gradient-from: #211f2f var(--tw-gradient-from-position) }",
        ".g { background-image: linear-gradient(to top, var(--tw-gradient-from), #074170) }",
    ];
    let page = [(Some(1), "div", "g")];
    let within = run(
        &[(Some(1), "div", "g"), (Some(2), "p", "c")],
        FONT,
        &[
            ".g { --tw-gradient-from: #211f2f }",
            ".c { background-image: linear-gradient(to top, var(--tw-gradient-from), #074170) }",
        ],
    );
    verified(&within);
    assert_eq!(within.classes[&2], "[--tw-site-gradient-from:#211f2f]");
    let inherited = &within.classes[&3];
    assert!(
        inherited.contains("var(--tw-site-gradient-from)"),
        "{inherited}"
    );
    // What an element reads of its own is what it holds.
    let recipes = |rules: &[&str]| {
        let plan = run(&page, FONT, rules);
        verified(&plan);
        let css = &plan.files["src/styles/recipes.css"];
        css.clone() + &plan.classes[&2].replace('_', " ")
    };
    let old = recipes(&gradient);
    assert!(old.contains("var(--tw-site-gradient-from)"), "{old}");
    assert!(!old.contains("--tw-gradient"), "{old}");
    // A site made with Tailwind 4 registers the names itself, as the project does.
    let registered = "@property --tw-gradient-via { syntax: \"<color>\"; inherits: false; initial-value: #0000; }";
    let new = recipes(&[registered, gradient[0], gradient[1]]);
    assert!(new.contains("(to top,#211f2f,#074170)"), "{new}");
}

#[test]
fn variables_the_site_never_defines_do_not_make_the_check_incomplete() {
    let p = run(
        &[(Some(1), "div", "a")],
        FONT,
        &[".a { color: var(--nowhere); padding: 4px }"],
    );
    verified(&p);
    assert!(p.report.untranslated.unresolved_variables.is_empty());
    assert_eq!(p.report.untranslated.undefined_in_original, ["--nowhere"]);
    assert!(p.files["styles.report.md"].contains("never defined"));
}

#[test]
fn a_shorthand_and_its_longhands_are_what_comes_last() {
    let p = run(
        &[
            (Some(1), "div", "x"),
            (Some(1), "div", "y"),
            (Some(1), "div", "z"),
        ],
        FONT,
        &[
            ".x { background: url(a.png) no-repeat; background-position: center }",
            ".y { font: 16px serif; font-variant-numeric: tabular-nums }",
            ".z { grid-row-start: 2; grid-row: 1 / 3 }",
        ],
    );
    verified(&p);
    for (node, wanted) in [
        (2, &["bg-center", "bg-no-repeat"][..]),
        (3, &["tabular-nums", "text-[16px]"]),
        (4, &["row-start-1", "row-end-3"]),
    ] {
        let classes: Vec<&str> = p.classes[&node].split(' ').collect();
        assert!(wanted.iter().all(|w| classes.contains(w)), "{classes:?}");
    }
    assert_eq!(p.report.recipes.fallback_hooks, 0);
}

#[test]
fn width_thresholds_in_points_and_inches_are_sampled() {
    let p = run(
        &[(Some(1), "div", "x")],
        FONT,
        &[".x { display: block } @media (min-width: 600pt) { .x { display: none } }"],
    );
    verified(&p);
    assert!(
        p.report.check.widths.iter().any(|w| *w < 800),
        "{:?}",
        p.report.check.widths
    );
    assert!(
        p.classes[&2].contains("min-[800px]:hidden"),
        "{}",
        p.classes[&2]
    );
}

#[test]
fn dropped_undecidable_properties_and_has_states_are_not_reported_as_verified() {
    let p = run(
        &[(Some(1), "div", "x"), (Some(1), "div", "card")],
        FONT,
        &[
            "body { container-type: size }",
            ".x { display: grid; color: red } @container (min-height: 400px) { .x { display: none } }",
            ".card:has(a:hover) { color: blue }",
        ],
    );
    assert_eq!(p.report.status, "static_check_incomplete");
    assert!(
        p.report
            .untranslated
            .undecidable_properties
            .contains_key("display")
    );
    assert!(
        p.report
            .untranslated
            .state_rules_on_ancestors_or_pseudo_elements
            >= 1,
        "{:?}",
        p.report.untranslated
    );
}

/// Nothing tells how high a container is, so when a query on that holds is not known. The value without it stays, and where the
/// element has the value of the query in the capture, that one is written (`hidden @md:flex`). So
/// is a size the query gave to a box that has none without it, captured as a length.
#[test]
fn an_undecidable_rule_does_not_take_the_decided_value_away() {
    let rules = &[
        "body { container-type: size }",
        ".x { display: none; padding: 4px; height: 80px; width: 0; grid-template-rows: 0fr }",
        "@container (min-height: 400px) { .x { display: grid; height: auto; width: 25%; grid-template-rows: 1fr } }",
    ];
    let with = |display, width, rows| {
        let computed = &[
            ("font-size", "16px"),
            ("display", display),
            ("height", "80px"),
            ("width", width),
            ("grid-template-rows", rows),
        ];
        run(&[(Some(1), "div", "x")], computed, rules)
    };
    let sorted = |p: &StylePlan| {
        let mut classes: Vec<&str> = p.classes[&2].split(' ').collect();
        classes.sort_unstable();
        classes.join(" ")
    };
    let closed = with("none", "0px", "0px");
    assert_eq!(sorted(&closed), "grid-rows-[0fr] h-20 hidden p-1 w-0");
    let p = with("grid", "250px", "200px");
    assert_eq!(sorted(&p), "grid grid-rows-[1fr] h-20 p-1 w-1/4");
    let undecidable = &p.report.untranslated.undecidable_properties;
    assert_eq!(undecidable["display"], 1);
    assert_eq!(p.report.status, "static_check_incomplete");
}

#[test]
fn numbered_recipe_names_avoid_tailwind_utilities() {
    if tailwind::locate().is_none() || !tailwind::bun_available() {
        eprintln!("skipped: no Tailwind package");
        return;
    }
    // Three different style groups on the class `order`: the numbered fallback `order-2` is a
    // Tailwind utility (`order: 2`) and must be skipped.
    let p = run(
        &[
            (Some(1), "div", "order"),
            (Some(1), "div", "order"),
            (Some(1), "span", "order"),
            (Some(1), "span", "order"),
            (Some(1), "p", "order"),
            (Some(1), "p", "order"),
        ],
        FONT,
        &[
            "div.order { color: red; padding: 4px; display: block }",
            "span.order { color: blue; padding: 4px; display: block }",
            "p.order { color: green; padding: 4px; display: block }",
        ],
    );
    verified(&p);
    for name in p.classes.values() {
        assert!(!name.contains("order-2"), "{name}");
    }

    // Tailwind makes something of every number after `col-`, not only of the first few.
    let tags = [
        "div", "p", "ul", "ol", "li", "dl", "dt", "dd", "pre", "em", "strong", "code", "b", "i",
    ];
    let of_row = |tag: &'static str| (Some(2), tag, "col");
    let mut nodes = vec![(Some(1), "div", "row")];
    nodes.extend(tags.iter().flat_map(|tag| [of_row(tag), of_row(tag)]));
    let rules: Vec<String> = (tags.iter().enumerate())
        .map(|(n, tag)| format!("{tag}.col {{ width: {n}px; padding: 4px; color: red }}"))
        .collect();
    let rules: Vec<&str> = rules.iter().map(String::as_str).collect();
    let p = run(&nodes, FONT, &rules);
    verified(&p);
    let names: Vec<&str> = (p.classes.values())
        .flat_map(|c| c.split_whitespace())
        .filter(|c| c.contains("col"))
        .collect();
    assert_eq!(names.len(), 2 * tags.len(), "{names:?}");
    for name in names {
        let number = name.strip_prefix("col-").map(str::parse::<u32>);
        assert!(!matches!(number, Some(Ok(_))), "{name}");
    }
}

#[test]
fn script_revealed_elements_are_written_in_their_end_state() {
    // The stylesheet hides the element (`opacity: 0; translate: 0 12px`); the capture, taken after
    // the original's script revealed it, computed opacity 1 and no translate.
    let p = run(
        &[(Some(1), "p", "reveal"), (Some(1), "p", "still-hidden")],
        &[
            ("font-size", "16px"),
            ("opacity", "1"),
            ("translate", "none"),
            ("visibility", "visible"),
        ],
        &[
            ".reveal { opacity: 0; translate: 0 12px; visibility: hidden; transition: opacity .2s }",
            ".still-hidden { color: red }",
        ],
    );
    verified(&p);
    let all = format!("{} {}", p.classes[&2], p.files["src/styles/recipes.css"]);
    assert!(
        !all.contains("opacity-0") && !all.contains("opacity:0") && !all.contains("opacity: 0"),
        "{all}"
    );
    assert!(!all.contains("translate"), "{all}");
    assert!(
        all.contains("visibility:visible") || all.contains("visible"),
        "{all}"
    );
    assert!(
        all.contains("transition"),
        "the animation/transition declarations are kept: {all}"
    );
    assert_eq!(p.report.untranslated.settled_from_computed["opacity"], 1);
    assert!(p.files["styles.report.md"].contains("End states written"));
}

#[test]
fn reduced_motion_overrides_become_motion_reduce_variants() {
    let p = run(
        &[(Some(1), "div", "card"), (Some(1), "div", "plain")],
        &[
            ("font-size", "16px"),
            ("transition-duration", "0.15s"),
            ("animation-name", "enter"),
        ],
        &[
            "@keyframes enter { from { opacity: 0 } to { opacity: 1 } }",
            ".card { transition: opacity 0.15s; animation: enter 0.3s both }",
            "@media (prefers-reduced-motion: reduce) { .card { transition-duration: 1e-05s; animation-duration: 1e-05s } }",
            "@media (prefers-reduced-motion: no-preference) { .plain { animation: enter 1s linear 1 } }",
            ".plain { color: red }",
        ],
    );
    verified(&p);
    let all = format!(
        "{} {} {}",
        p.classes[&2], p.classes[&3], p.files["src/styles/recipes.css"]
    );
    assert!(
        all.contains("motion-reduce:") || all.contains("prefers-reduced-motion: reduce"),
        "{all}"
    );
    assert!(all.contains("0.00001s"), "{all}");
    assert!(p.files["src/styles/at-rules.css"].contains("@keyframes enter"));
    assert!(
        p.report.check.states.iter().any(|s| s == "motion-reduce"),
        "{:?}",
        p.report.check.states
    );
    assert!(
        !p.report
            .untranslated
            .never_applicable_conditions
            .keys()
            .any(|k| k.contains("reduced-motion")),
        "{:?}",
        p.report.untranslated.never_applicable_conditions
    );
}

type NodeList<'a> = &'a [(Option<usize>, &'a str, &'a str)];

/// Captured viewports of one page: `(width, nodes)`; the widest is the primary.
fn translate_views(views: &[(u32, NodeList)], rules: &[&str]) -> StylePlan {
    let dir = tempfile::tempdir().unwrap();
    let pages = dir.path().join("reconstruction").join("pages");
    std::fs::create_dir_all(&pages).unwrap();
    let mut widest = String::new();
    let mut widest_w = 0;
    for (width, nodes) in views {
        let nodes: Vec<serde_json::Value> = nodes
            .iter()
            .map(|(parent, tag, class)| {
                json!({"parent": parent, "kind": "element", "tag": tag,
                       "attributes": [{"name": "class", "value": class}], "style": 0, "pseudo": {}})
            })
            .collect();
        let page = json!({
            "url": "https://t.test/", "viewport": {"width": width, "height": 800}, "color_scheme": "dark",
            "nodes": nodes,
            "styles": {"strings": ["font-size", "16px"], "maps": [[[0, 1]]]},
            "stylesheets": [{"href": null, "rules": rules}],
        });
        let name = format!("page-00000-{width}x800.json");
        std::fs::write(pages.join(&name), page.to_string()).unwrap();
        if *width > widest_w {
            widest_w = *width;
            widest = name;
        }
    }
    translate(
        dir.path(),
        &Path::new("reconstruction/pages").join(widest),
        &StyleOptions::standard(),
    )
    .unwrap()
}

/// Two captured viewports of one page: `(width, class of the card)`.
fn translate_viewports(views: &[(u32, &str)], rules: &[&str]) -> StylePlan {
    type Owned<'a> = Vec<(u32, Vec<(Option<usize>, &'a str, &'a str)>)>;
    let owned: Owned = views
        .iter()
        .map(|(w, c)| {
            (
                *w,
                vec![
                    (None, "html", ""),
                    (Some(0), "body", ""),
                    (Some(1), "div", *c),
                ],
            )
        })
        .collect();
    let refs: Vec<(u32, NodeList)> = owned.iter().map(|(w, n)| (*w, n.as_slice())).collect();
    translate_views(&refs, rules)
}

#[test]
fn a_narrower_captured_viewport_overrides_its_width_interval() {
    // At 375 a script had added `card--compact`; at 1440 it had not.
    let p = translate_viewports(
        &[(1440, "card"), (375, "card card--compact")],
        &[
            ".card { font-size: 16px; color: red }",
            ".card--compact { font-size: 10px }",
            "@media (min-width: 600px) { .card { margin-top: 1px } }",
        ],
    );
    verified(&p);
    let o = &p.report.untranslated.viewport_overlays;
    assert_eq!(o.len(), 1, "{o:?}");
    assert!(
        o[0].skipped.is_none() && o[0].aligned_elements >= 3,
        "{o:?}"
    );
    assert_eq!(o[0].overridden["font-size"], 1, "{o:?}");
    assert!(p.report.check.overlay_compared > 0);
    let classes = &p.classes[&2];
    let css = &p.files["src/styles/recipes.css"];
    let all = format!("{classes} {css}");
    assert!(all.contains("10px") && all.contains("16px"), "{all}");
    assert!(
        all.contains("min-[600px]") || all.contains("width >= 600px"),
        "{all}"
    );
    assert!(p.files["styles.report.md"].contains("Viewport 375x800"));
}

#[test]
fn a_viewport_in_the_same_width_interval_is_not_used() {
    let p = translate_viewports(
        &[(1440, "card"), (1200, "card card--compact")],
        &[
            ".card { font-size: 16px }",
            ".card--compact { font-size: 10px }",
            "@media (min-width: 600px) { .card { margin-top: 1px } }",
        ],
    );
    verified(&p);
    let o = &p.report.untranslated.viewport_overlays;
    assert!(o[0].skipped.is_some(), "{o:?}");
    assert!(!p.classes[&2].contains("10px"));
}

#[test]
fn a_universal_reduced_motion_reset_is_proven() {
    let p = run(
        &[(Some(1), "div", "card")],
        FONT,
        &[
            ".card { transition: opacity 0.15s }",
            "@media (prefers-reduced-motion: reduce) { *, ::before, ::after { animation-duration: 0.01ms !important; transition-duration: 0.01ms !important } }",
        ],
    );
    verified(&p);
    // Once, for every element, and not among the classes of any.
    let base = &p.files["src/styles/base.css"];
    assert!(
        base.contains("@media (prefers-reduced-motion: reduce)"),
        "{base}"
    );
    assert!(
        base.contains("animation-duration: 0.01ms !important"),
        "{base}"
    );
    assert_eq!(p.classes[&0], "");
    assert!(
        !p.classes[&2].contains("motion-reduce:"),
        "{}",
        p.classes[&2]
    );
}

#[test]
fn rules_for_kinds_of_elements_are_written_once_and_classes_say_what_differs() {
    let p = run(
        &[
            (Some(1), "a", ""),
            (Some(1), "a", "quiet"),
            (Some(1), "p", "note"),
        ],
        FONT,
        &[
            "@layer reset, site;",
            "@layer site { a { color: red } }",
            "@layer reset { a, p { color: blue; margin: 0 } }",
            "@media (min-width: 600px) { a:hover { opacity: 0.5 } }",
            ".quiet { color: green }",
            ".note a { color: gray }",
        ],
    );
    verified(&p);
    let base = &p.files["src/styles/base.css"];
    // In the order of the site's layers, whatever the order of the source.
    let (reset, site) = (base.find("blue").unwrap(), base.find("red").unwrap());
    assert!(reset < site, "{base}");
    assert!(base.contains("a,\n  p {"), "{base}");
    assert!(base.contains("@media (min-width: 600px)"), "{base}");
    assert!(!base.contains("gray") && !base.contains("green"), "{base}");
    assert_eq!(p.classes[&2], "");
    assert!(
        p.classes[&3].contains("green") && p.classes[&3].split(' ').count() == 1,
        "{}",
        p.classes[&3]
    );
    assert_eq!(p.classes[&4], "");
}

#[test]
fn an_important_general_rule_stays_with_the_elements_when_another_one_beats_it() {
    let p = run(
        &[(Some(1), "a", ""), (Some(1), "a", "loud")],
        FONT,
        &[
            "a { color: red !important; opacity: 0.5 !important }",
            ".loud { color: green !important }",
        ],
    );
    verified(&p);
    let base = &p.files["src/styles/base.css"];
    assert!(base.contains("opacity: 0.5 !important"), "{base}");
    assert!(!base.contains("red"), "{base}");
    assert!(p.classes[&2].contains("red"), "{}", p.classes[&2]);
    assert!(p.classes[&3].contains("green"), "{}", p.classes[&3]);
}

#[test]
fn a_class_takes_back_what_the_base_layer_gives() {
    let p = run(
        &[(Some(1), "a", "plain"), (Some(1), "a", "")],
        FONT,
        &[
            "a { color: red; padding: 4px }",
            ".plain { all: revert; margin: 1px }",
        ],
    );
    verified(&p);
    let own = format!("{} {}", p.classes[&2], p.files["src/styles/recipes.css"]);
    assert!(own.contains("revert"), "{own}");
    assert_eq!(p.classes[&3], "");
}

#[test]
fn reduced_motion_and_viewport_overlays_work_together() {
    let p = translate_viewports(
        &[(1440, "card"), (375, "card card--compact")],
        &[
            ".card { font-size: 16px; transition: opacity 0.2s }",
            ".card--compact { font-size: 10px }",
            "@media (min-width: 600px) { .card { margin-top: 1px } }",
            "@media (prefers-reduced-motion: reduce) { *, ::before, ::after { transition-duration: 0.01ms !important } }",
        ],
    );
    verified(&p);
    assert!(p.report.check.overlay_compared > 0);
}

// ----- regressions from the third adversarial review -----------------------------------------

#[test]
fn identity_at_rest_because_of_a_variable_is_not_a_reveal() {
    let p = run(
        &[(Some(1), "div", "card")],
        &[
            ("font-size", "16px"),
            ("transform", "matrix(1, 0, 0, 1, 0, 0)"),
        ],
        &[
            ".card { transform: translateY(var(--y, 0px)) }",
            ".card:hover { --y: -4px }",
            "@media (max-width: 599px) { .card { --y: 10px } }",
        ],
    );
    verified(&p);
    let all = format!("{} {}", p.classes[&2], p.files["src/styles/recipes.css"]);
    assert!(
        !all.contains("transform:none") && !all.contains("transform: none"),
        "{all}"
    );
    assert!(all.contains("-4px") && all.contains("10px"), "{all}");
    assert!(p.report.untranslated.settled_from_computed.is_empty());
}

#[test]
fn overlay_states_come_from_the_other_captures_own_cascade() {
    // At 375 the link also has `--dim`; `.nav-link:hover` still wins there (higher specificity).
    let p = translate_viewports(
        &[(1440, "nav-link"), (375, "nav-link nav-link--dim")],
        &[
            ".nav-link { opacity: 1 }",
            ".nav-link--dim { opacity: 0.6 }",
            ".nav-link:hover { opacity: 1 }",
            "@media (min-width: 600px) { .nav-link { margin-top: 1px } }",
        ],
    );
    verified(&p);
    let all = format!("{} {}", p.classes[&2], p.files["src/styles/recipes.css"]);
    assert!(all.contains("0.6") || all.contains("opacity-60"), "{all}");
    assert!(all.contains("hover"), "{all}");
}

#[test]
fn reduced_motion_rules_bounded_by_width_are_not_deduplicated_away() {
    let p = run(
        &[(Some(1), "div", "hero")],
        FONT,
        &[
            ".hero { animation: rise 1s both }",
            "@media (prefers-reduced-motion: reduce) and (min-width: 800px) { .hero { animation: none } }",
        ],
    );
    verified(&p);
    let all = format!("{} {}", p.classes[&2], p.files["src/styles/recipes.css"]);
    assert!(
        all.contains("motion-reduce") || all.contains("prefers-reduced-motion"),
        "{all}"
    );
}

#[test]
fn motion_reduce_is_restated_where_a_wider_plain_utility_would_beat_it() {
    let p = run(
        &[(Some(1), "div", "hero")],
        FONT,
        &[
            ".hero { opacity: 0.5 }",
            "@media (min-width: 768px) { .hero { opacity: 0.7 } }",
            "@media (prefers-reduced-motion: reduce) { .hero { opacity: 1 } }",
        ],
    );
    verified(&p);
    let all = format!("{} {}", p.classes[&2], p.files["src/styles/recipes.css"]);
    assert!(all.contains("min-[768px]:motion-reduce:"), "{all}");
}

#[test]
fn a_shorthand_at_another_width_takes_its_longhand_away() {
    let p = run(
        &[(Some(1), "div", "x")],
        FONT,
        &[
            ".x { background: url(a.png) }",
            ".x { background-color: red }",
            "@media (min-width: 768px) { .x { background: url(a.png) } }",
        ],
    );
    verified(&p);
    let classes = &p.classes[&2];
    // The shorthand takes the color away again.
    assert!(classes.contains("bg-[red]"), "{classes}");
    assert!(classes.contains("min-[768px]:bg-transparent"), "{classes}");
    assert_eq!(classes.matches("url(a.png)").count(), 1, "{classes}");
}

#[test]
fn siblings_that_one_capture_has_fewer_of_show_as_it_has_them() {
    let three: NodeList = &[
        (None, "html", ""),
        (Some(0), "body", ""),
        (Some(1), "ul", ""),
        (Some(2), "li", "slide"),
        (Some(2), "li", "slide"),
        (Some(2), "li", "slide"),
    ];
    let two: NodeList = &[
        (None, "html", ""),
        (Some(0), "body", ""),
        (Some(1), "ul", ""),
        (Some(2), "li", "slide slide--b"),
        (Some(2), "li", "slide"),
    ];
    let css = [
        ".slide { color: red } .slide--b { color: blue }",
        "@media (min-width: 600px) { .slide { margin-top: 1px } }",
    ];
    let p = translate_views(&[(1440, three), (375, two)], &css);
    verified(&p);
    // The narrow page is a blue slide and a red one, and no third.
    let has = |node: usize, part: &str| p.classes[&node].contains(part);
    assert!(has(3, "blue") && !has(4, "blue") && !has(5, "blue"));
    assert!(!has(3, "hidden") && !has(4, "hidden") && has(5, "hidden"));

    // Which of three slides the two of a page are nobody can say.
    let p = translate_views(&[(1440, two), (375, three)], &css);
    verified(&p);
    let o = &p.report.untranslated.viewport_overlays;
    assert!(o[0].aligned_elements <= 3, "{o:?}");
    assert!(!p.classes[&4].contains("blue"), "{}", p.classes[&4]);
}

#[test]
fn reduced_motion_combined_with_a_state_is_reported_as_a_gap() {
    let p = run(
        &[(Some(1), "button", "btn")],
        FONT,
        &["@media (prefers-reduced-motion: no-preference) { .btn:hover { scale: 1.05 } }"],
    );
    assert_eq!(p.report.untranslated.reduced_motion_with_state, 1);
    assert!(p.files["styles.report.md"].contains("combine a state"));
}

// ----- reveal end states (Garden: hero nav, story copy, footer items hidden until a script ran) -----

/// One page with nodes `(parent, tag, [(attr, value)])`, a shared computed style and extra page keys.
type RawNode<'a> = (Option<usize>, &'a str, Vec<(&'a str, &'a str)>);

fn translate_raw(
    nodes: &[RawNode],
    computed: &[(&str, &str)],
    rules: &[&str],
    extra: serde_json::Value,
) -> StylePlan {
    try_translate_raw(nodes, computed, rules, extra).unwrap()
}

fn try_translate_raw(
    nodes: &[RawNode],
    computed: &[(&str, &str)],
    rules: &[&str],
    extra: serde_json::Value,
) -> anyhow::Result<StylePlan> {
    let dir = tempfile::tempdir().unwrap();
    let pages = dir.path().join("reconstruction").join("pages");
    std::fs::create_dir_all(&pages).unwrap();
    let mut strings: Vec<String> = Vec::new();
    let mut map: Vec<[usize; 2]> = Vec::new();
    for (k, v) in computed {
        strings.push((*k).to_string());
        strings.push((*v).to_string());
        map.push([strings.len() - 2, strings.len() - 1]);
    }
    // An attribute `#text` gives the element a text child (added after all elements).
    let mut texts: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = nodes
        .iter()
        .enumerate()
        .map(|(i, (parent, tag, attrs))| {
            if let Some((_, t)) = attrs.iter().find(|(k, _)| *k == "#text") {
                texts.push(json!({"parent": i, "kind": "text", "value": t}));
            }
            let attrs: Vec<serde_json::Value> = attrs
                .iter()
                .filter(|(k, _)| *k != "#text")
                .map(|(k, v)| json!({"name": k, "value": v}))
                .collect();
            json!({"parent": parent, "kind": "element", "tag": tag, "attributes": attrs, "style": 0, "pseudo": {}})
        })
        .collect();
    nodes.extend(texts);
    if let Some(scrolled) = extra.get("__scrolled") {
        let dir = dir.path().join("reconstruction").join("scrolled");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("page-00000-1000x800.json"), scrolled.to_string()).unwrap();
    }
    let mut page = json!({
        "url": "https://t.test/", "viewport": {"width": 1000, "height": 800}, "color_scheme": "dark",
        "nodes": nodes,
        "styles": {"strings": strings, "maps": [map]},
        "stylesheets": [{"href": null, "rules": rules}],
    });
    if let (Some(p), Some(e)) = (page.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            if !k.starts_with("__") {
                p.insert(k.clone(), v.clone());
            }
        }
    }
    std::fs::write(pages.join("page-00000-1000x800.json"), page.to_string()).unwrap();
    // `__other: [width, scrolled]`: the same page also captured at a narrower `width`, with its
    // own scrolled-state file.
    if let Some(o) = extra.get("__other") {
        page["viewport"]["width"] = o[0].clone();
        let name = format!("page-00000-{}x800.json", o[0]);
        std::fs::write(pages.join(&name), page.to_string()).unwrap();
        let dir = dir.path().join("reconstruction").join("scrolled");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), o[1].to_string()).unwrap();
    }
    translate(
        dir.path(),
        Path::new("reconstruction/pages/page-00000-1000x800.json"),
        &StyleOptions::standard(),
    )
}

fn emitted(p: &StylePlan, node: usize) -> String {
    format!("{} {}", p.classes[&node], p.files["src/styles/recipes.css"])
}

/// The browser makes these without `content`, and the capture has no styles of them. They are
/// written for the elements that have them.
#[test]
fn what_the_browser_itself_draws_around_an_element_is_translated() {
    let nodes: Vec<RawNode> = vec![
        (None, "html", vec![]),
        (Some(0), "body", vec![]),
        (Some(1), "dialog", vec![("class", "box")]),
        (
            Some(1),
            "input",
            vec![("class", "box"), ("placeholder", "Email")],
        ),
        (Some(1), "summary", vec![("class", "box")]),
        (Some(1), "div", vec![("class", "box")]),
    ];
    let p = translate_raw(
        &nodes,
        FONT,
        &[
            ".box::backdrop { background-color: gray }",
            ".box::placeholder { color: silver }",
            ".box::marker { content: \"\" }",
            ".box::selection { color: red }",
        ],
        json!({}),
    );
    verified(&p);
    let css = &p.files["src/styles/recipes.css"];
    assert_eq!(p.classes[&2], "backdrop:bg-[gray]");
    assert_eq!(p.classes[&3], "placeholder:text-[silver]");
    // Tailwind's `marker:` is for the elements inside as well.
    let hook = format!(".{}::marker {{", p.classes[&4]);
    assert!(css.contains(&hook), "no `{hook}` in {css}");
    assert_eq!(p.classes[&5], "");
    assert_eq!(css.matches("::").count(), 1, "{css}");
    let left = &p.report.untranslated.other_pseudo_element_examples;
    assert_eq!(left, &[".box::selection"]);
}

#[test]
fn elements_the_capture_lists_with_an_animation_keep_their_end_state() {
    // Computed opacity 1 is the end value of the hero's entrance animation (`animation_states`).
    let p = translate_raw(
        &[
            (None, "html", vec![("class", "")]),
            (Some(0), "body", vec![("class", "")]),
            (Some(1), "nav", vec![("class", "hero-nav")]),
        ],
        &[("font-size", "16px"), ("opacity", "1")],
        &[".hero-nav { opacity: 0; will-change: opacity }"],
        json!({"animation_states": {"2": {"opacity": "1"}}}),
    );
    verified(&p);
    let all = emitted(&p, 2);
    assert!(
        !all.contains("opacity-0") && !all.contains("opacity:0"),
        "{all}"
    );
}

#[test]
fn once_only_reveals_are_shown_but_toggles_panels_and_click_targets_are_not() {
    let a = |k: &'static str, v: &'static str| (k, v);
    let p = translate_raw(
        &[
            (None, "html", vec![a("class", "")]),
            (Some(0), "body", vec![a("class", "")]),
            // 2: named reveal; 3: has a `.is-revealed` rule that clears the offset.
            (
                Some(1),
                "p",
                vec![a("class", "story"), a("data-story-reveal", "")],
            ),
            (Some(1), "li", vec![a("class", "item")]),
            // 4/5: shown by the hover of an ANCESTOR; 6: visibility panel; 7: pointer-less popup.
            (Some(1), "div", vec![a("class", "cta")]),
            (Some(4), "span", vec![a("class", "arrow")]),
            (Some(1), "div", vec![a("class", "panel")]),
            (Some(1), "div", vec![a("class", "popup")]),
            // 8: class-toggled slide; 9: click-target select; 10: named, centered with a translate.
            (Some(1), "div", vec![a("class", "slide")]),
            (
                Some(1),
                "select",
                vec![a("class", "appearance-none overlay")],
            ),
            (Some(1), "div", vec![a("class", "fade-in centered")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("translate", "-50% -50%"),
            ("transition-property", "all"),
        ],
        &[
            "[data-story-reveal] { opacity: 0; transition: opacity .2s }",
            ".item { opacity: 0; translate: 0 12px } .item.is-revealed { opacity: 1; translate: none }",
            ".arrow { opacity: 0; translate: .5px .5px; transition: opacity .2s }",
            "@media (hover: hover) { .cta:hover .arrow { opacity: 1 } }",
            ".panel { opacity: 0; visibility: hidden; transition: opacity .2s }",
            ".popup { opacity: 0; pointer-events: none; translate: 0 8px }",
            ".slide { opacity: 0; translate: 30px 0 } .slide.is-active { opacity: 1; translate: none }",
            ".overlay { opacity: 0; appearance: none }",
            ".centered { opacity: 0; translate: -50% -50% }",
        ],
        json!({}),
    );
    let s = &p.report.untranslated;
    assert_eq!(s.reveal_pre_state_elements, 3, "{s:?}");
    let shown = |node: usize| !p.classes[&node].contains("opacity-0");
    for node in [2, 3, 10] {
        assert!(shown(node), "{node}: {}", p.classes[&node]);
    }
    for node in [5, 6, 7, 8, 9] {
        assert!(
            !shown(node),
            "{node} must stay hidden: {}",
            p.classes[&node]
        );
    }
    // The reveal rule's own end value clears the offset; a named fade-in with no end value keeps its centering.
    assert!(!p.classes[&3].contains("translate"), "{}", p.classes[&3]);
    assert!(p.classes[&10].contains("-50%"), "{}", p.classes[&10]);
}

#[test]
fn text_visibility_is_counted_with_inherited_visibility_and_opacity() {
    let a = |k: &'static str, v: &'static str| (k, v);
    let p = translate_raw(
        &[
            (None, "html", vec![a("class", "")]),
            (Some(0), "body", vec![a("class", "")]),
            (Some(1), "p", vec![a("class", "shown"), a("#text", "shown")]),
            (Some(1), "p", vec![a("class", "faded"), a("#text", "faded")]),
            (Some(1), "div", vec![a("class", "panel")]),
            (
                Some(4),
                "p",
                vec![a("class", "inside"), a("#text", "inside")],
            ),
            (Some(4), "p", vec![a("class", "back"), a("#text", "back")]),
            (Some(1), "p", vec![a("class", "gone"), a("#text", "gone")]),
            (Some(1), "p", vec![a("class", "blank"), a("#text", "  ")]),
        ],
        &[("font-size", "16px")],
        &[
            ".faded { opacity: 0 } .panel { visibility: hidden } .gone { display: none }",
            ".back { visibility: visible }",
        ],
        json!({}),
    );
    let t = &p.report.untranslated.text_visibility;
    // shown + back (explicit `visibility: visible` inside a hidden panel) are visible; whitespace-only text is not text.
    assert_eq!(
        (
            t.text_elements,
            t.visible,
            t.hidden_by_opacity,
            t.hidden_by_visibility,
            t.hidden_by_display
        ),
        (5, 2, 1, 1, 1),
        "{t:?}"
    );
}

/// The Garden capture of the main checkout (`.mochi/try/garden`; set `MOCHI_GARDEN_CAPTURE` to
/// point elsewhere, and `MOCHI_REQUIRE_GARDEN=1` to fail instead of skip when it is missing): the
/// home page's fade-in copy is shown, while hover toggles and visibility panels stay hidden.
#[test]
fn garden_home_reveals_its_fades_when_the_capture_is_available() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let capture = std::env::var_os("MOCHI_GARDEN_CAPTURE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join(".mochi/try/garden"));
    let page = Path::new("reconstruction/pages/page-00000-1440x900.json");
    if !capture.join(page).is_file() {
        assert!(
            std::env::var_os("MOCHI_REQUIRE_GARDEN").is_none(),
            "no Garden capture at {}",
            capture.display()
        );
        eprintln!("skipped: no Garden capture at {}", capture.display());
        return;
    }
    let p = translate(&capture, page, &StyleOptions::standard()).unwrap();
    let t = &p.report.untranslated.text_visibility;
    eprintln!("{t:?}");
    assert!(t.text_elements > 100, "{t:?}");
    assert!(t.visible >= 25, "{t:?}");
    assert!(t.hidden_by_opacity <= 3, "{t:?}");
    let u = &p.report.untranslated;
    assert!((20..=40).contains(&u.reveal_pre_state_elements), "{u:?}");
    // The scrolled-state files: at 1440 almost nothing is shown at the end of the scroll (the
    // story fades out behind the visitor); the 768 and 375 captures' files carry the reveals.
    eprintln!(
        "scrolled: end state {}, stale {}, unmatched {}",
        u.scrolled_end_state_elements, u.scrolled_stale_properties, u.scrolled_unmatched_entries
    );
    assert!(
        (600..=760).contains(&u.scrolled_end_state_elements),
        "{u:?}"
    );
    assert_eq!(u.scrolled_stale_properties, 0, "{u:?}");
    assert_eq!(u.scrolled_unmatched_entries, 0, "{u:?}");
    assert_eq!(p.report.check.different, 0, "{:?}", p.report.check.samples);
    // Known toggles stay hidden: the CTA arrows shown by an ancestor's hover.
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(capture.join(page)).unwrap()).unwrap();
    let mut checked = 0;
    for (i, n) in raw["nodes"].as_array().unwrap().iter().enumerate() {
        let class = n["attributes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["name"] == "class")
            .and_then(|a| a["value"].as_str())
            .unwrap_or("");
        if class
            .split_whitespace()
            .any(|c| c == "ig-interaction-cta__arrow--on")
            && let Some(classes) = p.classes.get(&i)
        {
            checked += 1;
            let all = emitted(&p, i);
            assert!(!classes.contains("opacity-100"), "{i}: {all}");
        }
    }
    eprintln!("{checked} hover-arrow elements checked");
}

#[test]
fn reveal_rules_apply_only_where_their_whole_selector_could_match() {
    let a = |k: &'static str, v: &'static str| (k, v);
    let p = translate_raw(
        &[
            (None, "html", vec![a("class", "")]),
            (Some(0), "body", vec![a("class", "")]),
            (Some(1), "ul", vec![a("class", "logos")]),
            (Some(2), "li", vec![a("class", "logo")]),
            (Some(1), "ul", vec![a("class", "carousel")]),
            (Some(4), "li", vec![a("class", "logo")]),
            (Some(1), "div", vec![a("class", "share-menu")]),
            (Some(1), "button", vec![a("class", "btn")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("translate", "0px 12px"),
        ],
        &[
            ".logo { opacity: 0; translate: 0 12px }",
            ".logos.is-revealed .logo { opacity: 1; translate: 0px }",
            ".carousel .logo:not(.is-hidden) { opacity: 1 }",
            ".share-menu { opacity: 0 } .share-menu.is-visible { opacity: 1 }",
            "button:disabled { opacity: .5 } [data-state=open] { opacity: 1 }",
            ".btn { opacity: 0 }",
        ],
        json!({}),
    );
    let shown = |n: usize| !p.classes[&n].contains("opacity-0");
    // Only the logo under `.logos` is a once-only reveal, with the rule's own end value.
    assert!(shown(3), "{}", p.classes[&3]);
    assert!(
        p.classes[&3].contains("translate:0px") || p.classes[&3].contains("translate-0"),
        "{}",
        p.classes[&3]
    );
    assert!(
        !shown(5),
        "carousel logo must stay hidden: {}",
        p.classes[&5]
    );
    assert!(
        !shown(6),
        "an `.is-visible` popover has no reveal evidence: {}",
        p.classes[&6]
    );
    assert!(!shown(7), "{}", p.classes[&7]);
}

// ----- Sourcery review of PR #12: each of these failed before its fix --------------------------

/// Is it seen in the base state (`motion-reduce:` and `hover:` do not count)?
fn opacity_shown(p: &StylePlan, node: usize) -> bool {
    p.classes[&node]
        .split_whitespace()
        .all(|c| !c.starts_with("opacity-"))
}

fn reveal_page(
    nodes: &[RawNode],
    computed: &[(&str, &str)],
    rules: &[&str],
    extra: serde_json::Value,
) -> StylePlan {
    translate_raw(nodes, computed, rules, extra)
}

const A: fn(&'static str, &'static str) -> (&'static str, &'static str) = |k, v| (k, v);

#[test]
fn the_reveal_end_value_comes_from_the_cascade_winner_not_the_last_rule_scanned() {
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "story")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("translate", "0px 12px"),
        ],
        &[
            ".story { opacity: 0; translate: 0 12px }",
            // higher specificity, earlier in the source: it wins
            ".story.is-revealed.is-revealed { opacity: 1; translate: none }",
            ".story.is-revealed { opacity: 1; translate: 5px }",
        ],
        json!({}),
    );
    assert!(opacity_shown(&p, 2), "{}", p.classes[&2]);
    let c = &p.classes[&2];
    assert!(!c.contains("translate"), "{c}");
}

#[test]
fn structural_pseudo_classes_of_a_reveal_rule_are_kept_when_matching() {
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "ul", vec![A("class", "")]),
            (Some(2), "li", vec![A("class", "item")]),
            (Some(2), "li", vec![A("class", "item")]),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        &[".item { opacity: 0 } .item:first-child.is-revealed { opacity: 1 }"],
        json!({}),
    );
    assert!(opacity_shown(&p, 3), "{}", p.classes[&3]);
    assert!(
        !opacity_shown(&p, 4),
        "the second item is not :first-child: {}",
        p.classes[&4]
    );
}

#[test]
fn a_pseudo_only_final_compound_is_still_a_toggle_for_its_ancestors_descendants() {
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "div", vec![A("class", "menu")]),
            (
                Some(2),
                "span",
                vec![A("class", "item"), A("data-reveal", "")],
            ),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        &[".menu .item { opacity: 0 } .menu .is-open { opacity: 1 }"],
        json!({}),
    );
    assert!(!opacity_shown(&p, 3), "{}", p.classes[&3]);
}

#[test]
fn zero_spelled_as_a_percentage_or_with_a_decimal_is_still_zero() {
    for zero in ["0.0", "0%", ".0"] {
        let p = reveal_page(
            &[
                (None, "html", vec![A("class", "")]),
                (Some(0), "body", vec![A("class", "")]),
                (
                    Some(1),
                    "p",
                    vec![A("class", "story"), A("data-reveal", "")],
                ),
            ],
            &[("font-size", "16px"), ("opacity", "0")],
            &[&format!(".story {{ opacity: {zero} }}")],
            json!({}),
        );
        assert!(opacity_shown(&p, 2), "opacity: {zero}: {}", p.classes[&2]);
    }
}

#[test]
fn reduced_motion_is_evidence_only_when_it_disables_the_motion_the_element_has() {
    let make = |reduced: &str| {
        reveal_page(
            &[
                (None, "html", vec![A("class", "")]),
                (Some(0), "body", vec![A("class", "")]),
                (Some(1), "div", vec![A("class", "x")]),
            ],
            &[("font-size", "16px"), ("opacity", "0")],
            &[
                ".x { opacity: 0; transition: opacity .2s }",
                &format!(
                    "@media (prefers-reduced-motion: reduce) {{ .x {{ opacity: 1; {reduced} }} }}"
                ),
            ],
            json!({}),
        )
    };
    // The element only transitions; switching off an animation it does not have proves nothing.
    assert!(!opacity_shown(&make("animation: none"), 2));
    assert!(opacity_shown(&make("transition: none"), 2));
}

#[test]
fn an_element_with_a_listed_animation_captured_hidden_is_not_revealed() {
    let node = |extra: &str| {
        (
            Some(1),
            "div",
            vec![
                A("class", "x"),
                A("data-reveal", ""),
                A("data-t", Box::leak(extra.to_string().into_boxed_str())),
            ],
        )
    };
    let nodes = [
        (None, "html", vec![A("class", "")]),
        (Some(0), "body", vec![A("class", "")]),
        node(""),
    ];
    // Captured at opacity 0 while its animation is listed: it may not have finished.
    let hidden = translate_raw(
        &nodes,
        &[("font-size", "16px"), ("opacity", "0")],
        &[".x { opacity: 0 }"],
        json!({"animation_states": {"2": {"opacity": "0"}}}),
    );
    assert!(!opacity_shown(&hidden, 2), "{}", hidden.classes[&2]);
}

#[test]
fn a_reveal_is_applied_only_at_widths_where_its_rule_is_active() {
    // The reveal rule exists below 1100px only; the capture (1000px) sees it.
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "x")]),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        &[".x { opacity: 0 } @media (max-width: 1100px) { .x.is-revealed { opacity: 1 } }"],
        json!({}),
    );
    let c = &p.classes[&2];
    let css = &p.files["src/styles/recipes.css"];
    let all = format!("{c} {css}");
    assert!(opacity_shown(&p, 2), "{all}");
    assert!(
        all.contains("min-[1101px]:opacity-0")
            || all.contains("opacity: 0")
            || all.contains("opacity:0"),
        "wider widths stay hidden: {all}"
    );
}

#[test]
fn text_visibility_ignores_the_document_head_and_reads_opacity_expressions() {
    let p = translate_raw(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "head", vec![A("class", "")]),
            (Some(1), "title", vec![A("#text", "A page")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(3), "p", vec![A("class", "pct"), A("#text", "a")]),
            (Some(3), "p", vec![A("class", "expr"), A("#text", "b")]),
            (Some(3), "p", vec![A("class", "plain"), A("#text", "c")]),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        &[".pct { opacity: 0% } .expr { opacity: var(--fade) }"],
        json!({}),
    );
    let t = &p.report.untranslated.text_visibility;
    assert_eq!(
        (t.text_elements, t.visible, t.hidden_by_opacity),
        (3, 1, 2),
        "title text is not page text; `0%` and `var()` fall back to the captured opacity: {t:?}"
    );
}

#[test]
fn a_reveal_rule_that_only_reaches_descendants_is_not_evidence_for_each_of_them() {
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "div", vec![A("class", "cards")]),
            (Some(2), "span", vec![A("class", "badge")]),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        // `.cards .is-revealed` is about whatever in `.cards` gets the class, not about every badge.
        &[".cards .badge { opacity: 0 } .cards .is-revealed { opacity: 1 }"],
        json!({}),
    );
    assert!(!opacity_shown(&p, 3), "{}", p.classes[&3]);
}

#[test]
fn the_later_declaration_inside_one_reveal_rule_wins() {
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "x")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("translate", "0px 12px"),
        ],
        &[
            ".x { opacity: 0; translate: 0 12px } .x.is-revealed { opacity: 1; translate: 3px; translate: none }",
        ],
        json!({}),
    );
    let c = &p.classes[&2];
    assert!(opacity_shown(&p, 2), "{c}");
    assert!(!c.contains("translate"), "{c}");
}

#[test]
fn a_zero_opacity_rule_spelled_with_a_decimal_is_not_a_show_rule_and_short_durations_are_exact() {
    // `.x.is-open { opacity: 0.0 }` hides; it must not make `.x` an `other` toggle (so the reveal stays).
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "x"), A("data-reveal", "")]),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        &[".x { opacity: 0 } .x.is-open { opacity: 0.0 }"],
        json!({}),
    );
    assert!(opacity_shown(&p, 2), "{}", p.classes[&2]);
    // 0.05s is a visible fade, 0ms is not: only the latter counts as turning the motion off.
    let reduced = |duration: &str| {
        reveal_page(
            &[
                (None, "html", vec![A("class", "")]),
                (Some(0), "body", vec![A("class", "")]),
                (Some(1), "div", vec![A("class", "x")]),
            ],
            &[("font-size", "16px"), ("opacity", "0")],
            &[
                ".x { opacity: 0; transition: opacity .2s }",
                &format!(
                    "@media (prefers-reduced-motion: reduce) {{ .x {{ opacity: 1; transition: opacity {duration} }} }}"
                ),
            ],
            json!({}),
        )
    };
    assert!(opacity_shown(&reduced("0ms"), 2));
    assert!(!opacity_shown(&reduced("0.05s"), 2));
}

#[test]
fn the_measured_scrolled_state_is_written_for_what_it_shows_and_nothing_else() {
    let a = |k: &'static str, v: &'static str| (k, v);
    let p = translate_raw(
        &[
            (None, "html", vec![a("class", "")]),
            (Some(0), "body", vec![a("class", "")]),
            (Some(1), "div", vec![a("class", "card")]),
            (Some(1), "div", vec![a("class", "hero")]),
            (Some(1), "div", vec![a("class", "pulse")]),
            (Some(1), "div", vec![a("class", "stale")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("visibility", "hidden"),
            ("transform", "matrix(0.8, 0, 0, 0.8, 0, 0)"),
        ],
        &[".card, .hero, .pulse, .stale { opacity: 0; visibility: hidden; transform: scale(0.8) }"],
        json!({"__scrolled": {
        "version": 3, "viewport": "1000x800", "scroll_height": 3000, "elements": 4,
        "shown": ["0", "2", "3", "9"],
        "changed": [
            // shown after the scroll: opacity, visibility and the scale are all taken
            ["0", "div", "card", {
                "opacity": ["0", "1"], "visibility": ["hidden", "visible"],
                "transform": ["matrix(0.8, 0, 0, 0.8, 0, 0)", "matrix(1, 0, 0, 1, 0, 0)"]}],
            // hidden again at the end: not taken
            ["1", "div", "hero", {"opacity": ["0", "0"], "visibility": ["visible", "hidden"]}],
            // mid-animation value: not taken
            ["2", "div", "pulse", {"opacity": ["0", "0.43"]}],
            // the load value the collector saw is not the snapshot's: counted, not taken
            ["3", "div", "stale", {"opacity": ["0.5", "1"]}],
            // no such element
            ["9", "div", "ghost", {"opacity": ["0", "1"]}],
        ]}}),
    );
    let all = |n: usize| emitted(&p, n);
    let card = all(2);
    assert!(!card.contains("opacity"), "{card}");
    assert!(
        card.contains("visibility:visible") || card.contains("visible"),
        "{card}"
    );
    assert!(!card.contains("scale(0.8)"), "{card}");
    for n in [3, 4, 5] {
        let c = p.classes[&n].clone();
        assert!(
            c.contains("opacity-0") || c.contains("opacity:0"),
            "{n}: {c}"
        );
    }
    let u = &p.report.untranslated;
    assert_eq!(u.scrolled_end_state_elements, 1, "{u:?}");
    assert_eq!(u.scrolled_stale_properties, 1, "{u:?}");
    assert_eq!(u.scrolled_unmatched_entries, 1, "{u:?}");
}

#[test]
fn only_elements_shown_at_the_end_of_the_scroll_start_in_their_measured_state() {
    let a = |k: &'static str, v: &'static str| (k, v);
    let nodes = [
        (None, "html", vec![a("class", "")]),
        (Some(0), "body", vec![a("class", "")]),
        (Some(1), "div", vec![a("class", "row")]),
        (Some(1), "div", vec![a("class", "row")]),
        (Some(1), "div", vec![a("class", "pinned")]),
    ];
    let computed = [
        ("font-size", "16px"),
        ("opacity", "0"),
        ("visibility", "hidden"),
    ];
    let rules = [".row, .pinned { opacity: 0; visibility: hidden }"];
    let reveal = json!({"opacity": ["0", "1"], "visibility": ["hidden", "visible"]});
    let changed = json!([
        ["0", "div", "row", reveal],
        ["1", "div", "row", reveal],
        // revealed on the way, but in a pinned layer at the end: the file does not list it as shown
        ["2", "div", "pinned", reveal],
    ]);
    let p = translate_raw(
        &nodes,
        &computed,
        &rules,
        json!({"__scrolled": {
            "version": 3, "viewport": "1000x800", "scroll_height": 3000, "elements": 3,
            "changed": changed, "shown": ["0", "1"]}}),
    );
    for n in [2, 3] {
        let c = emitted(&p, n);
        assert!(!c.contains("opacity"), "{n}: {c}");
    }
    let c = p.classes[&4].clone();
    assert!(c.contains("opacity-0") || c.contains("opacity:0"), "{c}");
    let u = &p.report.untranslated;
    assert_eq!(u.scrolled_end_state_elements, 2, "{u:?}");
    assert_eq!(u.scrolled_unmatched_entries, 0, "{u:?}");
    // A file in another format version is refused, not half-read.
    let old = try_translate_raw(
        &nodes,
        &computed,
        &rules,
        json!({"__scrolled": {"version": 2, "elements": 3, "changed": changed,
            "defaults": {"opacity": ["0", "1"]}}}),
    );
    let message = format!("{:#}", old.err().expect("a version 2 file is refused"));
    assert!(message.contains("format version 2"), "{message}");
}

#[test]
fn a_measured_end_state_replaces_the_reveal_guess_for_the_same_property() {
    let a = |k: &'static str, v: &'static str| (k, v);
    let p = translate_raw(
        &[
            (None, "html", vec![a("class", "")]),
            (Some(0), "body", vec![a("class", "")]),
            (Some(1), "ul", vec![a("class", "logos")]),
            (Some(2), "li", vec![a("class", "logo")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("translate", "0px 12px"),
        ],
        &[
            ".logo { opacity: 0; translate: 0 12px }",
            ".logos.is-revealed .logo { opacity: 1; translate: 0px }",
        ],
        // The fade was measured; the offset was not, and is still revealed from the rule.
        json!({"__scrolled": {
            "version": 3, "viewport": "1000x800", "scroll_height": 3000, "elements": 2,
            "changed": [["0.0", "li", "logo", {"opacity": ["0", "1"]}]],
            "shown": ["0", "0.0"]}}),
    );
    let logo = &p.classes[&3];
    assert!(opacity_shown(&p, 3), "{logo}");
    assert!(
        logo.contains("translate:0px") || logo.contains("translate-0"),
        "{logo}"
    );
    let u = &p.report.untranslated;
    assert_eq!(u.scrolled_end_state_elements, 1, "{u:?}");
    assert_eq!(u.reveal_pre_state_elements, 1, "{u:?}");
    // Each property is written, and counted, once.
    assert_eq!(u.settled_from_computed.get("opacity"), Some(&1), "{u:?}");
    assert_eq!(u.settled_from_computed.get("translate"), Some(&1), "{u:?}");
    assert_eq!(p.report.check.different, 0, "{:?}", p.report.check.samples);
}

#[test]
fn a_measured_end_state_is_applied_only_at_widths_that_activate_the_captured_rules() {
    // The reveal rule exists below 1100px only; the capture (1000px) and the scroll measurement
    // see it. Wider, no rule shows the element, so it stays hidden there as on the page.
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "x")]),
        ],
        &[("font-size", "16px"), ("opacity", "0")],
        &[".x { opacity: 0 } @media (max-width: 1100px) { .x.is-revealed { opacity: 1 } }"],
        json!({"__scrolled": {
            "version": 3, "viewport": "1000x800", "scroll_height": 3000, "elements": 1,
            "changed": [["0", "p", "x", {"opacity": ["0", "1"]}]],
            "shown": ["0"]}}),
    );
    let c = &p.classes[&2];
    let has = |class: &str| c.split_whitespace().any(|x| x == class);
    assert!(opacity_shown(&p, 2), "{c}");
    assert!(
        has("min-[1101px]:opacity-0"),
        "wider widths stay hidden: {c}"
    );
    let u = &p.report.untranslated;
    assert_eq!(u.scrolled_end_state_elements, 1, "{u:?}");
    assert_eq!(u.settled_from_computed.get("opacity"), Some(&1), "{u:?}");
    assert_eq!(p.report.check.different, 0, "{:?}", p.report.check.samples);
    // Captured mid-fade (0.2 against the rule's 0): the load value is settled at every width and
    // the measured end replaces it at the captured one. The property is still counted once.
    let q = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "x")]),
        ],
        &[("font-size", "16px"), ("opacity", "0.2")],
        &[".x { opacity: 0 }"],
        json!({"__scrolled": {
            "version": 3, "viewport": "1000x800", "scroll_height": 3000, "elements": 1,
            "changed": [["0", "p", "x", {"opacity": ["0.2", "1"]}]],
            "shown": ["0"]}}),
    );
    assert!(opacity_shown(&q, 2), "{}", q.classes[&2]);
    let u = &q.report.untranslated;
    assert_eq!(u.settled_from_computed.get("opacity"), Some(&1), "{u:?}");
    assert_eq!(q.report.check.different, 0, "{:?}", q.report.check.samples);
}

// ----- Review rounds of the scrolled-state increment: each failed before its fix, except the
// identity-tolerance test, which pins existing behaviour -----------------------------------------

#[test]
fn a_measured_end_state_keeps_the_values_hover_declares() {
    // A card that reveals on scroll and dims or lifts on hover: the measured end replaces the
    // resting declaration only, never the one `:hover` declares.
    let p = reveal_page(
        &[
            (None, "html", vec![A("class", "")]),
            (Some(0), "body", vec![A("class", "")]),
            (Some(1), "p", vec![A("class", "x")]),
            (Some(1), "p", vec![A("class", "y")]),
            (Some(1), "p", vec![A("class", "z")]),
            (Some(1), "p", vec![A("class", "w")]),
        ],
        &[
            ("font-size", "16px"),
            ("opacity", "0"),
            ("transform", "matrix(1, 0, 0, 1, 0, 20)"),
        ],
        &[
            ".x { opacity: 0 } .x:hover { opacity: 0.5 }",
            ".y { transform: translateY(20px) } .y:hover { transform: translateY(-4px) }",
            // No rule declares the opacity (a scroll timeline owns it): nothing is written.
            "@keyframes f { from { opacity: 0 } to { opacity: 1 } }",
            ".z { animation: f linear both; animation-timeline: view() }",
            // `:hover` declares no opacity: it gets the measured end too, or the card would
            // vanish on hover.
            ".w { opacity: 0 } .w:hover { color: red }",
        ],
        json!({"__scrolled": {
            "version": 3, "viewport": "1000x800", "scroll_height": 3000, "elements": 3,
            "changed": [
                ["0", "p", "x", {"opacity": ["0", "1"]}],
                ["1", "p", "y", {"transform": ["matrix(1, 0, 0, 1, 0, 20)", "none"]}],
                ["2", "p", "z", {"opacity": ["0", "1"]}],
                ["3", "p", "w", {"opacity": ["0", "1"]}],
            ],
            "shown": ["0", "1", "2", "3"]}}),
    );
    let x = emitted(&p, 2);
    assert!(opacity_shown(&p, 2), "{x}");
    assert!(x.contains("hover:opacity-50"), "{x}");
    let y = emitted(&p, 3);
    assert!(y.contains("hover:transform-[translateY(-4px)]"), "{y}");
    assert!(!y.contains("20"), "{y}");
    assert!(!p.classes[&4].contains("opacity"), "{}", p.classes[&4]);
    let w = emitted(&p, 5);
    assert!(opacity_shown(&p, 5), "{w}");
    assert!(w.contains("hover:text-[red]"), "{w}");
    assert!(!w.contains("hover:opacity-0"), "{w}");
    let u = &p.report.untranslated;
    assert_eq!(u.scrolled_end_state_elements, 3, "{u:?}");
    assert_eq!(p.report.check.different, 0, "{:?}", p.report.check.samples);
}

#[test]
fn another_captured_viewport_brings_its_own_measured_end_state() {
    // Only the 375px capture was scrolled: its measurement shows the element below 600px, and
    // the 1000px capture's widths keep the page's own rule.
    let nodes = [
        (None, "html", vec![A("class", "")]),
        (Some(0), "body", vec![A("class", "")]),
        (Some(1), "p", vec![A("class", "x")]),
    ];
    let computed = [("font-size", "16px"), ("opacity", "0")];
    let rules = [
        ".x { opacity: 0 } .x:hover { color: red }",
        "@media (min-width: 600px) { .x { margin-top: 1px } }",
    ];
    let narrow = |load: &str| {
        json!({"__other": [375, {
            "version": 3, "viewport": "375x800", "scroll_height": 3000, "elements": 1,
            // The second entry names no element of the page.
            "changed": [["0", "p", "x", {"opacity": [load, "1"]}], ["9", "p", "x", {"opacity": ["0", "1"]}]],
            "shown": ["0"]}]})
    };
    let p = reveal_page(&nodes, &computed, &rules, narrow("0"));
    let c = &p.classes[&2];
    let has = |class: &str| c.split_whitespace().any(|x| x == class);
    assert!(opacity_shown(&p, 2), "{c}");
    assert!(has("min-[600px]:opacity-0"), "{c}");
    // `:hover` declares no opacity, so below 600px it is shown on hover as well.
    assert!(
        has("hover:text-[red]") && !c.contains("hover:opacity-0"),
        "{c}"
    );
    let o = &p.report.untranslated.viewport_overlays;
    assert!(o.len() == 1 && o[0].skipped.is_none(), "{o:?}");
    assert_eq!(p.report.untranslated.scrolled_stale_properties, 0);
    assert_eq!(p.report.untranslated.scrolled_unmatched_entries, 1);
    // A load value the 375px snapshot does not have is counted, not taken.
    let q = reveal_page(&nodes, &computed, &rules, narrow("0.5"));
    assert!(!opacity_shown(&q, 2), "{}", q.classes[&2]);
    let u = &q.report.untranslated;
    assert_eq!(u.scrolled_stale_properties, 1, "{u:?}");
}

#[test]
fn a_transform_captured_within_rounding_of_identity_has_settled() {
    // An animation's end value read back as a matrix carries rounding noise; a real offset has
    // not settled.
    for (computed, settled) in [
        ("matrix(0.99999, 0, 0, 0.99999, 0.2, 0)", true),
        (
            "matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0.0004, 0, 1)",
            true,
        ),
        ("matrix(1, 0, 0, 1, 0, 3)", false),
    ] {
        let p = reveal_page(
            &[
                (None, "html", vec![A("class", "")]),
                (Some(0), "body", vec![A("class", "")]),
                (Some(1), "p", vec![A("class", "x")]),
            ],
            &[("font-size", "16px"), ("transform", computed)],
            &[".x { transform: translateY(12px) }"],
            json!({}),
        );
        let c = &p.classes[&2];
        assert_eq!(!c.contains("transform"), settled, "{computed}: {c}");
        let u = &p.report.untranslated;
        assert_eq!(
            u.settled_from_computed.contains_key("transform"),
            settled,
            "{computed}: {u:?}"
        );
    }
}
