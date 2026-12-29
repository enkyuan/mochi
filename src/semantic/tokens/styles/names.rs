//! Names for the values that the pages of a project use more than once and that no name of the
//! site or of Tailwind stands for: `transition-[opacity,translate]` on forty elements becomes
//! `transition-opacity-translate`, a key of the theme, and `[transform:scaleY(0.92)]` becomes
//! `transform-scale-y-0_92`, a utility of the project. A name says the value; what it is for only
//! the author of the site knew. Sizes that a script measured (`531.498px`) get none: they are no
//! part of a design.
use super::super::css::{self, Component, Node, Tok};
use super::super::selector::Simple;
use super::super::value::{self, Color};
use super::classes::{Theme, expand, keyed, words};
use super::normal::wide;
use super::tailwind;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// Words that a name does without.
const SILENT: &[&str] = &["var", "calc", "minmax", "important"];
const LONGEST: usize = 36;

#[derive(Default)]
pub struct Names {
    /// By utility without variants, the utility that says the same.
    renamed: HashMap<String, String>,
    /// Definitions for the theme, in two kinds: values, and texts to put in where they are used.
    values: Vec<(String, String)>,
    texts: Vec<(String, String)>,
    /// Utilities of the project's own.
    own: BTreeMap<String, (String, String)>,
}

/// The utility in a class, after its variants.
fn body(class: &str) -> &str {
    tailwind::parse_class(class).map_or(class, |p| p.body)
}

/// A value in the letters of a name, without units of pixels if `bare`.
fn slug(value: &str, bare: bool) -> String {
    let value = &colors(value);
    if matches!(value.trim(), "''" | "\"\"") {
        return "empty".to_owned();
    }
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut flush = |word: &mut String| {
        let mut w = std::mem::take(word);
        let number = w
            .trim_start_matches("neg")
            .starts_with(|c: char| c.is_ascii_digit());
        if number
            && bare
            && let Some(n) = w.strip_suffix("px")
        {
            w = n.to_owned();
        }
        let w = w.trim_matches(['-', '_']).to_owned();
        if !w.is_empty() && !SILENT.contains(&w.as_str()) {
            words.push(w);
        }
    };
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        let before = i.checked_sub(1).map_or(' ', |i| chars[i]);
        match c {
            '-' if !before.is_ascii_alphanumeric() && (next.is_ascii_digit() || next == '.') => {
                flush(&mut word);
                word.push_str("neg");
            }
            '-' => word.push('-'),
            '.' if next.is_ascii_digit() => {
                if !before.is_ascii_digit() {
                    word.push('0');
                }
                word.push('_');
            }
            '%' => word.push_str("pct"),
            '#' => {}
            c if c.is_ascii_uppercase() => {
                if before.is_ascii_lowercase() {
                    word.push('-');
                }
                word.push(c.to_ascii_lowercase());
            }
            c if c.is_ascii_alphanumeric() => word.push(c),
            _ => flush(&mut word),
        }
    }
    flush(&mut word);
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && out.len() + w.len() >= LONGEST {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.extend(w.chars().take(LONGEST));
    }
    // Tailwind looks up `left-87.75`, a step of its scale, as `87_75`: no value may be named so.
    if let Some((whole, part)) = out.split_once('_')
        && [whole, part]
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return match value.trim().ends_with("px") {
            true => format!("{out}px"),
            false => format!("{whole}-{part}"),
        };
    }
    match out.is_empty() {
        true => "none".to_owned(),
        false => out,
    }
}

/// Colors in the letters that say them the shortest: `rgb(12 15 25/1)` -> `#0c0f19`.
fn colors(value: &str) -> String {
    let parts = css::parse_components(value);
    fn walk(parts: &[Component]) -> Vec<Component> {
        let one = |c: &Component| {
            let Component::Func(name, inner) = c else {
                return c.clone();
            };
            if let Some(Color::Srgb([r, g, b, a])) = value::parse_color(c) {
                let mut hex = format!("{r:02x}{g:02x}{b:02x}");
                if a != 255 {
                    hex.push_str(&format!("-{}", (f64::from(a) / 2.55).round()));
                }
                return Component::Tok(Tok::Ident(hex));
            }
            Component::Func(name.clone(), walk(inner))
        };
        parts.iter().map(one).collect()
    }
    css::to_css(&walk(&parts))
}

/// The parts of a value that do something: a `transform` of the third version of Tailwind names
/// every kind of move, and a shadow has places for the ones that others may add.
fn telling(property: &str, value: &str) -> String {
    let still = |c: &Component| {
        let Component::Func(name, inner) = c else {
            return false;
        };
        let start = if name.to_ascii_lowercase().starts_with("scale") {
            1.0
        } else {
            0.0
        };
        inner.iter().all(|c| match c {
            Component::Tok(Tok::Number { value, .. } | Tok::Dimension { value, .. }) => {
                f64::from(*value) == start
            }
            Component::Tok(Tok::Percentage { unit_value, .. }) => f64::from(*unit_value) == start,
            c => c.is_whitespace() || matches!(c, Component::Tok(Tok::Comma)),
        })
    };
    let parts = css::parse_components(value);
    match property {
        "transform" => {
            let moves: Vec<Component> = parts.into_iter().filter(|c| !still(c)).collect();
            match css::to_css(&css::trim(&moves)) {
                moves if moves.is_empty() => "identity".to_owned(),
                moves => moves,
            }
        }
        "shadow" => {
            let shadows = value::split_commas(&parts).into_iter();
            let shadows = shadows.map(|s| css::to_css(&css::trim(&s)));
            let shadows: Vec<String> = shadows.filter(|s| s != "0 0 #0000").collect();
            match shadows.is_empty() {
                true => "none".to_owned(),
                false => shadows.join(", "),
            }
        }
        _ => value.to_owned(),
    }
}

/// Did a script or a layout come to this number, and no author?
fn is_measured(value: &str) -> bool {
    let mut decimals = None;
    let mut most = 0;
    for c in value.chars() {
        decimals = match (c, decimals) {
            ('.', _) => Some(0),
            (c, Some(n)) if c.is_ascii_digit() => Some(n + 1),
            _ => None,
        };
        most = most.max(decimals.unwrap_or(0));
    }
    // An easing is written with that many.
    most > 2 && !value.contains("cubic-bezier")
}

impl Names {
    /// Find names for what the classes of a project repeat. `site`: does the site's own theme
    /// define a variable?
    pub fn of<'a>(pages: &[Vec<&'a str>], theme: &Theme, site: &dyn Fn(&str) -> bool) -> Names {
        // What stands once on each of three pages is in what they share: it is used once.
        let mut uses: BTreeMap<&'a str, usize> = BTreeMap::new();
        for page in pages {
            let mut own: BTreeMap<&'a str, usize> = BTreeMap::new();
            for class in page.iter().flat_map(|c| c.split_ascii_whitespace()) {
                *own.entry(body(class)).or_default() += 1;
            }
            for (class, n) in own {
                let most = uses.entry(class).or_default();
                *most = n.max(*most);
            }
        }
        let mut names = Names::default();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        let mut keys: BTreeMap<(&str, String), String> = BTreeMap::new();
        let mut often: Vec<(&str, usize)> = (uses.iter())
            .filter(|(b, n)| **n > 1 && b.contains('[') && !b.contains("url("))
            .filter(|(b, _)| !b.starts_with("[--") && !b.contains("stroke-dash") && !is_measured(b))
            .map(|(b, n)| (*b, *n))
            .collect();
        // The most used takes the plain name.
        often.sort_by_key(|(b, n)| (std::cmp::Reverse(*n), *b));
        for (class, _) in often {
            let Some(decls) = expand(class, theme) else {
                continue;
            };
            let property = class.strip_prefix('[').and_then(|c| c.split_once(':'));
            // A word for every property (`inherit`) means something else in a variable.
            let key = keyed(class, theme).filter(|(_, value)| !wide(value));
            let (prefix, value) = match (property, &key) {
                (Some((property, _)), _) => (
                    property.trim_start_matches('-').to_ascii_lowercase(),
                    decls[0].1.clone(),
                ),
                (None, Some((_, value))) => (
                    class.split("-[").next().unwrap_or_default().to_owned(),
                    value.clone(),
                ),
                (None, None) => {
                    let [(_, value)] = decls.as_slice() else {
                        continue;
                    };
                    (
                        class.split("-[").next().unwrap_or_default().to_owned(),
                        value.clone(),
                    )
                }
            };
            if !prefix.starts_with(|c: char| c.is_ascii_lowercase()) {
                continue;
            }
            // `ease-ease-out` is `ease-out`.
            let shorter = |s: String| match s.strip_prefix(&format!("{prefix}-")) {
                Some(rest) if !rest.is_empty() => rest.to_owned(),
                _ => s,
            };
            let namespace = key.as_ref().map(|(ns, _)| *ns);
            let told = telling(&prefix, &value);
            let (short, long) = (shorter(slug(&told, true)), shorter(slug(&told, false)));
            let same = namespace.and_then(|ns| keys.get(&(ns, value.clone())));
            let numbered = (2..100).map(|n| format!("{long}-{n}"));
            let mut candidates = (same.cloned().into_iter())
                .chain([short, long.clone()])
                .chain(numbered);
            let found = candidates.find(|name| {
                let class = format!("{prefix}-{name}");
                // A name of Tailwind's that nothing on the pages uses may say what it does here.
                let variable = namespace.map(|ns| format!("{ns}{name}"));
                let known = variable.as_ref().and_then(|v| theme.defines(v));
                let again = same.is_some_and(|s| s == name);
                let other = keys
                    .iter()
                    .any(|((ns, _), key)| Some(*ns) == namespace && key == name);
                if other && !again {
                    return false;
                }
                let unused = !uses.contains_key(class.as_str())
                    && variable
                        .as_ref()
                        .is_some_and(|v| !site(v) && !uses.keys().any(|u| u.contains(v.as_str())));
                let free = match expand(&class, theme) {
                    None => known.is_none(),
                    Some(_) => known == Some(true) && unused,
                };
                let word = words().any(|(word, _)| word == class);
                free && !word && !taken.contains(&class) && !uses.contains_key(class.as_str())
            });
            let Some(name) = found else {
                continue;
            };
            let named = format!("{prefix}-{name}");
            match namespace {
                Some(ns) => {
                    let list = match value.contains("var(") {
                        true => &mut names.texts,
                        false => &mut names.values,
                    };
                    let definition = (format!("{ns}{name}"), value.clone());
                    if !list.contains(&definition) {
                        list.push(definition);
                    }
                    keys.insert((ns, value), name.clone());
                }
                None => {
                    names.own.insert(named.clone(), decls[0].clone());
                }
            }
            taken.insert(named.clone());
            names.renamed.insert(class.to_owned(), named);
        }
        names
    }

    /// The class string with those names.
    pub fn rename(&self, classes: &str) -> String {
        let all = classes.split_ascii_whitespace().map(|class| {
            let body = body(class);
            match self.renamed.get(body) {
                Some(name) => format!("{}{name}", &class[..class.len() - body.len()]),
                None => class.to_owned(),
            }
        });
        all.collect::<Vec<_>>().join(" ")
    }

    pub fn len(&self) -> usize {
        self.renamed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.renamed.is_empty()
    }

    /// The definitions, as CSS for Tailwind.
    pub fn css(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "/* Values that the pages use more than once and that the site has no name for. */\n",
        );
        for (kind, list) in [("@theme", &self.values), ("@theme inline", &self.texts)] {
            let mut list: Vec<_> = list.iter().collect();
            list.sort();
            if !list.is_empty() {
                let lines = list.iter().map(|(n, v)| format!("  {n}: {v};\n"));
                out.push_str(&format!("{kind} {{\n{}}}\n", lines.collect::<String>()));
            }
        }
        for (name, (property, value)) in &self.own {
            out.push_str(&format!("@utility {name} {{\n  {property}: {value};\n}}\n"));
        }
        out
    }

    /// Give up the names for which Tailwind does not write what it writes for the value itself.
    /// Returns how many those are.
    pub fn check(&mut self, tailwind: &Path, theme_css: &str) -> Result<usize> {
        if self.is_empty() {
            return Ok(0);
        }
        let input = format!("{theme_css}\n{}\n@tailwind utilities;\n", self.css());
        let candidates: Vec<String> = (self.renamed.iter())
            .flat_map(|(a, b)| [a.clone(), b.clone()])
            .collect();
        let sheet = css::parse_sheet(&tailwind::compile(tailwind, &input, &candidates)?);
        let mut written: HashMap<String, String> = HashMap::new();
        for node in &sheet.nodes {
            if let Node::Style(rule) = node
                && let Some(Simple::Class(class)) = rule
                    .selectors
                    .0
                    .first()
                    .and_then(|s| s.compounds.last())
                    .and_then(|c| c.simples.first())
            {
                let mut text = String::new();
                css::write_node(node, 0, &mut text);
                let text = text.split_once('{').map_or("", |(_, t)| t).to_owned();
                written.entry(class.clone()).or_default().push_str(&text);
            }
        }
        let known: Vec<(String, &String)> = (self.values.iter().chain(&self.texts))
            .map(|(n, v)| (format!("var({n})"), v))
            .collect();
        let plain = |text: &str| text.split_whitespace().collect::<String>();
        let css_of = |class: &str| {
            let mut text = written.get(class).cloned()?;
            for (name, value) in &known {
                text = text.replace(name, value);
            }
            Some(plain(&text))
        };
        let wrong: Vec<String> = (self.renamed.iter())
            .filter(|(a, b)| css_of(a).is_none() || css_of(a) != css_of(b))
            .map(|(a, _)| a.clone())
            .collect();
        for class in &wrong {
            self.renamed.remove(class);
        }
        Ok(wrong.len())
    }
}

#[cfg(test)]
mod tests {
    use super::super::classes::tests::speller;
    use super::*;

    #[test]
    fn no_value_is_named_as_a_step_of_the_scale_is_looked_up() {
        assert_eq!(slug("87.75px", true), "87_75px");
        assert_eq!(slug("1.5", true), "1-5");
        assert_eq!(slug("scale(1.5)", true), "scale-1_5");
        assert_eq!(slug("-0.6em", true), "neg0_6em");
    }

    #[test]
    fn only_values_that_one_page_repeats_get_a_name() {
        let speller = speller("@theme { --color-ink: #111 }", Some(4.0));
        let odd = "w-[37.5%] hover:transition-[opacity,translate]";
        let pages = [
            vec![
                odd,
                "transition-[opacity,translate] w-[531.498px] [--x:1px]",
            ],
            vec!["w-[531.498px] w-[41%] [--x:1px]"],
            vec!["w-[531.498px] w-[531.498px] w-[41%] [--x:1px] [--x:1px]"],
        ];
        let names = Names::of(&pages, &speller.theme, &|_| false);
        assert_eq!(names.len(), 1, "{}", names.css());
        let renamed = names.rename(odd);
        assert_eq!(renamed, "w-[37.5%] hover:transition-opacity-translate");
        assert!(names.css().contains("opacity-translate"), "{}", names.css());
    }
}
