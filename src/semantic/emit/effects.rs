//! What operating a control changes on the page besides what its component shows by itself: an
//! attribute, a text, an element that comes or goes. The component writes each of them as a
//! condition on its own state.
use super::jsx::{AtTimes, Insert, Jsx};
use super::popup::after_added;
use super::region::Point;
use super::ts::ts_string;
use crate::evidence::operated::State;
use crate::semantic::ir::{Doc, NodeId, is_blank};
use crate::semantic::patterns::{Match, is_in_sight, told};
use std::collections::{BTreeMap, BTreeSet};

/// An attribute, or a text, that has another value in some states of a control.
#[derive(Debug, Clone)]
struct Varies {
    node: NodeId,
    /// `None` for the text of a text node.
    attribute: Option<String>,
    at_rest: Option<String>,
    /// By the place of the state in [`Match::shown`].
    then: BTreeMap<usize, Option<String>>,
}

/// An element that is only there in one state.
#[derive(Debug, Clone)]
struct Comes {
    /// The place of the state in [`Match::shown`].
    state: usize,
    parent: NodeId,
    node: NodeId,
    /// The node of the page after it.
    before: Option<NodeId>,
}

/// What a member shows is seen only while the member shows it. What happens in there on the way is
/// not written as a condition: it is there from the start as a visitor sees it.
#[derive(Debug, Clone)]
struct Inside {
    shown: NodeId,
    node: NodeId,
    what: What,
}

#[derive(Debug, Clone)]
enum What {
    Attribute(String, Option<String>),
    Text(String),
    Comes(NodeId, Option<NodeId>),
    Goes,
}

impl Inside {
    fn place(&self) -> Point {
        match self.what {
            What::Comes(parent, before) => Point::Gap(parent, before),
            _ => Point::Node(self.node),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Effects {
    varies: Vec<Varies>,
    comes: Vec<Comes>,
    /// Elements that are not there in some states.
    goes: BTreeMap<NodeId, BTreeSet<usize>>,
    inside: Vec<Inside>,
}

/// What a component does without being told.
pub(super) struct Own<'a> {
    /// Sets an attribute of an element, or adds or removes an element.
    pub does: &'a dyn Fn(NodeId, Option<&str>) -> bool,
    /// Shows and hides these, each with the member that shows it.
    pub shows: Vec<(Option<String>, NodeId)>,
}

impl Effects {
    pub fn of(doc: &Doc, m: &Match, own: &Own<'_>) -> Effects {
        let mut out = Effects::default();
        let seen: Vec<bool> = own
            .shows
            .iter()
            .map(|(_, n)| is_in_sight(doc, *n))
            .collect();
        for (at, shown) in m.shown.iter().enumerate() {
            let state: &State = &doc.states()[shown.state];
            // Is a node in something that the component shows and hides? `Some(None)` when nobody
            // sees what happens there.
            let within = |node: NodeId| {
                let mut all = own.shows.iter().zip(&seen);
                let (of, seen) = all.find(|((_, top), seen)| {
                    doc.is_ancestor(*top, node) || *top == node && !**seen
                })?;
                Some((of.0 == shown.key && !seen).then_some(of.1))
            };
            for change in told(state) {
                let node = doc.node(change.node);
                let page = matches!(node.tag.as_str(), "html" | "body" | "head");
                if page || (own.does)(node.id, Some(&change.attribute)) {
                    continue;
                }
                let (name, after) = (change.attribute.clone(), change.after.clone());
                if let Some(shown) = within(node.id) {
                    out.inside(shown, node.id, What::Attribute(name, after));
                    continue;
                }
                out.set(at, node.id, Some(name), change.before.clone(), after);
            }
            for text in &state.texts {
                if !(is_blank(&text.before) && is_blank(&text.after)) {
                    let (before, after) = (text.before.clone(), text.after.clone());
                    match within(text.node) {
                        Some(shown) => out.inside(shown, text.node, What::Text(after)),
                        None => out.set(at, text.node, None, Some(before), Some(after)),
                    }
                }
            }
            // Nothing that a visitor could see.
            let is_unseen = |node: NodeId| {
                let n = doc.node(node);
                // A library's own help for screen readers: Base UI brings its own.
                let dot = n.bounds.is_some_and(|b| b.width <= 1.0 && b.height <= 1.0);
                matches!(n.tag.as_str(), "script" | "style" | "link" | "template")
                    || n.text.as_deref().is_some_and(is_blank)
                    || n.is_element() && dot && doc.visible_text(node, 1).is_empty()
            };
            for added in &state.added {
                let node = added.node;
                if let Some(parent) = doc.node(node).parent
                    && !(is_unseen(node) || (own.does)(node, None))
                {
                    let before = after_added(state, added.before);
                    match within(node) {
                        Some(shown) => out.inside(shown, node, What::Comes(parent, before)),
                        None => out.comes.push(Comes {
                            state: at,
                            parent,
                            node,
                            before,
                        }),
                    }
                }
            }
            for &node in &state.removed {
                if is_unseen(node) || (own.does)(node, None) {
                    continue;
                }
                match within(node) {
                    Some(shown) => out.inside(shown, node, What::Goes),
                    None => {
                        out.goes.entry(node).or_default().insert(at);
                    }
                }
            }
        }
        out
    }

    fn inside(&mut self, shown: Option<NodeId>, node: NodeId, what: What) {
        self.inside
            .extend(shown.map(|shown| Inside { shown, node, what }));
    }

    fn set(
        &mut self,
        state: usize,
        node: NodeId,
        attribute: Option<String>,
        at_rest: Option<String>,
        then: Option<String>,
    ) {
        let same = |v: &&mut Varies| v.node == node && v.attribute == attribute;
        match self.varies.iter_mut().find(same) {
            Some(v) => {
                v.then.insert(state, then);
            }
            None => self.varies.push(Varies {
                node,
                attribute,
                at_rest,
                then: BTreeMap::from([(state, then)]),
            }),
        }
    }

    /// Does nothing here depend on the state of the control?
    pub fn is_empty(&self) -> bool {
        self.varies.is_empty() && self.comes.is_empty() && self.goes.is_empty()
    }

    /// The places in what the control shows where something is different from the page at rest,
    /// each with the element that is shown.
    pub fn places_inside(&self) -> Vec<(NodeId, Point)> {
        self.inside.iter().map(|i| (i.shown, i.place())).collect()
    }

    /// Is this in something that the control adds?
    pub fn brings(&self, doc: &Doc, node: NodeId) -> bool {
        let added = |n: NodeId| n == node || doc.is_ancestor(n, node);
        let inside = self.inside.iter().any(|i| {
            let comes = matches!(i.what, What::Comes(..));
            comes && added(i.node)
        });
        inside || self.comes.iter().any(|c| added(c.node))
    }

    /// The elements that come with a state of the control.
    pub fn come(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.comes.iter().map(|c| c.node)
    }

    /// Do not write what belongs to this place in what the control shows.
    pub fn leave_inside(&mut self, place: Point) {
        self.inside.retain(|i| i.place() != place);
    }

    /// Where the component has to write, each place once.
    pub fn places(&self) -> Vec<Point> {
        let mut out: Vec<Point> = Vec::new();
        let varies = self.varies.iter().map(|v| Point::Node(v.node));
        let comes = self.comes.iter().map(|c| Point::Gap(c.parent, c.before));
        for at in varies
            .chain(comes)
            .chain(self.goes.keys().map(|n| Point::Node(*n)))
        {
            if !out.contains(&at) {
                out.push(at);
            }
        }
        out
    }

    /// Does nobody see what happens here, but for the programs that read a page aloud?
    pub fn is_unseen(&self, place: Point) -> bool {
        let here = |v: &&Varies| Point::Node(v.node) == place;
        let quiet = |v: &Varies| matches!(v.attribute.as_deref(), Some("aria-hidden" | "inert"));
        let comes = self
            .comes
            .iter()
            .any(|c| Point::Gap(c.parent, c.before) == place);
        let goes = self.goes.keys().any(|n| Point::Node(*n) == place);
        !comes && !goes && self.varies.iter().filter(here).all(quiet)
    }

    /// Do not write what belongs to this place.
    pub fn leave_out(&mut self, place: Point) {
        self.varies.retain(|v| Point::Node(v.node) != place);
        self.comes
            .retain(|c| Point::Gap(c.parent, c.before) != place);
        self.goes.retain(|n, _| Point::Node(*n) != place);
    }

    /// What is different in what the control shows and cannot be written.
    pub fn unwritten_inside(&self, jsx: &Jsx<'_>) -> Vec<String> {
        let unwritten = |i: &Inside| match &i.what {
            What::Attribute(name, value) => {
                let written = jsx.prop_values(i.node, name, &[value.as_deref()]);
                written.is_none().then(|| unwritten(jsx.doc, i.node, name))
            }
            _ => None,
        };
        self.inside.iter().filter_map(unwritten).collect()
    }

    /// Write what is different in what the control shows, whatever its state.
    pub fn write_inside(&self, jsx: &mut Jsx<'_>) {
        for Inside { node, what, .. } in &self.inside {
            match what {
                What::Attribute(name, value) => {
                    let Some((prop, values)) = jsx.prop_values(*node, name, &[value.as_deref()])
                    else {
                        continue;
                    };
                    let there = jsx.doc.node(*node).has_attr(name);
                    let written = value.as_ref().map(|_| prop.with(&values[0]));
                    match written {
                        Some(all) if !there => {
                            jsx.extra_attrs.entry(*node).or_default().push(all);
                        }
                        all => {
                            let slot = (*node, name.clone());
                            jsx.attr_slots.insert(slot, all.unwrap_or_default());
                        }
                    }
                }
                What::Text(text) => {
                    let slot = match is_blank(text) {
                        true => String::new(),
                        false => format!("{{{}}}", jsx.text_value(*node, text)),
                    };
                    jsx.text_slots.insert(*node, slot);
                }
                What::Comes(parent, before) => {
                    let place = jsx.inserts.entry((*parent, *before)).or_default();
                    place.push(Insert::Node(*node));
                }
                What::Goes if jsx.doc.node(*node).is_element() => {
                    jsx.overrides.insert(*node, String::new());
                }
                What::Goes => {
                    jsx.text_slots.insert(*node, String::new());
                }
            }
        }
    }

    /// Write what depends on the state of the control into the markup of the component. What comes
    /// and goes is only noted, and written where it stands: parts can still be put into it.
    /// Returns what cannot be written.
    pub fn write(&self, jsx: &mut Jsx<'_>, says: &Says, tables: &mut Tables) -> Vec<String> {
        let mut gaps: Vec<String> = Vec::new();
        for v in &self.varies {
            let Some(name) = &v.attribute else {
                let value = |text: &Option<String>| {
                    let text = text.as_deref().unwrap_or_default();
                    jsx.text_value(v.node, text)
                };
                let then = v.then.iter().map(|(at, text)| (*at, value(text)));
                let expr = says.pick(&value(&v.at_rest), &then.collect(), "texts", tables);
                jsx.text_slots.insert(v.node, format!("{{{expr}}}"));
                continue;
            };
            let all = std::iter::once(&v.at_rest).chain(v.then.values());
            let all: Vec<Option<&str>> = all.map(Option::as_deref).collect();
            let Some((prop, values)) = jsx.prop_values(v.node, name, &all) else {
                gaps.push(unwritten(jsx.doc, v.node, name));
                continue;
            };
            let then = v.then.keys().copied().zip(values[1..].iter().cloned());
            let expr = says.pick(&values[0], &then.collect(), table_name(name), tables);
            if jsx.doc.node(v.node).has_attr(name) {
                let slot = (v.node, name.clone());
                jsx.attr_slots.insert(slot, prop.with(&expr));
            } else {
                let more = jsx.extra_attrs.entry(v.node).or_default();
                more.push(prop.with(&expr));
            }
        }
        // One element in the place of another is one choice between them.
        let mut replaced: BTreeSet<usize> = BTreeSet::new();
        for (node, states) in &self.goes {
            let mut others = self.comes.iter().enumerate();
            let other = others.find(|(at, c)| {
                let next = c.before == Some(*node) || follows(jsx.doc, *node, c.before);
                let same = jsx.doc.node(*node).parent == Some(c.parent) && next;
                same && !replaced.contains(at) && states.iter().eq([&c.state])
            });
            replaced.extend(other.map(|(at, _)| at));
            let at_times = AtTimes {
                there: says.when(states, false),
                gone: says.when(states, true),
                instead: other.map(|(_, c)| c.node),
            };
            jsx.at_times.insert(*node, at_times);
        }
        for (at, c) in self.comes.iter().enumerate() {
            if !replaced.contains(&at) {
                let while_there = says.when(&BTreeSet::from([c.state]), true);
                let place = jsx.inserts.entry((c.parent, c.before)).or_default();
                place.push(Insert::While(while_there, c.node));
            }
        }
        gaps
    }
}

fn unwritten(doc: &Doc, node: NodeId, attribute: &str) -> String {
    format!(
        "operating it also changes `{attribute}` of the <{}> at node {node}: not written",
        doc.node(node).tag
    )
}

/// Is `next` the first node after `node` that shows anything?
fn follows(doc: &Doc, node: NodeId, next: Option<NodeId>) -> bool {
    let Some(parent) = doc.node(node).parent else {
        return false;
    };
    let after = doc
        .node(parent)
        .children
        .iter()
        .skip_while(|c| **c != node)
        .skip(1);
    let mut after =
        after.filter(|c| Some(**c) == next || !doc.node(**c).text.as_deref().is_some_and(is_blank));
    after.next().copied() == next
}

/// What to call the values of an attribute, one for each member of a control.
fn table_name(attribute: &str) -> &'static str {
    match attribute {
        "aria-label" | "alt" | "title" | "placeholder" => "labels",
        "src" | "srcset" | "poster" => "images",
        "href" => "links",
        _ => "values",
    }
}

/// How a component says in which state it is.
pub(super) enum Says {
    /// By a boolean. What is true in the state that was seen, and what is true at rest: `open` and
    /// `!open`.
    Flag(String, String),
    /// `value`: the key of the member that is on; a `None` among the keys says that none has to
    /// be. With the keys of the members whose state was seen, in the order of [`Match::shown`].
    OneOf(Vec<Option<String>>, Vec<String>),
    /// `value`: the keys of all members that are on. With the members whose state was seen, and
    /// whether they were on in it.
    Each(Vec<(String, bool)>),
}

/// The variable that holds the key of the member that is on, or the keys of all that are.
pub(super) const VALUE: &str = "value";

/// The members in a condition: `null` stands for none of them.
fn quoted(key: Option<&String>) -> String {
    key.map_or("null".to_owned(), |k| ts_string(k))
}

impl Says {
    /// `on`: the variable is true while the control is at rest.
    pub fn flag(name: &str, on: bool) -> Says {
        let (is, is_not) = (name.to_owned(), format!("!{name}"));
        match on {
            true => Says::Flag(is_not, is),
            false => Says::Flag(is, is_not),
        }
    }

    /// One of these members is on, or `none`.
    pub fn one_of(m: &Match, keys: &[String], none: bool) -> Says {
        let none = none.then_some(None);
        let keys = none.into_iter().chain(keys.iter().cloned().map(Some));
        Says::OneOf(keys.collect(), shown_keys(m))
    }

    /// Every member is on or off by itself. `on`: those that are at rest.
    pub fn each(m: &Match, on: &[String]) -> Says {
        let seen = shown_keys(m).into_iter();
        Says::Each(seen.map(|k| (k.clone(), !on.contains(&k))).collect())
    }

    /// Is one of these states there (or not)?
    fn when(&self, states: &BTreeSet<usize>, there: bool) -> String {
        match self {
            Says::Flag(is, is_not) => if there { is } else { is_not }.clone(),
            Says::OneOf(keys, shown) => {
                let of = |s: &usize| shown.get(*s).cloned().map(Some);
                is_one_of(keys, &states.iter().filter_map(of).collect(), there)
            }
            Says::Each(shown) => {
                let seen = states.iter().filter_map(|s| shown.get(*s));
                any(seen.map(|m| holds(m, there)).collect(), there)
            }
        }
    }

    /// An expression for a value that differs between the states.
    fn pick(
        &self,
        at_rest: &str,
        then: &BTreeMap<usize, String>,
        table: &str,
        tables: &mut Tables,
    ) -> String {
        let (keys, shown) = match self {
            Says::Flag(is, is_not) => {
                let on = then.values().next().map_or(at_rest, String::as_str);
                return match is.starts_with('!') {
                    true => choice(is_not, is, at_rest, on),
                    false => choice(is, is_not, on, at_rest),
                };
            }
            Says::Each(shown) => {
                let mut out = at_rest.to_owned();
                for (at, value) in then.iter().rev().filter(|(_, v)| *v != at_rest) {
                    if let Some(member) = shown.get(*at) {
                        out = choice(&holds(member, true), &holds(member, false), value, &out);
                    }
                }
                return out;
            }
            Says::OneOf(keys, shown) => (keys, shown),
        };
        let value = |key: &Option<String>| {
            let mut seen = then.iter();
            let own = seen.find(|(at, _)| key.is_some() && shown.get(**at) == key.as_ref());
            own.map_or(at_rest, |(_, v)| v)
        };
        let mut by_value: BTreeMap<&str, BTreeSet<Option<String>>> = BTreeMap::new();
        for key in keys {
            by_value.entry(value(key)).or_default().insert(key.clone());
        }
        let mut sorted: Vec<(&str, &BTreeSet<Option<String>>)> =
            by_value.iter().map(|(v, k)| (*v, k)).collect();
        sorted.sort_by_key(|(_, keys)| keys.len());
        match sorted[..] {
            [] => at_rest.to_owned(),
            [(only, _)] => only.to_owned(),
            [(few, own), (many, _)] => {
                let is = is_one_of(keys, own, true);
                choice(&is, &is_one_of(keys, own, false), few, many)
            }
            _ => {
                let of = |key: &Option<String>| Some((key.clone()?, value(key).to_owned()));
                let table = tables.add(table, keys.iter().filter_map(of).collect());
                match keys.contains(&None) {
                    true => format!("{VALUE} === null ? {at_rest} : {table}[{VALUE}]"),
                    false => format!("{table}[{VALUE}]"),
                }
            }
        }
    }
}

/// The keys of the members whose state was seen, in the order of [`Match::shown`].
fn shown_keys(m: &Match) -> Vec<String> {
    let keys = m.shown.iter().map(|s| s.key.clone().unwrap_or_default());
    keys.collect()
}

/// Is a member in the state it was seen in (or not)?
fn holds((key, on): &(String, bool), there: bool) -> String {
    let not = if *on == there { "" } else { "!" };
    format!("{not}{VALUE}.includes({})", ts_string(key))
}

/// Is one of these members on (or not)? The fewer are named.
fn is_one_of(keys: &[Option<String>], on: &BTreeSet<Option<String>>, there: bool) -> String {
    let rest: Vec<&Option<String>> = keys.iter().filter(|k| !on.contains(*k)).collect();
    let (list, there) = match on.len() <= rest.len() {
        true => (on.iter().collect(), there),
        false => (rest, !there),
    };
    let is = if there { "===" } else { "!==" };
    let each = |k: &&Option<String>| format!("{VALUE} {is} {}", quoted(k.as_ref()));
    any(list.iter().map(each).collect(), there)
}

/// One of these conditions, or none of them when they are told as what is not.
fn any(all: Vec<String>, there: bool) -> String {
    match all.len() {
        0 => (!there).to_string(),
        1 => all.concat(),
        _ => format!("({})", all.join(if there { " || " } else { " && " })),
    }
}

/// `is ? on : off`, and shorter for what is only true or not.
fn choice(is: &str, is_not: &str, on: &str, off: &str) -> String {
    match (on, off) {
        ("true", "false") => is.to_owned(),
        ("false", "true") => is_not.to_owned(),
        _ => format!("{is} ? {on} : {off}"),
    }
}

/// What differs with every member of a control, as constants above the component.
#[derive(Debug, Default)]
pub(super) struct Tables(Vec<(String, Vec<(String, String)>)>);

impl Tables {
    fn add(&mut self, name: &str, rows: Vec<(String, String)>) -> String {
        if let Some((name, _)) = self.0.iter().find(|(_, other)| *other == rows) {
            return name.clone();
        }
        let taken = |n: &String| self.0.iter().any(|(other, _)| other == n);
        let numbered = (2..).map(|n| format!("{name}{n}"));
        let mut names = std::iter::once(name.to_owned()).chain(numbered);
        let name = names.find(|n| !taken(n)).unwrap_or_default();
        self.0.push((name.clone(), rows));
        name
    }

    pub fn source(&self) -> String {
        let row = |(key, value): &(String, String)| {
            format!("  {}: {value},\n", super::jsx::prop_key(key))
        };
        let table = |(name, rows): &(String, Vec<(String, String)>)| {
            let rows: String = rows.iter().map(row).collect();
            format!("\nconst {name} = {{\n{rows}}} as const\n")
        };
        self.0.iter().map(table).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(all: &[&str]) -> Vec<String> {
        all.iter().map(|k| k.to_string()).collect()
    }

    fn values(all: &[(usize, &str)]) -> BTreeMap<usize, String> {
        all.iter().map(|(at, v)| (*at, v.to_string())).collect()
    }

    #[test]
    fn a_value_that_differs_is_picked_by_the_state() {
        let mut tables = Tables::default();
        let flag = Says::flag("open", false);
        let pick = |says: &Says, rest: &str, then: &[(usize, &str)], tables: &mut Tables| {
            says.pick(rest, &values(then), "texts", tables)
        };
        assert_eq!(
            pick(&flag, "'Open'", &[(0, "'Close'")], &mut tables),
            "open ? 'Close' : 'Open'"
        );
        assert_eq!(pick(&flag, "false", &[(0, "true")], &mut tables), "open");
        assert_eq!(pick(&flag, "true", &[(0, "false")], &mut tables), "!open");
        // One that is open at rest was seen closed.
        let open = Says::flag("open", true);
        assert_eq!(
            pick(&open, "'Close'", &[(0, "'Open'")], &mut tables),
            "open ? 'Close' : 'Open'"
        );
        let all = keys(&["react", "vue", "solid"]);
        let some = |all: &[String]| all.iter().cloned().map(Some).collect::<Vec<_>>();
        let tabs = Says::OneOf(some(&all), keys(&["vue", "solid"]));
        assert_eq!(
            pick(&tabs, "'a.jsx'", &[(0, "'a.vue'")], &mut tables),
            "value === 'vue' ? 'a.vue' : 'a.jsx'"
        );
        // Every other member has the value of the one that is on at rest.
        assert_eq!(
            pick(&tabs, "'on'", &[(0, "'off'"), (1, "'off'")], &mut tables),
            "value === 'react' ? 'on' : 'off'"
        );
        assert_eq!(
            pick(&tabs, "false", &[(0, "true"), (1, "true")], &mut tables),
            "value !== 'react'"
        );
        assert_eq!(tables.source(), "");
        let three = [(0, "'b'"), (1, "'c'")];
        assert_eq!(pick(&tabs, "'a'", &three, &mut tables), "texts[value]");
        assert_eq!(pick(&tabs, "'a'", &three, &mut tables), "texts[value]");
        assert_eq!(pick(&tabs, "'x'", &three, &mut tables), "texts2[value]");
        assert!(tables.source().starts_with(
            "\nconst texts = {\n  react: 'a',\n  vue: 'b',\n  solid: 'c',\n} as const\n"
        ));
    }

    #[test]
    fn a_condition_names_the_fewer_members() {
        let all = keys(&["a", "b", "c", "d"]);
        let all = all.into_iter().map(Some).collect();
        let tabs = Says::OneOf(all, keys(&["b", "c", "d"]));
        let when = |states: &[usize], there| tabs.when(&states.iter().copied().collect(), there);
        assert_eq!(when(&[0], true), "value === 'b'");
        assert_eq!(when(&[0], false), "value !== 'b'");
        assert_eq!(when(&[0, 1], true), "(value === 'b' || value === 'c')");
        assert_eq!(when(&[0, 1], false), "(value !== 'b' && value !== 'c')");
        assert_eq!(when(&[0, 1, 2], true), "value !== 'a'");
        assert_eq!(when(&[0, 1, 2], false), "value === 'a'");
    }

    /// Of some controls no member has to be on: the page at rest is a state of its own.
    #[test]
    fn none_of_the_members_can_be_on() {
        let mut tables = Tables::default();
        let menus = |all: &[&str], seen: &[&str]| {
            let members = keys(all).into_iter().map(Some);
            Says::OneOf(std::iter::once(None).chain(members).collect(), keys(seen))
        };
        let two = menus(&["a", "b"], &["a", "b"]);
        let seen = values(&[(0, "'on'")]);
        assert_eq!(
            two.pick("'off'", &seen, "texts", &mut tables),
            "value === 'a' ? 'on' : 'off'"
        );
        let both = values(&[(0, "'on'"), (1, "'on'")]);
        assert_eq!(
            two.pick("'off'", &both, "texts", &mut tables),
            "value === null ? 'off' : 'on'"
        );
        let each = values(&[(0, "'x'"), (1, "'y'")]);
        assert_eq!(
            two.pick("'off'", &each, "texts", &mut tables),
            "value === null ? 'off' : texts[value]"
        );
        assert_eq!(two.when(&BTreeSet::from([0, 1]), true), "value !== null");
        assert_eq!(two.when(&BTreeSet::from([0]), false), "value !== 'a'");
    }

    /// Of others several can be on at once.
    #[test]
    fn members_can_be_on_side_by_side() {
        let mut tables = Tables::default();
        // The second was on at rest and was seen off.
        let says = Says::Each(vec![("a".into(), true), ("b".into(), false)]);
        let then = values(&[(0, "'x'"), (1, "'y'")]);
        assert_eq!(
            says.pick("'rest'", &then, "texts", &mut tables),
            "value.includes('a') ? 'x' : !value.includes('b') ? 'y' : 'rest'"
        );
        let one = BTreeSet::from([1]);
        assert_eq!(says.when(&one, true), "!value.includes('b')");
        assert_eq!(says.when(&one, false), "value.includes('b')");
        let two = BTreeSet::from([0, 1]);
        assert_eq!(
            says.when(&two, false),
            "(!value.includes('a') && value.includes('b'))"
        );
    }
}
