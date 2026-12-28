//! Declaration <-> Tailwind v4 utility.
//!
//! [`Speller::spell`] picks the utility for a declaration in normal form and [`expand`] says
//! which declarations a utility stands for. What has no utility of its own becomes an arbitrary
//! property (`[prop:value]`), which Tailwind defines as exactly that declaration. The tables are
//! checked against a real Tailwind build by `tailwind::tests` (skipped when none is found), and
//! every translation by the equality check.

use super::super::css::{self, Component, Tok};
use super::super::eval::{self, Metrics};
use super::super::value;
use super::normal::{Kind, Normal, Vars, text};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The names and values of the project's theme: the central tokens file, and the part of
/// Tailwind's own theme that it leaves as it is.
#[derive(Debug, Default, Clone)]
pub struct Theme {
    values: BTreeMap<String, String>,
    /// px per `--spacing` step when a scale exists.
    pub spacing_base_px: Option<f64>,
    /// Keys the theme defines in the spacing-like namespaces (`--spacing-0`, `--container-full`):
    /// Tailwind then resolves `p-0`, `h-full`, ... to `var(--spacing-0)` instead of the built-in
    /// value, so those keys must not be written as if they had the built-in meaning.
    shadowed_keys: BTreeSet<String>,
}

/// Theme namespaces that feed the spacing/sizing utilities.
const SIZING_NAMESPACES: &[&str] = &[
    "--spacing-",
    "--inset-",
    "--margin-",
    "--padding-",
    "--gap-",
    "--width-",
    "--height-",
    "--size-",
    "--container-",
    "--max-width-",
    "--max-height-",
    "--min-width-",
    "--min-height-",
];

/// The part of Tailwind's own theme whose names say what they are on any site.
pub const TAILWIND_THEME: &[(&str, &str)] = &[
    ("--color-black", "#000"),
    ("--color-white", "#fff"),
    ("--font-weight-thin", "100"),
    ("--font-weight-extralight", "200"),
    ("--font-weight-light", "300"),
    ("--font-weight-normal", "400"),
    ("--font-weight-medium", "500"),
    ("--font-weight-semibold", "600"),
    ("--font-weight-bold", "700"),
    ("--font-weight-extrabold", "800"),
    ("--font-weight-black", "900"),
    ("--tracking-tighter", "-0.05em"),
    ("--tracking-tight", "-0.025em"),
    ("--tracking-normal", "0em"),
    ("--tracking-wide", "0.025em"),
    ("--tracking-wider", "0.05em"),
    ("--tracking-widest", "0.1em"),
    ("--leading-tight", "1.25"),
    ("--leading-snug", "1.375"),
    ("--leading-normal", "1.5"),
    ("--leading-relaxed", "1.625"),
    ("--leading-loose", "2"),
    ("--ease-in", "cubic-bezier(0.4, 0, 1, 1)"),
    ("--ease-out", "cubic-bezier(0, 0, 0.2, 1)"),
    ("--ease-in-out", "cubic-bezier(0.4, 0, 0.2, 1)"),
];

/// What a `transition-*` utility takes for the time and the easing that no class gives. Tailwind
/// has 150ms and a curve of its own; CSS has none and `ease`, which is what the site was written
/// against.
pub const TRANSITION_DEFAULTS: [(&str, &str); 2] = [
    ("--default-transition-duration", "0s"),
    ("--default-transition-timing-function", "ease"),
];

/// Is this a variable of Tailwind's own theme, with its value there?
pub fn is_default(name: &str, value: &str) -> bool {
    let unit = std::iter::once(&("--spacing", "0.25rem"));
    let mut theme = TAILWIND_THEME
        .iter()
        .chain(unit)
        .filter(|(n, _)| *n == name);
    theme.any(|(_, v)| text(&css::parse_components(v)) == value)
}

impl Theme {
    pub fn new(
        definitions: &BTreeMap<String, Vec<Component>>,
        spacing_base_px: Option<f64>,
    ) -> Theme {
        let mut values: BTreeMap<String, String> = TAILWIND_THEME
            .iter()
            .chain(&TRANSITION_DEFAULTS)
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect();
        for (name, value) in definitions {
            match text(value).as_str() {
                "initial" => values.remove(name),
                v => values.insert(name.clone(), v.to_owned()),
            };
        }
        let shadowed = definitions.keys().filter_map(|name| {
            let mut spaces = SIZING_NAMESPACES.iter();
            spaces.find_map(|ns| name.strip_prefix(ns))
        });
        Theme {
            shadowed_keys: shadowed.map(str::to_owned).collect(),
            values,
            spacing_base_px,
        }
    }

    /// The same with the unit of the spacing scale that the theme itself defines, or Tailwind's.
    pub fn with_spacing(mut self, root_px: f64) -> Theme {
        if self.spacing_base_px.is_none() {
            let unit = self
                .values
                .get("--spacing")
                .map(|v| css::parse_components(v));
            let metrics = Metrics {
                font_size: root_px,
                root_font_size: root_px,
                vw: 0.0,
                vh: 0.0,
                layout_rounding: false,
            };
            self.spacing_base_px = match unit {
                Some(unit) => eval::to_px(&unit, &metrics).filter(|px| *px > 0.0),
                None => {
                    self.values.insert("--spacing".into(), "0.25rem".into());
                    Some(root_px / 4.0)
                }
            };
        }
        self
    }

    /// Is there a definition of this name, and is it only Tailwind's own?
    pub fn defines(&self, name: &str) -> Option<bool> {
        let value = self.values.get(name)?;
        let own = TAILWIND_THEME.iter().find(|(n, _)| *n == name);
        Some(own.is_some_and(|(_, v)| v == value))
    }

    /// Every definition, for reading what a variable holds.
    pub fn definitions(&self) -> BTreeMap<String, Vec<Component>> {
        let parsed = |(n, v): (&String, &String)| (n.clone(), css::parse_components(v));
        self.values.iter().map(parsed).collect()
    }

    /// Can `name` be written as a key of the namespace?
    fn key<'n>(&self, namespace: &str, name: &'n str) -> Option<&'n str> {
        let key = name.strip_prefix(namespace)?;
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let other = namespace == "--font-" && key.starts_with("weight-");
        // `text-sm` would bring the line height that belongs to the size.
        let more = namespace == "--text-"
            && (key.contains("--") || self.values.contains_key(&format!("{name}--line-height")));
        (self.values.contains_key(name) && key.chars().all(plain) && !other && !more).then_some(key)
    }

    fn has(&self, namespace: &str, key: &str) -> bool {
        self.key(namespace, &format!("{namespace}{key}")).is_some()
    }
}

/// `(class, property, value)` utilities whose expansion is exactly one declaration.
pub const KEYWORDS: &[(&str, &str, &str)] = &[
    ("font-stretch-normal", "font-stretch", "normal"),
    ("font-stretch-condensed", "font-stretch", "condensed"),
    ("font-stretch-expanded", "font-stretch", "expanded"),
    ("block", "display", "block"),
    ("inline-block", "display", "inline-block"),
    ("inline", "display", "inline"),
    ("flex", "display", "flex"),
    ("inline-flex", "display", "inline-flex"),
    ("grid", "display", "grid"),
    ("inline-grid", "display", "inline-grid"),
    ("hidden", "display", "none"),
    ("contents", "display", "contents"),
    ("flow-root", "display", "flow-root"),
    ("table", "display", "table"),
    ("static", "position", "static"),
    ("relative", "position", "relative"),
    ("absolute", "position", "absolute"),
    ("fixed", "position", "fixed"),
    ("sticky", "position", "sticky"),
    ("visible", "visibility", "visible"),
    ("invisible", "visibility", "hidden"),
    ("overflow-auto", "overflow", "auto"),
    ("overflow-hidden", "overflow", "hidden"),
    ("overflow-visible", "overflow", "visible"),
    ("overflow-scroll", "overflow", "scroll"),
    ("overflow-clip", "overflow", "clip"),
    ("overflow-x-auto", "overflow-x", "auto"),
    ("overflow-x-hidden", "overflow-x", "hidden"),
    ("overflow-x-visible", "overflow-x", "visible"),
    ("overflow-x-scroll", "overflow-x", "scroll"),
    ("overflow-x-clip", "overflow-x", "clip"),
    ("overflow-y-auto", "overflow-y", "auto"),
    ("overflow-y-hidden", "overflow-y", "hidden"),
    ("overflow-y-visible", "overflow-y", "visible"),
    ("overflow-y-scroll", "overflow-y", "scroll"),
    ("overflow-y-clip", "overflow-y", "clip"),
    ("flex-row", "flex-direction", "row"),
    ("flex-row-reverse", "flex-direction", "row-reverse"),
    ("flex-col", "flex-direction", "column"),
    ("flex-col-reverse", "flex-direction", "column-reverse"),
    ("flex-wrap", "flex-wrap", "wrap"),
    ("flex-nowrap", "flex-wrap", "nowrap"),
    ("flex-wrap-reverse", "flex-wrap", "wrap-reverse"),
    ("grow", "flex-grow", "1"),
    ("grow-0", "flex-grow", "0"),
    ("shrink", "flex-shrink", "1"),
    ("shrink-0", "flex-shrink", "0"),
    ("items-start", "align-items", "flex-start"),
    ("items-end", "align-items", "flex-end"),
    ("items-center", "align-items", "center"),
    ("items-baseline", "align-items", "baseline"),
    ("items-stretch", "align-items", "stretch"),
    ("justify-start", "justify-content", "flex-start"),
    ("justify-end", "justify-content", "flex-end"),
    ("justify-center", "justify-content", "center"),
    ("justify-between", "justify-content", "space-between"),
    ("justify-around", "justify-content", "space-around"),
    ("justify-evenly", "justify-content", "space-evenly"),
    ("justify-stretch", "justify-content", "stretch"),
    ("justify-normal", "justify-content", "normal"),
    ("self-auto", "align-self", "auto"),
    ("self-start", "align-self", "flex-start"),
    ("self-end", "align-self", "flex-end"),
    ("self-center", "align-self", "center"),
    ("self-stretch", "align-self", "stretch"),
    ("self-baseline", "align-self", "baseline"),
    ("text-left", "text-align", "left"),
    ("text-center", "text-align", "center"),
    ("text-right", "text-align", "right"),
    ("text-justify", "text-align", "justify"),
    ("text-start", "text-align", "start"),
    ("text-end", "text-align", "end"),
    ("uppercase", "text-transform", "uppercase"),
    ("lowercase", "text-transform", "lowercase"),
    ("capitalize", "text-transform", "capitalize"),
    ("normal-case", "text-transform", "none"),
    ("whitespace-normal", "white-space", "normal"),
    ("whitespace-nowrap", "white-space", "nowrap"),
    ("whitespace-pre", "white-space", "pre"),
    ("whitespace-pre-line", "white-space", "pre-line"),
    ("whitespace-pre-wrap", "white-space", "pre-wrap"),
    ("whitespace-break-spaces", "white-space", "break-spaces"),
    ("italic", "font-style", "italic"),
    ("not-italic", "font-style", "normal"),
    ("cursor-auto", "cursor", "auto"),
    ("cursor-default", "cursor", "default"),
    ("cursor-pointer", "cursor", "pointer"),
    ("cursor-text", "cursor", "text"),
    ("cursor-move", "cursor", "move"),
    ("cursor-not-allowed", "cursor", "not-allowed"),
    ("cursor-grab", "cursor", "grab"),
    ("cursor-grabbing", "cursor", "grabbing"),
    ("pointer-events-none", "pointer-events", "none"),
    ("pointer-events-auto", "pointer-events", "auto"),
    ("box-border", "box-sizing", "border-box"),
    ("box-content", "box-sizing", "content-box"),
    ("object-contain", "object-fit", "contain"),
    ("object-cover", "object-fit", "cover"),
    ("object-fill", "object-fit", "fill"),
    ("object-none", "object-fit", "none"),
    ("object-scale-down", "object-fit", "scale-down"),
    ("isolate", "isolation", "isolate"),
    ("resize-none", "resize", "none"),
    ("text-ellipsis", "text-overflow", "ellipsis"),
    ("text-clip", "text-overflow", "clip"),
    ("list-item", "display", "list-item"),
    ("inline-table", "display", "inline-table"),
    ("table-cell", "display", "table-cell"),
    ("table-row", "display", "table-row"),
    ("collapse", "visibility", "collapse"),
    ("overscroll-auto", "overscroll-behavior", "auto"),
    ("overscroll-contain", "overscroll-behavior", "contain"),
    ("overscroll-none", "overscroll-behavior", "none"),
    ("overscroll-y-contain", "overscroll-behavior-y", "contain"),
    ("overscroll-x-contain", "overscroll-behavior-x", "contain"),
    ("overscroll-y-none", "overscroll-behavior-y", "none"),
    ("overscroll-x-none", "overscroll-behavior-x", "none"),
    ("content-normal", "align-content", "normal"),
    ("content-start", "align-content", "flex-start"),
    ("content-end", "align-content", "flex-end"),
    ("content-center", "align-content", "center"),
    ("content-between", "align-content", "space-between"),
    ("content-around", "align-content", "space-around"),
    ("content-evenly", "align-content", "space-evenly"),
    ("content-stretch", "align-content", "stretch"),
    ("content-baseline", "align-content", "baseline"),
    ("justify-items-start", "justify-items", "start"),
    ("justify-items-end", "justify-items", "end"),
    ("justify-items-center", "justify-items", "center"),
    ("justify-items-stretch", "justify-items", "stretch"),
    ("justify-items-normal", "justify-items", "normal"),
    ("justify-self-auto", "justify-self", "auto"),
    ("justify-self-start", "justify-self", "flex-start"),
    ("justify-self-end", "justify-self", "flex-end"),
    ("justify-self-center", "justify-self", "center"),
    ("justify-self-stretch", "justify-self", "stretch"),
    ("place-items-center", "place-items", "center"),
    ("place-items-start", "place-items", "start"),
    ("place-items-end", "place-items", "end"),
    ("place-items-stretch", "place-items", "stretch"),
    ("place-content-center", "place-content", "center"),
    ("place-content-start", "place-content", "start"),
    ("place-content-end", "place-content", "end"),
    ("place-content-between", "place-content", "space-between"),
    ("place-content-stretch", "place-content", "stretch"),
    ("place-self-center", "place-self", "center"),
    ("place-self-start", "place-self", "start"),
    ("place-self-end", "place-self", "end"),
    ("place-self-stretch", "place-self", "stretch"),
    ("text-inherit", "color", "inherit"),
    ("text-current", "color", "currentcolor"),
    ("text-transparent", "color", "transparent"),
    ("bg-inherit", "background-color", "inherit"),
    ("bg-current", "background-color", "currentcolor"),
    ("bg-transparent", "background-color", "transparent"),
    ("border-inherit", "border-color", "inherit"),
    ("border-current", "border-color", "currentcolor"),
    ("border-transparent", "border-color", "transparent"),
    ("fill-none", "fill", "none"),
    ("fill-inherit", "fill", "inherit"),
    ("fill-current", "fill", "currentcolor"),
    ("fill-transparent", "fill", "transparent"),
    ("stroke-none", "stroke", "none"),
    ("stroke-inherit", "stroke", "inherit"),
    ("stroke-current", "stroke", "currentcolor"),
    ("stroke-transparent", "stroke", "transparent"),
    ("accent-current", "accent-color", "currentcolor"),
    ("accent-auto", "accent-color", "auto"),
    ("caret-current", "caret-color", "currentcolor"),
    ("caret-transparent", "caret-color", "transparent"),
    (
        "decoration-current",
        "text-decoration-color",
        "currentcolor",
    ),
    (
        "decoration-transparent",
        "text-decoration-color",
        "transparent",
    ),
    ("decoration-inherit", "text-decoration-color", "inherit"),
    ("outline-current", "outline-color", "currentcolor"),
    ("outline-transparent", "outline-color", "transparent"),
    ("bg-none", "background-image", "none"),
    ("bg-auto", "background-size", "auto"),
    ("bg-cover", "background-size", "cover"),
    ("bg-contain", "background-size", "contain"),
    ("bg-repeat", "background-repeat", "repeat"),
    ("bg-no-repeat", "background-repeat", "no-repeat"),
    ("bg-repeat-x", "background-repeat", "repeat-x"),
    ("bg-repeat-y", "background-repeat", "repeat-y"),
    ("bg-repeat-space", "background-repeat", "space"),
    ("bg-repeat-round", "background-repeat", "round"),
    ("bg-fixed", "background-attachment", "fixed"),
    ("bg-local", "background-attachment", "local"),
    ("bg-scroll", "background-attachment", "scroll"),
    ("bg-clip-border", "background-clip", "border-box"),
    ("bg-clip-padding", "background-clip", "padding-box"),
    ("bg-clip-content", "background-clip", "content-box"),
    ("bg-clip-text", "background-clip", "text"),
    ("bg-origin-border", "background-origin", "border-box"),
    ("bg-origin-padding", "background-origin", "padding-box"),
    ("bg-origin-content", "background-origin", "content-box"),
    ("bg-center", "background-position", "center"),
    ("bg-top", "background-position", "top"),
    ("bg-bottom", "background-position", "bottom"),
    ("bg-left", "background-position", "left"),
    ("bg-right", "background-position", "right"),
    ("object-center", "object-position", "center"),
    ("object-top", "object-position", "top"),
    ("object-bottom", "object-position", "bottom"),
    ("object-left", "object-position", "left"),
    ("object-right", "object-position", "right"),
    ("rounded-none", "border-radius", "0"),
    ("rounded-full", "border-radius", "calc(infinity * 1px)"),
    ("underline", "text-decoration-line", "underline"),
    ("overline", "text-decoration-line", "overline"),
    ("line-through", "text-decoration-line", "line-through"),
    ("no-underline", "text-decoration-line", "none"),
    ("decoration-solid", "text-decoration-style", "solid"),
    ("decoration-double", "text-decoration-style", "double"),
    ("decoration-dotted", "text-decoration-style", "dotted"),
    ("decoration-dashed", "text-decoration-style", "dashed"),
    ("decoration-wavy", "text-decoration-style", "wavy"),
    ("decoration-auto", "text-decoration-thickness", "auto"),
    (
        "decoration-from-font",
        "text-decoration-thickness",
        "from-font",
    ),
    ("underline-offset-auto", "text-underline-offset", "auto"),
    ("text-wrap", "text-wrap", "wrap"),
    ("text-nowrap", "text-wrap", "nowrap"),
    ("text-balance", "text-wrap", "balance"),
    ("text-pretty", "text-wrap", "pretty"),
    ("wrap-break-word", "overflow-wrap", "break-word"),
    ("wrap-anywhere", "overflow-wrap", "anywhere"),
    ("wrap-normal", "overflow-wrap", "normal"),
    ("break-all", "word-break", "break-all"),
    ("break-keep", "word-break", "keep-all"),
    ("align-baseline", "vertical-align", "baseline"),
    ("align-top", "vertical-align", "top"),
    ("align-middle", "vertical-align", "middle"),
    ("align-bottom", "vertical-align", "bottom"),
    ("align-text-top", "vertical-align", "text-top"),
    ("align-text-bottom", "vertical-align", "text-bottom"),
    ("align-sub", "vertical-align", "sub"),
    ("align-super", "vertical-align", "super"),
    ("list-none", "list-style-type", "none"),
    ("list-disc", "list-style-type", "disc"),
    ("list-decimal", "list-style-type", "decimal"),
    ("list-inside", "list-style-position", "inside"),
    ("list-outside", "list-style-position", "outside"),
    ("list-image-none", "list-style-image", "none"),
    ("appearance-none", "appearance", "none"),
    ("appearance-auto", "appearance", "auto"),
    ("normal-nums", "font-variant-numeric", "normal"),
    ("transform-none", "transform", "none"),
    ("translate-none", "translate", "none"),
    ("scale-none", "scale", "none"),
    ("rotate-none", "rotate", "none"),
    ("transform-3d", "transform-style", "preserve-3d"),
    ("transform-flat", "transform-style", "flat"),
    ("backface-hidden", "backface-visibility", "hidden"),
    ("backface-visible", "backface-visibility", "visible"),
    ("origin-center", "transform-origin", "center"),
    ("origin-top", "transform-origin", "top"),
    ("origin-bottom", "transform-origin", "bottom"),
    ("origin-left", "transform-origin", "0"),
    ("origin-right", "transform-origin", "100%"),
    ("origin-top-left", "transform-origin", "0 0"),
    ("origin-top-right", "transform-origin", "100% 0"),
    ("origin-bottom-left", "transform-origin", "0 100%"),
    ("origin-bottom-right", "transform-origin", "100% 100%"),
    ("filter-none", "filter", "none"),
    ("perspective-none", "perspective", "none"),
    ("will-change-auto", "will-change", "auto"),
    ("will-change-contents", "will-change", "contents"),
    ("will-change-scroll", "will-change", "scroll-position"),
    ("will-change-transform", "will-change", "transform"),
    ("transition-none", "transition-property", "none"),
    (
        "transition-discrete",
        "transition-behavior",
        "allow-discrete",
    ),
    ("transition-normal", "transition-behavior", "normal"),
    ("animate-none", "animation", "none"),
    ("isolation-auto", "isolation", "auto"),
    ("mix-blend-normal", "mix-blend-mode", "normal"),
    ("mix-blend-multiply", "mix-blend-mode", "multiply"),
    ("mix-blend-screen", "mix-blend-mode", "screen"),
    ("mix-blend-overlay", "mix-blend-mode", "overlay"),
    ("mix-blend-darken", "mix-blend-mode", "darken"),
    ("mix-blend-lighten", "mix-blend-mode", "lighten"),
    ("mix-blend-difference", "mix-blend-mode", "difference"),
    ("mix-blend-exclusion", "mix-blend-mode", "exclusion"),
    ("mix-blend-color", "mix-blend-mode", "color"),
    ("mix-blend-luminosity", "mix-blend-mode", "luminosity"),
    ("mix-blend-soft-light", "mix-blend-mode", "soft-light"),
    ("mix-blend-hard-light", "mix-blend-mode", "hard-light"),
    ("mix-blend-plus-lighter", "mix-blend-mode", "plus-lighter"),
    ("scroll-auto", "scroll-behavior", "auto"),
    ("scroll-smooth", "scroll-behavior", "smooth"),
    ("snap-none", "scroll-snap-type", "none"),
    ("snap-start", "scroll-snap-align", "start"),
    ("snap-center", "scroll-snap-align", "center"),
    ("snap-end", "scroll-snap-align", "end"),
    ("snap-align-none", "scroll-snap-align", "none"),
    ("snap-always", "scroll-snap-stop", "always"),
    ("snap-normal", "scroll-snap-stop", "normal"),
    ("@container", "container-type", "inline-size"),
    ("@container-size", "container-type", "size"),
    ("@container-normal", "container-type", "normal"),
    ("touch-auto", "touch-action", "auto"),
    ("touch-none", "touch-action", "none"),
    ("touch-manipulation", "touch-action", "manipulation"),
    ("float-left", "float", "left"),
    ("float-right", "float", "right"),
    ("float-none", "float", "none"),
    ("clear-both", "clear", "both"),
    ("clear-left", "clear", "left"),
    ("clear-right", "clear", "right"),
    ("clear-none", "clear", "none"),
    ("grid-flow-row", "grid-auto-flow", "row"),
    ("grid-flow-col", "grid-auto-flow", "column"),
    ("grid-flow-dense", "grid-auto-flow", "dense"),
    ("grid-flow-row-dense", "grid-auto-flow", "row dense"),
    ("grid-flow-col-dense", "grid-auto-flow", "column dense"),
    ("grid-cols-none", "grid-template-columns", "none"),
    ("grid-cols-subgrid", "grid-template-columns", "subgrid"),
    ("grid-rows-none", "grid-template-rows", "none"),
    ("grid-rows-subgrid", "grid-template-rows", "subgrid"),
    ("auto-cols-auto", "grid-auto-columns", "auto"),
    ("auto-cols-min", "grid-auto-columns", "min-content"),
    ("auto-cols-max", "grid-auto-columns", "max-content"),
    ("auto-cols-fr", "grid-auto-columns", "minmax(0, 1fr)"),
    ("auto-rows-auto", "grid-auto-rows", "auto"),
    ("auto-rows-min", "grid-auto-rows", "min-content"),
    ("auto-rows-max", "grid-auto-rows", "max-content"),
    ("auto-rows-fr", "grid-auto-rows", "minmax(0, 1fr)"),
    ("col-auto", "grid-column", "auto"),
    ("row-auto", "grid-row", "auto"),
    ("col-start-auto", "grid-column-start", "auto"),
    ("col-end-auto", "grid-column-end", "auto"),
    ("row-start-auto", "grid-row-start", "auto"),
    ("row-end-auto", "grid-row-end", "auto"),
    ("col-span-full", "grid-column", "1 / -1"),
    ("row-span-full", "grid-row", "1 / -1"),
    ("flex-1", "flex", "1"),
    ("flex-auto", "flex", "auto"),
    ("flex-initial", "flex", "0 auto"),
    ("flex-none", "flex", "none"),
    ("basis-auto", "flex-basis", "auto"),
    ("basis-full", "flex-basis", "100%"),
    ("border-collapse", "border-collapse", "collapse"),
    ("border-separate", "border-collapse", "separate"),
    ("table-auto", "table-layout", "auto"),
    ("table-fixed", "table-layout", "fixed"),
    ("resize", "resize", "both"),
    ("resize-x", "resize", "horizontal"),
    ("resize-y", "resize", "vertical"),
    ("cursor-none", "cursor", "none"),
    ("cursor-wait", "cursor", "wait"),
    ("cursor-help", "cursor", "help"),
    ("cursor-zoom-in", "cursor", "zoom-in"),
    ("cursor-crosshair", "cursor", "crosshair"),
    ("cursor-ew-resize", "cursor", "ew-resize"),
    ("cursor-col-resize", "cursor", "col-resize"),
    ("aspect-auto", "aspect-ratio", "auto"),
    ("aspect-square", "aspect-ratio", "1 / 1"),
    ("scheme-dark", "color-scheme", "dark"),
    ("scheme-light", "color-scheme", "light"),
    ("scheme-light-dark", "color-scheme", "light dark"),
    ("scheme-normal", "color-scheme", "normal"),
    ("field-sizing-content", "field-sizing", "content"),
    ("mask-none", "mask-image", "none"),
    ("mask-cover", "mask-size", "cover"),
    ("mask-contain", "mask-size", "contain"),
    ("mask-no-repeat", "mask-repeat", "no-repeat"),
    ("mask-center", "mask-position", "center"),
];

/// Utilities of several declarations. Of two properties for one thing, the browser takes the
/// unprefixed one.
const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "truncate",
        &[
            ("overflow", "hidden"),
            ("text-overflow", "ellipsis"),
            ("white-space", "nowrap"),
        ],
    ),
    (
        "antialiased",
        &[
            ("-webkit-font-smoothing", "antialiased"),
            ("-moz-osx-font-smoothing", "grayscale"),
        ],
    ),
    (
        "subpixel-antialiased",
        &[
            ("-webkit-font-smoothing", "auto"),
            ("-moz-osx-font-smoothing", "auto"),
        ],
    ),
    (
        "select-none",
        &[("-webkit-user-select", "none"), ("user-select", "none")],
    ),
    (
        "select-text",
        &[("-webkit-user-select", "text"), ("user-select", "text")],
    ),
    (
        "select-all",
        &[("-webkit-user-select", "all"), ("user-select", "all")],
    ),
    (
        "select-auto",
        &[("-webkit-user-select", "auto"), ("user-select", "auto")],
    ),
    (
        "hyphens-none",
        &[("-webkit-hyphens", "none"), ("hyphens", "none")],
    ),
    (
        "hyphens-manual",
        &[("-webkit-hyphens", "manual"), ("hyphens", "manual")],
    ),
    (
        "hyphens-auto",
        &[("-webkit-hyphens", "auto"), ("hyphens", "auto")],
    ),
    (
        "backdrop-filter-none",
        &[
            ("-webkit-backdrop-filter", "none"),
            ("backdrop-filter", "none"),
        ],
    ),
    (
        "outline-none",
        &[("--tw-outline-style", "none"), ("outline-style", "none")],
    ),
    (
        "outline-solid",
        &[("--tw-outline-style", "solid"), ("outline-style", "solid")],
    ),
    (
        "outline-dashed",
        &[
            ("--tw-outline-style", "dashed"),
            ("outline-style", "dashed"),
        ],
    ),
    (
        "outline-dotted",
        &[
            ("--tw-outline-style", "dotted"),
            ("outline-style", "dotted"),
        ],
    ),
    (
        "outline-double",
        &[
            ("--tw-outline-style", "double"),
            ("outline-style", "double"),
        ],
    ),
    (
        "border-none",
        &[("--tw-border-style", "none"), ("border-style", "none")],
    ),
    (
        "border-solid",
        &[("--tw-border-style", "solid"), ("border-style", "solid")],
    ),
    (
        "border-dashed",
        &[("--tw-border-style", "dashed"), ("border-style", "dashed")],
    ),
    (
        "border-dotted",
        &[("--tw-border-style", "dotted"), ("border-style", "dotted")],
    ),
    (
        "border-double",
        &[("--tw-border-style", "double"), ("border-style", "double")],
    ),
    (
        "leading-none",
        &[("--tw-leading", "1"), ("line-height", "1")],
    ),
    (
        "ease-linear",
        &[
            ("--tw-ease", "linear"),
            ("transition-timing-function", "linear"),
        ],
    ),
    ("shadow-none", &[("box-shadow", "none")]),
    (
        "content-none",
        &[("--tw-content", "none"), ("content", "none")],
    ),
    ("tabular-nums", &[("font-variant-numeric", "tabular-nums")]),
    ("lining-nums", &[("font-variant-numeric", "lining-nums")]),
    ("slashed-zero", &[("font-variant-numeric", "slashed-zero")]),
    ("sr-only", SR_ONLY),
];

/// The lists of properties that Tailwind has a name for.
pub const NAMED_TRANSITIONS: &[(&str, &str)] = &[
    ("transition-all", "all"),
    ("transition-colors", COLORS),
    ("transition-opacity", "opacity"),
    ("transition-shadow", "box-shadow"),
    (
        "transition-transform",
        "transform, translate, scale, rotate",
    ),
    ("transition", USUAL),
];
const COLORS: &str = "color, background-color, border-color, outline-color, text-decoration-color, \
    fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to";
const USUAL: &str = "color, background-color, border-color, outline-color, text-decoration-color, \
    fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to, opacity, box-shadow, \
    transform, translate, scale, rotate, filter, -webkit-backdrop-filter, backdrop-filter, \
    display, content-visibility, overlay, pointer-events";

const SR_ONLY: &[(&str, &str)] = &[
    ("position", "absolute"),
    ("width", "1px"),
    ("height", "1px"),
    ("padding", "0"),
    ("margin", "-1px"),
    ("overflow", "hidden"),
    ("clip-path", "inset(50%)"),
    ("white-space", "nowrap"),
    ("border-width", "0"),
];

/// Every utility without a value, with its declarations.
pub fn words() -> impl Iterator<Item = (&'static str, Vec<(&'static str, &'static str)>)> {
    let single = KEYWORDS.iter().map(|(c, p, v)| (*c, vec![(*p, *v)]));
    single.chain(GROUPS.iter().map(|(c, all)| (*c, all.to_vec())))
}

/// What the plain number after a family's name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bare {
    No,
    /// `z-10`
    Count,
    /// `opacity-40`
    Percent,
    /// `duration-200`
    Ms,
    /// `border-2`
    Px,
    /// `rotate-45`
    Deg,
    /// `grid-cols-3`: columns of equal width.
    Tracks,
    /// `col-span-2`
    Span,
    /// `aspect-16/9`
    Ratio,
}

/// Utilities of one name that take a value.
#[derive(Debug, Clone, Copy)]
pub struct Family {
    pub prefix: &'static str,
    /// The properties it sets, all to the same value.
    pub props: &'static [&'static str],
    /// The theme namespaces its keys come from.
    keys: &'static [&'static str],
    /// The type to write before a value where the name is shared (`text-(length:--x)`); empty
    /// for the family that a value without a type belongs to.
    hint: &'static str,
    /// Takes steps of the spacing scale.
    steps: bool,
    fractions: bool,
    negative: bool,
    /// Its words for sizes: `full`, `fit`, ...
    sizes: bool,
    bare: Bare,
    /// The variable that keeps the value for other utilities.
    own: &'static str,
}

const fn family(prefix: &'static str, props: &'static [&'static str]) -> Family {
    Family {
        prefix,
        props,
        keys: &[],
        hint: "",
        steps: false,
        fractions: false,
        negative: false,
        sizes: false,
        bare: Bare::No,
        own: "",
    }
}

impl Family {
    const fn keys(mut self, keys: &'static [&'static str]) -> Family {
        self.keys = keys;
        self
    }
    const fn hint(mut self, hint: &'static str) -> Family {
        self.hint = hint;
        self
    }
    const fn bare(mut self, bare: Bare) -> Family {
        self.bare = bare;
        self
    }
    const fn own(mut self, own: &'static str) -> Family {
        self.own = own;
        self
    }
    const fn negative(mut self) -> Family {
        self.negative = true;
        self
    }
    const fn fractions(mut self) -> Family {
        self.fractions = true;
        self
    }
    const fn sizes(mut self) -> Family {
        self.sizes = true;
        self
    }
    /// A color, or the width of a line.
    pub fn is_line(&self) -> bool {
        matches!(self.prefix.split('-').next(), Some("border" | "outline")) && self.hint == "length"
    }
}

const fn space(prefix: &'static str, props: &'static [&'static str]) -> Family {
    let mut f = family(prefix, props).keys(&["--spacing-"]);
    f.steps = true;
    f
}
const fn color(prefix: &'static str, props: &'static [&'static str]) -> Family {
    family(prefix, props).keys(&["--color-"])
}
const fn line(prefix: &'static str, props: &'static [&'static str]) -> Family {
    family(prefix, props)
        .keys(&["--border-width-"])
        .hint("length")
        .bare(Bare::Px)
}
const fn round(prefix: &'static str, props: &'static [&'static str]) -> Family {
    family(prefix, props).keys(&["--radius-"])
}

/// In the order in which they are written; of families for some of the same sides, the one for
/// more of them comes first.
pub const FAMILIES: &[Family] = &[
    family("z", &["z-index"])
        .keys(&["--z-index-"])
        .bare(Bare::Count)
        .negative(),
    family("order", &["order"]).bare(Bare::Count).negative(),
    space("inset", &["inset"]).negative().fractions(),
    space("inset-x", &["inset-inline"]).negative().fractions(),
    space("inset-y", &["inset-block"]).negative().fractions(),
    space("top", &["top"]).negative().fractions(),
    space("right", &["right"]).negative().fractions(),
    space("bottom", &["bottom"]).negative().fractions(),
    space("left", &["left"]).negative().fractions(),
    family("col-start", &["grid-column-start"])
        .bare(Bare::Count)
        .negative(),
    family("col-end", &["grid-column-end"])
        .bare(Bare::Count)
        .negative(),
    family("row-start", &["grid-row-start"])
        .bare(Bare::Count)
        .negative(),
    family("row-end", &["grid-row-end"])
        .bare(Bare::Count)
        .negative(),
    space("m", &["margin"]).negative(),
    space("mx", &["margin-inline"]).negative(),
    space("my", &["margin-block"]).negative(),
    space("mt", &["margin-top"]).negative(),
    space("mr", &["margin-right"]).negative(),
    space("mb", &["margin-bottom"]).negative(),
    space("ml", &["margin-left"]).negative(),
    family("aspect", &["aspect-ratio"])
        .keys(&["--aspect-"])
        .bare(Bare::Ratio),
    space("size", &["width", "height"]).fractions().sizes(),
    space("h", &["height"]).fractions().sizes(),
    space("min-h", &["min-height"]).fractions().sizes(),
    space("max-h", &["max-height"]).fractions().sizes(),
    space("w", &["width"])
        .keys(&["--spacing-", "--container-"])
        .fractions()
        .sizes(),
    space("min-w", &["min-width"])
        .keys(&["--spacing-", "--container-"])
        .fractions()
        .sizes(),
    space("max-w", &["max-width"])
        .keys(&["--spacing-", "--container-"])
        .fractions()
        .sizes(),
    space("basis", &["flex-basis"])
        .keys(&["--spacing-", "--container-"])
        .fractions(),
    family("grow", &["flex-grow"]).bare(Bare::Count),
    family("shrink", &["flex-shrink"]).bare(Bare::Count),
    family("origin", &["transform-origin"]).keys(&["--transform-origin-"]),
    family("scale", &["scale"]),
    family("rotate", &["rotate"]).bare(Bare::Deg).negative(),
    family("transform", &["transform"]),
    family("perspective", &["perspective"]).keys(&["--perspective-"]),
    family("perspective-origin", &["perspective-origin"]),
    family("cursor", &["cursor"]).keys(&["--cursor-"]),
    family("columns", &["columns"]).bare(Bare::Count),
    family("auto-cols", &["grid-auto-columns"]).keys(&["--grid-auto-columns-"]),
    family("auto-rows", &["grid-auto-rows"]).keys(&["--grid-auto-rows-"]),
    family("grid-cols", &["grid-template-columns"])
        .keys(&["--grid-template-columns-"])
        .bare(Bare::Tracks),
    family("grid-rows", &["grid-template-rows"])
        .keys(&["--grid-template-rows-"])
        .bare(Bare::Tracks),
    space("gap", &["gap"]),
    space("gap-x", &["column-gap"]),
    space("gap-y", &["row-gap"]),
    space("scroll-m", &["scroll-margin"]).negative(),
    space("scroll-mt", &["scroll-margin-top"]).negative(),
    space("scroll-mb", &["scroll-margin-bottom"]).negative(),
    space("scroll-ml", &["scroll-margin-left"]).negative(),
    space("scroll-mr", &["scroll-margin-right"]).negative(),
    space("scroll-p", &["scroll-padding"]),
    space("scroll-pt", &["scroll-padding-top"]),
    space("scroll-pb", &["scroll-padding-bottom"]),
    space("scroll-pl", &["scroll-padding-left"]),
    space("scroll-pr", &["scroll-padding-right"]),
    round("rounded", &["border-radius"]),
    round(
        "rounded-t",
        &["border-top-left-radius", "border-top-right-radius"],
    ),
    round(
        "rounded-r",
        &["border-top-right-radius", "border-bottom-right-radius"],
    ),
    round(
        "rounded-b",
        &["border-bottom-right-radius", "border-bottom-left-radius"],
    ),
    round(
        "rounded-l",
        &["border-top-left-radius", "border-bottom-left-radius"],
    ),
    round("rounded-tl", &["border-top-left-radius"]),
    round("rounded-tr", &["border-top-right-radius"]),
    round("rounded-br", &["border-bottom-right-radius"]),
    round("rounded-bl", &["border-bottom-left-radius"]),
    line("border", &["border-width"]),
    line("border-x", &["border-inline-width"]),
    line("border-y", &["border-block-width"]),
    line("border-t", &["border-top-width"]),
    line("border-r", &["border-right-width"]),
    line("border-b", &["border-bottom-width"]),
    line("border-l", &["border-left-width"]),
    color("border", &["border-color"]),
    color("border-x", &["border-inline-color"]),
    color("border-y", &["border-block-color"]),
    color("border-t", &["border-top-color"]),
    color("border-r", &["border-right-color"]),
    color("border-b", &["border-bottom-color"]),
    color("border-l", &["border-left-color"]),
    color("bg", &["background-color"]),
    family("bg", &["background-image"])
        .keys(&["--background-image-"])
        .hint("image"),
    family("bg-size", &["background-size"]),
    family("bg-position", &["background-position"]),
    family("mask", &["mask-image"]).hint("image"),
    family("mask-size", &["mask-size"]),
    family("mask-position", &["mask-position"]),
    color("fill", &["fill"]),
    color("stroke", &["stroke"]),
    family("stroke", &["stroke-width"])
        .keys(&["--stroke-width-"])
        .hint("length")
        .bare(Bare::Count),
    family("object", &["object-position"]).keys(&["--object-position-"]),
    space("p", &["padding"]),
    space("px", &["padding-inline"]),
    space("py", &["padding-block"]),
    space("pt", &["padding-top"]),
    space("pr", &["padding-right"]),
    space("pb", &["padding-bottom"]),
    space("pl", &["padding-left"]),
    space("indent", &["text-indent"]).negative(),
    family("align", &["vertical-align"]),
    family("font", &["font-family"])
        .keys(&["--font-"])
        .hint("family-name"),
    family("text", &["font-size"])
        .keys(&["--text-"])
        .hint("length"),
    space("leading", &["line-height"])
        .keys(&["--leading-", "--spacing-"])
        .own("--tw-leading"),
    family("font", &["font-weight"])
        .keys(&["--font-weight-"])
        .own("--tw-font-weight"),
    family("font-stretch", &["font-stretch"]),
    family("font-features", &["font-feature-settings"]).keys(&["--font-feature-settings-"]),
    family("tracking", &["letter-spacing"])
        .keys(&["--tracking-"])
        .own("--tw-tracking"),
    color("text", &["color"]),
    color("decoration", &["text-decoration-color"]),
    family("decoration", &["text-decoration-thickness"])
        .hint("length")
        .bare(Bare::Px),
    family("underline-offset", &["text-underline-offset"])
        .bare(Bare::Px)
        .negative(),
    family("list", &["list-style-type"]).keys(&["--list-style-type-"]),
    color("caret", &["caret-color"]),
    color("accent", &["accent-color"]),
    family("opacity", &["opacity"])
        .keys(&["--opacity-"])
        .bare(Bare::Percent),
    family("shadow", &["box-shadow"]).keys(&["--shadow-"]),
    family("outline", &["outline-width"])
        .keys(&["--outline-width-"])
        .hint("length")
        .bare(Bare::Px),
    family("outline-offset", &["outline-offset"])
        .bare(Bare::Px)
        .negative(),
    color("outline", &["outline-color"]),
    family("filter", &["filter"]),
    family(
        "backdrop-filter",
        &["-webkit-backdrop-filter", "backdrop-filter"],
    ),
    family("transition", &["transition-property"]).keys(&["--transition-property-"]),
    family("delay", &["transition-delay"])
        .keys(&["--transition-delay-"])
        .bare(Bare::Ms),
    family("duration", &["transition-duration"])
        .keys(&["--transition-duration-"])
        .bare(Bare::Ms)
        .own("--tw-duration"),
    family("ease", &["transition-timing-function"])
        .keys(&["--ease-"])
        .own("--tw-ease"),
    family("animate", &["animation"]).keys(&["--animate-"]),
    family("will-change", &["will-change"]),
    family("content", &["content"])
        .keys(&["--content-"])
        .own("--tw-content"),
    family("flex", &["flex"]).bare(Bare::Count),
    family("col-span", &["grid-column"]).bare(Bare::Span),
    family("row-span", &["grid-row"]).bare(Bare::Span),
    family("col", &["grid-column"]).keys(&["--grid-column-"]),
    family("row", &["grid-row"]).keys(&["--grid-row-"]),
];

/// Sizing keywords: `(suffix, value)` per property family.
const SIZE_WORDS: &[(&str, &str)] = &[
    ("full", "100%"),
    ("fit", "fit-content"),
    ("min", "min-content"),
    ("max", "max-content"),
    ("auto", "auto"),
    ("none", "none"),
    ("screen", "100v"),
    ("svw", "100svw"),
    ("dvw", "100dvw"),
    ("lvw", "100lvw"),
    ("svh", "100svh"),
    ("dvh", "100dvh"),
    ("lvh", "100lvh"),
];

/// The value of a word of the scales (`auto`, `full`, `screen`).
fn size_word(f: &Family, word: &str) -> Option<String> {
    let high = f.prefix.ends_with('h');
    let both = f.prefix == "size";
    let offers = match word {
        "auto" => {
            f.negative && !f.prefix.starts_with("scroll") && f.prefix != "indent"
                || f.sizes && !f.prefix.starts_with("max")
        }
        "none" => f.prefix.starts_with("max"),
        "full" => f.sizes || (f.fractions && f.prefix != "basis"),
        "screen" => f.sizes && !both,
        _ => f.sizes && (both || !word.ends_with('w') || word == "min" || !high),
    };
    let (_, value) = SIZE_WORDS.iter().find(|(w, _)| *w == word)?;
    offers.then(|| match word {
        "screen" => format!("{value}{}", if high { 'h' } else { 'w' }),
        _ => (*value).to_owned(),
    })
}

fn number_text(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn var_name(value: &[Component]) -> Option<&str> {
    match value {
        [Component::Func(name, inner)] if name == "var" => match inner.as_slice() {
            [Component::Tok(Tok::Ident(n))] => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// Escape a CSS value for Tailwind's arbitrary-property syntax: spaces become `_`, literal
/// underscores `\_`. `None` when the value cannot be written safely inside a class token.
fn arbitrary_value(value: &str) -> Option<String> {
    // `]` would end the class; braces and semicolons would split the declaration; backslashes
    // and newlines are left to plain-CSS recipes; `&` would be decoded as an entity by JSX.
    if value.trim().is_empty() || value.contains(['\n', '\r', '\\', '[', ']', '{', '}', ';', '&']) {
        return None;
    }
    // Quotes become single quotes (JSX strings are double-quoted); that is only safe when the
    // value has no single quote of its own.
    if value.contains('"') && value.contains('\'') {
        return None;
    }
    // Tailwind does not decode `_` back to a space inside url(): leave those to plain CSS.
    let mut rest = value;
    while let Some(i) = rest.find("url(") {
        let after = &rest[i + 4..];
        let end = after.find(')').unwrap_or(after.len());
        if after[..end].contains(' ') {
            return None;
        }
        rest = &after[end..];
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            ' ' => out.push('_'),
            '_' => out.push_str("\\_"),
            // JSX attribute strings are double-quoted: use single quotes inside values.
            '"' => {
                quoted = !quoted;
                out.push('\'');
            }
            // The space after a comma says nothing.
            ',' if !quoted && !value.contains('\'') => {
                out.push(',');
                while chars.next_if_eq(&' ').is_some() {}
            }
            other => out.push(other),
        }
    }
    Some(out)
}

pub fn arbitrary(prop: &str, value: &str) -> Option<String> {
    Some(format!("[{prop}:{}]", arbitrary_value(value)?))
}

/// Does Tailwind tell from the value alone that it is of this type?
fn told(value: &[Component], hint: &str) -> bool {
    let [one] = value else {
        return hint == "image"
            && matches!(value.first(), Some(c) if told(std::slice::from_ref(c), hint));
    };
    let math = |c: &Component| {
        matches!(c, Component::Func(name, _)
            if matches!(name.as_str(), "calc" | "min" | "max" | "clamp"))
    };
    match Vars::default().kind(one) {
        Kind::Length | Kind::Percent => hint == "length",
        Kind::Number => hint == "length",
        Kind::Image => hint == "image",
        _ => hint == "length" && math(one),
    }
}

/// Finds the utility for a declaration.
pub struct Speller {
    pub theme: Theme,
    pub normal: Normal,
    /// By namespace, the first key of each value.
    by_value: HashMap<&'static str, HashMap<String, String>>,
    /// The longhands of every family.
    pub atoms: Vec<Vec<String>>,
    /// The utilities without a value by one longhand and its value.
    words: HashMap<(String, String), Vec<usize>>,
    pub all_words: Vec<(&'static str, Vec<(String, String)>)>,
}

impl Speller {
    pub fn new(theme: Theme, normal: Normal) -> Speller {
        let mut by_value: HashMap<&'static str, HashMap<String, String>> = HashMap::new();
        for f in FAMILIES {
            for ns in f.keys {
                let atom = normal.names(f.props[0])[0].clone();
                by_value.entry(ns).or_insert_with(|| {
                    let mut keys = HashMap::new();
                    for (name, value) in &theme.values {
                        // `--spacing-gutter` says what it is for; `--spacing-12` is a size.
                        let sized = |key: &str| {
                            !matches!(*ns, "--spacing-" | "--container-")
                                || key.starts_with(|c: char| c.is_ascii_digit())
                        };
                        if let Some(key) = theme.key(ns, name).filter(|key| sized(key))
                            && normal.vars.constant(name).is_some()
                        {
                            let of = signature_of(&normal, f, &atom, value);
                            let known: &mut String =
                                keys.entry(of).or_insert_with(|| key.to_owned());
                            if key.len() < known.len() {
                                *known = key.to_owned();
                            }
                        }
                    }
                    keys
                });
            }
        }
        let atoms = FAMILIES
            .iter()
            .map(|f| f.props.iter().flat_map(|p| normal.names(p)).collect())
            .collect();
        let all_words: Vec<(&'static str, Vec<(String, String)>)> = words()
            .filter(|(c, _)| *c != "sr-only")
            .map(|(class, decls)| {
                let mut all: Vec<(String, String)> = Vec::new();
                for (p, v) in decls {
                    if p.starts_with("--") || p.starts_with("-moz-") {
                        continue;
                    }
                    for (atom, value) in normal.lowered(p, v) {
                        all.retain(|(a, _)| *a != atom);
                        all.push((atom, value));
                    }
                }
                (class, all)
            })
            .collect();
        let mut words: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for (i, (_, decls)) in all_words.iter().enumerate() {
            for (atom, value) in decls {
                let key = (atom.clone(), normal.signature(atom, value));
                words.entry(key).or_default().push(i);
            }
        }
        Speller {
            theme,
            normal,
            by_value,
            atoms,
            words,
            all_words,
        }
    }

    /// The utilities without a value that set a longhand to a value.
    pub fn words_for(&self, atom: &str, value: &str) -> &[usize] {
        let key = (atom.to_owned(), self.normal.signature(atom, value));
        self.words.get(&key).map_or(&[], Vec::as_slice)
    }

    /// Steps of the scale in a length: `calc(var(--spacing) * 4)`, `1rem` or `16px` -> 4.
    fn steps(&self, atom: &str, value: &str) -> Option<f64> {
        let base = self.theme.spacing_base_px?;
        let px = self.normal.px(atom, value)?;
        let n = px / base;
        // Lengths come as single precision.
        let quarters = (n * 4.0).round() / 4.0;
        ((n - quarters).abs() < 1e-5 && (quarters != 0.0 || px == 0.0)).then_some(quarters)
    }

    /// The utility of a family for a value, without variants. `None` if the value cannot be
    /// carried by a class.
    pub fn spell(&self, f: &Family, value: &str) -> Option<String> {
        let atom = f.props[f.props.len() - 1];
        let mut components = css::trim(&css::parse_components(value));
        if f.prefix != "content" && !value.contains("var(") && value.contains("calc(") {
            let sum = self.normal.summed(&components);
            if !text(&sum).contains("calc(") {
                components = sum;
            }
        }
        if f.prefix == "shadow" {
            components = lengths_first(components);
        }
        let whole = text(&components);
        let named = |body: &str| format!("{}-{body}", f.prefix);
        let free = |key: &str| !self.theme.shadowed_keys.contains(key);
        // A key means something else to a family of the same name, or to a word.
        let only = |ns: &str, key: &str| {
            let others = FAMILIES.iter().filter(|o| o.prefix == f.prefix);
            let mut spaces = others.flat_map(|o| o.keys).filter(|n| **n != ns);
            let class = named(key);
            !spaces.any(|n| self.theme.has(n, key)) && !words().any(|(c, _)| c == class)
        };
        if let Some(name) = var_name(&components) {
            for ns in f.keys {
                if let Some(key) = self.theme.key(ns, name)
                    && only(ns, key)
                {
                    return Some(named(key));
                }
            }
            let scale = name == "--spacing" && f.steps;
            if !scale {
                return Some(match f.hint {
                    "" => named(&format!("({name})")),
                    hint => named(&format!("({hint}:{name})")),
                });
            }
        }
        if let [Component::Func(name, inner)] = components.as_slice()
            && name == "var"
            && let (own, Some(fallback)) = value::split_commas_first(inner)
            && let Some(own) = own.iter().find_map(|c| c.ident())
            && !own.starts_with("--tw-")
            && let Some(fallback) = arbitrary_value(&text(&fallback))
        {
            let hint = match f.hint {
                "" => String::new(),
                hint => format!("{hint}:"),
            };
            return Some(named(&format!("({hint}{own},{fallback})")));
        }
        let signed = |text: String, below: bool| match below {
            true => format!("-{}", named(&text)),
            false => named(&text),
        };
        if f.sizes || f.fractions || f.negative {
            for (word, _) in SIZE_WORDS {
                if size_word(f, word).is_some_and(|v| v == whole) && free(word) {
                    return Some(named(word));
                }
            }
        }
        if f.steps && whole != "0" {
            let known = |ns: &&str| {
                let of = signature_of(&self.normal, f, atom, &whole);
                let key = self.by_value.get(*ns)?.get(&of)?;
                only(ns, key).then_some(key)
            };
            if let Some(key) = f.keys.iter().find_map(known) {
                return Some(named(key));
            }
        }
        if f.steps {
            let unitless = matches!(components.as_slice(), [Component::Tok(Tok::Number { value, .. })] if *value != 0.0);
            if self.normal.px(atom, &whole) == Some(1.0) && free("px") && f.prefix != "leading" {
                return Some(named("px"));
            }
            // A line height without a unit is a factor.
            if let Some(n) = self.steps(atom, &whole).filter(|_| !unitless) {
                let step = number_text(n.abs());
                if free(&step) && (n >= 0.0 || f.negative) && !(n == 0.0 && f.prefix == "leading") {
                    return Some(signed(step, n < 0.0));
                }
            }
        }
        if f.fractions
            && let [Component::Tok(Tok::Percentage { unit_value, .. })] = components.as_slice()
        {
            let share = f64::from(*unit_value);
            for of in [2u32, 3, 4, 5, 6, 8, 10, 12, 16, 20] {
                let part = (share.abs() * f64::from(of)).round();
                // As exact as a stylesheet writes a third.
                let same = (part / f64::from(of) - share.abs()).abs() < 5e-7;
                if same && part % f64::from(of) != 0.0 && (share > 0.0 || f.negative) {
                    let text = format!("{part}/{of}");
                    if free(&text) {
                        return Some(signed(text, share < 0.0));
                    }
                }
            }
        }
        if let Some((n, below)) = bare_number(f, &components, &whole) {
            return Some(match n.as_str() {
                "1" if f.is_line() => f.prefix.to_owned(),
                "1" if matches!(f.prefix, "grow" | "shrink") => f.prefix.to_owned(),
                _ => signed(n, below),
            });
        }
        if !super::normal::wide(&whole) {
            for ns in f.keys {
                if let Some(keys) = self.by_value.get(ns) {
                    let of = signature_of(&self.normal, f, atom, &whole);
                    if let Some(key) = keys.get(&of)
                        && only(ns, key)
                    {
                        return Some(named(key));
                    }
                }
            }
        }
        let body = arbitrary_value(&whole)?;
        Some(match f.hint {
            "" => match f.prefix {
                // A word would be taken for something else.
                "text" | "bg" | "border" | "outline" | "stroke" | "fill" | "decoration"
                    if super::normal::wide(&whole) =>
                {
                    return arbitrary(f.props[0], &whole);
                }
                "font"
                    if !matches!(components.as_slice(), [Component::Tok(Tok::Number { .. })]) =>
                {
                    return arbitrary(f.props[0], &whole);
                }
                _ => named(&format!("[{body}]")),
            },
            hint if told(&components, hint) => named(&format!("[{body}]")),
            hint => named(&format!("[{hint}:{body}]")),
        })
    }
}

/// Tailwind takes `shadow-[rgba(..)_0_1px_2px]` for the colour of another shadow: the colour of
/// the first shadow goes behind its lengths, where it means the same.
fn lengths_first(mut value: Vec<Component>) -> Vec<Component> {
    let is_color = |c: &Component| matches!(Vars::default().kind(c), Kind::Color);
    if !matches!(&value[..], [color, space, _, ..] if is_color(color) && space.is_whitespace()) {
        return value;
    }
    let comma = |c: &Component| matches!(c, Component::Tok(Tok::Comma));
    let end = value.iter().position(comma).unwrap_or(value.len());
    let color = value.remove(0);
    value.insert(end - 1, color);
    // The space that stood behind it.
    let space = value.remove(0);
    value.insert(end - 2, space);
    value
}

/// A value by what it comes to; an animation or a list of columns by its words.
fn signature_of(normal: &Normal, f: &Family, atom: &str, value: &str) -> String {
    match f.prefix {
        "animate" => {
            let all = normal.lowered("animation", value);
            let all = all.iter().map(|(a, v)| normal.signature(a, v));
            all.collect::<Vec<_>>().join(";")
        }
        _ => normal.signature(atom, value),
    }
}

/// The number for a family that takes plain ones, and whether it is below zero.
fn bare_number(f: &Family, value: &[Component], whole: &str) -> Option<(String, bool)> {
    let of = |v: f64| -> Option<(String, bool)> {
        let whole = (v - v.round()).abs() < 1e-3;
        (whole && (v >= 0.0 || f.negative)).then(|| (number_text(v.abs()), v < 0.0))
    };
    match (f.bare, value) {
        (Bare::Count | Bare::Px, [Component::Tok(Tok::Number { value, .. })])
            if f.bare == Bare::Count || *value == 0.0 =>
        {
            of(f64::from(*value))
        }
        (Bare::Px, [Component::Tok(Tok::Dimension { value, unit, .. })]) if unit == "px" => {
            of(f64::from(*value))
        }
        (Bare::Deg, [Component::Tok(Tok::Dimension { value, unit, .. })]) if unit == "deg" => {
            of(f64::from(*value))
        }
        (Bare::Ms, [one]) => of(value::parse_time(one)?),
        (Bare::Percent, [Component::Tok(t)]) => {
            let v = match t {
                Tok::Number { value, .. } => f64::from(*value) * 100.0,
                Tok::Percentage { unit_value, .. } => f64::from(*unit_value) * 100.0,
                _ => return None,
            };
            let quarters = (v * 4.0).round() / 4.0;
            let fits = (v - quarters).abs() < 1e-4 && (0.0..=100.0).contains(&quarters);
            fits.then(|| (number_text(quarters), false))
        }
        (Bare::Tracks, _) => {
            let compact = whole.replace(' ', "");
            let n = compact
                .strip_prefix("repeat(")?
                .strip_suffix(",minmax(0px,1fr))")
                .or_else(|| {
                    let rest = compact.strip_prefix("repeat(")?;
                    rest.strip_suffix(",minmax(0,1fr))")
                })?;
            n.parse::<u32>().ok().map(|n| (n.to_string(), false))
        }
        (Bare::Span, _) => {
            let n = whole.strip_prefix("span ")?;
            n.parse::<u32>().ok().map(|n| (n.to_string(), false))
        }
        (Bare::Ratio, _) => {
            let (w, h) = whole.split_once('/')?;
            let [w, h] = [w, h].map(|s| s.trim().parse::<u32>().ok());
            Some((format!("{}/{}", w?, h?), false))
        }
        _ => None,
    }
}

/// The namespace of the theme that a value of a utility can be a key of, and the value:
/// `transition-[color]` -> `--transition-property-`, `color`.
pub fn keyed(class: &str, theme: &Theme) -> Option<(&'static str, String)> {
    let (prefix, rest) = class.split_once("-[")?;
    let same: Vec<&Family> = FAMILIES.iter().filter(|f| f.prefix == prefix).collect();
    same.iter().find_map(|f| {
        let value = value_of(f, &same, &format!("[{rest}"), false, theme)?;
        Some((*f.keys.first()?, value))
    })
}

/// Declarations a utility stands for (variants already removed). `None` = not a utility this
/// module renders.
pub fn expand(class: &str, theme: &Theme) -> Option<Vec<(String, String)>> {
    if let Some((_, decls)) = words().find(|(c, _)| *c == class) {
        let owned = decls.into_iter().map(|(p, v)| (p.to_owned(), v.to_owned()));
        return Some(owned.collect());
    }
    if let Some((container, name)) = class.split_once('/').filter(|(c, _)| c.starts_with('@')) {
        let mut out = expand(container, theme)?;
        out.push(("container-name".to_owned(), name.to_owned()));
        return Some(out);
    }
    if let Some(inner) = class.strip_prefix('[').and_then(|c| c.strip_suffix(']')) {
        let (prop, value) = inner.split_once(':')?;
        return Some(vec![(prop.to_string(), unescape_arbitrary(value))]);
    }
    if let Some((_, list)) = NAMED_TRANSITIONS.iter().find(|(c, _)| *c == class) {
        let mut out = vec![("transition-property".to_owned(), (*list).to_owned())];
        out.extend(with_transition());
        return Some(out);
    }
    let (negative, body) = match class.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, class),
    };
    // The longest name wins: `border-t-2` is not a border of `t-2`.
    let mut named: Vec<(&Family, &str)> = FAMILIES
        .iter()
        .filter_map(|f| match body.strip_prefix(f.prefix)? {
            "" if f.is_line() || matches!(f.prefix, "grow" | "shrink") => Some((f, "1")),
            rest => Some((f, rest.strip_prefix('-')?)),
        })
        .collect();
    named.sort_by_key(|(f, _)| std::cmp::Reverse(f.prefix.len()));
    let (f, value) = named.iter().find_map(|&(f, rest)| {
        if negative && !f.negative {
            return None;
        }
        let same: Vec<&Family> = (FAMILIES.iter()).filter(|o| o.prefix == f.prefix).collect();
        Some((f, value_of(f, &same, rest, negative, theme)?))
    })?;
    let mut out: Vec<(String, String)> = Vec::new();
    if f.is_line() {
        let own = match f.prefix {
            "outline" => "--tw-outline-style",
            _ => "--tw-border-style",
        };
        let styles = f.props.iter().map(|p| p.replace("width", "style"));
        out.extend(styles.map(|p| (p, format!("var({own})"))));
    }
    if !f.own.is_empty() {
        out.push((f.own.to_owned(), value.clone()));
    }
    let value = match f.own {
        "--tw-content" => "var(--tw-content)".to_owned(),
        _ => value,
    };
    out.extend(f.props.iter().map(|p| ((*p).to_owned(), value.clone())));
    if f.prefix == "transition" {
        out.extend(with_transition());
    }
    Some(out)
}

/// What a utility for transitioned properties says of their time, for others to change.
fn with_transition() -> [(String, String); 2] {
    [
        (
            "transition-timing-function",
            "var(--tw-ease, var(--default-transition-timing-function))",
        ),
        (
            "transition-duration",
            "var(--tw-duration, var(--default-transition-duration))",
        ),
    ]
    .map(|(p, v)| (p.to_owned(), v.to_owned()))
}

/// The value that the rest of a class name stands for in a family, if it is that family's.
fn value_of(
    f: &Family,
    same: &[&Family],
    rest: &str,
    negative: bool,
    theme: &Theme,
) -> Option<String> {
    let typed = |inner: &str| -> Option<String> {
        let (hint, value) = match inner.split_once(':') {
            Some((hint, value)) if same.iter().any(|o| o.hint == hint) => (Some(hint), value),
            _ => (None, inner),
        };
        let fits = match hint {
            Some(hint) => hint == f.hint,
            None if inner.starts_with("--") => f.hint.is_empty(),
            None => {
                let parsed = css::parse_components(&unescape_arbitrary(value));
                let known = |o: &&&Family| !o.hint.is_empty() && told(&parsed, o.hint);
                match same.iter().find(known) {
                    Some(o) => o.hint == f.hint,
                    None => f.hint.is_empty(),
                }
            }
        };
        fits.then(|| value.to_owned())
    };
    if let Some(inner) = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        return Some(format!("var({})", unescape_arbitrary(&typed(inner)?)));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return Some(unescape_arbitrary(&typed(inner)?));
    }
    for ns in f.keys {
        if theme.has(ns, rest) && !negative {
            return Some(format!("var({ns}{rest})"));
        }
    }
    if (f.steps || f.fractions || f.sizes) && theme.shadowed_keys.contains(rest) {
        return None; // the theme redefines this key: not the built-in meaning
    }
    let turned = |v: String| match negative {
        true => format!("calc({v} * -1)"),
        false => v,
    };
    if !negative && let Some(v) = size_word(f, rest) {
        return Some(v);
    }
    if f.steps && rest == "px" {
        return Some(if negative { "-1px" } else { "1px" }.to_owned());
    }
    if f.fractions {
        if rest == "full" {
            return Some(turned("100%".to_owned()));
        }
        if let Some((part, of)) = rest.split_once('/') {
            let whole = |s: &str| s.parse::<u32>().is_ok();
            let v = format!("calc({part} / {of} * 100%)");
            return (whole(part) && whole(of)).then(|| turned(v));
        }
    }
    if f.steps {
        let n = rest.parse::<f64>().ok()?;
        if n < 0.0 || (n * 4.0).fract() != 0.0 {
            return None;
        }
        theme
            .spacing_base_px
            .filter(|_| n != 0.0)
            .or((n == 0.0).then_some(0.0))?;
        return Some(match (n, negative) {
            (0.0, _) => "0px".to_owned(),
            (_, true) => format!("calc(var(--spacing) * -{rest})"),
            _ => format!("calc(var(--spacing) * {rest})"),
        });
    }
    let whole = rest.parse::<u32>().ok();
    match f.bare {
        Bare::No => None,
        Bare::Count => whole.map(|n| turned(n.to_string())),
        Bare::Px => whole.map(|n| turned(format!("{n}px"))),
        Bare::Ms => whole.map(|n| turned(format!("{n}ms"))),
        Bare::Deg => whole.map(|n| turned(format!("{n}deg"))),
        Bare::Percent => rest.parse::<f64>().ok().map(|n| format!("{n}%")),
        Bare::Tracks => whole.map(|n| format!("repeat({n}, minmax(0, 1fr))")),
        Bare::Span => whole.map(|n| format!("span {n} / span {n}")),
        Bare::Ratio => {
            let (w, h) = rest.split_once('/')?;
            let number = |s: &str| s.parse::<u32>().is_ok();
            (number(w) && number(h)).then(|| rest.to_owned())
        }
    }
}

pub fn unescape_arbitrary(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'_') => {
                chars.next();
                out.push('_');
            }
            '_' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A theme and the normal form of a site without rules of its own.
    pub fn speller(theme_css: &str, spacing_base_px: Option<f64>) -> Speller {
        let definitions = css::parse_declarations(theme_css)
            .into_iter()
            .map(|d| (d.name, d.value))
            .collect();
        let theme = Theme::new(&definitions, spacing_base_px);
        let vars = Vars::new(theme.definitions(), std::iter::empty(), std::iter::empty());
        let normal = Normal::new(vars, 16.0, std::iter::empty(), std::iter::empty());
        Speller::new(theme, normal)
    }

    pub const THEME: &str = "--spacing: 4px; --color-ink: #111; --color-white: #fff; \
        --radius-card: 12px; --font-sans: Arial; --text-sm: 14px; --text-lead: 21px; --color-sm: #123; \
        --ease-enter: cubic-bezier(0.1, 0.2, 0.3, 1)";

    fn spelled(prop: &str, value: &str) -> String {
        let s = speller(THEME, Some(4.0));
        let f = FAMILIES
            .iter()
            .find(|f| f.props == [prop])
            .unwrap_or_else(|| panic!("{prop} has no family"));
        s.spell(f, value).unwrap()
    }

    #[test]
    fn values_get_the_shortest_name_and_expand_to_the_same() {
        for (prop, value, class) in [
            ("padding-top", "calc(var(--spacing) * 4)", "pt-4"),
            ("padding", "var(--spacing)", "p-1"),
            ("margin-left", "calc(var(--spacing) * -2.5)", "-ml-2.5"),
            ("padding-top", "13px", "pt-3.25"),
            ("padding-top", "1rem", "pt-4"),
            ("padding-top", "1px", "pt-px"),
            ("padding-top", "13.2px", "pt-[13.2px]"),
            ("gap", "0", "gap-0"),
            ("width", "100%", "w-full"),
            ("width", "45%", "w-9/20"),
            ("width", "44.4%", "w-[44.4%]"),
            ("width", "var(--card)", "w-(--card)"),
            ("height", "100vh", "h-screen"),
            ("max-width", "none", "max-w-none"),
            ("margin-left", "auto", "ml-auto"),
            ("color", "var(--color-ink)", "text-ink"),
            ("color", "rgb(255 255 255/1)", "text-white"),
            ("color", "var(--color-sm)", "text-(--color-sm)"),
            ("color", "#f00", "text-[#f00]"),
            ("background-color", "var(--color-white)", "bg-white"),
            ("border-radius", "var(--radius-card)", "rounded-card"),
            ("border-radius", "3px", "rounded-[3px]"),
            ("font-family", "var(--font-sans)", "font-sans"),
            ("font-family", "var(--x)", "font-(family-name:--x)"),
            ("font-size", "var(--text-sm)", "text-(length:--text-sm)"),
            ("font-size", "var(--text-lead)", "text-lead"),
            ("font-size", "var(--x)", "text-(length:--x)"),
            ("font-size", "13px", "text-[13px]"),
            (
                "font-size",
                "calc(1px + var(--x))",
                "text-[calc(1px_+_var(--x))]",
            ),
            ("font-weight", "500", "font-medium"),
            ("font-weight", "450", "font-[450]"),
            ("line-height", "1.5", "leading-normal"),
            ("line-height", "1.2", "leading-[1.2]"),
            ("line-height", "24px", "leading-6"),
            ("letter-spacing", "-0.01em", "tracking-[-0.01em]"),
            ("opacity", "0.37", "opacity-37"),
            ("opacity", ".025", "opacity-2.5"),
            ("z-index", "-3", "-z-3"),
            ("z-index", "10", "z-10"),
            ("transition-duration", ".2s", "duration-200"),
            (
                "transition-timing-function",
                "cubic-bezier(.1,.2,.3,1)",
                "ease-enter",
            ),
            ("border-width", "1px", "border"),
            ("border-width", "2px", "border-2"),
            ("border-width", "1.5px", "border-[1.5px]"),
            ("border-top-width", "0", "border-t-0"),
            (
                "grid-template-columns",
                "repeat(3, minmax(0, 1fr))",
                "grid-cols-3",
            ),
            ("grid-template-columns", "1fr auto", "grid-cols-[1fr_auto]"),
            ("aspect-ratio", "16 / 9", "aspect-16/9"),
        ] {
            assert_eq!(spelled(prop, value), class, "{prop}: {value}");
            let s = speller(THEME, Some(4.0));
            let expanded =
                expand(class, &s.theme).unwrap_or_else(|| panic!("{class} has no expansion"));
            let same = expanded
                .iter()
                .any(|(p, v)| p == prop && s.normal.same(&s.normal.names(prop)[0], v, value));
            assert!(same, "{class}: {expanded:?} is not {prop}: {value}");
        }
    }

    #[test]
    fn arbitrary_values_are_escaped_and_round_trip() {
        let of = |prop: &str, value: &str| arbitrary(prop, value);
        let class = of("font-family", "\"STK Gerhard\", sans-serif").unwrap();
        assert_eq!(class, "[font-family:'STK_Gerhard',sans-serif]");
        let theme = Theme::default();
        let back = expand(&class, &theme).unwrap();
        let family = ("font-family".to_string(), "'STK Gerhard',sans-serif".into());
        assert_eq!(back[0], family);
        let class = of("content", "\"a_b\"").unwrap();
        assert_eq!(class, "[content:'a\\_b']");
        assert_eq!(expand(&class, &theme).unwrap()[0].1, "'a_b'");
        assert_eq!(
            of("background", "url(\"a]b.png\")"),
            None,
            "`]` ends a class"
        );
    }

    #[test]
    fn theme_keys_that_redefine_builtin_sizes_are_not_taken_for_them() {
        let s = speller(
            "--spacing: 4px; --spacing-0: 1px; --spacing-full: 2px; --container-4: 3px",
            Some(4.0),
        );
        let spelled = |prefix: &str, value: &str| {
            let f = FAMILIES.iter().find(|f| f.prefix == prefix).unwrap();
            s.spell(f, value).unwrap()
        };
        assert_eq!(spelled("pt", "0"), "pt-[0]");
        assert_eq!(spelled("h", "100%"), "h-[100%]");
        assert_eq!(spelled("mt", "calc(var(--spacing) * 5)"), "mt-5");
        assert_eq!(spelled("h", "var(--spacing-full)"), "h-full");
        let expanded = expand("h-full", &s.theme).unwrap();
        assert_eq!(expanded[0].1, "var(--spacing-full)");
        assert_eq!(expand("mt-4", &s.theme), None);
    }

    #[test]
    fn a_scale_is_required_for_spacing_utilities() {
        let none = speller("", None);
        let f = FAMILIES.iter().find(|f| f.prefix == "pt").unwrap();
        assert_eq!(none.spell(f, "16px").unwrap(), "pt-[16px]");
        assert!(expand("pt-4", &none.theme).is_none());
        assert_eq!(none.spell(f, "1px").unwrap(), "pt-px");
    }
}
