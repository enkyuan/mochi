//! Trees of markup as TSX.
use super::tree::{Attr, Code, Element, Node, Piece, Value};
use crate::semantic::emit::{attr_value, jsx_text, ts_string_lit};

/// How long a line may be when it can be broken.
pub const WIDTH: usize = 100;

fn pad(indent: usize) -> String {
    "  ".repeat(indent)
}

/// The one text of an element between its tags, or `None` for one that JSX would change.
fn plain(text: &str) -> Option<String> {
    let space = |c: char| c == ' ';
    let inside = text.contains(['\n', '\t', '\r']) || text.contains("  ");
    if inside || text.starts_with(space) || text.ends_with(space) || text.is_empty() {
        return None;
    }
    Some(jsx_text(text))
}

/// A text among other children, on lines of its own.
fn text_lines(text: &str) -> String {
    if let Some(plain) = plain(text) {
        return plain;
    }
    let inner = text.trim_matches(' ');
    let around = |blank: bool| if blank { "{' '}" } else { "" };
    match plain(inner) {
        Some(plain) if text.len() - inner.len() <= 2 => {
            let (before, after) = (text.starts_with(' '), text.ends_with(' '));
            format!("{}{plain}{}", around(before), around(after))
        }
        _ => format!("{{{}}}", ts_string_lit(text)),
    }
}

/// Code whose own lines are moved to where it stands now.
pub fn code(c: &Code, indent: usize) -> String {
    let texts = c.pieces.iter().filter_map(|p| match p {
        Piece::Text(t) => Some(t.as_str()),
        Piece::Jsx(_) => None,
    });
    let leading = |l: &str| l.len() - l.trim_start().len();
    // The least indented line says where it stood. A line in a template is part of its text.
    let lines = texts.clone().flat_map(|t| t.split('\n').skip(1));
    let shown = lines.filter(|l| !l.trim().is_empty());
    let least = shown.map(leading).min();
    let least = least.filter(|_| !texts.clone().any(|t| t.contains('`')));
    let mut out = String::new();
    for p in &c.pieces {
        match p {
            Piece::Text(t) => {
                for (i, line) in t.split('\n').enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    match least.filter(|_| i > 0) {
                        Some(_) if line.is_empty() => {}
                        Some(least) => {
                            out.push_str(&pad(indent));
                            out.push_str(&" ".repeat(leading(line).saturating_sub(least)));
                            out.push_str(line.trim_start());
                        }
                        None => out.push_str(line),
                    }
                }
            }
            Piece::Jsx(e) => {
                // After a bracket at the end of a line it stands on lines of its own.
                let at = match out.rsplit_once('\n') {
                    Some((_, line)) => leading(line) / 2,
                    None => indent,
                };
                out.push_str(element(e, at).trim());
            }
        }
    }
    out
}

/// Where a link leads, as code.
fn href(e: &Element) -> String {
    match e.attr("href") {
        Some(Value::Slot(slot)) => slot.clone(),
        Some(Value::Str(href)) => ts_string_lit(href),
        _ => "''".to_owned(),
    }
}

pub fn attr(a: &Attr, e: &Element, indent: usize) -> String {
    let name = &a.name;
    match &a.value {
        Value::Flag => name.clone(),
        Value::Str(s) => format!("{name}={}", attr_value(s)),
        Value::Slot(slot) => format!("{name}={{{slot}}}"),
        Value::Class { base, slot } => {
            let base = base
                .replace('\\', "\\\\")
                .replace('`', "\\`")
                .replace("${", "\\${");
            format!("{name}={{`{base} ${{{slot}}}`}}")
        }
        Value::Nodes(nodes) => format!("{name}={{{}}}", value(nodes, indent)),
        Value::Current(said) => {
            format!(
                "{name}={{isCurrent({}) ? {} : undefined}}",
                href(e),
                ts_string_lit(said)
            )
        }
        Value::CurrentClass { base, said, other } => {
            let of = |more: &str| ts_string_lit(format!("{base} {more}").trim());
            let (own, other) = (of(said), of(other));
            format!("{name}={{isCurrent({}) ? {own} : {other}}}", href(e))
        }
        Value::Code(c) if name == "..." => format!("{{...{}}}", code(c, indent)),
        Value::Code(c) => format!("{name}={{{}}}", code(c, indent)),
    }
}

/// Code that only names something, `footerContent.joinUs`.
fn path(c: &Code) -> Option<&str> {
    let [Piece::Text(text)] = &c.pieces[..] else {
        return None;
    };
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.');
    Some(text.trim()).filter(|t| !t.is_empty() && t.chars().all(part))
}

/// An element at an indent, with the end of its last line.
pub fn element(e: &Element, indent: usize) -> String {
    let own = pad(indent);
    let attrs: Vec<String> = e.attrs.iter().map(|a| attr(a, e, indent + 1)).collect();
    let tag = &e.tag;
    let fits = |s: &str| !s.contains('\n') && s.chars().count() <= WIDTH;
    let line = match attrs.is_empty() {
        true => format!("{own}<{tag}"),
        false => format!("{own}<{tag} {}", attrs.join(" ")),
    };
    let broken = || {
        let attrs: String = attrs.iter().map(|a| format!("{own}  {a}\n")).collect();
        format!("{own}<{tag}\n{attrs}{own}")
    };
    if e.children.is_empty() && !tag.is_empty() {
        return match fits(&format!("{line} />")) {
            true => format!("{line} />\n"),
            false => format!("{}/>\n", broken()),
        };
    }
    let open = match fits(&format!("{line}>")) || attrs.is_empty() {
        true => line,
        false => broken(),
    };
    // A component that takes a text as its children takes it in one piece.
    let whole = |s: &String| e.is_html() || !s.contains('{');
    let in_code = |t: &str| format!("{{{}}}", ts_string_lit(t));
    let short = match &e.children[..] {
        [Node::Text(t)] => Some(plain(t).filter(whole).unwrap_or_else(|| in_code(t))),
        [Node::Slot(slot)] => Some(format!("{{{slot}}}")),
        [Node::Code(c)] => path(c).map(|path| format!("{{{path}}}")),
        _ => None,
    };
    if let Some(short) = short.map(|s| format!("{open}>{s}</{tag}>"))
        && fits(&short)
    {
        return short + "\n";
    }
    if let [Node::Text(t)] = &e.children[..]
        && !e.is_html()
        && plain(t).filter(whole).is_none()
    {
        return format!("{open}>\n{own}  {}\n{own}</{tag}>\n", in_code(t));
    }
    format!("{open}>\n{}{own}</{tag}>\n", nodes(&e.children, indent + 1))
}

pub fn nodes(all: &[Node], indent: usize) -> String {
    let own = pad(indent);
    let one = |n: &Node| match n {
        Node::Element(e) => element(e, indent),
        Node::Text(t) => format!("{own}{}\n", text_lines(t)),
        Node::Slot(slot) => format!("{own}{{{slot}}}\n"),
        Node::Code(c) => format!("{own}{{{}}}\n", code(c, indent)),
    };
    all.iter().map(one).collect()
}

/// Nodes as the one value that a prop takes.
fn value(all: &[Node], indent: usize) -> String {
    match all {
        [Node::Text(t)] => ts_string_lit(t),
        [Node::Slot(slot)] => slot.clone(),
        [Node::Element(e)] => {
            let line = element(e, 0);
            let line = line.trim_end();
            if !line.contains('\n') && line.len() + indent * 2 <= WIDTH - 20 {
                return line.to_owned();
            }
            format!("(\n{}{})", element(e, indent + 1), pad(indent))
        }
        all => {
            let own = pad(indent);
            format!("(\n{own}  <>\n{}{own}  </>\n{own})", nodes(all, indent + 2))
        }
    }
}
