//! The classes of an element: what its placements declare, as few utilities as say it.
//!
//! Some utilities set more than what a variant needs (`border-b-2` the style of the line too,
//! `truncate` three properties). Such a one is only taken when, in every look of the element in
//! which it applies, the rest is what the look has anyway.

use super::base::Floor;
use super::classes::{FAMILIES, Family, NAMED_TRANSITIONS, Speller, arbitrary};
use super::contained::{When, is_name};
use super::emit::{LookLayers, variant_prefix};
use super::layers::{Layer, Placed, REVERT, State, Widths, implied};
use super::normal::{idle, start};
use std::collections::{BTreeMap, BTreeSet};

/// Every look of an element (or of a pseudo-element of one, by its `::name`), in normal form.
pub struct Looks<'a> {
    pub tag: &'a str,
    pub bounds: &'a [u32],
    pub rest: &'a [Layer],
    pub states: &'a BTreeMap<State, Vec<Layer>>,
    pub others: &'a [LookLayers],
}

type Decls = BTreeMap<String, String>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Variant<'a> {
    when: &'a When,
    widths: Widths,
    state: Option<State>,
}

impl<'a> Looks<'a> {
    /// The looks in which a class with these variants applies.
    fn under(&self, v: &Variant<'_>) -> Vec<&'a Layer> {
        let mut out = Vec::new();
        let mut add = |state: Option<State>, layers: &'a [Layer]| {
            if v.state.is_some_and(|s| !implied(state).contains(&s)) {
                return;
            }
            let at = self.bounds.iter().zip(layers);
            out.extend(at.filter(|(b, _)| v.widths.hold(**b)).map(|(_, l)| l));
        };
        if v.when.applies(When::ALWAYS) {
            add(None, self.rest);
            for (s, layers) in self.states {
                add(Some(*s), layers);
            }
        }
        for g in self.others.iter().filter(|g| v.when.applies(&g.when)) {
            add(None, &g.rest);
            for (s, layers) in &g.states {
                add(Some(*s), layers);
            }
        }
        out
    }

    fn all(&self) -> Vec<&'a Layer> {
        self.under(&Variant {
            when: When::ALWAYS,
            widths: Widths::default(),
            state: None,
        })
    }
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// In what order the classes for a property come: where the box is, how large, how its content
/// is laid out, then its lines, colors and type, then what moves.
const ORDER: &[&str] = &[
    "content",
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "container",
    "isolation",
    "z-index",
    "order",
    "grid-row-",
    "grid-column-",
    "float",
    "clear",
    "margin",
    "box-sizing",
    "display",
    "aspect-ratio",
    "height",
    "max-height",
    "min-height",
    "width",
    "max-width",
    "min-width",
    "flex-basis",
    "flex-grow",
    "flex-shrink",
    "transform",
    "translate",
    "scale",
    "rotate",
    "perspective",
    "grid-",
    "flex-",
    "align-content",
    "justify-content",
    "align-items",
    "justify-items",
    "row-gap",
    "column-gap",
    "align-self",
    "justify-self",
    "overflow",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
    "border",
    "background",
    "mask",
    "fill",
    "stroke",
    "object",
    "padding",
    "font-family",
    "font-size",
    "line-height",
    "font",
    "letter-spacing",
    "text-align",
    "text",
    "white-space",
    "vertical-align",
    "color",
    "list",
    "opacity",
    "visibility",
    "box-shadow",
    "outline",
    "filter",
    "backdrop-filter",
    "transition",
    "animation",
    "will-change",
];

fn rank(atom: &str) -> usize {
    let exact = ORDER.iter().position(|o| *o == atom);
    let family = || ORDER.iter().position(|o| atom.starts_with(o));
    exact.or_else(family).unwrap_or(ORDER.len())
}

/// How the style of a line is said.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lines {
    /// Every line of the element is solid, as the utilities for widths make it.
    Solid,
    /// By a class of its own, which the utilities for widths read.
    Named,
    /// Side by side, without the utilities.
    Apart,
}

struct Composer<'a> {
    speller: &'a Speller,
    tag: &'a str,
    borders: Lines,
    outline: Lines,
}

struct Group<'a> {
    left: Decls,
    looks: Vec<&'a Layer>,
    out: Vec<(usize, String)>,
}

impl Group<'_> {
    fn take(&mut self, atoms: &[String], class: String) {
        let first = atoms.iter().map(|a| rank(a)).min().unwrap_or(ORDER.len());
        for a in atoms {
            self.left.remove(a);
        }
        self.out.push((first, class));
    }
}

/// An element whose lines cannot be told the way that was tried.
struct Retry;

impl Composer<'_> {
    fn same(&self, atom: &str, a: &str, b: &str) -> bool {
        self.speller.normal.same(atom, a, b)
    }

    /// Does every look that the variant applies to have this value anyway?
    fn given(&self, looks: &[&Layer], atom: &str, value: &str) -> bool {
        looks.iter().all(|l| match l.decls.get(atom) {
            Some(v) => self.same(atom, v, value),
            None => {
                idle(&l.decls, atom, self.tag)
                    || start(atom, self.tag).is_some_and(|s| self.same(atom, s, value))
            }
        })
    }

    /// Is the property without effect in every look of the variant?
    fn unused(&self, looks: &[&Layer], atom: &str) -> bool {
        looks
            .iter()
            .all(|l| !l.decls.contains_key(atom) && idle(&l.decls, atom, self.tag))
    }

    /// What to write where a look lacks a declaration that others have.
    fn taken_back(&self, wanted: &BTreeMap<&str, &Option<String>>, looks: &[&Layer]) -> Decls {
        let mut out = Decls::new();
        let back = |p: &str| wanted.get(p).is_some_and(|v| v.is_none());
        for (prop, value) in wanted {
            if let Some(v) = value {
                out.insert((*prop).to_owned(), v.clone());
                continue;
            }
            if prop.starts_with("transition-") {
                // No time at all, or nothing that moves: one of them is enough.
                let quiet = looks
                    .iter()
                    .all(|l| !l.decls.keys().any(|p| p.starts_with("transition-")));
                if quiet {
                    let value = match *prop {
                        "transition-property" => "none",
                        _ if back("transition-property") => continue,
                        "transition-duration" => "0s",
                        "transition-delay" => "0s",
                        _ => continue,
                    };
                    out.insert((*prop).to_owned(), value.to_owned());
                    continue;
                }
            }
            if self.unused(looks, prop) {
                continue;
            }
            let value = match start(prop, self.tag) {
                Some("medium") => "0px",
                Some(v) => v,
                None => REVERT,
            };
            out.insert((*prop).to_owned(), value.to_owned());
        }
        out
    }

    /// Width and style of lines.
    fn lines(&self, g: &mut Group<'_>) -> Result<(), Retry> {
        let wanted = g.left.clone();
        for (i, f) in FAMILIES.iter().enumerate().filter(|(_, f)| f.is_line()) {
            let widths = &self.speller.atoms[i];
            let mode = match f.prefix {
                "outline" => self.outline,
                _ => self.borders,
            };
            let Some(value) = self.shared(g, widths) else {
                continue;
            };
            let styles: Vec<String> = (widths.iter())
                .map(|w| w.replace("width", "style"))
                .collect();
            // The class sets the style as well: there has to be one, or no line at all.
            let told = |l: &&Layer| {
                styles.iter().zip(widths).all(|(s, w)| {
                    l.decls.contains_key(s)
                        || (f.prefix != "outline"
                            && !l.decls.contains_key(w)
                            && start(s, self.tag).is_some())
                        || l.decls
                            .get(w)
                            .is_some_and(|w| matches!(w.as_str(), "0" | "0px"))
                })
            };
            if mode == Lines::Apart || !g.looks.iter().all(told) {
                continue;
            }
            let Some(class) = self.speller.spell(f, &value) else {
                continue;
            };
            let mut atoms = widths.clone();
            if mode == Lines::Solid {
                atoms.extend(styles);
            }
            g.take(&atoms, class);
        }
        for (prefix, mode, atoms) in [
            ("outline", self.outline, vec!["outline-style".to_owned()]),
            (
                "border",
                self.borders,
                SIDES.map(|s| format!("border-{s}-style")).to_vec(),
            ),
        ] {
            let left: Vec<String> = (atoms.iter())
                .filter(|a| g.left.contains_key(*a))
                .cloned()
                .collect();
            let Some(first) = left.first() else { continue };
            let style = g.left[first].clone();
            let known = ["none", "solid", "dashed", "dotted", "double"].contains(&style.as_str());
            let whole = known
                && left.iter().all(|a| g.left[a] == style)
                && atoms.iter().all(|a| self.given(&g.looks, a, &style));
            // Without a reset of the site a side that says nothing of its line has one as soon
            // as it gets a style, of a medium width.
            let bare = |a: &String| {
                let width = a.replace("style", "width");
                let open = |l: &&Layer| !l.decls.contains_key(a) && !l.decls.contains_key(&width);
                prefix == "border" && !wanted.contains_key(a) && g.looks.iter().any(open)
            };
            let (bare, drawn): (Vec<&String>, Vec<&String>) = atoms.iter().partition(|a| bare(a));
            if whole && !bare.is_empty() && mode != Lines::Apart {
                let quiet = |a: &&String| {
                    let width = a.replace("style", "width");
                    let mut looks = g.looks.iter();
                    looks.all(|l| !l.decls.contains_key(*a) && !l.decls.contains_key(&width))
                };
                let has_width = |a: &&String| wanted.contains_key(&a.replace("style", "width"));
                if !bare.iter().all(quiet) || !drawn.iter().all(has_width) {
                    return Err(Retry);
                }
                g.out.push((rank("border"), "border-0".to_owned()));
            }
            match (whole, mode) {
                (true, Lines::Solid | Lines::Named) => {
                    g.take(&left, format!("{prefix}-{style}"));
                }
                (_, Lines::Named) => return Err(Retry),
                _ => {}
            }
        }
        Ok(())
    }

    /// The value that all of these longhands are to get.
    fn shared(&self, g: &Group<'_>, atoms: &[String]) -> Option<String> {
        let first = g.left.get(atoms.first()?)?;
        let alike = |a: &String| g.left.get(a).is_some_and(|v| self.same(a, v, first));
        atoms.iter().all(alike).then(|| first.clone())
    }

    fn family(&self, prefix: &str, prop: &str) -> &'static Family {
        let mut all = FAMILIES.iter();
        all.find(|f| f.prefix == prefix && f.props.contains(&prop))
            .expect("a family of the table")
    }

    /// `animation-*` as one value.
    fn animation(&self, g: &mut Group<'_>) {
        const PARTS: [(&str, &str); 8] = [
            ("animation-name", "none"),
            ("animation-duration", "0s"),
            ("animation-timing-function", "ease"),
            ("animation-delay", "0s"),
            ("animation-iteration-count", "1"),
            ("animation-direction", "normal"),
            ("animation-fill-mode", "none"),
            ("animation-play-state", "running"),
        ];
        let Some(names) = g.left.get("animation-name").filter(|n| *n != "none") else {
            return;
        };
        let count = names.split(", ").count();
        let mut parts: Vec<Vec<String>> = Vec::new();
        for (part, initial) in PARTS {
            let value = match g.left.get(part) {
                Some(v) => v.clone(),
                None if self.given(&g.looks, part, initial) => initial.to_owned(),
                None => return,
            };
            let list: Vec<String> = split(&value);
            match list.len() {
                1 => parts.push(vec![list[0].clone(); count]),
                n if n == count => parts.push(list),
                _ => return,
            }
        }
        let one = |i: usize| {
            let shown = PARTS
                .iter()
                .zip(&parts)
                .enumerate()
                .filter(|(at, (p, v))| v[i] != p.1 || (*at == 1 && parts[3][i] != "0s"));
            let shown: Vec<&str> = shown.map(|(_, (_, v))| v[i].as_str()).collect();
            shown.join(" ")
        };
        let whole: Vec<String> = (0..count).map(one).collect();
        let class = (self.speller).spell(self.family("animate", "animation"), &whole.join(", "));
        if let Some(class) = class {
            g.take(&PARTS.map(|(p, _)| p.to_owned()), class);
        }
    }

    /// Properties whose utilities say several longhands with values of their own.
    fn composed(&self, g: &mut Group<'_>) {
        self.animation(g);
        let container = ["container-type", "container-name"].map(str::to_owned);
        if let [Some(kind), Some(name)] = [&container[0], &container[1]].map(|a| g.left.get(a))
            && name != "none"
            && is_name(name)
        {
            let class = match kind.as_str() {
                "inline-size" => Some(format!("@container/{name}")),
                "size" => Some(format!("@container-size/{name}")),
                _ => None,
            };
            if let Some(class) = class {
                g.take(&container, class);
            }
        }
        if let Some(value) = g.left.get("transition-property") {
            let named = NAMED_TRANSITIONS.iter();
            let mut named = named.filter(|(_, v)| self.same("transition-property", v, value));
            if let Some((class, _)) = named.next() {
                g.take(&["transition-property".to_owned()], (*class).to_owned());
            }
        }
        for (prefix, start) in [
            ("col-span", "grid-column-start"),
            ("row-span", "grid-row-start"),
        ] {
            let end = start.replace("start", "end");
            if let Some(n) = g.left.get(start).and_then(|v| v.strip_prefix("span "))
                && n.parse::<u32>().is_ok()
                && self.given(&g.looks, &end, "auto")
            {
                let class = format!("{prefix}-{n}");
                g.take(&[start.to_owned(), end], class);
            }
        }
        // An area of the grid that has a name.
        let lines = [
            "grid-row-start",
            "grid-column-start",
            "grid-row-end",
            "grid-column-end",
        ]
        .map(str::to_owned);
        let is_name = |v: &String| {
            let mut letters = v.chars();
            letters.next().is_some_and(char::is_alphabetic)
                && letters.all(|c| c.is_alphanumeric() || c == '-' || c == '_')
                && v != "auto"
                && !super::normal::wide(v)
        };
        if let Some(area) = self.shared(g, &lines).filter(is_name) {
            g.take(&lines, format!("[grid-area:{area}]"));
        }
        if let (Some(grow), Some(basis)) = (g.left.get("flex-grow"), g.left.get("flex-basis"))
            && basis == "0%"
            && grow.parse::<u32>().is_ok_and(|n| n > 1)
            && self.given(&g.looks, "flex-shrink", "1")
        {
            let class = format!("flex-{grow}");
            g.take(
                &["flex-grow", "flex-shrink", "flex-basis"].map(str::to_owned),
                class,
            );
        }
        let axes = ["background-position-x", "background-position-y"].map(str::to_owned);
        if axes.iter().any(|a| g.left.contains_key(a)) && !self.has_word(g, &axes) {
            let of = |a: &String| match g.left.get(a) {
                Some(v) => Some(v.clone()),
                None => self.given(&g.looks, a, "0%").then(|| "0%".to_owned()),
            };
            if let [Some(x), Some(y)] = [of(&axes[0]), of(&axes[1])]
                && !x.contains(',')
                && !y.contains(',')
            {
                let f = self.family("bg-position", "background-position");
                if let Some(class) = self.speller.spell(f, &format!("{x} {y}")) {
                    g.take(&axes, class);
                }
            }
        }
        let font = [
            "font-style",
            "font-weight",
            "font-size",
            "line-height",
            "font-family",
        ];
        if font
            .iter()
            .all(|p| g.left.get(*p).is_some_and(|v| v == "inherit"))
        {
            let mut all = self.speller.normal.names("font");
            let rest = all.iter().filter(|a| !g.left.contains_key(*a));
            if { rest }.all(|a| self.given(&g.looks, a, "inherit")) {
                all.retain(|a| g.left.contains_key(a));
                g.take(&all, "[font:inherit]".to_owned());
            }
        }
    }

    fn has_word(&self, g: &Group<'_>, atoms: &[String]) -> bool {
        let mut set = atoms.iter().filter_map(|a| Some((a, g.left.get(a)?)));
        set.any(|(a, v)| {
            let mut words = self.speller.words_for(a, v).iter();
            words.any(|&w| self.fits(g, w).is_some())
        })
    }

    /// How many of the wanted declarations a utility without a value covers, if it can be used.
    fn fits(&self, g: &Group<'_>, word: usize) -> Option<usize> {
        let (class, decls) = &self.speller.all_words[word];
        if (class.starts_with("border-") && decls[0].0.ends_with("-style"))
            || (class.starts_with("outline-") && decls[0].0 == "outline-style")
        {
            return None;
        }
        let mut covered = 0;
        for (atom, value) in decls {
            match g.left.get(atom) {
                Some(v) if self.same(atom, v, value) => covered += 1,
                Some(_) => return None,
                None if self.given(&g.looks, atom, value) => {}
                None => return None,
            }
        }
        Some(covered)
    }

    fn words(&self, g: &mut Group<'_>) {
        loop {
            // The word that says the most, then the shortest, then the first.
            type Score = (usize, std::cmp::Reverse<usize>, std::cmp::Reverse<usize>);
            let mut best: Option<(Score, usize)> = None;
            let mut seen = BTreeSet::new();
            for (atom, value) in &g.left {
                for &w in self.speller.words_for(atom, value) {
                    if !seen.insert(w) {
                        continue;
                    }
                    if let Some(covered) = self.fits(g, w) {
                        let size = self.speller.all_words[w].1.len();
                        let score = (covered, std::cmp::Reverse(size), std::cmp::Reverse(w));
                        if best.as_ref().is_none_or(|(b, _)| score > *b) {
                            best = Some((score, w));
                        }
                    }
                }
            }
            let Some((_, w)) = best else { break };
            let (class, decls) = &self.speller.all_words[w];
            let atoms: Vec<String> = decls.iter().map(|(a, _)| a.clone()).collect();
            g.take(&atoms, (*class).to_owned());
        }
    }

    /// The utilities for the declarations of one variant.
    fn group(&self, mut left: Decls, looks: Vec<&Layer>) -> Result<Option<Vec<String>>, Retry> {
        // A utility for what moves brings the time and the easing of the theme along.
        if left.get("transition-property").is_some_and(|p| p != "none") {
            for part in ["duration", "timing-function"] {
                let atom = format!("transition-{part}");
                let theirs = self.speller.normal.default_transition(part);
                let Some(start) = start(&atom, self.tag) else {
                    continue;
                };
                let own = self.given(&looks, &atom, start);
                if !left.contains_key(&atom) && own && !self.given(&looks, &atom, &theirs) {
                    left.insert(atom, start.to_owned());
                }
            }
        }
        let mut g = Group {
            left,
            looks,
            out: Vec::new(),
        };
        self.composed(&mut g);
        self.lines(&mut g)?;
        self.words(&mut g);
        for (i, f) in FAMILIES.iter().enumerate() {
            let apart = ["animate", "flex", "col-span", "row-span", "bg-position"];
            if f.is_line() || apart.contains(&f.prefix) {
                continue;
            }
            let atoms = &self.speller.atoms[i];
            if let Some(value) = self.shared(&g, atoms) {
                if value == REVERT {
                    continue;
                }
                if let Some(class) = self.speller.spell(f, &value) {
                    g.take(atoms, class);
                }
            }
        }
        while let Some((prop, value)) = g.left.pop_first() {
            let Some(class) = arbitrary(&prop, &value) else {
                return Ok(None);
            };
            g.out.push((rank(&prop), class));
        }
        g.out.sort();
        Ok(Some(g.out.into_iter().map(|(_, c)| c).collect()))
    }
}

fn split(value: &str) -> Vec<String> {
    let parts = super::super::value::split_commas(&super::super::css::parse_components(value));
    parts.iter().map(|p| super::normal::text(p)).collect()
}

/// The utilities for the placements of an element, sorted. `None` when some value has no safe
/// class spelling (the element then goes to a plain-CSS recipe).
pub fn classes_of(placed: &[Placed], looks: &Looks<'_>, speller: &Speller) -> Option<Vec<String>> {
    let mut groups: BTreeMap<Variant<'_>, BTreeMap<&str, &Option<String>>> = BTreeMap::new();
    for p in placed {
        let variant = Variant {
            when: &p.when,
            widths: p.widths,
            state: p.state,
        };
        let group = groups.entry(variant).or_default();
        group.insert(p.prop.as_str(), &p.value);
    }
    let all = looks.all();
    let mode = |atoms: &[String]| {
        let styles = |l: &&Layer| -> BTreeSet<String> {
            atoms
                .iter()
                .filter_map(|a| l.decls.get(a))
                .cloned()
                .collect()
        };
        let by_look: Vec<BTreeSet<String>> = all.iter().map(styles).collect();
        let solid = by_look.iter().flatten().all(|s| s == "solid");
        match by_look.iter().all(|s| s.len() <= 1) {
            true if solid => Lines::Solid,
            true => Lines::Named,
            false => Lines::Apart,
        }
    };
    let mut composer = Composer {
        speller,
        tag: looks.tag,
        borders: mode(&SIDES.map(|s| format!("border-{s}-style"))),
        outline: mode(&["outline-style".to_owned()]),
    };
    let render = |composer: &Composer<'_>| -> Result<Option<Vec<String>>, Retry> {
        let mut out = Vec::new();
        for (v, wanted) in &groups {
            let under = looks.under(v);
            let left = composer.taken_back(wanted, &under);
            let Some(classes) = composer.group(left, under)? else {
                return Ok(None);
            };
            let prefix = variant_prefix(v.widths, v.state, v.when);
            let pseudo = looks.tag.strip_prefix("::");
            let pseudo = pseudo.map(|p| format!("{p}:")).unwrap_or_default();
            out.extend(classes.iter().map(|c| format!("{prefix}{pseudo}{c}")));
        }
        Ok(Some(out))
    };
    render(&composer)
        .or_else(|_| {
            composer.borders = Lines::Apart;
            composer.outline = Lines::Apart;
            render(&composer)
        })
        .ok()
        .flatten()
        .map(|classes| without_empty_content(classes, placed, looks.tag))
}

/// `before:` and `after:` bring an empty `content` along: `before:content-['']` is only needed
/// where nothing else is said of the pseudo-element, or where it had another content.
fn without_empty_content(mut classes: Vec<String>, placed: &[Placed], tag: &str) -> Vec<String> {
    if !matches!(tag, "::before" | "::after") {
        return classes;
    }
    let mut contents = placed.iter().filter(|p| p.prop == "content");
    let empty = |v: &Option<String>| v.as_deref().is_some_and(|v| matches!(v, "\"\"" | "''"));
    if contents.all(|p| empty(&p.value)) {
        let all = classes.clone();
        classes.retain(|c| {
            let Some(variants) = c.strip_suffix("content-['']") else {
                return true;
            };
            !all.iter().any(|o| o != c && o.starts_with(variants))
        });
    }
    classes
}

/// Layers in normal form.
pub fn floor_of(floor: &Floor, speller: &Speller, tag: &str) -> Floor {
    let of = |layers: &Vec<Layer>| speller.normal.layers(layers, tag);
    Floor {
        rest: of(&floor.rest),
        states: floor.states.iter().map(|(s, l)| (*s, of(l))).collect(),
    }
}
