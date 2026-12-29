//! Which element of one viewport's snapshot is which element of another's.
//!
//! The captures of one page at several viewport widths share most of their DOM, but scripts add,
//! remove and re-class elements per width (`home-engines--compact` at 375, not at 1440). Elements
//! are paired only when their tag, identity attributes and *normalized* classes (modifier
//! suffixes and state-like classes stripped) are equal and they sit in the same place of the
//! aligned parent: a wrong pair would give an element another element's styles, and the check
//! compares against the paired element, so it could not notice.

use super::super::capture::Snapshot;
use super::super::selector::Dom;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A class that says what the element is, not what state or variant it is in.
fn stable_class(c: &str) -> Option<String> {
    let base = c.split("--").next().unwrap_or(c);
    let lower = base.to_ascii_lowercase();
    if base.is_empty()
        || lower.starts_with("is-")
        || lower.starts_with("has-")
        || lower.starts_with("js-")
        || matches!(
            lower.as_str(),
            "active" | "open" | "closed" | "visible" | "hidden" | "show" | "hide" | "loaded"
        )
    {
        return None;
    }
    Some(base.to_string())
}

/// The elements of a snapshot, however it is stored.
pub trait Tree {
    fn root(&self) -> Option<usize>;
    /// The elements in an element.
    fn below(&self, node: usize) -> Vec<usize>;
    fn tag_of(&self, node: usize) -> &str;
    fn attributes(&self, node: usize) -> Vec<(&str, &str)>;
    /// A number for all the text in an element; 0 if there is none.
    fn said(&self, node: usize) -> u64;
}

/// The number of one piece of text; those of an element are the sum of its pieces.
pub fn number_of(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    match text.trim() {
        "" => return 0,
        text => text.hash(&mut hasher),
    }
    hasher.finish()
}

impl Tree for Snapshot {
    fn root(&self) -> Option<usize> {
        self.elements().find(|&n| self.parent(n).is_none())
    }
    fn below(&self, node: usize) -> Vec<usize> {
        self.element_children(node).to_vec()
    }
    fn tag_of(&self, node: usize) -> &str {
        self.tag(node)
    }
    fn attributes(&self, node: usize) -> Vec<(&str, &str)> {
        let all = self.element(node).map(|e| e.attributes.iter());
        let all = all.into_iter().flatten();
        all.map(|(n, v)| (n.as_str(), v.as_str())).collect()
    }
    fn said(&self, node: usize) -> u64 {
        self.said[node]
    }
}

/// An element among its siblings.
struct Sibling {
    node: usize,
    /// Its tag and its classes: what it is, whatever it shows.
    kind: String,
    /// What must match for two elements to be the same one.
    key: String,
    tag: String,
    classes: BTreeSet<String>,
    /// What it is called and leads to.
    identity: String,
    /// See [`Tree::said`].
    said: u64,
    /// All that tells it from others of one key: variants, what scripts know it by, its text.
    marks: BTreeSet<String>,
}

fn siblings(tree: &dyn Tree, parent: usize) -> Vec<Sibling> {
    let one = |node: usize| {
        let attributes = tree.attributes(node);
        let attr = |name: &str| {
            let own = attributes.iter().find(|(n, _)| *n == name);
            own.map_or("", |(_, v)| *v)
        };
        let classes: Vec<&str> = attr("class").split_ascii_whitespace().collect();
        let stable: BTreeSet<String> = classes.iter().filter_map(|c| stable_class(c)).collect();
        let names: Vec<&str> = stable.iter().map(String::as_str).collect();
        let kind = format!("{}|{}", tree.tag_of(node), names.join("."));
        let mut identity = String::new();
        for name in ["id", "role", "href", "src", "type", "name", "for", "alt"] {
            identity.push('|');
            identity.push_str(attr(name));
        }
        let data = attributes.iter().filter(|(n, _)| n.starts_with("data-"));
        let marks = (classes.iter().map(|c| (*c).to_owned()))
            .chain(data.map(|(n, v)| format!("{n}={v}")))
            .chain((tree.said(node) != 0).then(|| format!("text={}", tree.said(node))))
            .collect();
        Sibling {
            node,
            key: format!("{kind}{identity}"),
            kind,
            tag: tree.tag_of(node).to_owned(),
            classes: stable,
            identity,
            said: tree.said(node),
            marks,
        }
    };
    tree.below(parent).into_iter().map(one).collect()
}

impl Sibling {
    /// How much an element is like one whose classes differ, 0 if they are not the same: a script
    /// says with a class how wide the window is or what was scrolled to. They say the same, or
    /// have most classes in common. A page has one `<body>`.
    fn likeness(&self, other: &Sibling) -> usize {
        if self.tag != other.tag || self.identity != other.identity {
            return 0;
        }
        let same = self.classes.intersection(&other.classes).count();
        let all = self.classes.union(&other.classes).count();
        let says = self.said != 0 && self.said == other.said;
        let is_same = says || 2 * same >= all || self.tag == "body";
        usize::from(is_same) * (1 + usize::from(says) * 1000 + 100 * same / all.max(1))
    }
}

/// Which elements of two snapshots are the same.
#[derive(Default)]
pub struct Aligned {
    /// Of `a`, which ones they are of `b`.
    pub pairs: HashMap<usize, usize>,
    /// What `b` does not have: of the children of one element that are of one kind, those that
    /// `a` has more than `b`.
    pub gone: BTreeSet<usize>,
}

/// Pair the elements of `b` with those of `a`. Children of paired parents are matched in their
/// order, as many as possible, and of equal ones those that say most of the same. `sure`: where `b`
/// has more equal siblings than `a` (a list item added), order cannot tell them apart, so they stay
/// unpaired.
pub fn align(a: &dyn Tree, b: &dyn Tree, sure: bool) -> Aligned {
    let mut out = Aligned::default();
    let (Some(ra), Some(rb)) = (a.root(), b.root()) else {
        return out;
    };
    if a.tag_of(ra) != b.tag_of(rb) {
        return out;
    }
    let mut stack = vec![(ra, rb)];
    while let Some((x, y)) = stack.pop() {
        out.pairs.insert(x, y);
        let (ca, cb) = (siblings(a, x), siblings(b, y));
        let count = |all: &[Sibling], key: &str| all.iter().filter(|s| s.key == key).count();
        let mut paired = vec![false; ca.len()];
        let mut pairs = common(&ca, &cb);
        by_what_they_say(&mut pairs, &ca, &cb);
        let mut taken: Vec<bool> = cb.iter().map(|_| false).collect();
        for (i, j) in pairs {
            if !sure || count(&ca, &ca[i].key) >= count(&cb, &cb[j].key) {
                stack.push((ca[i].node, cb[j].node));
                paired[i] = true;
                taken[j] = true;
            }
        }
        // Then those that only differ in their classes, or that their text tells from the others.
        let free =
            |marked: &[bool]| -> Vec<usize> { (0..marked.len()).filter(|i| !marked[*i]).collect() };
        // Of long lists that have nothing in common, nobody can say.
        let few = free(&paired).len() * free(&taken).len() <= 10_000;
        for i in free(&paired).into_iter().filter(|_| few) {
            let like = |j: &usize| {
                let (a, b) = (&ca[i], &cb[*j]);
                let is_told = a.key != b.key || (a.said != 0 && a.said == b.said);
                usize::from(is_told) * a.likeness(b)
            };
            let best = free(&taken).into_iter().rev().filter(|j| like(j) > 0);
            let Some(j) = best.max_by_key(like) else {
                continue;
            };
            let as_much = |n: &usize| *n == like(&j);
            let here = free(&paired).into_iter();
            let here = here.filter(|i| as_much(&ca[*i].likeness(&cb[j])));
            let there = free(&taken).iter().filter(|j| as_much(&like(j))).count();
            if !sure || here.count() >= there {
                stack.push((ca[i].node, cb[j].node));
                paired[i] = true;
                taken[j] = true;
            }
        }
        let count = |all: &[Sibling], left: &[usize], kind: &str| {
            left.iter().filter(|i| all[**i].kind == kind).count()
        };
        let (left, new) = (free(&paired), free(&taken));
        let mut more: BTreeMap<&str, usize> = BTreeMap::new();
        for s in left.iter().map(|i| &ca[*i]) {
            let than = count(&cb, &new, &s.kind);
            more.insert(&s.kind, count(&ca, &left, &s.kind).saturating_sub(than));
        }
        for i in left.into_iter().rev() {
            // What might be there under other classes is better shown than lost.
            if new.iter().any(|j| ca[i].likeness(&cb[*j]) > 0) {
                continue;
            }
            if let Some(left) = more.get_mut(ca[i].kind.as_str()).filter(|n| **n > 0) {
                *left -= 1;
                out.gone.insert(ca[i].node);
            }
        }
    }
    out
}

/// Of equal elements, the one that says the same is the one, though it stands somewhere else: a
/// diagram has its labels in another order when it is small.
fn by_what_they_say(pairs: &mut [(usize, usize)], a: &[Sibling], b: &[Sibling]) {
    let mut free: BTreeSet<usize> = (0..a.len()).collect();
    pairs.iter().for_each(|(i, _)| {
        free.remove(i);
    });
    for (i, j) in pairs {
        let own = &b[*j];
        if own.said == 0 || a[*i].said == own.said {
            continue;
        }
        let says = |s: &Sibling| s.key == own.key && s.said == own.said;
        let mut same = free.iter().copied().filter(|k| says(&a[*k]));
        if let (Some(k), None) = (same.next(), same.next())
            && b.iter().filter(|s| says(s)).count() == 1
        {
            free.remove(&k);
            free.insert(*i);
            *i = k;
        }
    }
}

/// The longest common subsequence by key, as pairs of places; among those of one length, the one
/// whose elements share most marks.
fn common(a: &[Sibling], b: &[Sibling]) -> Vec<(usize, usize)> {
    const PAIR: u32 = 1000;
    let (n, m) = (a.len(), b.len());
    // Siblings beyond this many make the quadratic table not worth it: pair by position only
    // while the keys agree.
    if n * m > 4_000_000 {
        return (0..n.min(m))
            .filter(|&i| a[i].key == b[i].key)
            .map(|i| (i, i))
            .collect();
    }
    // All marks of all pairs together are worth less than one more pair.
    let most = PAIR / (n.min(m) as u32 + 1);
    let worth = |i: usize, j: usize| -> Option<u32> {
        let (x, y) = (&a[i], &b[j]);
        (x.key == y.key).then(|| {
            let all = x.marks.union(&y.marks).count().max(1);
            let same = x.marks.intersection(&y.marks).count();
            PAIR + most * same as u32 / all as u32
        })
    };
    let mut table = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let both = worth(i, j).map_or(0, |w| w + table[i + 1][j + 1]);
            table[i][j] = both.max(table[i + 1][j]).max(table[i][j + 1]);
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if worth(i, j).is_some_and(|w| w + table[i + 1][j + 1] == table[i][j]) {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of elements, each `tag.class: text`, in one parent.
    struct List<'a>(&'a [&'a str]);

    impl Tree for List<'_> {
        fn root(&self) -> Option<usize> {
            Some(0)
        }
        fn below(&self, node: usize) -> Vec<usize> {
            match node {
                0 => (1..=self.0.len()).collect(),
                _ => Vec::new(),
            }
        }
        fn tag_of(&self, node: usize) -> &str {
            match node {
                0 => "ul",
                _ => self.0[node - 1].split('.').next().unwrap_or_default(),
            }
        }
        fn attributes(&self, node: usize) -> Vec<(&str, &str)> {
            match node {
                0 => Vec::new(),
                _ => {
                    let class = self.0[node - 1].split_once('.').map_or("", |p| p.1);
                    vec![("class", class.split(':').next().unwrap_or_default())]
                }
            }
        }
        fn said(&self, node: usize) -> u64 {
            let own = node.checked_sub(1).map(|n| self.0[n]);
            number_of(own.and_then(|s| s.split_once(':')).map_or("", |p| p.1))
        }
    }

    fn of(a: &[&str], b: &[&str], sure: bool) -> (Vec<(usize, usize)>, Vec<usize>) {
        let found = align(&List(a), &List(b), sure);
        let mut pairs: Vec<_> = found.pairs.into_iter().filter(|p| p.0 > 0).collect();
        pairs.sort_unstable();
        (pairs, found.gone.into_iter().collect())
    }

    #[test]
    fn equal_children_are_paired_in_order() {
        let (pairs, gone) = of(&["a", "b", "i", "p"], &["em", "a", "i", "p", "u"], true);
        assert_eq!(pairs, [(1, 2), (3, 3), (4, 4)]);
        assert_eq!(gone, [2]);
        assert_eq!(of(&[], &["a"], true), (Vec::new(), Vec::new()));
    }

    #[test]
    fn of_equal_children_the_ones_that_say_the_same_are_paired() {
        let wide = [
            "li.card card--from card--wide",
            "li.card card--brand",
            "li.card card--brand",
            "li.card card--result",
            "li.card card--result",
            "li.card card--answer",
        ];
        let small = [
            "li.card card--from",
            "li.card card--brand",
            "li.card card--result",
            "li.card card--answer",
        ];
        let (pairs, gone) = of(&wide, &small, true);
        assert_eq!(pairs, [(1, 1), (2, 2), (4, 3), (6, 4)]);
        assert_eq!(gone, [3, 5]);
        // The other way round some of them are new, and nobody can say which.
        assert!(of(&small, &wide, true).0.is_empty());
        let (pairs, gone) = of(&small, &wide, false);
        assert_eq!(pairs, [(1, 1), (2, 2), (3, 4), (4, 6)]);
        assert!(gone.is_empty());
        let (all, two) = (["p.a: A", "p.a: B", "p.a: C"], ["p.a: B", "p.a: D"]);
        assert_eq!(of(&all, &two, true).0, [(2, 1), (3, 2)]);
    }

    #[test]
    fn what_says_the_same_in_another_order_is_the_same() {
        let wide = ["p.a: A", "p.a: B", "p.a: C", "p.a: D"];
        let (pairs, gone) = of(&wide, &["p.a: A", "p.a: C", "p.a: B"], true);
        assert_eq!(pairs, [(1, 1), (2, 3), (3, 2)]);
        assert_eq!(gone, [4]);
        let twice = ["p.a: A", "p.a: B", "p.a: B", "p.a: C", "p.a: D"];
        let (pairs, _) = of(&twice, &["p.a: A", "p.a: C", "p.a: B"], true);
        assert_eq!(pairs, [(1, 1), (3, 3), (4, 2)]);
    }

    #[test]
    fn an_element_with_other_classes_is_still_there() {
        let wide = [
            "p.card in: A",
            "p.card in: B",
            "p.card: C",
            "div.inline: Next",
            "nav.wide: X",
        ];
        let small = [
            "p.card: A",
            "p.card: B",
            "p.card: C",
            "div.stacked: Next",
            "nav.small: Y",
        ];
        let (pairs, gone) = of(&wide, &small, true);
        assert_eq!(pairs, [(1, 1), (2, 2), (3, 3), (4, 4)]);
        // The one that says something else is another one.
        assert_eq!(gone, [5]);
    }

    #[test]
    fn modifier_and_state_classes_do_not_make_elements_different() {
        assert_eq!(stable_class("card--compact").as_deref(), Some("card"));
        assert_eq!(stable_class("is-open"), None);
        assert_eq!(stable_class("js-toggle"), None);
        assert_eq!(stable_class("hero__title").as_deref(), Some("hero__title"));
    }
}
