//! Closed panels out of sight by their own classes.
//!
//! Where a closed panel keeps its box in the capture (collapsed, transparent), the rebuilt control
//! leaves out the component library's `hidden`, which would take the box away. The closed look has
//! to hide the panel then. Mostly the author's rules do. Where they do not, because the page hides
//! the panel with `hidden="until-found"`, because only something around it clips it, or because
//! the capture shows it open and nothing tells how it looks closed, this module says what the
//! closed look declares on top: what hides the other closed panels of the control when they all
//! agree, else `display: none`.
//!
//! The state the capture shows stays right: a closed panel that is in sight there is left alone,
//! and so is a control whose open panel stands behind the box of a closed one.

use super::super::capture::Snapshot;
use super::super::cascade::Cascade;
use super::super::selector::Dom;
use super::layers::{Layer, layer_of};
use super::run::per_width;
use super::switches::{EditedDom, Holder, Overrides, Role, SwitchKind, SwitchPlan, clips, hides};
use std::collections::{BTreeMap, HashMap};

type Decls = Vec<(String, String)>;

/// What a panel's look declares on top while its switch is off, per width interval.
pub type Closed = HashMap<usize, (usize, Vec<Decls>)>;

#[derive(Default)]
pub struct Closing {
    pub closed: Closed,
    /// Panels in [`Closing::closed`], for the report.
    pub assumed: Vec<String>,
    /// Controls that keep their closed panels in the row: without them the open one would move.
    pub in_place: Vec<String>,
}

/// Properties that put an element elsewhere or cut it when they differ between two looks.
const PLACING: &[&str] = &[
    "transform",
    "translate",
    "scale",
    "top",
    "right",
    "bottom",
    "left",
    "width",
    "max-width",
    "height",
    "max-height",
    "grid-template-rows",
    "clip",
    "clip-path",
];

/// The declarations of a look that take its element out of sight, with those they need for it.
fn hiding(look: &Layer) -> Decls {
    let decls = || look.decls.iter().map(|(p, v)| (p.clone(), v.clone()));
    let cut = decls()
        .any(|(p, v)| p.starts_with("overflow") && (v.contains("hidden") || v.contains("clip")));
    let mut out: Decls = decls()
        .filter(|(p, v)| {
            clips(p, v) || hides(p, v) && (cut || !(p.contains("height") || p.contains("size")))
        })
        .collect();
    if !out.is_empty() {
        let needs = ["overflow", "overflow-x", "overflow-y", "pointer-events"];
        out.extend(decls().filter(|(p, _)| needs.contains(&p.as_str())));
    }
    out
}

/// A height of 0 does not hide what has a padding.
fn padded(look: &Layer) -> bool {
    ["padding-top", "padding-bottom", "min-height"]
        .iter()
        .filter_map(|p| look.decls.get(*p))
        .any(|v| !hides("height", v))
}

type Rect = [f64; 4];

fn overlap(a: Rect, b: Rect, axis: usize) -> f64 {
    (a[axis] + a[axis + 2]).min(b[axis] + b[axis + 2]) - a[axis].max(b[axis])
}

struct Capture<'a> {
    snap: &'a Snapshot,
    cascades: &'a [Cascade],
    rep_of: &'a [usize],
    plan: &'a SwitchPlan,
    edited: &'a HashMap<Vec<usize>, Overrides>,
}

impl Capture<'_> {
    fn style(&self, node: usize, prop: &str) -> &str {
        let of = self.snap.computed(node).and_then(|c| c.get(prop));
        of.map_or("", String::as_str)
    }

    fn bounds(&self, node: usize) -> Option<Rect> {
        self.snap.element(node)?.bounds
    }

    fn until_found(&self, node: usize) -> bool {
        let value = self.snap.attr(node, "hidden");
        value.is_some_and(|v| v.eq_ignore_ascii_case("until-found"))
    }

    fn above(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.snap.parent(node), |&p| self.snap.parent(p))
    }

    /// Is a part of the element's box inside everything that clips it?
    fn unclipped(&self, node: usize) -> bool {
        let Some(own) = self.bounds(node) else {
            return false;
        };
        let mut left = [own[0].max(0.0), own[1].max(0.0), own[2], own[3]];
        left[2] -= left[0] - own[0];
        left[3] -= left[1] - own[1];
        let mut position = self.style(node, "position");
        for a in self.above(node) {
            // An absolute box is clipped from its containing block on, a fixed one by nothing.
            match position {
                "fixed" => break,
                "absolute" if self.style(a, "position") == "static" => continue,
                _ => position = self.style(a, "position"),
            }
            for (axis, prop) in ["overflow-x", "overflow-y"].into_iter().enumerate() {
                if matches!(self.style(a, prop), "" | "visible") {
                    continue;
                }
                let around = self.bounds(a).unwrap_or_default();
                let size = overlap(left, around, axis);
                left[axis] = left[axis].max(around[axis]);
                left[axis + 2] = size;
            }
        }
        left[2] > 0.5 && left[3] > 0.5
    }

    /// The layers of an element per width with one switch on or off and the others at rest.
    fn look(&self, node: usize, switch: usize, on: bool) -> Vec<Layer> {
        let looks = self.plan.looks(node);
        let of = looks.iter().find(|(_, set)| set.contains(&switch) == on);
        let Some(overrides) = of.and_then(|(_, set)| self.edited.get(set)) else {
            return vec![Layer::default(); self.rep_of.len()];
        };
        let dom = EditedDom {
            inner: self.snap,
            overrides,
        };
        per_width(self.rep_of, self.cascades, |_, c| {
            layer_of(c, &dom, node, self.snap.computed(node))
        })
    }

    /// Per width: what hides the panel while its switch is off. `None` = nothing does; nothing in
    /// the list = a wrapper does, the item, or the only element inside it.
    fn hidden(&self, switch: usize, panel: usize, by_attribute: bool) -> Vec<Option<Decls>> {
        let mut out: Vec<Option<Decls>> = (self.look(panel, switch, false).iter())
            .map(|l| Some(hiding(l)).filter(|d| !d.is_empty()))
            .collect();
        let of = |n: &usize| self.plan.gates(*n).iter().any(|g| g.switch == switch);
        let shows = |n: &usize| {
            let at = self.plan.shown_by.get(n);
            at.is_some_and(|&at| self.plan.gates(*n)[at].switch == switch)
        };
        let below = std::iter::successors(Some(panel), |&n| match self.snap.element_children(n) {
            [child] if shows(child) => Some(*child),
            _ => None,
        });
        for n in below.chain(self.above(panel).take_while(of)) {
            if out.iter().all(Option::is_some) {
                break;
            }
            let (off, on) = (self.look(n, switch, false), self.look(n, switch, true));
            for (i, hidden) in out.iter_mut().enumerate() {
                // The page hides its panels with an attribute: a second place is only a place.
                let moves = !by_attribute
                    && (PLACING.iter()).any(|p| off[i].decls.get(*p) != on[i].decls.get(*p));
                if hidden.is_none() && (moves || shows(&n) && !hiding(&off[i]).is_empty()) {
                    *hidden = Some(Vec::new());
                }
            }
        }
        out
    }

    /// Is a closed panel in sight in the capture, not under the open one and not clipped? Where
    /// even the controls are clipped (in a closed menu) the capture cannot tell: it counts as seen.
    fn in_sight(&self, panel: usize, open: &[usize], controls: &[usize]) -> bool {
        if self.until_found(panel) || self.style(panel, "content-visibility") == "hidden" {
            return false;
        }
        let Some(own) = self.bounds(panel) else {
            return false;
        };
        let stacked = open.iter().filter_map(|o| self.bounds(*o)).any(|o| {
            (0..2).all(|axis| overlap(own, o, axis) * 2.0 > own[axis + 2].min(o[axis + 2]))
        });
        !stacked && (self.unclipped(panel) || !controls.iter().any(|c| self.unclipped(*c)))
    }

    /// Does a closed panel take up room in one row or column with the open one?
    fn beside(&self, closed: usize, open: usize) -> bool {
        let (Some(a), Some(b)) = (self.bounds(closed), self.bounds(open)) else {
            return false;
        };
        let common = |a: &usize| self.above(open).any(|o| o == *a);
        let mut own = std::iter::once(closed).chain(self.above(closed).take_while(|a| !common(a)));
        let shared = [0, 1].map(|axis| overlap(a, b, axis) > 0.5);
        shared[0] != shared[1]
            && !own.any(|n| matches!(self.style(n, "position"), "absolute" | "fixed"))
    }

    fn control(&self, members: &[usize], at_capture: usize, out: &mut Closing) {
        let switches = &self.plan.switches;
        let panels = |on: bool| -> Vec<(usize, usize, &Holder)> {
            (members.iter().filter(|&&s| switches[s].on == on))
                .flat_map(|&s| {
                    let holders = switches[s].holders.iter();
                    let panels = holders.filter(|h| h.role == Role::Content);
                    panels.enumerate().map(move |(k, h)| (s, k, h))
                })
                .collect()
        };
        let (open, closed) = (panels(true), panels(false));
        let boxed = |n: usize| !matches!(self.style(n, "display"), "" | "none");
        if !closed.iter().any(|(.., h)| boxed(h.node)) {
            return;
        }
        // What opens keeps `hidden="until-found"`: the component library writes it itself.
        let by_attribute = closed.iter().any(|(.., h)| self.until_found(h.node));
        let opens = |s: usize, h: &Holder| switches[s].kind == SwitchKind::Open && !h.portal;
        if by_attribute && closed.iter().any(|(s, _, h)| opens(*s, h)) {
            return;
        }
        let shown: Vec<usize> = open.iter().map(|(.., h)| h.node).collect();
        let controls: Vec<usize> = (members.iter())
            .flat_map(|&s| &switches[s].holders)
            .filter(|h| h.role == Role::Control)
            .map(|h| h.node)
            .collect();
        // What hides each closed panel per width, and those that need something for it.
        let hidden: Vec<Vec<Option<Decls>>> = (closed.iter())
            .map(|(s, _, h)| self.hidden(*s, h.node, by_attribute))
            .collect();
        let needs: Vec<bool> = (closed.iter().zip(&hidden))
            .map(|((.., h), hidden)| {
                hidden[at_capture].is_none() && !self.in_sight(h.node, &shown, &controls)
            })
            .collect();
        let rooms: Vec<(usize, usize)> = (closed.iter().zip(&needs))
            .filter(|(_, needs)| **needs)
            .flat_map(|((.., h), _)| shown.iter().map(|o| (h.node, *o)))
            .filter(|(closed, open)| self.beside(*closed, *open))
            .collect();
        let mut gone = ("display".to_string(), "none".to_string());
        if by_attribute && !rooms.is_empty() {
            // What the attribute does: the room stays.
            gone = ("content-visibility".to_string(), "hidden".to_string());
        } else if rooms.iter().any(|(closed, open)| closed < open) {
            // The open panel would move up.
            out.in_place.push(switches[members[0]].label.clone());
            return;
        }
        let mut close = |switch: usize, panel: usize, decls: Vec<Decls>| {
            if decls.iter().any(|d| !d.is_empty()) {
                let label = &switches[switch].label;
                out.assumed.push(format!("{label} (node {panel})"));
                out.closed.insert(panel, (switch, decls));
            }
        };
        for (((s, _, h), hidden), needs) in closed.iter().zip(&hidden).zip(&needs) {
            if *needs {
                let missing = |own: &Option<Decls>| match own {
                    None => vec![gone.clone()],
                    Some(_) => Vec::new(),
                };
                close(*s, h.node, hidden.iter().map(missing).collect());
            }
        }
        for (s, k, h) in open {
            let own = self.hidden(s, h.node, by_attribute);
            let look = self.look(h.node, s, false);
            let others: Vec<usize> = (0..closed.len()).filter(|&c| closed[c].1 == k).collect();
            let decls = (0..own.len()).map(|i| {
                // Out of sight already, or a width at which closed panels are meant to be seen.
                if own[i].is_some()
                    || others.is_empty()
                    || others.iter().any(|&c| hidden[c][i].is_none() && !needs[c])
                {
                    return Vec::new();
                }
                let first = hidden[others[0]][i].as_ref();
                let same = others.iter().all(|&c| hidden[c][i].as_ref() == first);
                let shared = first.filter(|d| same && !d.is_empty()).filter(|d| {
                    let sized = |p: &str| p.contains("height") || p.contains("size");
                    let whole = d
                        .iter()
                        .any(|(p, v)| hides(p, v) && !sized(p) || clips(p, v));
                    whole || !padded(&look[i])
                });
                shared.cloned().unwrap_or_else(|| vec![gone.clone()])
            });
            close(s, h.node, decls.collect());
        }
    }
}

impl Closing {
    /// `at_capture`: the width interval of the capture.
    pub fn new(
        snap: &Snapshot,
        (cascades, rep_of): (&[Cascade], &[usize]),
        at_capture: usize,
        plan: &SwitchPlan,
        edited: &HashMap<Vec<usize>, Overrides>,
    ) -> Closing {
        let capture = Capture {
            snap,
            cascades,
            rep_of,
            plan,
            edited,
        };
        let mut controls: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, s) in plan.switches.iter().enumerate() {
            controls.entry(s.control).or_default().push(i);
        }
        let mut out = Closing::default();
        for members in controls.values() {
            capture.control(members, at_capture, &mut out);
        }
        out
    }
}
