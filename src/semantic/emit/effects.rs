//! What operating a control changes on the page besides what its component shows by itself: an
//! attribute, a text, an element that comes or goes. The component writes each of them as a
//! condition on its own state.
use super::jsx::Jsx;
use super::popup::after_added;
use super::region::Point;
use super::ts::ts_string;
use crate::evidence::operated::State;
use crate::semantic::ir::{Doc, NodeId, is_blank};
use crate::semantic::patterns::{Match, told};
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

#[derive(Debug, Clone, Default)]
pub(super) struct Effects {
    varies: Vec<Varies>,
    comes: Vec<Comes>,
    /// Elements that are not there in some states.
    goes: BTreeMap<NodeId, BTreeSet<usize>>,
}

impl Effects {
    /// `own`: what the parts of the component do by themselves, an attribute of an element or an
    /// element that is added.
    pub fn of(doc: &Doc, m: &Match, own: &dyn Fn(NodeId, Option<&str>) -> bool) -> Effects {
        let mut out = Effects::default();
        for (at, shown) in m.shown.iter().enumerate() {
            let state: &State = &doc.states()[shown.state];
            for change in told(state) {
                let node = doc.node(change.node);
                let page = matches!(node.tag.as_str(), "html" | "body" | "head");
                if page || own(node.id, Some(&change.attribute)) {
                    continue;
                }
                let name = Some(change.attribute.clone());
                out.set(
                    at,
                    node.id,
                    name,
                    change.before.clone(),
                    change.after.clone(),
                );
            }
            for text in &state.texts {
                if !(is_blank(&text.before) && is_blank(&text.after)) {
                    let (before, after) = (text.before.clone(), text.after.clone());
                    out.set(at, text.node, None, Some(before), Some(after));
                }
            }
            for added in &state.added {
                let node = doc.node(added.node);
                let unseen = matches!(node.tag.as_str(), "script" | "style" | "link" | "template");
                let empty = node.text.as_deref().is_some_and(is_blank);
                if let Some(parent) = node.parent
                    && !(unseen || empty || own(node.id, None))
                {
                    let before = after_added(state, added.before);
                    let node = added.node;
                    out.comes.push(Comes {
                        state: at,
                        parent,
                        node,
                        before,
                    });
                }
            }
            for &node in &state.removed {
                if !doc.node(node).text.as_deref().is_some_and(is_blank) {
                    out.goes.entry(node).or_default().insert(at);
                }
            }
        }
        out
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

    pub fn is_empty(&self) -> bool {
        self.varies.is_empty() && self.comes.is_empty() && self.goes.is_empty()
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

    /// Write everything into the markup of the component.
    pub fn write(&self, jsx: &mut Jsx<'_>, says: &Says<'_>, tables: &mut Tables) {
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
            let value = |value: &Option<String>| jsx.prop_value(v.node, name, value.as_deref());
            let Some((prop, at_rest)) = value(&v.at_rest) else {
                continue;
            };
            let then: Option<BTreeMap<usize, String>> = (v.then.iter())
                .map(|(at, after)| Some((*at, value(after)?.1)))
                .collect();
            let Some(then) = then else {
                continue;
            };
            let expr = says.pick(&at_rest, &then, table_name(name), tables);
            let written = format!("{prop}={{{expr}}}");
            if jsx.doc.node(v.node).has_attr(name) {
                jsx.attr_slots.insert((v.node, name.clone()), written);
            } else {
                jsx.extra_attrs.entry(v.node).or_default().push(written);
            }
        }
        // One element in the place of another is one choice between them.
        let mut replaced: BTreeSet<usize> = BTreeSet::new();
        for (node, states) in &self.goes {
            let markup = jsx.render(*node, 1);
            let there = says.when(states, false);
            let mut others = self.comes.iter().enumerate();
            let other = others.find(|(at, c)| {
                let next = c.before == Some(*node) || follows(jsx.doc, *node, c.before);
                let same = jsx.doc.node(*node).parent == Some(c.parent) && next;
                same && !replaced.contains(at) && states.iter().eq([&c.state])
            });
            let written = match other {
                Some((at, c)) => {
                    replaced.insert(at);
                    let then = says.when(states, true);
                    let instead = jsx.render(c.node, 1);
                    format!("{{{then} ? (\n{instead}) : (\n{markup})}}")
                }
                None => format!("{{{there} && (\n{markup})}}"),
            };
            match jsx.doc.node(*node).text.is_some() {
                true => jsx.text_slots.insert(*node, one_line(&written)),
                false => jsx.overrides.insert(*node, written),
            };
        }
        for (at, c) in self.comes.iter().enumerate() {
            if replaced.contains(&at) {
                continue;
            }
            let then = says.when(&BTreeSet::from([c.state]), true);
            let markup = jsx.render(c.node, 1);
            let written = match jsx.doc.node(c.node).is_element() {
                true => format!("{{{then} && (\n{markup})}}"),
                false => {
                    let text = jsx.doc.node(c.node).text.as_deref().unwrap_or_default();
                    format!("{{{then} && {}}}", jsx.text_value(c.node, text))
                }
            };
            let place = jsx.inserts.entry((c.parent, c.before)).or_default();
            place.push(written);
        }
    }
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

fn one_line(jsx: &str) -> String {
    jsx.lines().map(str::trim).collect()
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
pub(super) enum Says<'a> {
    /// By a boolean. What is true in the state that was seen, and what is true at rest: `open` and
    /// `!open`.
    Flag(String, String),
    /// `value`: the key of the member that is on. With the keys of all members, and of those
    /// whose state was seen, in the order of [`Match::shown`].
    OneOf(&'a [String], Vec<String>),
}

/// The variable that holds the key of the member that is on.
pub(super) const VALUE: &str = "value";

impl<'a> Says<'a> {
    /// `on`: the variable is true while the control is at rest.
    pub fn flag(name: &str, on: bool) -> Says<'a> {
        let (is, is_not) = (name.to_owned(), format!("!{name}"));
        match on {
            true => Says::Flag(is_not, is),
            false => Says::Flag(is, is_not),
        }
    }

    /// Is one of these states there (or not)?
    fn when(&self, states: &BTreeSet<usize>, there: bool) -> String {
        let (keys, shown) = match self {
            Says::Flag(is, is_not) => return if there { is.clone() } else { is_not.clone() },
            Says::OneOf(keys, shown) => (keys, shown),
        };
        let of = |s: &usize| shown.get(*s).cloned();
        self.is_one_of(keys, &states.iter().filter_map(of).collect(), there)
    }

    fn is_one_of(&self, keys: &[String], on: &BTreeSet<String>, there: bool) -> String {
        let rest: Vec<&String> = keys.iter().filter(|k| !on.contains(*k)).collect();
        let (list, there) = match on.len() <= rest.len() {
            true => (on.iter().collect(), there),
            false => (rest, !there),
        };
        let (is, or) = if there {
            ("===", " || ")
        } else {
            ("!==", " && ")
        };
        let each = |k: &&String| format!("{VALUE} {is} {}", ts_string(k));
        let all: Vec<String> = list.iter().map(each).collect();
        match all.len() {
            0 => (!there).to_string(),
            1 => all.concat(),
            _ => format!("({})", all.join(or)),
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
            Says::OneOf(keys, shown) => (keys, shown),
        };
        let value = |key: &String| {
            let mut seen = then.iter();
            let own = seen.find(|(at, _)| shown.get(**at) == Some(key));
            own.map_or(at_rest, |(_, v)| v)
        };
        let mut by_value: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for key in keys.iter() {
            by_value.entry(value(key)).or_default().insert(key.clone());
        }
        let mut sorted: Vec<(&str, &BTreeSet<String>)> =
            by_value.iter().map(|(v, k)| (*v, k)).collect();
        sorted.sort_by_key(|(_, keys)| keys.len());
        match sorted[..] {
            [] => at_rest.to_owned(),
            [(only, _)] => only.to_owned(),
            [(few, own), (many, _)] => {
                let is = self.is_one_of(keys, own, true);
                choice(&is, &self.is_one_of(keys, own, false), few, many)
            }
            _ => {
                let rows = keys.iter().map(|k| (k.clone(), value(k).to_owned()));
                format!("{}[{VALUE}]", tables.add(table, rows.collect()))
            }
        }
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
        let pick = |says: &Says<'_>, rest: &str, then: &[(usize, &str)], tables: &mut Tables| {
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
        let tabs = Says::OneOf(&all, keys(&["vue", "solid"]));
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
        let tabs = Says::OneOf(&all, keys(&["b", "c", "d"]));
        let when = |states: &[usize], there| tabs.when(&states.iter().copied().collect(), there);
        assert_eq!(when(&[0], true), "value === 'b'");
        assert_eq!(when(&[0], false), "value !== 'b'");
        assert_eq!(when(&[0, 1], true), "(value === 'b' || value === 'c')");
        assert_eq!(when(&[0, 1], false), "(value !== 'b' && value !== 'c')");
        assert_eq!(when(&[0, 1, 2], true), "value !== 'a'");
        assert_eq!(when(&[0, 1, 2], false), "value === 'a'");
    }
}
