//! What the parts of a page are called: as their authors called them where the capture still says
//! so, else after the landmark they are, the heading they hold or what they stand in.
use super::tree::{Element, Mark, Node};
use super::unify::{Found, Given, Place};
use crate::semantic::components::{
    camel, identifier_or_pascal, is_component_name, is_latin, is_state_class, is_utility_class,
    pascal, words,
};
use std::collections::BTreeSet;

/// What the capture says about an element that its markup no longer does.
#[derive(Debug, Clone, Default)]
pub struct Hint {
    /// `data-component`
    pub component: Option<String>,
    /// Does anything else in the page have the same?
    pub is_common: bool,
    /// Classes that say what it is, not how it looks, and that no other element of the page has.
    pub classes: Vec<String>,
    /// The others that say what it is.
    pub common: Vec<String>,
}

pub type Hints<'a> = &'a dyn Fn(Mark) -> Hint;

/// Classes that a build made: a hash behind a name, or only one.
fn authored(class: &str) -> Option<String> {
    let class = class.trim_matches('_');
    let modules = class.split_once("_module__").map(|(block, rest)| {
        let element = rest.split("__").nth(1).or(rest.split("__").next());
        (block, element.unwrap_or_default())
    });
    if let Some((block, element)) = modules {
        return Some(format!("{block} {element}"));
    }
    let vowel = |w: &String| w.contains(['a', 'e', 'i', 'o', 'u', 'y']);
    let said = words(class);
    let real = said
        .iter()
        .all(|w| w.len() >= 2 && (vowel(w) || w.len() <= 3));
    (real && !said.is_empty()).then(|| class.to_owned())
}

pub fn classes<'a>(all: impl Iterator<Item = &'a String>) -> Vec<String> {
    all.filter(|c| !is_state_class(c) && !is_utility_class(c) && c.len() >= 3)
        .filter_map(|c| authored(c))
        .collect()
}

const MAX_WORDS: usize = 4;

/// What an element is, by its tag and what it holds.
pub fn noun(e: &Element, of_page: bool) -> &'static str {
    let mut has = BTreeSet::new();
    e.each(&mut |e| {
        has.insert(e.tag.clone());
    });
    let any = |tags: &[&str]| tags.iter().any(|t| has.contains(*t));
    match e.tag.as_str() {
        "li" => "Item",
        "article" => "Card",
        "tr" => "Row",
        "table" => "Table",
        "dl" | "ul" | "ol" => "List",
        "figure" => "Figure",
        "form" => "Form",
        "nav" => "Nav",
        "header" => "Header",
        "footer" => "Footer",
        "aside" => "Aside",
        "svg" => "Icon",
        "" => match e.children.first() {
            Some(Node::Element(e)) if e.tag == "path" => "Paths",
            Some(Node::Element(e)) if e.tag == "li" => "Items",
            _ => "Parts",
        },
        "picture" | "img" => "Image",
        "video" | "canvas" => "Media",
        "blockquote" => "Quote",
        "button" => "Button",
        "label" | "span" => "Label",
        "summary" => "Summary",
        "a" if any(&["img", "picture", "h2", "h3", "h4"]) => "Card",
        "a" => "Link",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "Heading",
        tag if !e.is_html() => {
            const PARTS: &[&str] = &[
                "Item", "Trigger", "Panel", "Content", "Link", "Button", "Card",
            ];
            PARTS
                .iter()
                .find(|p| tag.ends_with(*p))
                .copied()
                .unwrap_or("Block")
        }
        _ if of_page => "Section",
        _ if any(&["h2", "h3", "h4", "h5"]) && any(&["img", "picture", "svg", "a"]) => "Card",
        _ if any(&["form", "input"]) => "Form",
        _ if any(&["ul", "ol"]) => "List",
        _ if any(&["img", "picture", "video"]) => "Figure",
        _ if any(&["a", "button"]) => "Links",
        _ if any(&["p"]) => "Text",
        _ if any(&["svg"]) => "Art",
        _ => "Block",
    }
}

const LOOSE: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "to", "for", "with", "in", "on", "is", "are", "your",
    "our", "we", "at", "by", "from", "that", "it", "its", "s", "re", "ll", "ve", "t", "you",
    "this", "as", "be", "more", "can", "how", "what", "why", "section",
];
const MONTHS: &[&str] = &[
    "jan",
    "feb",
    "mar",
    "apr",
    "may",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
    "january",
    "february",
    "march",
    "april",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn is_loose(word: &str) -> bool {
    LOOSE.contains(&word.to_lowercase().as_str())
}

/// The words of a text that can name something: not its number, no date and no code.
fn telling(text: &str) -> Vec<String> {
    let is_code = |c: char| "<>{}=\\;()[]_$#@|`".contains(c);
    if !is_latin(text) || text.contains(is_code) || text.trim_start().starts_with('.') {
        return Vec::new();
    }
    let parts = text.split(|c: char| c.is_whitespace() || "-/–—&+,:".contains(c));
    let mut said: Vec<String> = parts
        .map(|w| {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric());
            let w = w.split(['\'', '’']).next().unwrap_or(w);
            w.chars().filter(|c| c.is_alphanumeric()).collect()
        })
        .filter(|w: &String| !w.is_empty())
        .collect();
    let digits = |w: &String| w.starts_with(|c: char| c.is_ascii_digit());
    let start = said.iter().position(|w| !digits(w)).unwrap_or(said.len());
    said.drain(..start);
    // `December 10, 2026` and `Page 1 of 17` say where, not what.
    let is_date = said
        .iter()
        .any(|w| MONTHS.contains(&w.to_lowercase().as_str()));
    let counts = said.iter().filter(|w| digits(w)).count();
    if counts > 0 && (is_date || said.len() <= 6) {
        Vec::new()
    } else {
        said
    }
}

/// A short text as a name.
fn short(text: &str) -> Option<String> {
    let said = telling(text);
    let letters = said.iter().any(|w| w.len() > 1 && !is_loose(w));
    let whole: usize = said.iter().map(String::len).sum();
    (said.len() <= MAX_WORDS && letters && whole <= 32).then(|| pascal(&said.join(" ")))
}

/// The first heading in it, or the title that a component in it is given.
fn heading(e: &Element) -> Option<String> {
    let mut found = None;
    e.each(&mut |e| {
        if found.is_some() {
            return;
        }
        if matches!(e.tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            found = Some(e.texts().join(" "));
        } else if !e.is_html()
            && let Some(title) = e.str("title")
        {
            found = Some(title.to_owned());
        }
    });
    found.filter(|f| !f.trim().is_empty())
}

/// The first words of a longer text that say something.
fn beginning(text: &str) -> Option<String> {
    let said: Vec<String> = (telling(text).into_iter())
        .filter(|w| !is_loose(w))
        .collect();
    let two = said.iter().take(2).map(String::len).sum::<usize>() >= 10;
    let start: Vec<String> = said.into_iter().take(if two { 2 } else { 3 }).collect();
    (!start.is_empty()).then(|| pascal(&start.join(" ")))
}

pub fn with(name: &str, noun: &str) -> String {
    match name.to_lowercase().ends_with(&noun.to_lowercase()) {
        true => name.to_owned(),
        false => format!("{name}{noun}"),
    }
}

/// Names for a component, best first.
pub struct Names {
    /// What the capture calls it, or what it says.
    pub said: Vec<String>,
    /// Where it stands.
    pub place: String,
    pub noun: &'static str,
}

impl Names {
    pub fn all(&self) -> Vec<String> {
        let place = std::iter::once(with(&self.place, self.noun));
        self.said.iter().cloned().chain(place).collect()
    }
}

/// `CommercialIntelligence` for `articles-commercial-intelligence-with-infinite-memory`.
pub fn page(ns: &str) -> String {
    let said = words(ns);
    if said.len() <= 3 {
        return pascal(ns);
    }
    let telling: Vec<String> = said[1..].iter().filter(|w| !is_loose(w)).cloned().collect();
    let start = if telling.len() < 2 {
        &said[..2]
    } else {
        &telling[..2]
    };
    let name = pascal(&start.join(" "));
    if is_component_name(&name) {
        name
    } else {
        pascal(ns)
    }
}

const NOUNS: &[&str] = &[
    "Section", "Card", "List", "Text", "Links", "Block", "Item", "Figure", "Form", "Tabs", "Nav",
];

/// `Pricing` for `PricingSection`
pub fn without_noun(name: &str) -> String {
    let bare = NOUNS.iter().find_map(|n| name.strip_suffix(n));
    bare.filter(|b| b.len() > 2).unwrap_or(name).to_owned()
}

/// `all`: the places it is written for; `parent`: the component or page they stand in; `always`:
/// what it says in each of them.
pub fn component(
    all: &[&Element],
    parent: &str,
    of_page: bool,
    always: &[&str],
    hints: Hints<'_>,
) -> Names {
    let first = all[0];
    let noun = noun(first, of_page);
    let known: Vec<Hint> = all.iter().map(|e| hints(e.mark)).collect();
    let mut out: Vec<String> = Vec::new();
    let single = all.len() == 1;
    // `Section` alone could be any.
    let component = (known[0].component.as_ref())
        .filter(|name| known.iter().all(|h| h.component.as_ref() == Some(name)))
        .map(|name| identifier_or_pascal(name))
        .filter(|name| words(name).len() > 1 || !NOUNS.contains(&name.as_str()));
    let is_common = single && known[0].is_common;
    out.extend(component.clone().filter(|_| !is_common));
    match first.tag.as_str() {
        "header" if of_page => out.push("SiteHeader".into()),
        "footer" if of_page => out.push("SiteFooter".into()),
        _ => {}
    }
    let of_classes = |list: &dyn Fn(&Hint) -> Vec<String>| {
        let of_all = |c: &String| known[1..].iter().all(|h| list(h).contains(c));
        let mut named: Vec<String> = list(&known[0]).into_iter().filter(of_all).collect();
        // `block__element` is the most specific, then the longest.
        named.sort_by_key(|c| (!c.contains("__"), std::cmp::Reverse(c.len())));
        let named: Vec<String> = named.iter().map(|c| pascal(c)).collect();
        let (long, short): (Vec<_>, Vec<_>) = named.into_iter().partition(|n| words(n).len() > 1);
        let mut out = long;
        out.extend(short.iter().map(|n| with(n, noun)));
        out
    };
    // A class that only this element has names it. One that its neighbours share does so for all
    // of them together.
    let own = |h: &Hint| h.classes.clone();
    let any = |h: &Hint| [h.classes.clone(), h.common.clone()].concat();
    out.extend(of_classes(if single { &own } else { &any }));
    let same = |f: &dyn Fn(&Element) -> Option<String>| {
        let name = f(first)?;
        let mut others = all[1..].iter();
        others.all(|e| f(e).as_ref() == Some(&name)).then_some(name)
    };
    let said = [
        same(&|e| e.str("aria-label").and_then(short)),
        same(&|e| heading(e).as_deref().and_then(short)),
        same(&|e| {
            e.str("id")
                .filter(|id| !is_utility_class(id))
                .and_then(short)
        }),
    ];
    out.extend(said.iter().flatten().map(|name| with(name, noun)));
    if single {
        out.extend(
            heading(first)
                .as_deref()
                .and_then(beginning)
                .map(|n| with(&n, noun)),
        );
        out.extend(component);
        out.extend(of_classes(&any));
        let texts = first.texts();
        let mut texts = texts
            .iter()
            .filter(|t| words(t).iter().any(|w| w.len() > 2));
        let text = texts.find_map(|t| short(t).or_else(|| beginning(t)));
        out.extend(text.map(|n| with(&n, noun)));
        let mut alt = None;
        first.each(&mut |e| alt = alt.take().or(e.str("alt").and_then(beginning)));
        out.extend(alt.map(|n| with(&n, noun)));
    } else {
        // What all of them say.
        let mut texts = always
            .iter()
            .filter(|t| words(t).iter().any(|w| w.len() > 2));
        let text = texts.find_map(|t| short(t).or_else(|| beginning(t)));
        out.extend(text.map(|n| with(&n, noun)));
    }
    out.retain(|n| is_component_name(n));
    Names {
        said: out,
        place: parent.to_owned(),
        noun,
    }
}

/// Names that a prop cannot have.
const TAKEN: &[&str] = &[
    "key",
    "ref",
    "default",
    "class",
    "for",
    "in",
    "new",
    "return",
    "switch",
    "case",
    "if",
    "else",
    "function",
    "var",
    "let",
    "const",
    "typeof",
    "delete",
    "do",
    "while",
    "with",
    "this",
    "null",
    "true",
    "false",
    "enum",
    "export",
    "import",
    "super",
    "try",
    "catch",
    "throw",
    "void",
    "yield",
    "await",
    "static",
    "package",
    "private",
    "public",
    "interface",
    "isCurrent",
    "undefined",
];

/// The word for an element in the name of a prop.
fn word(tag: &str, mark: Mark, hints: Hints<'_>) -> String {
    let hint = hints(mark);
    let element = hint.classes.into_iter().chain(hint.common).find_map(|c| {
        let e = c.split_once("__")?.1.split("--").next()?.to_owned();
        (words(&e).len() <= 2).then(|| camel(&e))
    });
    if let Some(element) = element.filter(|e| !e.is_empty()) {
        return element;
    }
    match tag {
        "img" | "picture" | "source" => "image",
        "svg" | "path" | "use" | "g" | "rect" | "circle" => "icon",
        "a" => "link",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "title",
        "p" => "text",
        "span" | "div" => "label",
        "li" => "item",
        "ul" | "ol" => "list",
        "button" => "button",
        "time" => "date",
        "input" | "textarea" | "select" => "field",
        "" => "content",
        tag if tag.ends_with("Trigger") || tag.ends_with("Title") => "title",
        tag if tag.ends_with("Description") => "text",
        tag if tag.ends_with("Panel") || tag.ends_with("Content") => "content",
        tag => return camel(tag),
    }
    .to_owned()
}

/// Names for the props of a component, in the order of its slots.
pub fn props(slots: &[Found], hints: Hints<'_>, reserved: &BTreeSet<String>) -> Vec<String> {
    let mut taken: BTreeSet<String> = reserved.clone();
    taken.extend(TAKEN.iter().map(|t| (*t).to_owned()));
    let mut out = vec![String::new(); slots.len()];
    for (at, slot) in slots.iter().enumerate() {
        if let Place::Local(name) = &slot.place {
            out[at] = name.clone();
            taken.insert(name.clone());
        }
    }
    // One place for whatever stands between the tags of the component.
    let text = |s: &&Found| matches!(s.place, Place::Text | Place::Nodes);
    let nodes = |s: &Found| matches!(s.place, Place::Nodes);
    let within: Vec<usize> = (0..slots.len()).filter(|i| text(&&slots[*i])).collect();
    let mut open: Vec<usize> = within
        .iter()
        .copied()
        .filter(|i| nodes(&slots[*i]))
        .collect();
    if open.is_empty() && within.len() == 1 {
        open = within.clone();
    }
    // Markup that fills a place reads best as children: the largest.
    let size = |i: &usize| {
        let of = |g: &Option<Given>| match g {
            Some(Given::Nodes(n)) => {
                let mut size = 0;
                super::tree::each(n, &mut |_| size += 1);
                size
            }
            _ => 0,
        };
        slots[*i].values.iter().map(of).max()
    };
    let only_icons = |i: usize| {
        let icon =
            |n: &Node| matches!(n, Node::Element(e) if e.tag == "svg" || e.tag.ends_with("Icon"));
        let mut values = slots[i].values.iter().flatten();
        values.all(|v| matches!(v, Given::Nodes(n) if n.iter().all(icon)))
    };
    if let Some(at) = (open
        .iter()
        .copied()
        .filter(|i| !only_icons(*i) || open.len() == 1 && within.len() == 1))
    .max_by_key(size)
    {
        out[at] = "children".into();
    }
    taken.insert("children".into());
    for (at, slot) in slots.iter().enumerate() {
        if !out[at].is_empty() {
            continue;
        }
        let around: Vec<String> = slot
            .around
            .iter()
            .map(|(tag, m)| word(tag, *m, hints))
            .collect();
        let nearest = around.last().cloned().unwrap_or_default();
        let depth = slot.around.len();
        let join = |a: &str, b: &str| camel(&format!("{a} {b}"));
        let mut names: Vec<String> = Vec::new();
        match &slot.place {
            Place::Attr(attr) => {
                let plain = attr.strip_prefix("data-").unwrap_or(attr);
                let plain = if plain == "aria-label" {
                    "label"
                } else {
                    plain
                };
                let own = match plain.contains(['-', ':']) {
                    true => camel(plain),
                    false => plain.to_owned(),
                };
                if depth <= 1 || !matches!(plain, "className" | "style" | "id" | "width" | "height")
                {
                    names.push(own.clone());
                }
                names.push(join(&nearest, &own));
                names.extend(around.iter().rev().skip(1).map(|a| join(a, &own)));
            }
            Place::Text => {
                names.push(match nearest.as_str() {
                    "text" => "description".into(),
                    other => other.to_owned(),
                });
                names.extend(["label", "text", "note", "detail"].map(str::to_owned));
            }
            Place::Nodes => {
                if only_icons(at) {
                    names.push("icon".into());
                }
                if nearest != "content" {
                    names.push(join(&nearest, "content"));
                }
                names.push("content".into());
                names.extend(["extra", "aside", "more"].map(str::to_owned));
            }
            Place::Local(_) => {}
        }
        let good = |n: &String| !n.is_empty() && n.starts_with(|c: char| c.is_ascii_lowercase());
        names.retain(good);
        let base = names.first().cloned().unwrap_or_else(|| "value".into());
        let numbered = (2..).map(|i| format!("{base}{i}"));
        let mut all = names.into_iter().chain(numbered);
        let name = all.find(|n| !taken.contains(n)).unwrap_or(base);
        taken.insert(name.clone());
        out[at] = name;
    }
    out
}
