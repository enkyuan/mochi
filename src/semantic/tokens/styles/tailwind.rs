//! The CSS the generated project's utilities produce: compiled by a real Tailwind v4 when one
//! is installed (the oracle for the equality check), otherwise written from this crate's own
//! model of the utilities it emits.

use super::classes::{self, Theme};
use super::classes::{TAILWIND_THEME, TRANSITION_DEFAULTS};
use super::contained::{When, Within};
use super::layers::{State, Widths, variant_ranks};
use super::switches::{Gate, Own};
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SCRIPT: &str = include_str!("../../../../scripts/tokens/tailwind-compile.mjs");

/// Find a Tailwind package: `MOCHI_TAILWIND_DIR`, or the first `node_modules/tailwindcss`
/// of an export below `.mochi/generated/exports` (relative to the working directory).
pub fn locate() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("MOCHI_TAILWIND_DIR") {
        let p = PathBuf::from(dir);
        return p.join("dist/lib.mjs").is_file().then_some(p);
    }
    let exports = Path::new(".mochi/generated/exports");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(exports)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    entries
        .into_iter()
        .map(|p| p.join("node_modules/tailwindcss"))
        .find(|p| p.join("dist/lib.mjs").is_file())
}

pub fn version(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["version"].as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

/// Is `bun` (which runs the Tailwind compiler) on the PATH?
pub fn bun_available() -> bool {
    Command::new("bun")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Class names (from `names`) for which Tailwind generates CSS with an empty theme: static
/// utilities such as `collapse` or `list-item`. A recipe with such a name would be styled twice.
pub fn generated_class_names(
    dir: &Path,
    names: &[String],
) -> Result<std::collections::BTreeSet<String>> {
    use super::super::css::{self, Item, Node};
    use super::super::selector::Simple;
    fn walk(nodes: &[Node], out: &mut std::collections::BTreeSet<String>) {
        for node in nodes {
            match node {
                Node::Style(rule) => {
                    for c in &rule.selectors.0 {
                        for k in &c.compounds {
                            for s in &k.simples {
                                if let Simple::Class(n) = s {
                                    out.insert(n.clone());
                                }
                            }
                        }
                    }
                }
                Node::At(at) => {
                    if let Some(items) = &at.items {
                        let inner: Vec<Node> = items
                            .iter()
                            .filter_map(|i| match i {
                                Item::Rule(n) => Some(n.clone()),
                                Item::Decl(_) => None,
                            })
                            .collect();
                        walk(&inner, out);
                    }
                }
                _ => {}
            }
        }
    }
    let compiled = compile(
        dir,
        "@theme static { --spacing: 4px; }\n@tailwind utilities;\n",
        names,
    )?;
    let mut found = std::collections::BTreeSet::new();
    walk(&css::parse_sheet(&compiled).nodes, &mut found);
    Ok(found.into_iter().filter(|n| names.contains(n)).collect())
}

/// What a project has from Tailwind's own theme (its spacing unit makes `p-0` exist) and what it
/// says against it, as far as the utilities written here read it.
pub fn default_theme() -> String {
    let own = TAILWIND_THEME.iter().chain(&TRANSITION_DEFAULTS);
    let own: String = own.map(|(n, v)| format!(" {n}: {v};")).collect();
    format!("@theme default {{ --spacing: 0.25rem;{own} }}")
}

/// Compile `css` (which must contain `@tailwind utilities;`) with `candidates`.
pub fn compile(dir: &Path, css: &str, candidates: &[String]) -> Result<String> {
    let script = tempfile::Builder::new()
        .suffix(".mjs")
        .tempfile()
        .context("temp script")?;
    std::fs::write(script.path(), SCRIPT)?;
    let dir = dir
        .canonicalize()
        .with_context(|| format!("tailwind dir {}", dir.display()))?;
    let mut child = Command::new("bun")
        .arg(script.path())
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("run bun")?;
    let payload = serde_json::json!({"css": css, "candidates": candidates}).to_string();
    // A failing script exits before reading its input; the error then comes from its stderr.
    let _ = child
        .stdin
        .take()
        .context("stdin")?
        .write_all(payload.as_bytes());
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!(
            "tailwind compile failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8(out.stdout)?)
}

fn escape_selector(class: &str) -> String {
    let mut out = String::new();
    for (i, c) in class.chars().enumerate() {
        if c.is_ascii_alphanumeric() && !(i == 0 && c.is_ascii_digit()) || c == '-' || c == '_' {
            out.push(c);
        } else if i == 0 && c.is_ascii_digit() {
            out.push_str(&format!("\\3{c} "));
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

/// The pseudo-elements with a variant of their name that is for them alone.
const PSEUDO: [&str; 4] = ["before", "after", "placeholder", "backdrop"];

/// A class split into its variants and body.
#[derive(Debug, PartialEq, Eq)]
pub struct Parsed<'a> {
    pub widths: Widths,
    pub state: Option<State>,
    pub when: When,
    /// `before:`: the class is for a pseudo-element.
    pub pseudo: Option<&'a str>,
    pub body: &'a str,
}

pub fn parse_class(class: &str) -> Option<Parsed<'_>> {
    let mut rest = class;
    let mut widths = Widths::default();
    let mut state = None;
    let mut when = When::default();
    let mut pseudo = None;
    loop {
        // Variant separators are the colons outside `[...]`.
        let mut depth = 0usize;
        let mut cut = None;
        for (i, c) in rest.char_indices() {
            match c {
                '[' => depth += 1,
                ']' => depth = depth.saturating_sub(1),
                ':' if depth == 0 => {
                    cut = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(i) = cut else { break };
        let variant = &rest[..i];
        let width = |side: &str| variant.strip_prefix(side)?.strip_suffix("px]");
        if let Some(w) = width("min-[") {
            if widths.min.replace(w.parse().ok()?).is_some() {
                return None;
            }
        } else if let Some(w) = width("max-[") {
            if widths.max.replace(w.parse().ok()?).is_some() {
                return None;
            }
        } else if let Some(s) = State::ALL.into_iter().find(|s| s.variant() == variant) {
            if state.is_some() {
                return None;
            }
            state = Some(s);
        } else if let Some(within) = Within::parse(variant) {
            if when.within.replace(within).is_some() {
                return None;
            }
        } else if PSEUDO.contains(&variant) {
            pseudo = Some(variant);
        } else if let Some(own) = Own::parse(variant) {
            // The second half of the gate before it.
            let gate = when.gate.as_mut().filter(|g| g.unless.is_none())?;
            gate.unless = Some(own);
        } else {
            let g = Gate::parse(variant)?;
            if when.gate.replace(g).is_some() {
                return None;
            }
        }
        rest = &rest[i + 1..];
    }
    Some(Parsed {
        widths,
        state,
        when,
        pseudo,
        body: rest,
    })
}

fn rule(selector: &str, decls: &[(String, String)]) -> String {
    let mut out = format!("{selector} {{\n");
    for (p, v) in decls {
        out.push_str(&format!("  {p}: {v};\n"));
    }
    out.push_str("}\n");
    out
}

/// The model of one utility's CSS: `selector` is the class selector (`.p-4`, `.recipe`).
/// Variants nest the way Tailwind's output does: state inside `@media (hover: hover)` (hover
/// only), width media outside. A gate is `[data-open]` on the element, or on the group it sits in
/// (`:where()` keeps the group's class out of the specificity).
fn utility_rule(selector: &str, p: &Parsed<'_>, decls: &[(String, String)]) -> String {
    let open = ":is([open], :popover-open, :open)";
    let condition = |gate: &Gate| match (gate.attr.as_str(), gate.has) {
        _ if gate.of.is_some() => gate.condition(),
        ("open", false) => open.to_string(),
        ("open", true) => format!(":has({open})"),
        _ => gate.condition(),
    };
    let gated = match &p.when.gate {
        None => selector.to_string(),
        Some(gate) => match &gate.group {
            None => format!("{selector}{}", condition(gate)),
            Some(name) => format!(
                ":is(:where({}){} {selector})",
                class_selector(&format!("group/{name}")),
                condition(gate)
            ),
        },
    };
    let gated = match p.when.gate.as_ref().and_then(|gate| gate.unless.as_ref()) {
        None => gated,
        Some(own) => {
            let rule = own
                .selector(&gated)
                .replace(":not([open])", &format!(":not({open})"));
            match own.group {
                None => rule,
                Some(_) => format!(":is({rule})"),
            }
        }
    };
    let sel = match p.state {
        Some(State::ReducedMotion) | None => gated,
        Some(s) => format!("{gated}:{}", s.variant()),
    };
    let css = match p.pseudo {
        Some(pseudo @ ("before" | "after")) => {
            let content = ("content".to_owned(), "var(--tw-content)".to_owned());
            let decls: Vec<_> = std::iter::once(content)
                .chain(decls.iter().cloned())
                .collect();
            rule(&format!("{sel}::{pseudo}"), &decls)
        }
        Some(pseudo) => rule(&format!("{sel}::{pseudo}"), decls),
        None => rule(&sel, decls),
    };
    let mut css = css;
    if p.state == Some(State::Hover) {
        css = format!("@media (hover: hover) {{\n{}}}\n", indent(&css));
    }
    if p.state == Some(State::ReducedMotion) {
        css = format!(
            "@media (prefers-reduced-motion: reduce) {{\n{}}}\n",
            indent(&css)
        );
    }
    if let Some(condition) = p.widths.media() {
        css = format!("@media {condition} {{\n{}}}\n", indent(&css));
    }
    if let Some(within) = &p.when.within {
        css = format!("@container {} {{\n{}}}\n", within.condition(), indent(&css));
    }
    css
}

fn indent(css: &str) -> String {
    css.lines().map(|l| format!("  {l}\n")).collect()
}

/// Utilities CSS written from [`classes::expand`]: `uses` are `(selector, class)` pairs
/// (`(".p-4", "p-4")`, or a recipe's selector with each class it applies). `None` if a class
/// is not one this model knows.
pub fn modelled(uses: &[(String, String)], theme: &Theme, theme_css: &str) -> Option<String> {
    let mut items: Vec<(Vec<u32>, String)> = Vec::new();
    for (selector, class) in uses {
        let parsed = parse_class(class)?;
        let decls = classes::expand(parsed.body, theme)?;
        items.push((
            variant_ranks(parsed.widths, parsed.state, &parsed.when),
            utility_rule(selector, &parsed, &decls),
        ));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::from(theme_css);
    for (_, css) in items {
        out.push_str(&css);
    }
    Some(out)
}

/// `.p-4` style selector for a utility class.
pub fn class_selector(class: &str) -> String {
    format!(".{}", escape_selector(class))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every utility this crate renders, compiled by a real Tailwind (skipped when none is installed):
    /// the declarations Tailwind generates must be exactly the ones `classes::expand` claims.
    #[test]
    fn utilities_expand_exactly_like_a_real_tailwind() {
        use super::super::super::css;
        use super::super::classes::tests::{THEME, speller};
        use super::super::layers::Layer;
        let Some(dir) = locate() else {
            eprintln!("skipped: no Tailwind package (set MOCHI_TAILWIND_DIR)");
            return;
        };
        let speller = speller(THEME, Some(4.0));
        let own = classes::TAILWIND_THEME
            .iter()
            .chain(&classes::TRANSITION_DEFAULTS);
        let own: String = own.map(|(n, v)| format!(" {n}: {v};")).collect();
        let input = format!(
            "@theme default {{{own} }}\n@theme static {{ {THEME}; }}\n@tailwind utilities;\n"
        );
        let mut names: Vec<String> = (classes::words().map(|(c, _)| c.to_string()))
            .chain(
                classes::NAMED_TRANSITIONS
                    .iter()
                    .map(|(c, _)| (*c).to_string()),
            )
            .collect();
        // Every kind of value of every family.
        for f in classes::FAMILIES {
            let values = [
                "0",
                "1px",
                "2px",
                "3.5px",
                "13px",
                "16px",
                "-8px",
                "50%",
                "-50%",
                "45%",
                "100%",
                "auto",
                "none",
                "fit-content",
                "min-content",
                "100vw",
                "100vh",
                "100svh",
                "2",
                "-2",
                "1.5",
                "0.25",
                "200ms",
                "0.35s",
                "45deg",
                "#fff",
                "#123456",
                "rgb(1 2 3/.5)",
                "var(--color-ink)",
                "var(--color-sm)",
                "var(--radius-card)",
                "var(--font-sans)",
                "var(--text-sm)",
                "var(--ease-enter)",
                "var(--x)",
                "calc(var(--x) + 1px)",
                "clamp(1px, 2vw, 3px)",
                "repeat(3, minmax(0, 1fr))",
                "1fr auto",
                "16 / 9",
                "linear-gradient(red, blue)",
                "url(/a.png)",
                "0 1px 2px #000",
                "500",
                "450",
                "cubic-bezier(0.4, 0, 0.2, 1)",
                "cubic-bezier(1, 0, 0, 1)",
                "blur(2px)",
                "Arial, sans-serif",
                "spin 1s linear infinite",
                "\"x\"",
                "\"ss01\"",
            ];
            let fitting = values.iter().filter(|v| fits(f, v));
            names.extend(fitting.filter_map(|v| speller.spell(f, v)));
        }
        names.sort();
        names.dedup();
        assert!(names.len() > 900, "{}", names.len());
        let compiled = css::parse_sheet(&compile(&dir, &input, &names).unwrap());
        let mut got: std::collections::HashMap<String, Vec<(String, String)>> = Default::default();
        for node in &compiled.nodes {
            if let css::Node::Style(rule) = node {
                let decls = rule.items.iter().filter_map(|i| match i {
                    css::Item::Decl(d) => Some((d.name.clone(), css::to_css(&css::trim(&d.value)))),
                    css::Item::Rule(_) => None,
                });
                got.insert(rule.source.trim().to_owned(), decls.collect());
            }
        }
        // Compared by what they come to on an element.
        let layer = |decls: Vec<(String, String)>| {
            let mut layer = Layer::default();
            for (p, v) in decls {
                layer.order.retain(|o| *o != p);
                layer.order.push(p.clone());
                layer.decls.insert(p, v);
            }
            speller.normal.layer(&layer, "img")
        };
        let mut mismatches: Vec<String> = Vec::new();
        for class in &names {
            let Some(expected) = classes::expand(class, &speller.theme) else {
                mismatches.push(format!("{class}: no expansion"));
                continue;
            };
            let Some(got) = got.get(&class_selector(class)) else {
                mismatches.push(format!("{class}: Tailwind produced nothing"));
                continue;
            };
            let (want, have) = (layer(expected.clone()), layer(got.clone()));
            let props: std::collections::BTreeSet<&String> =
                want.decls.keys().chain(have.decls.keys()).collect();
            for p in props {
                let same = match (want.decls.get(p), have.decls.get(p)) {
                    (Some(a), Some(b)) => speller.normal.same(p, a, b),
                    _ => false,
                };
                if !same {
                    mismatches.push(format!("{class}: {p}: {expected:?} vs Tailwind {got:?}"));
                    break;
                }
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    /// Is this a value that a property of the family can have?
    fn fits(f: &classes::Family, value: &str) -> bool {
        use super::super::normal::{Kind, Vars};
        let prop = f.props[0];
        let parsed = super::super::super::css::parse_components(value);
        let color = prop.ends_with("color") || matches!(prop, "fill" | "stroke");
        let kinds: Vec<Kind> = parsed.iter().map(|c| Vars::default().kind(c)).collect();
        let reads = value.starts_with("var(--");
        if reads {
            let own = match value {
                "var(--x)" => !f.prefix.ends_with("span"),
                "var(--color-ink)" | "var(--color-sm)" => color,
                "var(--radius-card)" => prop.ends_with("radius"),
                "var(--font-sans)" => prop == "font-family",
                "var(--text-sm)" => prop == "font-size",
                _ => prop.ends_with("timing-function"),
            };
            return own;
        }
        let one = |k: &[Kind]| parsed.len() == 1 && k.contains(&kinds[0]);
        let lengths = f.prefix.starts_with("scroll")
            || [
                "width", "height", "size", "offset", "indent", "basis", "gap", "radius",
            ]
            .iter()
            .any(|p| prop.contains(p))
            || [
                "margin",
                "padding",
                "inset",
                "top",
                "left",
                "right",
                "bottom",
                "letter-spacing",
            ]
            .iter()
            .any(|p| prop.starts_with(p));
        match prop {
            _ if color => one(&[Kind::Color]),
            "stroke-width" => value == "2" || value == "1.5" || value == "13px",
            p if p.ends_with("timing-function") => one(&[Kind::Easing]),
            p if p.ends_with("duration") || p.ends_with("delay") => one(&[Kind::Time]),
            "font-weight" => value == "500" || value == "450",
            "font-family" => value.starts_with("Arial"),
            "font-size" => one(&[Kind::Length]) || value.starts_with("c"),
            "line-height" => matches!(value, "1.5" | "13px" | "16px" | "0"),
            "z-index" | "order" | "flex-grow" | "flex-shrink" => value == "2" || value == "-2",
            p if p.starts_with("grid-template") => value.contains("fr"),
            "aspect-ratio" => value == "16 / 9" || value == "1.5",
            "opacity" => value == "0.25",
            "rotate" => value == "45deg",
            "box-shadow" => value.starts_with("0 "),
            p if p.ends_with("filter") => value.starts_with("blur"),
            "animation" => value.starts_with("spin"),
            "font-feature-settings" => value.contains("ss01"),
            "content" => value.starts_with('"'),
            p if p.ends_with("image") => one(&[Kind::Image]),
            _ if value == "auto" || value.ends_with("-content") || value == "none" => {
                has_word(f, value)
            }
            _ if lengths => {
                let below = value.starts_with('-');
                let negative = [
                    "margin",
                    "inset",
                    "top",
                    "left",
                    "right",
                    "bottom",
                    "text-indent",
                ]
                .iter()
                .any(|p| prop.contains(p) && !prop.contains("border") && !prop.contains("padding"));
                (one(&[Kind::Length]) || one(&[Kind::Percent]) || value.starts_with("c"))
                    && !value.contains("cubic")
                    && (!below || negative)
                    && !(prop.starts_with("border")
                        && prop.contains("width")
                        && value.contains('%'))
            }
            _ => false,
        }
    }

    fn has_word(f: &classes::Family, value: &str) -> bool {
        match f.props[0] {
            "width" | "height" | "min-width" | "min-height" => value != "none",
            "max-width" | "max-height" => value != "auto",
            p => value == "auto" && (p.starts_with("margin") || p == "top" || p == "inset"),
        }
    }

    #[test]
    fn variants_are_split_outside_brackets() {
        let from = |width: u32| Widths {
            min: Some(width),
            max: None,
        };
        assert_eq!(
            parse_class("min-[900px]:hover:bg-ink"),
            Some(Parsed {
                widths: from(900),
                state: Some(State::Hover),
                when: When::default(),
                pseudo: None,
                body: "bg-ink"
            })
        );
        assert_eq!(
            parse_class("[background:url(a:b)]"),
            Some(Parsed {
                widths: Widths::default(),
                state: None,
                when: When::default(),
                pseudo: None,
                body: "[background:url(a:b)]"
            })
        );
        assert_eq!(
            parse_class("min-[900px]:group-data-open/item:hover:opacity-100"),
            Some(Parsed {
                widths: from(900),
                state: Some(State::Hover),
                when: Gate::parse("group-data-open/item").unwrap().into(),
                pseudo: None,
                body: "opacity-100"
            })
        );
        let two = "group-has-data-open/list:group-not-data-open/item:hover:p-4";
        let parsed = parse_class(two).unwrap();
        let gate = parsed.when.gate.unwrap();
        assert_eq!((parsed.state, parsed.body), (Some(State::Hover), "p-4"));
        assert_eq!(format!("{}:hover:p-4", gate.variant()), two);
        assert_eq!(gate.unless, Own::parse("group-not-data-open/item"));
        assert_eq!(parse_class("group-not-data-open/item:p-4"), None);
        assert_eq!(parse_class("data-open:group-open/details:p-4"), None);
        let between = parse_class("min-[600px]:max-[900px]:data-open:p-4").unwrap();
        assert_eq!(between.widths.variants(), "min-[600px]:max-[900px]:");
        assert_eq!(parse_class("max-[600px]:max-[900px]:p-4"), None);
        assert_eq!(parse_class("md:p-4"), None);
        assert_eq!(parse_class("hover:focus:p-4"), None);
    }

    /// Which of two utilities wins is a matter of their order: ours has to be Tailwind's. Several
    /// attributes and groups go by their names there. Two of these on one element belong to two
    /// controls, whose looks add up.
    #[test]
    fn variants_stand_in_the_order_of_a_real_tailwind() {
        let Some(dir) = locate() else {
            eprintln!("skipped: no Tailwind package (set MOCHI_TAILWIND_DIR)");
            return;
        };
        for (attr, value) in [("data-open", ""), ("data-[value=a]", "='a'")] {
            let name = if value.is_empty() { attr } else { "data-value" };
            let of_one = format!("[:where(.faq)[{name}{value}]]");
            let pair = format!("group-has-{attr}/list:group-not-{attr}/item");
            let mut classes = vec![
                format!("group-has-{of_one}/list:not-{attr}"),
                format!("group-has-{attr}/list:not-{attr}"),
                format!("group-has-{attr}/list"),
                format!("group-has-{of_one}/list"),
                format!("group-{attr}/list"),
                format!("has-{attr}"),
                format!("has-{of_one}"),
                attr.to_string(),
                format!("{pair}:hover"),
                format!("{attr}:hover"),
                format!("min-[600px]:{pair}"),
                format!("min-[600px]:{attr}:hover"),
                pair,
            ];
            classes.extend(
                ["min-[600px]:max-[900px]", "max-[900px]", "max-[600px]"]
                    .iter()
                    .flat_map(|widths| {
                        let gated = [format!("{widths}:{attr}"), format!("{widths}:{attr}:hover")];
                        gated.into_iter().chain([widths.to_string()])
                    }),
            );
            let others = [
                "group-has-open/list:group-not-open/item",
                "group-has-open/list",
                "group-open/list",
                "has-open",
                "open",
                "min-[600px]",
                "min-[900px]",
            ];
            classes.extend(others.map(str::to_string));
            // Those of a container come last, whatever stands behind them. One element asks one.
            let mut inner = vec![attr.to_string(), format!("{attr}:hover"), "hover".into()];
            let widths = ["min-[600px]", "min-[600px]:max-[900px]", "max-[900px]"];
            inner.extend(widths.map(str::to_string));
            for size in [
                "@min-[448px]",
                "@min-[500px]/card",
                "@min-[576px]",
                "@min-[1000px]",
            ] {
                classes.push(size.to_string());
                classes.extend(inner.iter().map(|variants| format!("{size}:{variants}")));
            }
            classes.extend(State::ALL.map(|s| s.variant().to_string()));
            let mut classes: Vec<String> = classes.iter().map(|v| format!("{v}:p-1")).collect();
            let input = "@theme static { --spacing: 4px; }\n@tailwind utilities;\n";
            let css = compile(&dir, input, &classes).unwrap();
            classes.sort_by_key(|class| css.find(&class_selector(class)).expect("in the output"));
            let rank = |class: &str| {
                let p = parse_class(class).unwrap();
                variant_ranks(p.widths, p.state, &p.when)
            };
            for pair in classes.windows(2) {
                assert!(rank(&pair[0]) < rank(&pair[1]), "{pair:?}");
            }
        }
    }

    #[test]
    fn modelled_rules_nest_like_tailwind_and_sort_by_width() {
        let theme = Theme::new(&Default::default(), Some(4.0));
        let uses: Vec<(String, String)> =
            ["min-[900px]:p-4", "p-2", "hover:p-3", "min-[600px]:p-8"]
                .iter()
                .map(|c| (class_selector(c), (*c).to_string()))
                .collect();
        let css = modelled(&uses, &theme, "").unwrap();
        let positions: Vec<usize> = [
            ".p-2",
            ".hover\\:p-3:hover",
            "min-\\[600px\\]",
            "min-\\[900px\\]",
        ]
        .iter()
        .map(|n| css.find(n).unwrap_or_else(|| panic!("{n} in {css}")))
        .collect();
        assert!(positions.windows(2).all(|w| w[0] < w[1]), "{css}");
        assert!(
            css.contains("@media (hover: hover) {\n  .hover\\:p-3:hover {"),
            "{css}"
        );
    }

    #[test]
    fn selectors_escape_everything_unsafe() {
        assert_eq!(escape_selector("[padding:7px]"), "\\[padding\\:7px\\]");
        assert_eq!(escape_selector("-ml-2.5"), "-ml-2\\.5");
        assert_eq!(escape_selector("2xl:p-4"), "\\32 xl\\:p-4");
    }
}
