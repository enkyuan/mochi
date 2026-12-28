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
        let stable: Vec<String> = stable.into_iter().collect();
        let kind = format!("{}|{}", tree.tag_of(node), stable.join("."));
        let mut key = kind.clone();
        for name in ["id", "role", "href", "src", "type", "name", "for", "alt"] {
            key.push('|');
            key.push_str(attr(name));
        }
        let data = attributes.iter().filter(|(n, _)| n.starts_with("data-"));
        let marks = (classes.iter().map(|c| (*c).to_owned()))
            .chain(data.map(|(n, v)| format!("{n}={v}")))
            .chain((tree.said(node) != 0).then(|| format!("text={}", tree.said(node))))
            .collect();
        Sibling {
            node,
            kind,
            key,
            marks,
        }
    };
    tree.below(parent).into_iter().map(one).collect()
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
        for (i, j) in common(&ca, &cb) {
            if !sure || count(&ca, &ca[i].key) >= count(&cb, &cb[j].key) {
                stack.push((ca[i].node, cb[j].node));
                paired[i] = true;
            }
        }
        let count = |all: &[Sibling], kind: &str| all.iter().filter(|s| s.kind == kind).count();
        let mut more: BTreeMap<&str, usize> = BTreeMap::new();
        for s in &ca {
            let than = count(&cb, &s.kind);
            more.insert(&s.kind, count(&ca, &s.kind).saturating_sub(than));
        }
        for i in (0..ca.len()).rev().filter(|i| !paired[*i]) {
            if let Some(left) = more.get_mut(ca[i].kind.as_str()).filter(|n| **n > 0) {
                *left -= 1;
                out.gone.insert(ca[i].node);
            }
        }
    }
    out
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
    fn modifier_and_state_classes_do_not_make_elements_different() {
        assert_eq!(stable_class("card--compact").as_deref(), Some("card"));
        assert_eq!(stable_class("is-open"), None);
        assert_eq!(stable_class("js-toggle"), None);
        assert_eq!(stable_class("hero__title").as_deref(), Some("hero__title"));
    }
}
