//! What two parts of a project both say though they are built differently, such as the footer of
//! the home page and the one of all others: the links, the pictures and the texts stand in one
//! file, and each part only says how they look in it.
use super::tree::{Attr, Code, Decl, Element, Import, Node, Piece, Value};
use super::{Module, World, names};
use crate::semantic::components::{camel, words};
use crate::semantic::emit::{kebab, prop_key, ts_string_lit};
use std::collections::{BTreeMap, BTreeSet};

/// How much of what the two say has to be the same.
const ALIKE: f64 = 0.6;
/// Fewer things are as easy to write twice.
const ENOUGH: usize = 3;

/// Attributes that say what something is, not how it looks in one place.
const TELLING: &[&str] = &[
    "alt",
    "aria-label",
    "download",
    "height",
    "href",
    "hrefLang",
    "rel",
    "src",
    "srcSet",
    "target",
    "title",
    "width",
];

/// One thing that is said: a text, or what an element brings beside its look.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Text(String),
    Props {
        attrs: Vec<(String, String)>,
        text: Option<String>,
    },
}

/// A file of what several parts say.
#[derive(Debug, Clone)]
pub struct Content {
    pub name: String,
    pub file: String,
    pub all: Vec<(String, Said)>,
}

impl Content {
    pub fn written(&self) -> String {
        let mut out = format!(
            "// What several components say. How it looks is up to each of them.\nexport const {} = {{\n",
            self.name
        );
        for (key, said) in &self.all {
            match said {
                Said::Text(text) => out.push_str(&format!("  {key}: {},\n", ts_string_lit(text))),
                Said::Props { attrs, text } => {
                    let props = attrs.iter().map(|(name, value)| (prop_key(name), value));
                    let text = text.iter().map(|text| ("children".to_owned(), text));
                    let props: Vec<String> = (props.chain(text))
                        .map(|(name, value)| format!("{name}: {}", ts_string_lit(value)))
                        .collect();
                    let line = format!("  {key}: {{ {} }},\n", props.join(", "));
                    if line.len() <= super::print::WIDTH {
                        out.push_str(&line);
                        continue;
                    }
                    let props: String = props.iter().map(|p| format!("    {p},\n")).collect();
                    out.push_str(&format!("  {key}: {{\n{props}  }},\n"));
                }
            }
        }
        out + "} as const\n"
    }
}

/// The one text between the tags of an element of HTML.
fn only_text(e: &Element) -> Option<&str> {
    match &e.children[..] {
        [Node::Text(text)] if e.is_html() => Some(text),
        _ => None,
    }
}

fn is_word(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphabetic()).count() > 2
}

/// By what a thing is known in both parts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Link(String, String),
    Picture(String, String),
    Text(String),
}

fn key(e: &Element) -> Option<Key> {
    let whole = !e
        .attrs
        .iter()
        .any(|a| a.name == "..." || a.value.is_current());
    let own = |name: &str| e.str(name).map(str::to_owned);
    let text = only_text(e);
    match e.tag.as_str() {
        "a" if whole && e.attr("href").is_some() => {
            let label = text.map(str::to_owned).or_else(|| own("aria-label"))?;
            Some(Key::Link(own("href")?, label))
        }
        "img" if whole => Some(Key::Picture(own("src")?, own("alt")?)),
        _ => text.filter(|t| is_word(t)).map(|t| Key::Text(t.to_owned())),
    }
}

/// Everything that a component says itself.
fn says(m: &Module) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    m.each(&mut |e| {
        for n in &e.children {
            out.extend(match n {
                Node::Text(text) => Some(text.trim()).filter(|t| !t.is_empty()),
                _ => None,
            });
        }
        let telling = ["href", "src", "alt", "aria-label", "title"];
        out.extend(telling.iter().filter_map(|name| e.str(name)));
    });
    out
}

fn attrs(e: &Element) -> Vec<(String, String)> {
    let telling = e
        .attrs
        .iter()
        .filter(|a| TELLING.contains(&a.name.as_str()));
    let said = telling.filter_map(|a| match &a.value {
        Value::Str(value) => Some((a.name.clone(), value.clone())),
        _ => None,
    });
    said.collect()
}

/// `joinUs` for "Join Us"
fn called(key: &Key) -> String {
    let (text, noun) = match key {
        Key::Link(_, text) | Key::Text(text) => (text, ""),
        Key::Picture(_, text) => (text, " image"),
    };
    let is_number = |w: &String| w.chars().all(|c| c.is_ascii_digit());
    let said = words(text).into_iter().skip_while(is_number);
    let said: Vec<String> = said.take(4).collect();
    let name = camel(&format!("{}{noun}", said.join(" ")));
    let is_name = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_alphanumeric());
    match (is_name, key) {
        (true, _) => name,
        (_, Key::Link(..)) => "link".into(),
        (_, Key::Picture(..)) => "image".into(),
        (_, Key::Text(_)) => "text".into(),
    }
}

impl World<'_> {
    pub(super) fn share_content(&mut self, spoken_for: &BTreeSet<String>) {
        let own: Vec<usize> = (0..self.modules.len())
            .filter(|i| !self.modules[*i].is_page)
            .collect();
        let said: BTreeMap<usize, BTreeSet<&str>> = (own.iter())
            .map(|i| (*i, says(&self.modules[*i])))
            .collect();
        let alike = |a: usize, b: usize| {
            let (a, b) = (&said[&a], &said[&b]);
            let shared = a.intersection(b).count();
            shared >= ENOUGH && shared as f64 >= ALIKE * a.len().max(b.len()) as f64
        };
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for i in own {
            match groups.iter_mut().find(|g| alike(g[0], i)) {
                Some(group) => group.push(i),
                None => groups.push(vec![i]),
            }
        }
        // Whoever says enough of it takes it from the same file, such as the header of the page.
        let own: Vec<Vec<Key>> = groups.iter().map(|g| self.keys(&g[..1])).collect();
        let (many, single): (Vec<_>, Vec<_>) =
            groups.into_iter().zip(own).partition(|g| g.0.len() > 1);
        let many = many.into_iter().map(|(group, _)| {
            let keys = self.in_common(&group);
            (group, keys)
        });
        let mut out: Vec<(Vec<usize>, Vec<Key>)> = Vec::new();
        for (mut group, mut keys) in many.chain(single) {
            while let Some(at) = out.iter().position(|(_, own)| {
                let shared = own.iter().filter(|key| keys.contains(*key));
                shared.count() >= ENOUGH
            }) {
                group.extend(out.remove(at).0);
                group.sort_unstable();
                keys = self.in_common(&group);
            }
            if group.len() > 1 {
                out.push((group, keys));
            }
        }
        for (group, keys) in out {
            if keys.len() >= ENOUGH {
                self.say_once(&group, keys, spoken_for);
            }
        }
    }

    /// In the order of the first part, what more than one of them says.
    fn in_common(&self, group: &[usize]) -> Vec<Key> {
        let all: Vec<Vec<Key>> = group.iter().map(|i| self.keys(&[*i])).collect();
        let times = |key: &Key| all.iter().filter(|own| own.contains(key)).count();
        let mut keys = self.keys(group);
        keys.retain(|key| times(key) > 1);
        keys
    }

    fn keys(&self, group: &[usize]) -> Vec<Key> {
        let mut out = Vec::new();
        for i in group {
            self.modules[*i].each(&mut |e| {
                if let Some(key) = key(e).filter(|key| !out.contains(key)) {
                    out.push(key);
                }
            });
        }
        out
    }

    fn say_once(&mut self, group: &[usize], keys: Vec<Key>, spoken_for: &BTreeSet<String>) {
        // What an element brings wherever it stands.
        let mut found: BTreeMap<Key, Vec<(String, String)>> = BTreeMap::new();
        for i in group {
            self.modules[*i].each(&mut |e| {
                let Some(key) = key(e) else { return };
                let own = attrs(e);
                let all = found.entry(key).or_insert_with(|| own.clone());
                all.retain(|a| own.contains(a));
            });
        }
        let mut taken: BTreeMap<String, usize> = BTreeMap::new();
        let mut all: Vec<(Key, String, Said)> = Vec::new();
        for key in keys {
            let attrs = &found[&key];
            let said = match &key {
                Key::Text(text) => Said::Text(text.clone()),
                Key::Picture(..) => Said::Props {
                    attrs: attrs.clone(),
                    text: None,
                },
                Key::Link(_, label) => Said::Props {
                    text: (!attrs.iter().any(|a| a.0 == "aria-label" && a.1 == *label))
                        .then(|| label.clone()),
                    attrs: attrs.clone(),
                },
            };
            let name = called(&key);
            let times = taken.entry(name.clone()).or_default();
            *times += 1;
            let name = match *times {
                1 => name,
                n => format!("{name}{n}"),
            };
            all.push((key, name, said));
        }
        let (name, file) = self.content_name(group, spoken_for);
        let by_key: BTreeMap<&Key, (&str, &Said)> =
            (all.iter()).map(|(k, n, s)| (k, (n.as_str(), s))).collect();
        for i in group {
            let m = &mut self.modules[*i];
            let mut times = 0;
            m.each_mut(&mut |e| {
                let Some((key, said)) = key(e).and_then(|k| by_key.get(&k)) else {
                    return;
                };
                times += 1;
                let code = Code {
                    pieces: vec![Piece::Text(format!("{name}.{key}"))],
                    uses: BTreeSet::from([name.clone()]),
                    binds: BTreeSet::new(),
                };
                match said {
                    Said::Text(_) => e.children = vec![Node::Code(code)],
                    Said::Props { attrs, text } => {
                        e.attrs
                            .retain(|a| !attrs.iter().any(|(name, _)| *name == a.name));
                        e.attrs.push(Attr {
                            name: "...".into(),
                            value: Value::Code(code),
                        });
                        if text.is_some() {
                            e.children.clear();
                        }
                    }
                }
            });
            if times > 0 {
                let import = Import {
                    from: super::import_path(&file),
                    name: name.clone(),
                    is_type: false,
                };
                m.scope.insert(name.clone(), Decl::Import(import));
            }
        }
        let all = all
            .into_iter()
            .map(|(_, name, said)| (name, said))
            .collect();
        self.contents.push(Content { name, file, all });
    }

    /// `footerContent` for what `SiteFooter` and `HomeFooterPanel` say.
    fn content_name(&self, group: &[usize], spoken_for: &BTreeSet<String>) -> (String, String) {
        let first = &self.modules[group[0]];
        let of = |i: &usize| words(&kebab(&self.modules[*i].name));
        let mut common = of(&group[0]);
        common.retain(|word| group.iter().all(|i| of(i).contains(word)));
        let mut routes: BTreeSet<&String> = BTreeSet::new();
        group
            .iter()
            .for_each(|i| routes.extend(&self.modules[*i].routes));
        let (dir, of_all) = match routes.len() {
            0 | 1 => (first.ns.as_str(), names::page(&first.ns)),
            _ => ("shared", "site".to_owned()),
        };
        let of_name = match common.is_empty() {
            true => of_all,
            false => common.join(" "),
        };
        let base = camel(&format!("{of_name} content"));
        let numbered = (2..).map(|n| format!("{base}{n}"));
        let mut all = std::iter::once(base.clone()).chain(numbered);
        let file = |name: &str| format!("src/data/{dir}/{}.ts", kebab(name));
        let free = |name: &String| {
            self.is_free(name)
                && !spoken_for.contains(&file(name))
                && !self.contents.iter().any(|c| c.name == *name)
        };
        let name = all.find(free).unwrap_or(base);
        let file = file(&name);
        (name, file)
    }
}
