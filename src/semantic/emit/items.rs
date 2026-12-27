//! What a list or a menu holds: options and items, each a part of its own.
//!
//! The options of a list are data, and the component writes one of them for all where they differ
//! in their words alone. The mark beside the chosen one is a part as well, and so is its look:
//! both go with the choice.
use super::draft::Draft;
use super::jsx::{Insert, attr_value, indented, prop};
use super::patterns::element;
use super::ts::{strings, ts_string};
use crate::semantic::ir::{Doc, NodeId, collapse_ws, is_blank};
use crate::semantic::patterns::{Part, Primitive};
use std::collections::BTreeSet;

fn elements(doc: &Doc, node: NodeId) -> Vec<NodeId> {
    doc.element_children(node).collect()
}

fn has_words(doc: &Doc, node: NodeId) -> bool {
    !doc.visible_text(node, 80).is_empty()
}

/// Are two elements built from the same tags, with words in the same places?
fn alike(doc: &Doc, a: NodeId, b: NodeId) -> bool {
    let (x, y) = (elements(doc, a), elements(doc, b));
    doc.node(a).tag == doc.node(b).tag
        && has_words(doc, a) == has_words(doc, b)
        && x.len() == y.len()
        && x.iter().zip(&y).all(|(x, y)| alike(doc, *x, *y))
}

/// The mark that the chosen item has and another one has not, and where that would have it.
fn mark(doc: &Doc, on: NodeId, off: NodeId) -> Option<(NodeId, (NodeId, Option<NodeId>))> {
    let (a, b) = (elements(doc, on), elements(doc, off));
    if a.len() == b.len() {
        let mut pairs = a.iter().zip(&b).filter(|(x, y)| !alike(doc, **x, **y));
        let (x, y) = pairs.next()?;
        let same = doc.node(*x).tag == doc.node(*y).tag;
        return mark(doc, *x, *y).filter(|_| same && pairs.next().is_none());
    }
    if a.len() != b.len() + 1 {
        return None;
    }
    let at = (0..a.len()).find(|at| {
        let mut rest = a[..*at].iter().chain(&a[at + 1..]).zip(&b);
        !has_words(doc, a[*at]) && rest.all(|(x, y)| alike(doc, *x, *y))
    })?;
    let shown = |n: &NodeId| !doc.node(*n).text.as_deref().is_some_and(is_blank);
    let children = &doc.node(on).children;
    let next = children
        .iter()
        .skip_while(|c| **c != a[at])
        .skip(1)
        .find(|c| shown(c));
    let before = match next {
        None => None,
        Some(next) if doc.node(*next).is_element() => b.get(at).copied(),
        Some(_) => {
            let after = at.checked_sub(1).map(|last| b[last]);
            let all = doc.node(off).children.iter().copied();
            let mut all = all.skip_while(|c| after.is_some_and(|after| *c != after));
            all.find(|c| doc.node(*c).text.is_some() && shown(c))
        }
    };
    Some((a[at], (off, before)))
}

/// The one text of an item: its nodes. Nothing when it has several, or none.
fn words(doc: &Doc, item: NodeId) -> Option<Vec<NodeId>> {
    let said = |n: &NodeId| doc.node(*n).text.as_deref().is_some_and(|t| !is_blank(t));
    let all: Vec<NodeId> = doc.descendants(item).into_iter().filter(said).collect();
    let run = doc.text_run(*all.first()?);
    all.iter().all(|n| run.contains(n)).then_some(run)
}

fn is_off(doc: &Doc, item: NodeId) -> bool {
    let n = doc.node(item);
    n.aria_bool("aria-disabled") == Some(true) || n.has_attr("disabled")
}

/// The options of a list and what they have in common.
struct Options {
    all: Vec<Part>,
    /// Those that are chosen at rest.
    on: Vec<Part>,
    /// Can more than one be chosen?
    several: bool,
}

impl Draft<'_, '_> {
    /// Does the look of a chosen item go with the choice? `sign`: the attribute it has then.
    fn follow_choice(&mut self, items: &[NodeId], on: &[NodeId], sign: &str) {
        let doc = self.cx.doc;
        let is_on = |n: &NodeId| on.contains(n);
        let (chosen, others): (Vec<NodeId>, Vec<NodeId>) = items.iter().partition(|n| is_on(n));
        let (Some(&first), Some(&other)) = (chosen.first(), others.first()) else {
            return;
        };
        let class = |n: &NodeId| self.jsx.class_value(*n);
        let (with, without) = (class(&first), class(&other));
        let same = chosen.iter().all(|n| class(n) == with);
        if self.cx.states() && same && others.iter().all(|n| class(n) == without) && with != without
        {
            let tokens = |class: &str| -> Vec<String> {
                class.split_whitespace().map(str::to_owned).collect()
            };
            let (with, without) = (tokens(&with), tokens(&without));
            let both = with.iter().filter(|c| without.contains(c)).cloned();
            let only = with.iter().filter(|c| !without.contains(c));
            let never = without.iter().filter(|c| !with.contains(c));
            let all: Vec<String> = both
                .chain(only.map(|c| format!("{sign}:{c}")))
                .chain(never.map(|c| format!("not-{sign}:{c}")))
                .collect();
            let all = all.join(" ");
            self.jsx
                .classes
                .extend(items.iter().map(|n| (*n, all.clone())));
        }
        // The mark of the chosen one, which the others get, too.
        let mut without = others.iter();
        let found = without.find_map(|o| Some((*o, mark(doc, first, *o)?.0)));
        let Some((other, shown)) = found else {
            return;
        };
        let part = match sign {
            "data-selected" => "ItemIndicator".to_owned(),
            _ => {
                let of = |n: NodeId| self.m.parts.iter().find(|p| p.node == n);
                match of(first) {
                    Some(item) => format!("{}Indicator", item.part),
                    None => return,
                }
            }
        };
        let markup = self.written(shown, self.m.primitive, &part, &[], None);
        for item in chosen {
            if let Some((shown, _)) = mark(doc, item, other) {
                self.put(shown, self.m.primitive, &part, &[]);
            }
        }
        for item in others {
            if let Some((_, place)) = mark(doc, first, item) {
                let here = self.jsx.inserts.entry(place).or_default();
                here.push(Insert::Markup(markup.clone()));
            }
        }
    }

    /// The parts of a menu, from the inside out.
    pub fn menu(&mut self, menu: NodeId) {
        let doc = self.cx.doc;
        let within = |n: NodeId| {
            let mut around = doc.ancestors(n);
            around.find(|a| doc.node(*a).role() == Some("menu")) == Some(menu)
        };
        let p = Primitive::Menu;
        let parts = self.m.parts.iter();
        let items: Vec<Part> = parts.filter(|i| within(i.node)).cloned().collect();
        let is_on = |i: &&Part| doc.node(i.node).aria_bool("aria-checked") == Some(true);
        for kind in ["CheckboxItem", "RadioItem"] {
            let own = items.iter().filter(|i| i.part == kind);
            let on: Vec<NodeId> = own.clone().filter(is_on).map(|i| i.node).collect();
            let own: Vec<NodeId> = own.map(|i| i.node).collect();
            self.follow_choice(&own, &on, "data-checked");
        }
        for item in items.iter().rev() {
            // Another menu opens from it, which is a component of its own.
            if self.jsx.overrides.contains_key(&item.node) {
                continue;
            }
            let own = match item.part.as_str() {
                "RadioItem" => vec![prop("value", item.key.as_deref().unwrap_or(""))],
                "CheckboxItem" => vec![format!("defaultChecked={{{}}}", is_on(&item))],
                "Item" | "LinkItem" | "Separator" => Vec::new(),
                _ => continue,
            };
            self.put(item.node, p, &item.part, &own);
        }
        // Of the items in a group, or between two lines, one is chosen.
        let mut groups: Vec<(Option<NodeId>, Vec<&Part>)> = Vec::new();
        let mut apart = true;
        for item in &items {
            if item.part != "RadioItem" {
                apart = true;
                continue;
            }
            let mut around = doc.ancestors(item.node).take_while(|a| *a != menu);
            let group = around.find(|a| doc.node(*a).role() == Some("group"));
            match groups.last_mut() {
                Some((of, all)) if *of == group && (group.is_some() || !apart) => all.push(item),
                _ => groups.push((group, vec![item])),
            }
            apart = false;
        }
        for (group, all) in groups {
            let checked = all.iter().copied().find(is_on);
            let checked = checked.and_then(|i| i.key.as_deref());
            let own: Vec<String> = checked
                .map(|k| prop("defaultValue", k))
                .into_iter()
                .collect();
            match group {
                Some(group) => self.put(group, p, "RadioGroup", &own),
                None => self.radio_run(&all, own),
            }
        }
    }

    /// Radio items that stand beside each other: a group that is no box goes around them.
    fn radio_run(&mut self, items: &[&Part], mut own: Vec<String>) {
        let doc = self.cx.doc;
        let nodes: Vec<NodeId> = items.iter().map(|i| i.node).collect();
        let around = match nodes[..] {
            [one] => doc.node(one).parent,
            _ => doc.lowest_common_ancestor(&nodes),
        };
        let Some(around) = around else {
            return;
        };
        let holds = |c: &NodeId| nodes.iter().any(|n| n == c || doc.is_ancestor(*c, *n));
        let all = elements(doc, around);
        let from = all.iter().position(holds).unwrap_or(0);
        let to = all.iter().rposition(holds).unwrap_or(from);
        let run = &all[from..=to];
        let inside: String = run.iter().map(|n| self.jsx.render(*n, 1)).collect();
        own.push("className=\"contents\"".to_owned());
        let group = self.part_of(Primitive::Menu, "RadioGroup");
        let group = element(&group, &own, Some(&inside), 0);
        self.jsx.overrides.insert(run[0], group);
        let rest = run[1..].iter().map(|n| (*n, String::new()));
        self.jsx.overrides.extend(rest);
    }

    fn listed(&self, list: NodeId) -> Result<Options, String> {
        let doc = self.cx.doc;
        let parts = self.m.parts.iter().filter(|i| i.part == "Item");
        let all: Vec<Part> = parts
            .filter(|i| doc.is_ancestor(list, i.node))
            .cloned()
            .collect();
        if all.is_empty() || all.iter().any(|i| i.key.is_none()) {
            return Err("the page does not have the options of the list".into());
        }
        let several = doc.node(list).aria_bool("aria-multiselectable") == Some(true);
        let is_on = |i: &&Part| match several {
            true => doc.node(i.node).aria_bool("aria-selected") == Some(true),
            false => i.key.as_ref() == self.m.props.get("defaultValue"),
        };
        Ok(Options {
            on: all.iter().filter(is_on).cloned().collect(),
            all,
            several,
        })
    }

    /// Do two options differ in their words alone?
    fn same_option(&self, a: NodeId, b: NodeId, top: bool) -> bool {
        let doc = self.cx.doc;
        let (n, o) = (doc.node(a), doc.node(b));
        // What the component says about an option by itself, and what only a script reads.
        let minor = |name: &str| {
            let of_option = matches!(
                name,
                "role"
                    | "tabindex"
                    | "type"
                    | "value"
                    | "disabled"
                    | "aria-disabled"
                    | "aria-selected"
                    | "aria-posinset"
                    | "aria-setsize"
            );
            matches!(name, "id" | "class" | "style")
                || top && of_option
                || name.starts_with("data-")
        };
        let mut names = n.attrs.keys().chain(o.attrs.keys());
        names.all(|name| minor(name) || n.attr(name) == o.attr(name))
            && self.jsx.class_value(a) == self.jsx.class_value(b)
            && {
                let (x, y) = (elements(doc, a), elements(doc, b));
                x.len() == y.len()
                    && x.iter().zip(&y).all(|(x, y)| {
                        doc.node(*x).tag == doc.node(*y).tag && self.same_option(*x, *y, false)
                    })
            }
    }

    /// Can one option stand for all? `mark` is the one that only the chosen ones have.
    fn are_alike(&self, options: &Options) -> bool {
        let doc = self.cx.doc;
        let marked = options.on.first();
        let other = options
            .all
            .iter()
            .find(|i| !options.on.iter().any(|o| o.node == i.node));
        let has_mark = |i: &Part| match (marked, other) {
            (Some(on), Some(off)) => {
                let chosen = options.on.iter().any(|o| o.node == i.node);
                chosen && mark(doc, on.node, off.node).is_some()
            }
            _ => false,
        };
        let plain: Vec<&Part> = options.all.iter().filter(|i| !has_mark(i)).collect();
        let marked: Vec<&Part> = options.all.iter().filter(|i| has_mark(i)).collect();
        let same = |all: &[&Part]| {
            let mut pairs = all.windows(2);
            pairs.all(|p| self.same_option(p[0].node, p[1].node, true))
        };
        let one_text = |i: &Part| words(doc, i.node).is_some();
        let tag = |i: &Part| doc.node(i.node).tag.clone();
        let tags: BTreeSet<String> = options.all.iter().map(tag).collect();
        options.all.iter().all(one_text) && tags.len() == 1 && same(&plain) && same(&marked)
    }

    /// The option that stands for all, its words from `item`.
    fn template(&mut self, options: &Options, value: &str) -> String {
        let doc = self.cx.doc;
        // One with the mark, where there is one.
        let first = options.on.first().unwrap_or(&options.all[0]).node;
        let run = words(doc, first).unwrap_or_default();
        for (at, text) in run.iter().enumerate() {
            let slot = if at == 0 { "{item.label}" } else { "" };
            self.jsx.text_slots.insert(*text, slot.to_owned());
        }
        let mut own = vec!["key={item.value}".to_owned(), format!("value={{{value}}}")];
        if options.all.iter().any(|i| is_off(doc, i.node)) {
            own.push("disabled={item.disabled}".to_owned());
        }
        let differs = |name: &String| {
            let value = |i: &Part| doc.node(i.node).attr(name).map(str::to_owned);
            let all: BTreeSet<Option<String>> = options.all.iter().map(value).collect();
            all.len() > 1
        };
        let n = doc.node(first);
        let off = |name: &str| matches!(name, "disabled" | "aria-disabled" | "value");
        let gone = n
            .attrs
            .keys()
            .filter(|name| *name != "class" && (off(name) || differs(name)));
        let gone = gone.map(|name| ((first, name.clone()), String::new()));
        self.jsx.attr_slots.extend(gone);
        self.written(first, self.m.primitive, "Item", &own, None)
    }

    /// The options as data.
    fn rows(&self, options: &[Part], indent: usize) -> String {
        let doc = self.cx.doc;
        let pad = "  ".repeat(indent);
        let row = |i: &Part| {
            let key = ts_string(i.key.as_deref().unwrap_or(""));
            let label = ts_string(&doc.visible_text(i.node, 200));
            let off = if is_off(doc, i.node) {
                ", disabled: true"
            } else {
                ""
            };
            format!("{pad}{{ value: {key}, label: {label}{off} }},\n")
        };
        options.iter().map(row).collect()
    }

    /// The options of a list. Returns what the root is told about them.
    pub fn options(&mut self, list: NodeId) -> Result<Vec<String>, String> {
        let doc = self.cx.doc;
        let p = self.m.primitive;
        let options = self.listed(list)?;
        let nodes = |all: &[Part]| all.iter().map(|i| i.node).collect::<Vec<NodeId>>();
        let mut root = Vec::new();
        if options.several {
            root.push("multiple".to_owned());
        }
        let groups = match p {
            Primitive::Combobox => self.grouped(list, &options),
            _ => None,
        };
        if groups.is_none() {
            let rows = self.rows(&options.all, 1);
            self.above
                .push_str(&format!("\nconst items = [\n{rows}]\n"));
            root.insert(0, "items={items}".to_owned());
        }
        let key = |i: &Part| i.key.clone().unwrap_or_default();
        if p == Primitive::Select {
            let chosen: Vec<String> = options.on.iter().map(key).collect();
            match &chosen[..] {
                [] => {}
                all if options.several => root.push(format!("defaultValue={{{}}}", strings(all))),
                all => root.push(prop("defaultValue", &all[0])),
            }
        } else {
            root.extend(self.typed(&options, groups.is_some()));
        }
        self.follow_choice(&nodes(&options.all), &nodes(&options.on), "data-selected");
        if let Some(groups) = groups {
            root.insert(0, "items={groups}".to_owned());
            self.write_groups(list, &options, &groups);
            return Ok(root);
        }
        let parent = |i: &Part| doc.node(i.node).parent;
        let around = parent(&options.all[0]).unwrap_or(list);
        let whole = elements(doc, around).len() == options.all.len()
            && options.all.iter().all(|i| parent(i) == Some(around));
        let mapped = whole && self.are_alike(&options);
        if p == Primitive::Combobox {
            // The list leaves out what does not match the words that are typed.
            if !mapped {
                self.gaps.push("the options of the list differ in more than their words: all are written like the first, with their words alone".into());
            }
            let around = if mapped { around } else { list };
            let item = self.template(&options, "item");
            let each = format!(
                "{{(item: (typeof items)[number]) => (\n{})}}\n",
                indented(&item, 1)
            );
            self.collection(list, around, &each);
            return Ok(root);
        }
        if mapped {
            let item = self.template(&options, "item.value");
            let each = format!("{{items.map((item) => (\n{}))}}\n", indented(&item, 1));
            self.over_children(around, &each);
            return Ok(root);
        }
        let parts = self.m.parts.iter();
        let mut parts: Vec<Part> = (parts.filter(|i| doc.is_ancestor(list, i.node)))
            .cloned()
            .collect();
        parts.sort_by_key(|i| std::cmp::Reverse(i.node));
        for part in &parts {
            let own = match part.part.as_str() {
                "Item" => vec![prop("value", part.key.as_deref().unwrap_or(""))],
                "Group" | "GroupLabel" => Vec::new(),
                _ => continue,
            };
            self.put(part.node, p, &part.part, &own);
        }
        Ok(root)
    }

    /// What a field that finds options holds at rest: the words of the chosen one, or others.
    fn typed(&self, options: &Options, grouped: bool) -> Option<String> {
        let doc = self.cx.doc;
        let input = self.plan.popups.first()?.trigger;
        let text = collapse_ws(doc.node(input).attr("value")?);
        let text = text.trim();
        let said = |i: &Part| doc.visible_text(i.node, 200) == text;
        let at = options.all.iter().position(said);
        match at.filter(|_| !grouped && !options.several) {
            _ if text.is_empty() => None,
            Some(at) => Some(format!("defaultValue={{items[{at}]}}")),
            None => Some(format!("defaultInputValue={}", attr_value(text))),
        }
    }

    /// The groups of a list whose options all stand in one, all built the same way: each with its
    /// heading and its options.
    fn grouped(&self, list: NodeId, options: &Options) -> Option<Vec<(NodeId, Vec<Part>)>> {
        let doc = self.cx.doc;
        let is_group = |n: NodeId| {
            let mut parts = self.m.parts.iter();
            parts.any(|p| p.part == "Group" && p.node == n)
        };
        let mut groups: Vec<(NodeId, Vec<Part>)> = Vec::new();
        for item in &options.all {
            let group = doc.node(item.node).parent.filter(|g| is_group(*g))?;
            match groups.last_mut() {
                Some((of, all)) if *of == group => all.push(item.clone()),
                _ => groups.push((group, vec![item.clone()])),
            }
        }
        let around = doc.node(groups.first()?.0).parent?;
        let all: Vec<NodeId> = groups.iter().map(|(g, _)| *g).collect();
        let whole =
            elements(doc, around) == all && (around == list || doc.is_ancestor(list, around));
        let same = |g: &NodeId| {
            let (first, own) = (elements(doc, all[0]), elements(doc, *g));
            let n = self.jsx.class_value(*g) == self.jsx.class_value(all[0]);
            n && self.heading(all[0]).is_some() == self.heading(*g).is_some()
                && first.len().min(1) == own.len().min(1)
        };
        let headed = |(g, items): &(NodeId, Vec<Part>)| {
            let extra = elements(doc, *g).len() - items.len();
            extra == usize::from(self.heading(*g).is_some())
        };
        let labels: BTreeSet<String> = groups.iter().map(|(g, _)| self.group_name(*g)).collect();
        (whole
            && labels.len() == groups.len()
            && !labels.contains("")
            && all.iter().all(same)
            && groups.iter().all(headed)
            && self.are_alike(options))
        .then_some(groups)
    }

    /// The element of a group that names it: the first in it, with nothing but a text.
    fn heading(&self, group: NodeId) -> Option<NodeId> {
        let doc = self.cx.doc;
        let first = doc.element_children(group).next()?;
        let mut parts = self.m.parts.iter();
        let is = parts.any(|p| p.part == "GroupLabel" && p.node == first);
        (is && words(doc, first).is_some()).then_some(first)
    }

    fn group_name(&self, group: NodeId) -> String {
        let doc = self.cx.doc;
        let heading = self.heading(group).map(|h| doc.visible_text(h, 200));
        let named = || doc.node(group).attr("aria-label").map(str::to_owned);
        heading.or_else(named).unwrap_or_default()
    }

    fn write_groups(&mut self, list: NodeId, options: &Options, groups: &[(NodeId, Vec<Part>)]) {
        let doc = self.cx.doc;
        let p = self.m.primitive;
        let rows = groups.iter().map(|(g, items)| {
            let label = ts_string(&self.group_name(*g));
            let rows = self.rows(items, 3);
            format!("  {{\n    label: {label},\n    items: [\n{rows}    ],\n  }},\n")
        });
        let rows: String = rows.collect();
        self.above
            .push_str(&format!("\nconst groups = [\n{rows}]\n"));
        // The group of the option that stands for all.
        let first = options.on.first().unwrap_or(&options.all[0]).node;
        let group = doc.node(first).parent.unwrap_or(list);
        let item = self.template(options, "item");
        let each = "(item: (typeof groups)[number]['items'][number])";
        let each = format!("{{{each} => (\n{})}}\n", indented(&item, 1));
        let collection = self.part("Collection");
        let collection = element(&collection, &[], Some(&indented(&each, 1)), 0);
        let mut inside = String::new();
        let mut own = vec![
            "key={group.label}".to_owned(),
            "items={group.items}".to_owned(),
        ];
        match self.heading(group) {
            Some(heading) => {
                let label = Some("  {group.label}\n");
                inside = self.written(heading, p, "GroupLabel", &[], label);
            }
            None => {
                own.push("aria-label={group.label}".to_owned());
                let slot = (group, "aria-label".to_owned());
                self.jsx.attr_slots.insert(slot, String::new());
            }
        }
        inside.push_str(&collection);
        let group_of = self.written(group, p, "Group", &own, Some(&indented(&inside, 1)));
        let around = doc.node(group).parent.unwrap_or(list);
        let each = "(group: (typeof groups)[number])";
        let each = format!("{{{each} => (\n{})}}\n", indented(&group_of, 1));
        self.collection(list, around, &each);
    }

    /// Let a function that writes one of the options stand for all that `around` holds.
    fn collection(&mut self, list: NodeId, around: NodeId, each: &str) {
        if around == list {
            self.over_children(list, each);
            return;
        }
        let collection = self.part("Collection");
        let each = element(&collection, &[], Some(&indented(each, 1)), 0);
        self.over_children(around, &each);
    }

    /// Let `markup` stand for everything an element holds.
    fn over_children(&mut self, node: NodeId, markup: &str) {
        let children = self.cx.doc.node(node).children.clone();
        let mut markup = Some(markup.to_owned());
        for child in children {
            match self.cx.doc.node(child).is_element() {
                true => self
                    .jsx
                    .overrides
                    .insert(child, markup.take().unwrap_or_default()),
                false => self.jsx.text_slots.insert(child, String::new()),
            };
        }
    }

    /// The text of a button that says which option is chosen.
    pub fn value(&mut self) {
        let doc = self.cx.doc;
        let mut parts = self.m.parts.iter();
        let said = parts.find(|p| p.part == "Value").map(|p| p.node);
        let mut own = Vec::new();
        let text = match said {
            Some(text) => text,
            // What it says while none is.
            None => {
                let Some(popup) = self.plan.popups.first() else {
                    return;
                };
                let one = words(doc, popup.trigger).filter(|run| run.len() == 1);
                let none = !self.m.props.contains_key("defaultValue");
                let Some(run) = one.filter(|_| none) else {
                    return;
                };
                let text = collapse_ws(doc.node(run[0]).text.as_deref().unwrap_or(""));
                own.push(format!("placeholder={}", attr_value(text.trim())));
                run[0]
            }
        };
        let around = doc.node(text).parent.filter(|p| {
            let alone = doc
                .node(*p)
                .children
                .iter()
                .all(|c| *c == text || doc.node(*c).text.as_deref().is_some_and(is_blank));
            alone && !self.cx.is_part(*p)
        });
        let p = self.m.primitive;
        match around {
            Some(around) => {
                let markup = self.written(around, p, "Value", &own, Some(""));
                self.jsx.overrides.insert(around, markup);
            }
            None => {
                let name = self.part("Value");
                let own: String = own.iter().map(|a| format!(" {a}")).collect();
                self.jsx.text_slots.insert(text, format!("<{name}{own} />"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_of_the_chosen_item_is_found() {
        let doc = Doc::from_html(
            r#"<body><ul><li id="a"><svg id="tick"></svg> Red</li><li id="b">Blue</li></ul>
            <ul><li id="c"><span id="slot"><svg id="dot"></svg></span><span>One</span></li><li id="d"><span id="empty"></span><span>Two</span></li></ul>
            <ul><li id="e"><b>New</b> Tea</li><li id="f">Milk</li></ul></body>"#,
        );
        let id = |name: &str| doc.by_id[name];
        let (shown, (parent, before)) = mark(&doc, id("a"), id("b")).unwrap();
        assert_eq!((shown, parent), (id("tick"), id("b")));
        assert_eq!(before, doc.node(id("b")).children.first().copied());
        let found = mark(&doc, id("c"), id("d"));
        assert_eq!(found, Some((id("dot"), (id("empty"), None))));
        // Words are no mark.
        assert_eq!(mark(&doc, id("e"), id("f")), None);
        assert_eq!(mark(&doc, id("b"), id("b")), None);
    }
}
