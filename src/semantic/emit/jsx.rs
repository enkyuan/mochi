//! Render a captured subtree as TSX. Pattern parts never come through here:
//! callers pass `overrides` that replace a node with component JSX. What this
//! drops or rewrites is counted in [`Stats`] and surfaced in the report.
use crate::references::{map_css, parse_srcset};
use crate::semantic::ir::{Doc, NodeId, Whitespace, ascii_ws, collapse_ws, is_blank};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

/// Maps a captured element to the `className` string of the emitted element.
/// The default keeps the original class names; the styles workstream replaces
/// this with Tailwind utilities backed by the central tokens.
pub trait StyleBridge {
    fn class_name(&self, doc: &Doc, node: NodeId, original: &[String]) -> String;
    /// Does the class string already carry what the element's inline `style` declares? (A
    /// translation of computed styles does; captured class names do not.)
    fn translates_inline_styles(&self) -> bool {
        false
    }
    /// Does the class string of a part, and of anything inside one, hold the looks of all the
    /// part's states, told apart by the attributes Base UI sets? (Captured class names show the
    /// one state the capture was in.)
    fn translates_states(&self) -> bool {
        false
    }
}

/// Maps an asset URL as written in the capture to the path the project serves it from.
pub type UrlMap<'a> = &'a dyn Fn(&str) -> Option<String>;

pub struct OriginalClasses;
impl StyleBridge for OriginalClasses {
    fn class_name(&self, _doc: &Doc, _node: NodeId, original: &[String]) -> String {
        original.join(" ")
    }
}

#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub inline_style_attributes_dropped: usize,
    pub state_classes_dropped: BTreeSet<String>,
    pub svg_subtrees: usize,
    pub nodes_emitted: usize,
    /// Components rendered through an override since the last drain (for imports).
    pub used_components: BTreeSet<String>,
    /// Nodes replaced by an override since the last drain.
    pub used_nodes: BTreeSet<NodeId>,
    /// Elements deliberately not emitted, by reason, since the last drain.
    pub elements_dropped: BTreeMap<String, usize>,
    /// Custom element tags (`core-tabs`) needing a JSX type declaration.
    pub custom_elements: BTreeSet<String>,
    /// Non-standard attributes carried through an object spread.
    pub custom_attributes: usize,
    /// Buttons tell the browser what to do, in attributes that need a type declaration.
    pub commands: bool,
}

#[derive(Clone)]
pub struct Jsx<'a> {
    pub doc: &'a Doc,
    pub style: &'a dyn StyleBridge,
    /// Rewrites asset URLs in `src`, `srcset` and `poster`.
    pub urls: Option<UrlMap<'a>>,
    /// Replace the whole node with this JSX.
    pub overrides: HashMap<NodeId, String>,
    /// Component name behind an override that is a component call.
    pub override_component: HashMap<NodeId, String>,
    /// Extra JSX attributes for a node (`onClick={...}`).
    pub extra_attrs: HashMap<NodeId, Vec<String>>,
    /// Text nodes replaced by an expression (`{title}`) in a component body.
    pub text_slots: HashMap<NodeId, String>,
    /// Attributes replaced by an expression: `(node, attribute name) -> full JSX attribute`, an
    /// empty one to leave the attribute out.
    pub attr_slots: HashMap<(NodeId, String), String>,
    /// JSX between the children of an element, by the one it goes before (`None`: after them all).
    pub inserts: HashMap<(NodeId, Option<NodeId>), Vec<String>>,
    /// Elements that something in the project puts in their place: how they look is written, not
    /// where they are.
    pub placeless: BTreeSet<NodeId>,
    /// Class tokens that encode a state the primitive now owns (dropped).
    pub state_classes: BTreeSet<String>,
    pub stats: Rc<RefCell<Stats>>,
}

/// Deeper subtrees are cut with an explicit comment rather than recursing without bound.
const MAX_DEPTH: usize = 200;

/// Custom elements that exist only to run the original framework's client router.
const FRAMEWORK_ELEMENTS: &[&str] = &["next-route-announcer", "nextjs-portal"];

const INLINE_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "button", "cite", "code", "data", "dfn", "em", "i", "img",
    "input", "kbd", "label", "mark", "q", "s", "samp", "select", "small", "span", "strong", "sub",
    "sup", "svg", "textarea", "time", "u", "var", "wbr",
];

/// Does the `<p>` hold content the HTML parser cannot keep inside it? (Not counting what sits in a
/// `button` or an svg: those are scope boundaries or foreign content.)
pub fn paragraph_holds_block(doc: &Doc, id: NodeId) -> bool {
    doc.descendants(id).into_iter().any(|d| {
        let c = doc.node(d);
        c.is_element()
            && P_CLOSERS.contains(&c.tag.as_str())
            && !doc
                .ancestors(d)
                .take_while(|a| *a != id)
                .any(|a| matches!(doc.node(a).tag.as_str(), "button" | "svg"))
    })
}

/// Start tags that close an open `<p>` in the HTML parser.
pub const P_CLOSERS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "dialog",
    "dd",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "li",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "search",
    "section",
    "table",
    "ul",
];

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// State words that make a BEM modifier a state class when no script evidence exists.
const STATE_SUFFIXES: &[&str] = &[
    "selected",
    "active",
    "open",
    "opened",
    "expanded",
    "current",
    "pressed",
    "checked",
    "collapsed",
];

/// Inline-style properties that describe where an animation currently is, not where the element
/// sits: nothing emitted runs the script that would move them on, so they are not carried.
fn is_transient_style(name: &str) -> bool {
    let name = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-moz-"))
        .or_else(|| name.strip_prefix("-ms-"))
        .unwrap_or(name);
    matches!(
        name,
        "transform"
            | "transform-origin"
            | "translate"
            | "scale"
            | "rotate"
            | "opacity"
            | "visibility"
            | "clip-path"
            | "filter"
            | "backdrop-filter"
            | "will-change"
            | "pointer-events"
            | "stroke-dasharray"
            | "stroke-dashoffset"
            | "stroke-opacity"
            | "fill-opacity"
    ) || name.starts_with("transition")
        || name.starts_with("animation")
}

/// Split an inline `style` attribute into the declarations that are emitted as a typed style
/// object (property name as written, value) and the names of the transient ones left out.
/// Declarations the browser would ignore (empty values) and `!important` flags are not carried.
pub fn inline_style_props(value: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for d in crate::semantic::tokens::css::parse_declarations(value) {
        let text = d.raw.clone().unwrap_or_else(|| d.value_css());
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if is_transient_style(&d.name) {
            dropped.push(d.name.clone());
        } else {
            // A repeated property (`display: -webkit-box; display: flex`) keeps the last value:
            // an object literal cannot hold the key twice.
            kept.retain(|(k, _): &(String, String)| *k != d.name);
            kept.push((d.name.clone(), text.to_owned()));
        }
    }
    (kept, dropped)
}

/// JSX for a text node that is not blank. A collapsed boundary space is kept as `{' '}` (it
/// separates inline neighbours and is part of an accessible name); kept spaces and line breaks
/// need a string expression, because JSX trims lines.
fn text_jsx(raw: &str, whitespace: Whitespace) -> String {
    let shown = whitespace.shown(raw);
    if whitespace != Whitespace::Collapse && collapse_ws(&shown) != shown {
        return format!("{{{}}}", ts_string(&shown));
    }
    let mut s = jsx_text(&shown);
    if whitespace == Whitespace::Collapse {
        if raw.starts_with(ascii_ws) {
            s = format!("{{' '}}{s}");
        }
        if raw.ends_with(ascii_ws) {
            s.push_str("{' '}");
        }
    }
    s
}

/// Classes a script selects by (`js-menu-toggle`); they carry no style.
pub fn is_script_hook(class: &str) -> bool {
    class.starts_with("js-") || class.starts_with("js_")
}

/// What the bridge says for `classes`, plus the script hook classes (`js-*`) the translation
/// would otherwise take away: they style nothing, but they are how a script finds the element.
pub fn translate_classes(
    style: &dyn StyleBridge,
    doc: &Doc,
    id: NodeId,
    classes: &[String],
) -> String {
    let cn = style.class_name(doc, id, classes);
    if cn == classes.join(" ") {
        return cn;
    }
    let have: BTreeSet<&str> = cn.split_ascii_whitespace().collect();
    let hooks: Vec<&str> = classes
        .iter()
        .map(String::as_str)
        .filter(|c| is_script_hook(c) && !have.contains(c))
        .collect();
    match (cn.is_empty(), hooks.is_empty()) {
        (_, true) => cn,
        (true, false) => hooks.join(" "),
        (false, false) => format!("{cn} {}", hooks.join(" ")),
    }
}

/// A class that encodes a state a primitive now owns: `block--active`, `is-open`. Utility
/// variants (`is-active:opacity-100`, `has-[..]:`) and framework classes (`is-layout-flex`)
/// are styling and are kept.
pub fn is_state_modifier(class: &str) -> bool {
    if class.contains([':', '[', ']']) {
        return false;
    }
    let state = |s: &str| STATE_SUFFIXES.contains(&s);
    class.strip_prefix("is-").is_some_and(state)
        || class.strip_prefix("has-").is_some_and(state)
        || class.rsplit_once("--").is_some_and(|(_, m)| state(m))
}

pub fn ts_string(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            // Nobody sees these in the source (a no-break space).
            c if !c.is_ascii() && c.is_whitespace() => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// `&` followed by what would parse as a character reference (`&amp;`, `&#38;`).
fn entity_at(rest: &str) -> bool {
    let body = rest.strip_prefix('&').unwrap_or("");
    let end = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .unwrap_or(body.len());
    end > 0 && body[end..].starts_with(';')
}

fn jsx_text(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.char_indices() {
        match c {
            '{' => out.push_str("{'{'}"),
            '}' => out.push_str("{'}'}"),
            '<' => out.push_str("{'<'}"),
            '>' => out.push_str("{'>'}"),
            // A literal "&amp;" in the text must not be decoded again by JSX.
            '&' if entity_at(&s[i..]) => out.push_str("{'&'}"),
            // Nobody sees these in the source, and compilers trim them at the end of a line.
            '\u{a0}' => out.push_str("&nbsp;"),
            c if !c.is_ascii() && c.is_whitespace() => {
                out.push_str(&format!("&#x{:x};", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out
}

pub fn attr_name(name: &str) -> Option<String> {
    Some(match name {
        "class" => "className".into(),
        "for" => "htmlFor".into(),
        "tabindex" => "tabIndex".into(),
        "readonly" => "readOnly".into(),
        "maxlength" => "maxLength".into(),
        "autocomplete" => "autoComplete".into(),
        "crossorigin" => "crossOrigin".into(),
        "srcset" => "srcSet".into(),
        "fetchpriority" => "fetchPriority".into(),
        "colspan" => "colSpan".into(),
        "rowspan" => "rowSpan".into(),
        "viewbox" => "viewBox".into(),
        "novalidate" => "noValidate".into(),
        "formnovalidate" => "formNoValidate".into(),
        "autofocus" => "autoFocus".into(),
        "autoplay" => "autoPlay".into(),
        "playsinline" => "playsInline".into(),
        "contenteditable" => "contentEditable".into(),
        "spellcheck" => "spellCheck".into(),
        "datetime" => "dateTime".into(),
        "enterkeyhint" => "enterKeyHint".into(),
        "inputmode" => "inputMode".into(),
        "hreflang" => "hrefLang".into(),
        "srclang" => "srcLang".into(),
        "usemap" => "useMap".into(),
        "accesskey" => "accessKey".into(),
        "itemprop" => "itemProp".into(),
        "itemscope" => "itemScope".into(),
        "itemtype" => "itemType".into(),
        "itemid" => "itemID".into(),
        "referrerpolicy" => "referrerPolicy".into(),
        "minlength" => "minLength".into(),
        "srcdoc" => "srcDoc".into(),
        "allowfullscreen" => "allowFullScreen".into(),
        "formaction" => "formAction".into(),
        "formenctype" => "formEncType".into(),
        "formmethod" => "formMethod".into(),
        "formtarget" => "formTarget".into(),
        "frameborder" => "frameBorder".into(),
        "enctype" => "encType".into(),
        "autocapitalize" => "autoCapitalize".into(),
        "charset" => "charSet".into(),
        "accept-charset" => "acceptCharset".into(),
        "http-equiv" => "httpEquiv".into(),
        "autocorrect" => "autoCorrect".into(),
        "cellpadding" => "cellPadding".into(),
        "cellspacing" => "cellSpacing".into(),
        "marginheight" => "marginHeight".into(),
        "marginwidth" => "marginWidth".into(),
        "controlslist" => "controlsList".into(),
        "disablepictureinpicture" => "disablePictureInPicture".into(),
        "disableremoteplayback" => "disableRemotePlayback".into(),
        "popovertarget" => "popoverTarget".into(),
        "popovertargetaction" => "popoverTargetAction".into(),
        n if n.starts_with("aria-") || n.starts_with("data-") => n.to_owned(),
        n if n.starts_with("xmlns") => return None,
        n if n.starts_with("xlink:") => format!("xlink{}", pascal_tail(&n[6..])),
        n => n.to_owned(),
    })
}

fn pascal_tail(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn camel_hyphen(s: &str) -> String {
    let mut parts = s.split('-');
    let mut out = parts.next().unwrap_or("").to_owned();
    for p in parts {
        out.push_str(&pascal_tail(p));
    }
    out
}

pub fn attr_value(v: &str) -> String {
    let unseen = |c: char| !c.is_ascii() && c.is_whitespace();
    // JSX decodes a literal "&amp;" in an attribute, too.
    let entity = || v.match_indices('&').any(|(i, _)| entity_at(&v[i..]));
    if v.contains(['"', '\n', '{']) || v.contains(unseen) || entity() {
        format!("{{{}}}", ts_string(v))
    } else {
        format!("\"{v}\"")
    }
}

/// An attribute with a text of the page: `value="latest"`.
pub fn prop(name: &str, value: &str) -> String {
    format!("{name}={}", attr_value(value))
}

/// A class string without what says where the element is.
fn without_place(class: &str) -> String {
    let is_place = |token: &&str| {
        // `md:[left:12px]`: a variant ends at a colon that is in no bracket.
        let mut depth = 0;
        let ends = token.char_indices().filter(|(_, c)| {
            depth += i32::from(*c == '[') - i32::from(*c == ']');
            *c == ':' && depth == 0
        });
        let from = ends.last().map_or(0, |(at, _)| at + 1);
        let utility = token[from..]
            .trim_start_matches(['-', '['])
            .trim_end_matches('!');
        let starts = |all: &[&str]| all.iter().any(|p| utility.starts_with(p));
        matches!(utility, "fixed" | "absolute" | "min-w-max")
            || starts(&[
                "left-",
                "right-",
                "top-",
                "bottom-",
                "inset-",
                "translate-",
                "transform-",
                "will-change-",
                "left:",
                "right:",
                "top:",
                "bottom:",
                "inset:",
                "translate:",
                "transform:",
                "position:",
                "will-change:",
            ])
    };
    let kept: Vec<&str> = class
        .split_ascii_whitespace()
        .filter(|t| !is_place(t))
        .collect();
    kept.join(" ")
}

/// The same for a declaration of an inline style.
fn is_place(name: &str, value: &str) -> bool {
    matches!(
        name,
        "position"
            | "left"
            | "right"
            | "top"
            | "bottom"
            | "inset"
            | "translate"
            | "transform"
            | "will-change"
    ) || name == "min-width" && value == "max-content"
}

/// Attributes React types as a number.
const NUMERIC_ATTRS: &[&str] = &[
    "tabIndex",
    "colSpan",
    "rowSpan",
    "maxLength",
    "minLength",
    "size",
    "rows",
    "cols",
    "span",
    "start",
    "high",
    "low",
    "optimum",
    "aria-colcount",
    "aria-colindex",
    "aria-colspan",
    "aria-level",
    "aria-posinset",
    "aria-rowcount",
    "aria-rowindex",
    "aria-rowspan",
    "aria-setsize",
    "aria-valuemax",
    "aria-valuemin",
    "aria-valuenow",
];

/// The words React's types accept for an attribute that does not take any string. Browsers ignore
/// a word they do not know, so real pages hold others (`aria-haspopup=""`).
fn accepted_words(tag: &str, js_name: &str) -> Option<&'static [&'static str]> {
    Some(match js_name {
        "aria-atomic"
        | "aria-busy"
        | "aria-disabled"
        | "aria-expanded"
        | "aria-grabbed"
        | "aria-hidden"
        | "aria-modal"
        | "aria-multiline"
        | "aria-multiselectable"
        | "aria-readonly"
        | "aria-required"
        | "aria-selected"
        | "autoReverse"
        | "draggable"
        | "externalResourcesRequired"
        | "preserveAlpha"
        | "spellCheck" => &["true", "false"],
        "aria-checked" | "aria-pressed" => &["true", "false", "mixed"],
        "focusable" => &["true", "false", "auto"],
        "contentEditable" => &["true", "false", "inherit", "plaintext-only"],
        "aria-autocomplete" => &["none", "inline", "list", "both"],
        "aria-current" => &["true", "false", "page", "step", "location", "date", "time"],
        "aria-dropeffect" => &["none", "copy", "execute", "link", "move", "popup"],
        "aria-haspopup" => &["true", "false", "menu", "listbox", "tree", "grid", "dialog"],
        "aria-invalid" => &["true", "false", "grammar", "spelling"],
        "aria-live" => &["off", "assertive", "polite"],
        "aria-orientation" => &["horizontal", "vertical"],
        "aria-relevant" => &[
            "all",
            "additions",
            "removals",
            "text",
            "additions removals",
            "additions text",
            "removals additions",
            "removals text",
            "text additions",
            "text removals",
        ],
        "aria-sort" => &["none", "ascending", "descending", "other"],
        "closedby" => &["any", "closerequest", "none"],
        "crossOrigin" => &["", "anonymous", "use-credentials"],
        "decoding" => &["async", "auto", "sync"],
        "enterKeyHint" => &["enter", "done", "go", "next", "previous", "search", "send"],
        "fetchPriority" => &["high", "low", "auto"],
        "inputMode" => &[
            "none", "text", "tel", "url", "email", "numeric", "decimal", "search",
        ],
        "loading" => &["eager", "lazy"],
        "popover" => &["", "auto", "manual", "hint"],
        "popoverTargetAction" => &["toggle", "show", "hide"],
        "referrerPolicy" => &[
            "",
            "no-referrer",
            "no-referrer-when-downgrade",
            "origin",
            "origin-when-cross-origin",
            "same-origin",
            "strict-origin",
            "strict-origin-when-cross-origin",
            "unsafe-url",
        ],
        "translate" => &["yes", "no"],
        "unselectable" => &["on", "off"],
        "type" if tag == "button" => &["submit", "reset", "button"],
        "type" if tag == "ol" => &["1", "a", "A", "i", "I"],
        // SVG
        "accumulate" => &["none", "sum"],
        "additive" => &["replace", "sum"],
        "alignmentBaseline" => &[
            "auto",
            "baseline",
            "before-edge",
            "text-before-edge",
            "middle",
            "central",
            "after-edge",
            "text-after-edge",
            "ideographic",
            "alphabetic",
            "hanging",
            "mathematical",
            "inherit",
        ],
        "colorInterpolationFilters" => &["auto", "sRGB", "linearRGB", "inherit"],
        "dominantBaseline" => &[
            "auto",
            "use-script",
            "no-change",
            "reset-size",
            "ideographic",
            "alphabetic",
            "hanging",
            "mathematical",
            "central",
            "middle",
            "text-after-edge",
            "text-before-edge",
            "inherit",
        ],
        "fillRule" => &["nonzero", "evenodd", "inherit"],
        "strokeLinecap" => &["butt", "round", "square", "inherit"],
        "strokeLinejoin" => &["miter", "round", "bevel", "inherit"],
        "textAnchor" => &["start", "middle", "end", "inherit"],
        _ => return None,
    })
}

/// Whether TSX types `name` on the intrinsic element `tag`: the global attributes plus the ones
/// the element defines. Anything else would not type-check on an intrinsic element, so the caller
/// carries it through an object spread instead.
pub fn is_standard_html_attr(tag: &str, name: &str) -> bool {
    if is_global_attr(name) || GLOBAL_EXTRA.contains(&name) {
        return true;
    }
    let own: &[&str] = match tag {
        "a" => &[
            "href",
            "target",
            "rel",
            "download",
            "hreflang",
            "type",
            "referrerpolicy",
            "ping",
            "media",
        ],
        "area" => &[
            "href",
            "target",
            "rel",
            "download",
            "hreflang",
            "referrerpolicy",
            "media",
            "alt",
            "coords",
            "shape",
        ],
        "img" => &[
            "src",
            "srcset",
            "sizes",
            "alt",
            "width",
            "height",
            "loading",
            "decoding",
            "crossorigin",
            "referrerpolicy",
            "usemap",
            "fetchpriority",
        ],
        "source" => &["src", "srcset", "sizes", "media", "type", "width", "height"],
        "video" => &[
            "src",
            "controls",
            "loop",
            "muted",
            "autoplay",
            "playsinline",
            "preload",
            "poster",
            "width",
            "height",
            "crossorigin",
            "controlslist",
            "disablepictureinpicture",
            "disableremoteplayback",
        ],
        "audio" => &[
            "src",
            "controls",
            "loop",
            "muted",
            "autoplay",
            "preload",
            "crossorigin",
        ],
        "track" => &["kind", "src", "srclang", "label", "default"],
        "input" => &[
            "type",
            "name",
            "value",
            "placeholder",
            "required",
            "disabled",
            "checked",
            "readonly",
            "maxlength",
            "minlength",
            "min",
            "max",
            "step",
            "pattern",
            "autocomplete",
            "autofocus",
            "multiple",
            "accept",
            "list",
            "size",
            "form",
            "width",
            "height",
            "src",
            "alt",
            "formaction",
            "formenctype",
            "formmethod",
            "formnovalidate",
            "formtarget",
        ],
        "button" => &[
            "type",
            "name",
            "value",
            "disabled",
            "form",
            "autofocus",
            "formaction",
            "formenctype",
            "formmethod",
            "formnovalidate",
            "formtarget",
            // Declared by the project itself (`Stats::commands`).
            "command",
            "commandfor",
        ],
        "textarea" => &[
            "name",
            "placeholder",
            "required",
            "disabled",
            "readonly",
            "rows",
            "cols",
            "maxlength",
            "minlength",
            "autocomplete",
            "autofocus",
            "wrap",
            "form",
        ],
        "select" => &[
            "name",
            "required",
            "disabled",
            "multiple",
            "size",
            "autocomplete",
            "autofocus",
            "form",
        ],
        "option" => &["value", "selected", "disabled", "label"],
        "optgroup" => &["label", "disabled"],
        "label" => &["for", "form"],
        "form" => &[
            "action",
            "method",
            "enctype",
            "novalidate",
            "target",
            "autocomplete",
            "name",
            "accept-charset",
        ],
        "fieldset" => &["disabled", "form", "name"],
        "output" => &["for", "form", "name"],
        "iframe" => &[
            "src",
            "srcdoc",
            "width",
            "height",
            "allow",
            "allowfullscreen",
            "loading",
            "name",
            "referrerpolicy",
            "sandbox",
        ],
        "embed" => &["src", "type", "width", "height"],
        "object" => &["data", "type", "width", "height", "name", "form", "usemap"],
        "td" | "th" => &["colspan", "rowspan", "headers", "scope", "abbr"],
        "col" | "colgroup" => &["span"],
        "ol" => &["start", "reversed", "type"],
        "li" => &["value"],
        "time" => &["datetime"],
        "blockquote" | "q" => &["cite"],
        "del" | "ins" => &["cite", "datetime"],
        "details" | "dialog" => &["open"],
        "progress" => &["value", "max"],
        "meter" => &["value", "max", "min", "low", "high", "optimum", "form"],
        "canvas" => &["width", "height"],
        "html" => &["xmlns"],
        "meta" => &["name", "content", "charset", "property", "http-equiv"],
        _ => &[],
    };
    own.contains(&name)
}

/// Global attributes beyond the ones every element accepts in `is_global_attr`.
const GLOBAL_EXTRA: &[&str] = &[
    "accesskey",
    "autocapitalize",
    "contenteditable",
    "draggable",
    "enterkeyhint",
    "inputmode",
    "spellcheck",
    "translate",
    "itemprop",
    "itemscope",
    "itemtype",
    "itemid",
    "nonce",
    "is",
    "autocorrect",
    "popover",
    "popovertarget",
    "popovertargetaction",
];

/// SVG props React's typings accept (camelCase JSX names). Others go through the spread.
const SVG_TYPED: &[&str] = &[
    "accumulate",
    "additive",
    "alignmentBaseline",
    "amplitude",
    "attributeName",
    "azimuth",
    "baseFrequency",
    "baselineShift",
    "begin",
    "bias",
    "calcMode",
    "clipPath",
    "clipPathUnits",
    "clipRule",
    "color",
    "colorInterpolation",
    "colorInterpolationFilters",
    "crossOrigin",
    "cursor",
    "cx",
    "cy",
    "d",
    "diffuseConstant",
    "direction",
    "display",
    "divisor",
    "dominantBaseline",
    "dur",
    "dx",
    "dy",
    "edgeMode",
    "elevation",
    "end",
    "exponent",
    "fill",
    "fillOpacity",
    "fillRule",
    "filter",
    "filterUnits",
    "floodColor",
    "floodOpacity",
    "focusable",
    "fontFamily",
    "fontSize",
    "fontSizeAdjust",
    "fontStretch",
    "fontStyle",
    "fontVariant",
    "fontWeight",
    "fr",
    "from",
    "fx",
    "fy",
    "gradientTransform",
    "gradientUnits",
    "height",
    "href",
    "imageRendering",
    "in",
    "in2",
    "intercept",
    "k",
    "k1",
    "k2",
    "k3",
    "k4",
    "kernelMatrix",
    "kernelUnitLength",
    "keyPoints",
    "keySplines",
    "keyTimes",
    "lengthAdjust",
    "letterSpacing",
    "lightingColor",
    "limitingConeAngle",
    "markerEnd",
    "markerHeight",
    "markerMid",
    "markerStart",
    "markerUnits",
    "markerWidth",
    "mask",
    "maskContentUnits",
    "maskUnits",
    "max",
    "media",
    "method",
    "min",
    "mode",
    "numOctaves",
    "offset",
    "opacity",
    "operator",
    "order",
    "orient",
    "orientation",
    "overflow",
    "paintOrder",
    "path",
    "pathLength",
    "patternContentUnits",
    "patternTransform",
    "patternUnits",
    "pointerEvents",
    "points",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "r",
    "radius",
    "refX",
    "refY",
    "repeatCount",
    "repeatDur",
    "requiredExtensions",
    "requiredFeatures",
    "restart",
    "result",
    "rotate",
    "rx",
    "ry",
    "scale",
    "seed",
    "shapeRendering",
    "slope",
    "spacing",
    "specularConstant",
    "specularExponent",
    "speed",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stemh",
    "stemv",
    "stitchTiles",
    "stopColor",
    "stopOpacity",
    "stroke",
    "strokeDasharray",
    "strokeDashoffset",
    "strokeLinecap",
    "strokeLinejoin",
    "strokeMiterlimit",
    "strokeOpacity",
    "strokeWidth",
    "surfaceScale",
    "systemLanguage",
    "tableValues",
    "targetX",
    "targetY",
    "textAnchor",
    "textDecoration",
    "textLength",
    "textRendering",
    "to",
    "transform",
    "transformOrigin",
    "type",
    "values",
    "vectorEffect",
    "version",
    "viewBox",
    "visibility",
    "width",
    "wordSpacing",
    "writingMode",
    "x",
    "x1",
    "x2",
    "xChannelSelector",
    "xlinkHref",
    "xmlSpace",
    "xmlLang",
    "y",
    "y1",
    "y2",
    "yChannelSelector",
    "z",
    "zoomAndPan",
    "id",
    "className",
    "role",
    "tabIndex",
    "lang",
];

fn is_typed_svg_prop(js_name: &str) -> bool {
    SVG_TYPED.contains(&js_name) || js_name.starts_with("aria-") || js_name.starts_with("data-")
}

/// Attributes every HTML element (custom elements included) accepts in TSX.
fn is_global_attr(name: &str) -> bool {
    matches!(
        name,
        "class"
            | "id"
            | "title"
            | "lang"
            | "dir"
            | "role"
            | "slot"
            | "hidden"
            | "inert"
            | "tabindex"
            | "style"
    ) || name.starts_with("aria-")
        || name.starts_with("data-")
}

/// The key React's `style` object uses for a CSS property (`clip-path` -> `clipPath`,
/// `-webkit-x` -> `WebkitX`, `--custom` stays quoted as written).
fn style_key(name: &str) -> String {
    if name.starts_with("--") {
        return ts_string(name);
    }
    let name = name
        .strip_prefix("-ms-")
        .map_or_else(|| name.to_owned(), |rest| format!("ms-{rest}"));
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    if out.chars().all(|c| c.is_alphanumeric()) {
        out
    } else {
        ts_string(&out)
    }
}

pub(super) fn prop_key(name: &str) -> String {
    if name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
    {
        name.to_owned()
    } else {
        ts_string(name)
    }
}

/// SVG attributes: hyphenated presentation attributes become camelCase, `class` -> `className`.
fn svg_attr_name(name: &str) -> Option<String> {
    match name {
        "class" => Some("className".into()),
        n if n.starts_with("aria-") || n.starts_with("data-") => Some(n.to_owned()),
        n if n.starts_with("xmlns") => None,
        n if n.starts_with("xlink:") => Some(format!("xlink{}", pascal_tail(&n[6..]))),
        "viewbox" => Some("viewBox".into()),
        "xml:space" => Some("xmlSpace".into()),
        "xml:lang" => Some("xmlLang".into()),
        n if n.contains('-') => Some(camel_hyphen(n)),
        n => Some(n.to_owned()),
    }
}

const BOOLEAN_ATTRS: &[&str] = &[
    "disabled",
    "checked",
    "required",
    "readonly",
    "multiple",
    "selected",
    "autofocus",
    "async",
    "defer",
    "controls",
    "loop",
    "muted",
    "playsinline",
    "autoplay",
    "inert",
    "hidden",
    "itemscope",
    "novalidate",
    "allowfullscreen",
    "open",
    "reversed",
    "default",
    "formnovalidate",
    "disablepictureinpicture",
    "disableremoteplayback",
];

impl<'a> Jsx<'a> {
    pub fn new(doc: &'a Doc, style: &'a dyn StyleBridge) -> Self {
        Jsx {
            doc,
            style,
            urls: None,
            overrides: HashMap::new(),
            override_component: HashMap::new(),
            extra_attrs: HashMap::new(),
            text_slots: HashMap::new(),
            attr_slots: HashMap::new(),
            inserts: HashMap::new(),
            placeless: BTreeSet::new(),
            state_classes: BTreeSet::new(),
            stats: Rc::new(RefCell::new(Stats::default())),
        }
    }

    /// The `className` value an element would get (state classes dropped), or empty. The bridge
    /// is asked for every element, class-less ones included: a translation can style an element
    /// by tag or ancestor selectors that the original markup never named.
    pub fn class_value(&self, id: NodeId) -> String {
        let n = self.doc.node(id);
        let mut classes: Vec<String> = Vec::new();
        for c in &n.classes {
            if self.state_classes.contains(c) || is_state_modifier(c) {
                self.stats
                    .borrow_mut()
                    .state_classes_dropped
                    .insert(c.clone());
            } else {
                classes.push(c.clone());
            }
        }
        self.translated_class(id, &classes)
    }

    fn translated_class(&self, id: NodeId, classes: &[String]) -> String {
        let class = translate_classes(self.style, self.doc, id, classes);
        match self.placeless.contains(&id) {
            true => without_place(&class),
            false => class,
        }
    }

    /// The value of an attribute that points at an asset, mapped to where the project serves it.
    /// Map an asset URL attribute to where the project serves it (also used for the values a
    /// repeated-structure component receives as props).
    pub fn rewrite_url(&self, tag: &str, name: &str, value: &str) -> String {
        let Some(map) = self.urls else {
            return value.to_owned();
        };
        let is_url = matches!(name, "src" | "poster")
            || (matches!(tag, "image" | "use") && matches!(name, "href" | "xlink:href"));
        if is_url {
            // A sprite reference keeps its fragment: `/sprite.svg#icon`.
            let (path, fragment) = match value.split_once('#') {
                Some((p, f)) if tag == "use" => (p, Some(f)),
                _ => (value, None),
            };
            return match (map(path), fragment) {
                (Some(local), Some(f)) => format!("{local}#{f}"),
                (Some(local), None) => local,
                (None, _) => value.to_owned(),
            };
        }
        if name == "srcset" {
            let candidates = parse_srcset(value);
            let rewritten: Vec<Option<String>> =
                candidates.iter().map(|(url, _)| map(url)).collect();
            if rewritten.iter().all(Option::is_none) {
                return value.to_owned();
            }
            // A size without a file would show as a broken picture at the widths that pick it.
            return candidates
                .iter()
                .zip(rewritten)
                .filter_map(|((url, descriptor), new)| {
                    let inline = url.starts_with("data:").then(|| (*url).to_owned());
                    let url = new.or(inline)?;
                    Some(if descriptor.is_empty() {
                        url
                    } else {
                        format!("{url} {descriptor}")
                    })
                })
                .collect::<Vec<_>>()
                .join(", ");
        }
        value.to_owned()
    }

    /// Attributes of a plain markup node as TSX attribute strings: every captured class is kept.
    pub fn attributes(&self, id: NodeId, skip: &[&str]) -> Vec<String> {
        let all = self.attributes_impl(id, skip, false);
        all.into_iter().map(|(a, _)| a).collect()
    }

    /// Attributes of a part of a Base UI composition: classes that encode a state the primitive
    /// now owns (`--active`, `is-open`, script-driven modifiers) are dropped and listed.
    pub fn part_attributes(&self, id: NodeId, skip: &[&str]) -> Vec<String> {
        let all = self.attributes_impl(id, skip, true);
        all.into_iter().map(|(a, _)| a).collect()
    }

    /// [`Jsx::part_attributes`] for a part that renders the captured element in place of its own:
    /// what goes on the part, and what only the captured element takes (`src`, `action`). The
    /// part is typed after its own element and knows none of those but the ones in `props`.
    pub fn rendered_attributes(
        &self,
        id: NodeId,
        skip: &[&str],
        props: &[&str],
    ) -> (Vec<String>, Vec<String>) {
        let all = self.attributes_impl(id, skip, true);
        let (own, part): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|(_, own)| own.is_some_and(|name| !props.contains(&name)));
        let text = |v: Vec<(String, Option<&str>)>| v.into_iter().map(|(a, _)| a).collect();
        (text(part), text(own))
    }

    /// The prop an attribute is written as, with one of its values as TypeScript (`None`: the
    /// element does not have the attribute). Nothing when React does not take it.
    pub fn prop_value(
        &self,
        id: NodeId,
        name: &str,
        value: Option<&str>,
    ) -> Option<(String, String)> {
        let n = self.doc.node(id);
        let in_svg = n.tag == "svg" || self.in_svg(id);
        let prop = match in_svg {
            true => svg_attr_name(name).filter(|p| is_typed_svg_prop(p)),
            false => attr_name(name)
                .filter(|p| p.contains('-') || is_standard_html_attr(n.tag.as_str(), name)),
        }?;
        if name.starts_with("on") || name.contains(':') {
            return None;
        }
        let value = match value {
            _ if BOOLEAN_ATTRS.contains(&name) => value.is_some_and(|v| v != "false").to_string(),
            None => "undefined".to_owned(),
            Some(v @ ("true" | "false")) if name.starts_with("aria-") => v.to_owned(),
            Some(v) if NUMERIC_ATTRS.contains(&prop.as_str()) => v
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())?
                .to_string(),
            Some(v) if accepted_words(&n.tag, &prop).is_some_and(|all| !all.contains(&v)) => {
                return None;
            }
            Some(v) => ts_string(&self.rewrite_url(&n.tag, name, v)),
        };
        Some((prop, value))
    }

    /// TypeScript for a text that the text node `id` holds at times, with the space the page shows
    /// at either end of it.
    pub fn text_value(&self, id: NodeId, text: &str) -> String {
        let whitespace = self.doc.whitespace(id);
        let mut shown = whitespace.shown(text);
        if whitespace == Whitespace::Collapse && !shown.is_empty() {
            if text.starts_with(ascii_ws) && self.inline_neighbour(id, false) {
                shown.insert(0, ' ');
            }
            if text.ends_with(ascii_ws) && self.inline_neighbour(id, true) {
                shown.push(' ');
            }
        }
        ts_string(&shown)
    }

    /// The tag `id` is written with. A `<p>` that holds block content (built by script, which
    /// allows it) cannot be written as HTML: the parser closes it at the first block child and
    /// hydration fails. It is a `div` instead.
    pub fn tag(&self, id: NodeId) -> String {
        let tag = &self.doc.node(id).tag;
        if tag == "p" && self.holds_block(id) {
            return "div".to_owned();
        }
        if tag.contains('-') && !self.in_svg(id) {
            self.stats.borrow_mut().custom_elements.insert(tag.clone());
        }
        tag.clone()
    }

    fn in_svg(&self, id: NodeId) -> bool {
        self.doc
            .ancestors(id)
            .any(|a| self.doc.node(a).tag == "svg")
    }

    /// Each attribute with its captured name, when only elements of this tag take it.
    fn attributes_impl(
        &self,
        id: NodeId,
        skip: &[&str],
        drop_state: bool,
    ) -> Vec<(String, Option<&'a str>)> {
        let n = self.doc.node(id);
        let mut out = Vec::new();
        let mut custom: Vec<String> = Vec::new();
        let mut classes: Vec<String> = Vec::new();
        for c in &n.classes {
            if drop_state && (self.state_classes.contains(c) || is_state_modifier(c)) {
                self.stats
                    .borrow_mut()
                    .state_classes_dropped
                    .insert(c.clone());
            } else {
                classes.push(c.clone());
            }
        }
        let cn = self.translated_class(id, &classes);
        if !cn.is_empty() {
            out.push((format!("className={}", attr_value(&cn)), None));
        }
        for (name, value) in &n.attrs {
            if matches!(name.as_str(), "class" | "data-component") || skip.contains(&name.as_str())
            {
                continue;
            }
            // Script of the page (`onclick="…"`): nothing of it runs here.
            if name.starts_with("on") {
                continue;
            }
            if name == "style" {
                if self.style.translates_inline_styles() {
                    continue;
                }
                let (mut kept, _) = inline_style_props(value);
                if self.placeless.contains(&id) {
                    kept.retain(|(name, value)| !is_place(name, value));
                }
                if kept.is_empty() {
                    self.stats.borrow_mut().inline_style_attributes_dropped += 1;
                } else {
                    let body = kept
                        .iter()
                        .map(|(k, v)| {
                            let v = map_css(v, |url| self.urls.and_then(|map| map(url)));
                            format!("{}: {}", style_key(k), ts_string(&v))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push((
                        format!("style={{{{ {body} }} as React.CSSProperties}}"),
                        None,
                    ));
                }
                continue;
            }
            let own = Some(name.as_str())
                .filter(|n| !n.contains('-') && !is_global_attr(n) && !GLOBAL_EXTRA.contains(n));
            if let Some(slot) = self.attr_slots.get(&(id, name.clone())) {
                if !slot.is_empty() {
                    out.push((slot.clone(), own));
                }
                continue;
            }
            let in_svg = n.tag == "svg" || self.in_svg(id);
            let Some(js_name) = (if in_svg {
                svg_attr_name(name)
            } else {
                attr_name(name)
            }) else {
                continue;
            };
            // A name that is neither standard HTML nor hyphenated cannot be typed on an
            // intrinsic element: carry it through an object spread instead of dropping it.
            let custom_element = n.tag.contains('-') && !in_svg;
            let untyped_here = custom_element && !is_global_attr(name);
            // Names TSX cannot write as an attribute (`:class`, `@click`, `xml:lang` on HTML) and
            // values React's types do not accept cannot be typed either.
            let numeric = NUMERIC_ATTRS.contains(&js_name.as_str());
            let number = value.trim().parse::<f64>().ok().filter(|n| n.is_finite());
            let misfit = numeric && number.is_none()
                || accepted_words(&n.tag, &js_name).is_some_and(|w| !w.contains(&value.as_str()));
            if untyped_here
                || misfit
                || (in_svg && !is_typed_svg_prop(&js_name))
                || (!in_svg
                    && (name.starts_with([':', '@'])
                        || (name.contains(':') && !name.starts_with("xlink:"))
                        || (!js_name.contains('-')
                            && !name.contains(':')
                            && !is_standard_html_attr(n.tag.as_str(), name))))
            {
                // React knows the name in its own spelling, except on a custom element, and
                // leaves out one that is on or off when it is empty.
                let on_off = !untyped_here && BOOLEAN_ATTRS.contains(&name.as_str());
                let name = if untyped_here { name } else { &js_name };
                let value = if on_off { "true" } else { value };
                custom.push(format!("{}: {}", prop_key(name), ts_string(value)));
                continue;
            }
            if matches!(name.as_str(), "command" | "commandfor") {
                self.stats.borrow_mut().commands = true;
            }
            let value = &self.rewrite_url(n.tag.as_str(), name, value);
            // A captured form value is the initial value, not a controlled one.
            let js_name = match (n.tag.as_str(), name.as_str()) {
                ("input", "value") => "defaultValue".to_owned(),
                ("input", "checked") => "defaultChecked".to_owned(),
                _ => js_name,
            };
            let written = if BOOLEAN_ATTRS.contains(&name.as_str()) {
                js_name
            } else if let Some(number) = number.filter(|_| numeric) {
                format!("{js_name}={{{number}}}")
            } else {
                format!("{js_name}={}", attr_value(value))
            };
            out.push((written, own));
        }
        if !custom.is_empty() {
            self.stats.borrow_mut().custom_attributes += custom.len();
            // Typed as a string record so a prop React knows with another type cannot clash.
            let spread = format!(
                "{{...({{ {} }} as Record<string, string>)}}",
                custom.join(", ")
            );
            out.push((spread, None));
        }
        if let Some(extra) = self.extra_attrs.get(&id) {
            out.extend(extra.iter().map(|a| (a.clone(), None)));
        }
        out
    }

    /// Why an element is not emitted at all, when it is not: scripts and styles (nothing here runs
    /// or embeds them), framework runtime elements, nested document elements, and any element
    /// whose `src`/`href`/`action` is a `javascript:` URL (injected detection code).
    fn dropped(&self, id: NodeId) -> Option<String> {
        let n = self.doc.node(id);
        let tag = n.tag.as_str();
        if matches!(tag, "script" | "style" | "template" | "noscript") {
            return Some(format!("<{tag}> is never emitted"));
        }
        if FRAMEWORK_ELEMENTS.contains(&tag) {
            return Some(format!(
                "<{tag}> exists only to run the original framework's router"
            ));
        }
        if matches!(tag, "html" | "head" | "body") {
            return Some(format!("<{tag}> below the document body"));
        }
        for attr in ["src", "href", "action", "formaction", "data"] {
            if let Some(v) = n.attr(attr)
                && v.trim_start()
                    .to_ascii_lowercase()
                    .starts_with("javascript:")
            {
                return Some(format!("<{tag}> with a javascript: {attr}"));
            }
        }
        None
    }

    /// Does a text node of nothing but spaces and line breaks show? One that keeps them does;
    /// one that collapses them is a space between two inline neighbours (also in their accessible
    /// name) and nothing between blocks.
    fn blank_shows(&self, id: NodeId, text: &str) -> bool {
        let shown_by = |p| !self.shows_no_blanks(p);
        !text.is_empty()
            && self.doc.node(id).parent.is_none_or(shown_by)
            && match self.doc.whitespace(id) {
                Whitespace::Keep => true,
                Whitespace::KeepBreaks if text.contains('\n') => true,
                _ => self.inline_neighbour(id, false) && self.inline_neighbour(id, true),
            }
    }

    /// The text that starts with the text node `id`: scripts often split one text into several
    /// nodes (`$`, `10`, `.50`), and lines of JSX of their own would put spaces in between.
    /// `None` for a node that an earlier one already speaks for.
    fn whole_text(&self, id: NodeId) -> Option<String> {
        let siblings = match self.doc.node(id).parent {
            Some(p) => self.doc.node(p).children.as_slice(),
            None => &[id],
        };
        let at = siblings.iter().position(|s| *s == id)?;
        let text = |s: &NodeId| {
            let text = self.doc.node(*s).text.as_deref();
            text.filter(|_| !self.text_slots.contains_key(s))
        };
        let written = |s: &&NodeId| {
            self.doc.node(**s).text.is_some()
                || match self.overrides.get(*s) {
                    Some(jsx) => !jsx.is_empty(),
                    None => self.dropped(**s).is_none(),
                }
        };
        let before = siblings[..at].iter().rev().find(written);
        if before.is_some_and(|s| text(s).is_some()) {
            return None;
        }
        Some(
            siblings[at..]
                .iter()
                .filter(written)
                .map_while(text)
                .collect(),
        )
    }

    /// What a text node writes: its slot, or the text that starts with it. `None` when nothing
    /// is to be written here.
    fn text_line(&self, id: NodeId) -> Option<String> {
        match self.text_slots.get(&id) {
            Some(slot) => Some(slot.clone()).filter(|s| !s.is_empty()),
            None => self.text(id, &self.whole_text(id)?),
        }
    }

    /// A text as JSX, or `None` when it shows nothing.
    fn text(&self, id: NodeId, text: &str) -> Option<String> {
        let whitespace = self.doc.whitespace(id);
        if is_blank(text) {
            return self.blank_shows(id, text).then(|| {
                let shown = whitespace.shown(text);
                let blank = if shown.is_empty() { " " } else { &shown };
                format!("{{{}}}", ts_string(blank))
            });
        }
        Some(text_jsx(text, whitespace))
    }

    /// Let `slot` (`{title}`) stand for the text run that starts at `first`, with the space the
    /// page shows at either end of it. Kept whitespace is part of the value.
    pub fn slot_text(&mut self, first: NodeId, slot: &str) {
        let run = self.doc.text_run(first);
        let raw = self.doc.run_text(&run);
        let collapses = self.doc.whitespace(first) == Whitespace::Collapse;
        let space = |shown: bool| if collapses && shown { "{' '}" } else { "" };
        let before = raw.starts_with(ascii_ws) && self.inline_neighbour(first, false);
        let after = raw.ends_with(ascii_ws)
            && self.inline_neighbour(run.last().copied().unwrap_or(first), true);
        let jsx = format!("{}{slot}{}", space(before), space(after));
        for rest in run {
            self.text_slots.insert(rest, String::new());
        }
        self.text_slots.insert(first, jsx);
    }

    pub fn render(&self, id: NodeId, indent: usize) -> String {
        let mut out = String::new();
        self.node(id, indent, &mut out);
        out
    }

    fn pad(indent: usize) -> String {
        "  ".repeat(indent)
    }

    /// Children of `id` rendered one per line at `indent`.
    pub fn children(&self, id: NodeId, indent: usize) -> String {
        let count = self.doc.node(id).children.len();
        self.some_children(id, 0..count, indent)
    }

    /// Those of them at these places, with what is inserted around them.
    pub fn some_children(&self, id: NodeId, places: Range<usize>, indent: usize) -> String {
        let mut out = String::new();
        let children = &self.doc.node(id).children;
        for &c in &children[places.clone()] {
            self.inserted(id, Some(c), indent, &mut out);
            self.node(c, indent, &mut out);
        }
        self.inserted(id, children.get(places.end).copied(), indent, &mut out);
        out
    }

    fn inserted(&self, id: NodeId, before: Option<NodeId>, indent: usize, out: &mut String) {
        let pad = Self::pad(indent);
        for jsx in self.inserts.get(&(id, before)).into_iter().flatten() {
            for line in jsx.lines() {
                out.push_str(&format!("{pad}{line}\n"));
            }
        }
    }

    /// Whitespace between table structure, in a flex or grid container, among options or in an svg
    /// is not rendered, whatever `white-space` says.
    fn shows_no_blanks(&self, id: NodeId) -> bool {
        let n = self.doc.node(id);
        let structure = |d: &str| {
            d.contains("flex")
                || d.contains("grid")
                || (d.starts_with("table") && !matches!(d, "table-cell" | "table-caption"))
        };
        n.tag == "svg"
            || self.in_svg(id)
            || matches!(
                n.tag.as_str(),
                "table" | "tbody" | "thead" | "tfoot" | "tr" | "colgroup" | "select" | "optgroup"
            )
            || n.style("display").is_some_and(structure)
    }

    /// Is the sibling before (or after) `id` rendered inline (text, or an element that is not a
    /// block)? Uses the captured `display` when there is one, the tag otherwise.
    fn inline_neighbour(&self, id: NodeId, after: bool) -> bool {
        let mut at_node = id;
        loop {
            let Some(parent) = self.doc.node(at_node).parent else {
                return false;
            };
            let p = self.doc.node(parent);
            if matches!(p.tag.as_str(), "ul" | "ol")
                || p.style("display") == Some("none")
                || self.shows_no_blanks(parent)
            {
                return false;
            }
            let kids = &p.children;
            let Some(at) = kids.iter().position(|k| *k == at_node) else {
                return false;
            };
            let mut sibs: Box<dyn Iterator<Item = &NodeId>> = if after {
                Box::new(kids[at + 1..].iter())
            } else {
                Box::new(kids[..at].iter().rev())
            };
            let found = sibs.find_map(|k| {
                let c = self.doc.node(*k);
                if let Some(t) = &c.text {
                    return (!is_blank(t)).then_some(true);
                }
                // What has no box, or one outside the flow, does not part the text around it.
                let apart = c.style("display") == Some("none")
                    || matches!(c.style("position"), Some("absolute" | "fixed"));
                if apart || self.dropped(*k).is_some() {
                    return None;
                }
                Some(match c.style("display") {
                    Some(d) => d.starts_with("inline"),
                    None => INLINE_TAGS.contains(&c.tag.as_str()),
                })
            });
            match found {
                Some(v) => return v,
                // Nothing on this side inside an inline parent: the neighbour is the parent's.
                None => {
                    let inline_parent = match p.style("display") {
                        Some(d) => d.starts_with("inline"),
                        None => INLINE_TAGS.contains(&p.tag.as_str()),
                    };
                    if !inline_parent {
                        return false;
                    }
                    at_node = parent;
                }
            }
        }
    }

    /// Does the element hold block-level content that HTML does not allow inside a `<p>`?
    fn holds_block(&self, id: NodeId) -> bool {
        paragraph_holds_block(self.doc, id)
    }

    fn node(&self, id: NodeId, indent: usize, out: &mut String) {
        let n = self.doc.node(id);
        if indent > MAX_DEPTH {
            out.push_str(&format!(
                "{}{{/* subtree deeper than {MAX_DEPTH} levels not emitted */}}\n",
                Self::pad(indent)
            ));
            return;
        }
        let pad = Self::pad(indent);
        if n.text.is_some() {
            if let Some(line) = self.text_line(id) {
                out.push_str(&format!("{pad}{line}\n"));
            }
            return;
        }
        if let Some(o) = self.overrides.get(&id) {
            self.stats.borrow_mut().used_nodes.insert(id);
            if let Some(c) = self.override_component.get(&id) {
                self.stats.borrow_mut().used_components.insert(c.clone());
            }
            for line in o.lines() {
                out.push_str(&format!("{pad}{line}\n"));
            }
            return;
        }
        if let Some(reason) = self.dropped(id) {
            *self
                .stats
                .borrow_mut()
                .elements_dropped
                .entry(reason)
                .or_default() += 1;
            return;
        }
        self.stats.borrow_mut().nodes_emitted += 1;
        if n.tag == "svg" {
            self.stats.borrow_mut().svg_subtrees += 1;
        }
        let tag = &self.tag(id);
        let mut attrs = self.attributes(id, &[]);
        if *tag != n.tag && !n.has_attr("role") {
            attrs.push("role=\"paragraph\"".to_owned());
        }
        // React takes the text of a field as a prop, and every character of it counts.
        if tag == "textarea" {
            let value = self.doc.run_text(&n.children);
            if !value.is_empty() {
                attrs.push(format!("defaultValue={}", attr_value(&value)));
            }
        }
        let open = if attrs.is_empty() {
            format!("<{tag}")
        } else if attrs.iter().map(String::len).sum::<usize>() < 70 {
            format!("<{tag} {}", attrs.join(" "))
        } else {
            format!(
                "<{tag}\n{}",
                attrs
                    .iter()
                    .map(|a| format!("{pad}  {a}\n"))
                    .collect::<String>()
                    + &pad
            )
        };
        // An iframe's content document is not part of this document: never descend into it.
        let kids: Vec<NodeId> = if matches!(tag.as_str(), "iframe" | "textarea") {
            Vec::new()
        } else {
            n.children.clone()
        };
        let has_inserts = self.inserts.keys().any(|(parent, _)| *parent == id);
        let meaningful = has_inserts
            || kids.iter().any(|k| match self.doc.node(*k).is_element() {
                true => self.dropped(*k).is_none(),
                false => self.text_line(*k).is_some(),
            });
        if (VOID.contains(&tag.as_str()) || !meaningful)
            && (VOID.contains(&tag.as_str())
                || tag == "path"
                || tag == "circle"
                || tag == "rect"
                || !meaningful)
        {
            out.push_str(&format!("{pad}{open} />\n"));
            return;
        }
        // A single short text stays on the line of its element.
        let only_text = !has_inserts && kids.iter().all(|k| self.doc.node(*k).text.is_some());
        if !open.contains('\n') && only_text {
            let short = |k: NodeId| match self.whole_text(k) {
                Some(t) => self.doc.whitespace(k).shown(&t).len() < 60,
                None => self.text_slots.contains_key(&k),
            };
            let lines: Vec<(NodeId, String)> = kids
                .iter()
                .filter_map(|k| Some((*k, self.text_line(*k)?)))
                .collect();
            if let [(k, line)] = &lines[..]
                && short(*k)
            {
                out.push_str(&format!("{pad}{open}>{line}</{tag}>\n"));
                return;
            }
        }
        out.push_str(&format!("{pad}{open}>\n"));
        out.push_str(&self.children(id, indent + 1));
        out.push_str(&format!("{pad}</{tag}>\n"));
    }
}

/// Props for a document element (`html`, `body`) as JSX property names and string values.
/// `style` is dropped and non-standard unhyphenated attributes are returned in the second list,
/// so the caller can report what it could not carry.
pub fn element_props(
    doc: &Doc,
    id: NodeId,
    style: &dyn StyleBridge,
) -> (Vec<(String, String)>, Vec<String>) {
    let n = doc.node(id);
    let mut props = Vec::new();
    let mut dropped = Vec::new();
    let class = translate_classes(style, doc, id, &n.classes);
    if !class.is_empty() {
        props.push(("className".to_owned(), class));
    }
    for (name, value) in &n.attrs {
        if matches!(name.as_str(), "class" | "data-component") {
            continue;
        }
        if name == "style" {
            dropped.push("style".to_owned());
            continue;
        }
        let Some(js) = attr_name(name) else { continue };
        if !name.contains('-') && !name.contains(':') && !is_standard_html_attr(&n.tag, name) {
            dropped.push(name.clone());
            continue;
        }
        props.push((js, value.clone()));
    }
    (props, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_string_loses_its_place() {
        assert_eq!(
            without_place(
                "fixed left-0 top-0 z-50 [transform:translate(4px,_8px)] min-w-max md:-left-2 md:[left:12px] group-data-[side=top]/note:top-2 flex -translate-x-1/2 hover:underline"
            ),
            "z-50 flex hover:underline"
        );
    }
}
