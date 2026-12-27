//! Where the components of a route are called.
//!
//! Components stand in each other, and one that stands for a few neighbours can have another
//! component among these: an element then has a call for each of them.
use crate::semantic::ir::NodeId;
use std::cmp::Reverse;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call {
    /// For how many neighbours the component stands.
    width: usize,
    /// The component.
    pub name: String,
    /// Its markup; empty for all but the first of the neighbours.
    pub markup: String,
}

#[derive(Debug, Default)]
pub(super) struct Calls(BTreeMap<NodeId, Vec<Call>>);

impl Calls {
    pub fn insert(&mut self, node: NodeId, width: usize, name: &str, markup: &str) {
        let all = self.0.entry(node).or_default();
        all.retain(|c| c.width != width);
        all.push(Call {
            width,
            name: name.to_owned(),
            markup: markup.to_owned(),
        });
        all.sort_by_key(|c| Reverse(c.width));
    }

    /// What the page has in place of a node.
    pub fn get(&self, node: NodeId) -> Option<&Call> {
        self.0.get(&node)?.first()
    }

    /// What a component that stands for `width` neighbours has in place of one of them.
    pub fn inside(&self, node: NodeId, width: usize) -> Option<&Call> {
        self.0.get(&node)?.iter().find(|c| c.width < width)
    }

    /// Does a component stand for this node alone?
    pub fn is_one(&self, node: NodeId) -> bool {
        let mut all = self.0.get(&node).into_iter().flatten();
        all.any(|c| c.width == 1)
    }

    /// Everything the page has a component for.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &Call)> {
        self.0
            .iter()
            .filter_map(|(n, all)| Some((*n, all.first()?)))
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Call> {
        self.0.values_mut().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_among_the_neighbours_of_another_keeps_its_call() {
        let mut calls = Calls::default();
        calls.insert(7, 1, "Menu", "<Menu />");
        calls.insert(6, 3, "Dialog", "<Dialog />");
        calls.insert(7, 3, "Dialog", "");
        assert_eq!(calls.get(7).map(|c| c.name.as_str()), Some("Dialog"));
        assert_eq!(calls.inside(7, 3).map(|c| c.name.as_str()), Some("Menu"));
        assert_eq!(calls.inside(7, 1), None);
        assert_eq!(calls.inside(6, 3), None);
        assert!(calls.is_one(7) && !calls.is_one(6) && !calls.is_one(5));
    }
}
