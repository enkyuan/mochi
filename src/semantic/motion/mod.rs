//! What scrolling a page does, as code: `src/evidence/motion.rs` says what was seen at every size,
//! this says it as few named motions that the elements of the page have, and as drawings for its
//! canvases. `motion.ts` and `drawing.ts` play them.
mod course;
mod scenes;
pub mod shapes;
mod value;
mod write;

use self::course::{Back, Change, Course};
use self::scenes::{Place, Scene, Seen, scenes_of};
use self::shapes::Shaped;
use self::value::Value;
use crate::evidence::{self, Capture, Content, Node, motion::Motion};
use crate::semantic::ir::{Doc, NodeId};
use crate::semantic::tokens::styles::align::{Tree, align, number_of};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub use write::{Written, write};

/// How far apart two places may be, as a share of the window, to be the same one: a page is
/// looked at every 50 pixels.
const NEAR: f64 = 0.05;
/// The same where the places are known better.
const EXACT: f64 = 0.005;

/// The look of an element: the value of each property.
type Look = BTreeMap<String, String>;

/// What a motion does at one size. Places as `progressIn` in `scroll.ts` counts them.
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    /// The look before anything, if the element does not have it anyway.
    pub from: Look,
    pub to: Look,
    pub course: Way,
    pub back: Option<Back>,
    pub once: bool,
    /// The look stays an animation, as on the original.
    pub holds: bool,
    /// Before it begins, the look is up to the steps that another motion takes.
    pub goes_on: bool,
    /// Several elements say where it is, see [`measure_together`].
    pub is_exact: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    Steps(Vec<(f64, Look)>),
    /// How much of the way from the one look to the other is done.
    Shares(Vec<(f64, f64)>),
    Looks(Vec<(f64, Look)>),
}

/// A motion of one element.
#[derive(Debug, Clone)]
pub struct Moves {
    pub page: usize,
    pub node: NodeId,
    /// What places are measured from.
    pub scene: Scene,
    /// By the width of the window; one for all of them where they agree.
    pub plays: Vec<(u32, Option<Play>)>,
    pub delay: u32,
    pub duration: u32,
}

pub struct Drawn {
    pub page: usize,
    pub node: NodeId,
    pub scene: Option<NodeId>,
    /// The width of the window, where the scene stands in it, and what was seen.
    pub sizes: Vec<(u32, Place, evidence::motion::Canvas)>,
}

/// A drawing that goes on moving.
pub struct Moving {
    pub page: usize,
    pub node: NodeId,
    pub scene: Option<NodeId>,
    /// The width of the window, where the scene stands in it, and what was seen.
    pub sizes: Vec<(u32, Place, evidence::motion::Moving)>,
}

/// By the width of the window, the files of a `<source>` that is only there.
type Files = Vec<(u32, Option<String>)>;

/// What was seen of one page.
#[derive(Default)]
pub struct Found {
    pub moves: Vec<Moves>,
    pub drawn: Vec<Drawn>,
    pub moving: Vec<Moving>,
    /// The sizes that the page was scrolled at.
    pub widths: Vec<u32>,
    pub shaped: Vec<Shaped>,
    /// Pictures that show another file at another size, with that size.
    pub pictures: Vec<(NodeId, Files)>,
    /// Was it scrolled at all?
    pub scrolled: bool,
    pub gaps: Vec<String>,
}

/// The elements of a snapshot, with those in each and what each says.
struct Elements<'a>(&'a [Node], Vec<Vec<usize>>, Vec<u64>);

impl Tree for Elements<'_> {
    fn root(&self) -> Option<usize> {
        (!self.0.is_empty()).then_some(0)
    }
    fn below(&self, node: usize) -> Vec<usize> {
        self.1[node].clone()
    }
    fn tag_of(&self, node: usize) -> &str {
        match &self.0[node].content {
            Content::Element { tag, .. } => tag,
            Content::Text { .. } => "",
        }
    }
    fn attributes(&self, node: usize) -> Vec<(&str, &str)> {
        match &self.0[node].content {
            Content::Element { attributes, .. } => {
                let all = attributes.iter();
                all.map(|a| (a.name.as_str(), a.value.as_str())).collect()
            }
            Content::Text { .. } => Vec::new(),
        }
    }
    fn said(&self, node: usize) -> u64 {
        self.2[node]
    }
}

/// Which element of the snapshot `b` every node of `a` is.
fn same(a: &[Node], b: &[Node]) -> Vec<Option<usize>> {
    let elements = |nodes| {
        let mut below = vec![Vec::new(); <[Node]>::len(nodes)];
        for (i, node) in nodes.iter().enumerate() {
            if let (Content::Element { .. }, Some(parent)) = (&node.content, node.parent) {
                below[parent].push(i);
            }
        }
        let mut said = vec![0u64; nodes.len()];
        for (i, node) in nodes.iter().enumerate().rev() {
            if let Content::Text { value, .. } = &node.content {
                said[i] = number_of(value);
            }
            if let Some(parent) = node.parent {
                said[parent] = said[parent].wrapping_add(said[i]);
            }
        }
        Elements(nodes, below, said)
    };
    // Elements that this page has more of than the other are compared as well.
    let pairs = align(&elements(b), &elements(a), false).pairs;
    let mut out = vec![None; a.len()];
    for (there, here) in pairs {
        out[here] = Some(there);
    }
    out
}

/// Properties that keep the value the capture has: each element has one of its own.
fn is_own(property: &str) -> bool {
    property.starts_with("--")
        || matches!(
            property,
            "stroke-dasharray" | "stroke-dashoffset" | "d" | "cx" | "cy" | "r"
        )
}

/// What scrolling a page did, by the elements of the snapshot `primary` that it is built from.
/// `sizes`: its snapshots at every size.
pub fn find(
    root: &Path,
    page: usize,
    doc: &Doc,
    primary: (&str, &Capture),
    sizes: &[String],
) -> Result<Found> {
    let mut found = Found::default();
    let mut seen: Vec<(u32, Seen)> = Vec::new();
    let mut canvases: BTreeMap<NodeId, Vec<(u32, evidence::motion::Canvas)>> = BTreeMap::new();
    let mut moving: BTreeMap<NodeId, Vec<(u32, evidence::motion::Moving)>> = BTreeMap::new();
    let mut changes: Changes = BTreeMap::new();
    let mut shaped: BTreeMap<NodeId, BTreeMap<_, _>> = BTreeMap::new();
    let mut pictures: BTreeMap<NodeId, BTreeMap<u32, String>> = BTreeMap::new();
    let mut widths = Vec::new();
    let mut lost = 0;
    for snapshot in sizes {
        let own;
        let capture = if snapshot == primary.0 {
            primary.1
        } else {
            own = evidence::load(root, Path::new(snapshot))?;
            &own
        };
        let width = capture.viewport.width;
        let to: Vec<Option<usize>> = match snapshot == primary.0 {
            true => (0..capture.nodes.len()).map(Some).collect(),
            false => same(&capture.nodes, &primary.1.nodes),
        };
        widths.push(width);
        for (node, shapes) in shapes::compare(doc, primary.1, capture, &to) {
            shaped.entry(node).or_default().insert(width, shapes);
        }
        for (node, files) in shapes::pictures(primary.1, capture, &to) {
            pictures.entry(node).or_default().insert(width, files);
        }
        let Some(motion) = Motion::load(root, Path::new(snapshot), capture)? else {
            continue;
        };
        found.scrolled = true;
        for issue in &motion.issues {
            found.gaps.push(match issue.code.as_str() {
                evidence::motion::FAILED => format!(
                    "motion: at {width} pixels the page could not be scrolled ({}), so nothing is known of what that does",
                    issue.detail
                ),
                evidence::motion::INSIDE => format!(
                    "motion: at {width} pixels something in the page is scrolled instead of the page, and what that does is absent"
                ),
                "not_to_the_end" => format!(
                    "motion: at {width} pixels the page was only scrolled for {} pixels, so what is further down stays at rest",
                    motion.bottom
                ),
                _ => format!("motion: at {width} pixels: {}", issue.detail),
            });
        }
        for canvas in &motion.canvases {
            if canvas.frames.is_empty() && canvas.picture.is_none() {
                let why = canvas.why.as_deref().unwrap_or("nothing was drawn on it");
                found.gaps.push(format!(
                    "motion: at {width} pixels the canvas {} stays empty ({why})",
                    canvas.node
                ));
            }
        }
        for track in &motion.tracks {
            let parts = Change::all(track, motion.back, motion.bottom);
            let node = to[track.node].filter(|n| *n < doc.at_rest);
            let Some(node) = node else {
                lost += usize::from(!parts.is_empty());
                continue;
            };
            for (part, change) in parts.into_iter().enumerate() {
                let of = (node, track.property.clone(), part);
                changes.entry(of).or_default().insert(width, change);
            }
        }
        for canvas in motion
            .canvases
            .iter()
            .filter(|c| !c.frames.is_empty() || c.picture.is_some())
        {
            match to[canvas.node] {
                Some(node) => canvases
                    .entry(node)
                    .or_default()
                    .push((width, canvas.clone())),
                None => lost += 1,
            }
        }
        let still = motion.moving.iter().filter(|m| m.parts.is_empty()).count();
        if still > 0 {
            found.gaps.push(format!(
                "motion: at {width} pixels {still} drawings go on moving without coming back to where they were, and stand still in the project"
            ));
        }
        for one in motion.moving.iter().filter(|m| !m.parts.is_empty()) {
            let here = |node: usize| to[node].filter(|n| *n < doc.at_rest);
            let Some(node) = one.node.and_then(here) else {
                lost += 1;
                continue;
            };
            let mut one = one.clone();
            let had = one.parts.len();
            one.parts.retain_mut(|part| {
                part.node = part.node.and_then(here);
                if let Some(own) = &mut part.own {
                    let Some(inside) = here(own.inside) else {
                        return false;
                    };
                    own.inside = inside;
                }
                part.node.is_some() || part.own.is_some()
            });
            lost += had - one.parts.len();
            moving.entry(node).or_default().push((width, one));
        }
        seen.push((width, Seen::of(&motion, capture, &to, doc)));
    }
    widths.sort_unstable();
    for (node, files) in pictures {
        let sizes = widths.iter().map(|w| (*w, files.get(w).cloned()));
        found.pictures.push((node, sizes.collect()));
    }
    for (node, mut sizes) in shaped {
        for width in &widths {
            sizes.entry(*width).or_default();
        }
        found.shaped.push(Shaped { page, node, sizes });
    }
    if lost > 0 {
        found.gaps.push(format!(
            "motion: {lost} changes are of elements that the page only has at another size"
        ));
    }
    seen.sort_by_key(|(width, _)| *width);
    found.widths = seen.iter().map(|(width, _)| *width).collect();
    measure_together(&seen, &mut changes);
    found.moves = moves(page, doc, primary.1, &seen, changes);
    for (node, sizes) in canvases {
        let (scene, sizes) = placed(doc, node, &seen, sizes);
        found.drawn.push(Drawn {
            page,
            node,
            scene,
            sizes,
        });
    }
    for (node, sizes) in moving {
        let (scene, sizes) = placed(doc, node, &seen, sizes);
        found.moving.push(Moving {
            page,
            node,
            scene,
            sizes,
        });
    }
    Ok(found)
}

/// What was seen of something at each width, with where the scene around it stands there.
fn placed<T>(
    doc: &Doc,
    node: NodeId,
    seen: &[(u32, Seen)],
    mut sizes: Vec<(u32, T)>,
) -> (Option<NodeId>, Vec<(u32, Place, T)>) {
    sizes.sort_by_key(|(width, _)| *width);
    let widths: Vec<u32> = sizes.iter().map(|s| s.0).collect();
    let scene = scenes::around(doc, node, seen, &widths);
    let place = |width: u32| {
        let seen = &seen.iter().find(|(w, _)| *w == width)?.1;
        Some(match scene {
            Some(scene) => seen.places.get(&scene)?.clone(),
            None => Place::page(),
        })
    };
    let sizes = sizes.into_iter();
    let sizes = sizes.filter_map(|(width, one)| Some((width, place(width)?, one)));
    (scene, sizes.collect())
}

/// By element, property and which part of what that does.
type Changes = BTreeMap<(NodeId, String, usize), BTreeMap<u32, Change>>;
type Together<'a> = BTreeMap<u32, Vec<(&'a str, &'a Change)>>;

/// A place is only known to 50 pixels, the distance between two looks at the page. Where several
/// elements do the same, and there is one place in the window that fits what was seen of each, it
/// is the place for all of them, and known that much better.
fn measure_together(seen: &[(u32, Seen)], changes: &mut Changes) {
    // With about how long it takes: twice as long is something else.
    type Does<'a> = Vec<(&'a str, String, String, bool, u32)>;
    type Ranges = Vec<((f64, f64), Option<(f64, f64)>)>;
    type Alike<'a> = BTreeMap<(u32, Does<'a>), Vec<(NodeId, u32, Ranges)>>;
    let mut does: BTreeMap<(u32, NodeId, u32), (Does, Ranges)> = BTreeMap::new();
    let top = |width: u32, node: NodeId| -> Option<f64> {
        let (_, seen) = seen.iter().find(|(w, _)| *w == width)?;
        Some(seen.places.get(&node)?.top)
    };
    for ((node, property, _), sizes) in changes.iter() {
        for (width, change) in sizes {
            let (Some(taken), Some(top)) = (change.taken, top(*width, *node)) else {
                continue;
            };
            if change.back == Some(Back::Up) {
                continue;
            }
            let from = |(a, b): (f64, f64)| (a - top, b - top);
            let own = does.entry((*width, *node, change.places[0])).or_default();
            let (rest, last) = (change.rest.text(), change.last().text());
            let takes = change.duration.max(1).ilog2();
            own.0.push((property, rest, last, change.once, takes));
            own.1.push((from(taken), change.undone.map(from)));
        }
    }
    let mut alike = Alike::new();
    for ((width, node, place), (does, ranges)) in does {
        let all = alike.entry((width, does)).or_default();
        all.push((node, place, ranges));
    }
    let common = |all: &[(f64, f64)]| {
        let from = all.iter().map(|r| r.0).fold(f64::MIN, f64::max);
        let to = all.iter().map(|r| r.1).fold(f64::MAX, f64::min);
        (from < to).then_some((from, to))
    };
    let middle = |(from, to): (f64, f64)| (from + to) / 2.0;
    let mut known: Vec<(u32, NodeId, u32, f64, Option<f64>)> = Vec::new();
    for ((width, _), all) in alike {
        let ranges = || all.iter().flat_map(|(.., ranges)| ranges);
        let taken: Vec<_> = ranges().map(|(taken, _)| *taken).collect();
        let undone: Vec<_> = ranges().filter_map(|(_, undone)| *undone).collect();
        let Some(taken) = common(&taken).filter(|_| all.len() > 1) else {
            continue;
        };
        let (at, back) = if undone.is_empty() {
            (middle(taken), None)
        } else if let Some(undone) = common(&undone) {
            match common(&[taken, undone]) {
                Some(both) => (middle(both), None),
                None => (middle(taken), Some(middle(undone))),
            }
        } else {
            continue;
        };
        known.extend(
            all.iter()
                .map(|(node, place, _)| (width, *node, *place, at, back)),
        );
    }
    for (width, node, place, at, back) in known {
        let Some(top) = top(width, node) else {
            continue;
        };
        let own = changes.range_mut((node, String::new(), 0)..(node + 1, String::new(), 0));
        for change in own.filter_map(|(_, sizes)| sizes.get_mut(&width)) {
            if change.places == [place]
                && let Course::Steps(steps) = &mut change.course
                && let [step] = steps.as_mut_slice()
            {
                step.0 = top + at;
                change.back = back.map(|back| Back::At(top + back));
                change.is_exact = true;
            }
        }
    }
}

/// Properties of an element that change at the same places, at every size, are one motion. Elements
/// that move at the same places have one scene.
fn moves(
    page: usize,
    doc: &Doc,
    primary: &Capture,
    seen: &[(u32, Seen)],
    changes: Changes,
) -> Vec<Moves> {
    type When = Vec<(u32, bool, Vec<u32>)>;
    type Properties = Vec<(String, BTreeMap<u32, Change>)>;
    let mut at_once: BTreeMap<When, BTreeMap<NodeId, Properties>> = BTreeMap::new();
    for ((node, property, _), sizes) in changes {
        let follows = |c: &Change| matches!(c.course, Course::Follows(_));
        let when = sizes
            .iter()
            .map(|(w, c)| (*w, follows(c), c.places.clone()))
            .collect();
        let nodes = at_once.entry(when).or_default();
        nodes.entry(node).or_default().push((property, sizes));
    }
    let is_seen = |all: &Properties| !all.iter().all(|(_, s)| s.values().all(|c| c.is_quiet));
    at_once.retain(|_, nodes| {
        nodes.retain(|_, all| is_seen(all));
        !nodes.is_empty()
    });
    let mut out: Vec<Moves> = Vec::new();
    for nodes in at_once.values() {
        let one = nodes.values().next().map(|all| &all[0].1);
        let Some(one) = one else { continue };
        let members: Vec<NodeId> = nodes.keys().copied().collect();
        let scenes = scenes_of(doc, &members, seen, one);
        for ((node, all), scene) in nodes.iter().zip(scenes) {
            let mut by_size: Together = BTreeMap::new();
            for (property, sizes) in all {
                for (width, change) in sizes {
                    by_size.entry(*width).or_default().push((property, change));
                }
            }
            let style = style_of(primary, *node);
            // What an element shows at rest is in its styles, where each has a value of its own.
            let kept = |(property, sizes): &(String, BTreeMap<u32, Change>)| {
                let change = sizes.get(&primary.viewport.width);
                let has = style.get(property).map(|has| Value::parse(has));
                let same = has.zip(change).is_none_or(|(has, c)| has.is_near(&c.rest));
                (is_own(property) && same).then(|| property.clone())
            };
            let kept: BTreeSet<String> = all.iter().filter_map(kept).collect();
            let plays = seen.iter().map(|(width, seen)| {
                let own = by_size.get(width).map(|changes| {
                    let place = match scene {
                        Scene::Element(scene) => &seen.places[&scene],
                        Scene::WholePage => &Place::whole(seen.end),
                        Scene::Page => &Place::page(),
                    };
                    play(changes, place, &kept)
                });
                (*width, own)
            });
            let mut plays: Vec<(u32, Option<Play>)> = plays.collect();
            // A size without the element says nothing about it: there it does what it does at
            // the next one, so that nothing waits for a motion that is not written.
            for i in 0..plays.len() {
                if plays[i].1.is_none() && !seen[i].1.has.contains(node) {
                    let near = |j: &usize| (j.abs_diff(i), usize::MAX - j);
                    let known = (0..plays.len()).filter(|j| by_size.contains_key(&plays[*j].0));
                    plays[i].1 = known.min_by_key(near).and_then(|j| plays[j].1.clone());
                }
            }
            // No longer than where it is quickest.
            let time = |all: &[(&str, &Change)]| {
                let all = || all.iter().filter(|(_, c)| !c.is_quiet);
                let delay = all().map(|(_, c)| c.delay).min().unwrap_or(0);
                let end = all().map(|(_, c)| c.delay + c.duration).max();
                (delay, end.unwrap_or(0) - delay)
            };
            let quickest = by_size.values().map(|all| time(all)).min();
            let (delay, duration) = quickest.unwrap_or_default();
            out.push(Moves {
                page,
                node: *node,
                scene,
                plays: agreed(plays, scene == Scene::Page),
                delay: (delay + 50) / 100 * 100,
                duration: (duration + 25) / 50 * 50,
            });
        }
    }
    let unseen = waiting(page, doc, primary, &out);
    out.extend(unseen);
    out
}

/// Elements that stay hidden because scrolling never came to them: they are in a closed panel, and
/// others of their kind showed up when they came into sight. They do so as well.
fn waiting(page: usize, doc: &Doc, primary: &Capture, known: &[Moves]) -> Vec<Moves> {
    let hidden = |look: &Look| {
        let is = |name: &str, value: f64| look.get(name).is_some_and(|v| v.parse() == Ok(value));
        is("opacity", 0.0) || look.get("visibility").is_some_and(|v| v == "hidden")
    };
    // By class: what an element of it does that shows up in one step, and how it looked before.
    let mut kinds: BTreeMap<&str, &Moves> = BTreeMap::new();
    for one in known {
        let Some((_, Some(play))) = one.plays.last() else {
            continue;
        };
        if matches!(&play.course, Way::Steps(steps) if steps.len() == 1)
            && hidden(&play.from)
            && !hidden(&play.to)
        {
            for class in &doc.node(one.node).classes {
                kinds.entry(class).or_insert(one);
            }
        }
    }
    let moving: BTreeSet<NodeId> = known.iter().map(|m| m.node).collect();
    let mut out = Vec::new();
    for node in 0..doc.at_rest {
        let Content::Element { bounds, .. } = &primary.nodes[node].content else {
            continue;
        };
        // What a closed `<details>` holds has a box, but nobody sees it.
        let is_closed = doc
            .ancestors(node)
            .any(|n| doc.node(n).tag == "details" && !doc.node(n).has_attr("open"));
        if moving.contains(&node) || (!is_closed && bounds.width * bounds.height > 0.0) {
            continue;
        }
        let style = style_of(primary, node);
        let like = |one: &&&Moves| {
            let Some((_, Some(play))) = one.plays.last() else {
                return false;
            };
            // Of an element without a box, lengths are as they were written.
            let same = |(name, value): (&String, &String)| {
                name == "transform" || name == "translate" || {
                    let own = style.get(name).map(|v| Value::parse(v));
                    own.is_some_and(|own| own.is_near(&Value::parse(value)))
                }
            };
            play.from.iter().all(same)
        };
        let mut classes = doc.node(node).classes.iter();
        let Some(one) = classes.find_map(|c| kinds.get(c.as_str()).filter(like)) else {
            continue;
        };
        let play = one.plays.last().and_then(|(_, play)| play.clone());
        let play = play.map(|mut play| {
            if let Way::Steps(steps) = &mut play.course {
                steps[0].0 = IN_SIGHT;
            }
            Play {
                back: None,
                once: true,
                ..play
            }
        });
        out.push(Moves {
            page,
            node,
            scene: Scene::Element(node),
            plays: vec![(0, play)],
            delay: 0,
            duration: one.duration,
        });
    }
    out
}

/// Where most scripts say that an element is in sight.
const IN_SIGHT: f64 = -0.9;

fn style_of(capture: &Capture, node: NodeId) -> BTreeMap<String, String> {
    match &capture.nodes[node].content {
        evidence::Content::Element { style, .. } => capture.styles[*style].clone(),
        evidence::Content::Text { .. } => BTreeMap::new(),
    }
}

/// Several properties that change at the same places, as one motion measured from a scene.
fn play(changes: &[(&str, &Change)], place: &Place, kept: &BTreeSet<String>) -> Play {
    let mut from = Look::new();
    let mut to = Look::new();
    for (property, change) in changes {
        if !kept.contains(*property) && !change.is_quiet {
            from.insert((*property).to_owned(), change.rest.text());
        }
        to.insert((*property).to_owned(), change.last().text());
    }
    let look = |i: usize| -> Look {
        let value = |c: &Change| {
            let (Course::Steps(stops) | Course::Follows(stops)) = &c.course;
            stops[i.min(stops.len() - 1)].1.text()
        };
        changes
            .iter()
            .map(|(p, c)| ((*p).to_owned(), value(c)))
            .collect()
    };
    let (_, first) = changes[0];
    let course = match &first.course {
        Course::Steps(steps) => {
            let steps = steps.iter().enumerate();
            Way::Steps(steps.map(|(i, (y, _))| (place.at(*y), look(i))).collect())
        }
        Course::Follows(_) => {
            // One way through the places of all properties.
            let mut ys: Vec<f64> = Vec::new();
            for (_, change) in changes {
                if let Course::Follows(stops) = &change.course {
                    ys.extend(stops.iter().map(|(y, _)| *y));
                }
            }
            ys.sort_by(f64::total_cmp);
            ys.dedup();
            let along = |y: f64| -> Vec<(&str, Value)> {
                let value = |c: &Change| match &c.course {
                    Course::Follows(stops) => course::at(stops, y),
                    Course::Steps(_) => c.rest.clone(),
                };
                changes.iter().map(|(p, c)| (*p, value(c))).collect()
            };
            let all: Vec<(f64, Vec<(&str, Value)>)> = ys.iter().map(|y| (*y, along(*y))).collect();
            match shares(changes, &all) {
                Some((far, shares)) => {
                    to = far
                        .into_iter()
                        .map(|(p, v)| (p.to_owned(), v.text()))
                        .collect();
                    Way::Shares(shares.into_iter().map(|(y, s)| (place.at(y), s)).collect())
                }
                None => {
                    let text = |look: &Vec<(&str, Value)>| {
                        look.iter()
                            .map(|(p, v)| ((*p).to_owned(), v.text()))
                            .collect()
                    };
                    Way::Looks(
                        all.iter()
                            .map(|(y, look)| (place.at(*y), text(look)))
                            .collect(),
                    )
                }
            }
        }
    };
    Play {
        from,
        to,
        course,
        back: changes
            .iter()
            .find_map(|(_, c)| c.back)
            .map(|back| match back {
                Back::At(y) => Back::At(place.at(y)),
                Back::Up => Back::Up,
            }),
        once: changes.iter().all(|(_, c)| c.once),
        holds: changes.iter().any(|(_, c)| c.holds),
        goes_on: changes.iter().any(|(_, c)| c.goes_on),
        is_exact: changes.iter().any(|(_, c)| c.is_exact),
    }
}

type Named<'a> = Vec<(&'a str, Value)>;

/// Do all values go one way, from how they are at rest to one other look? Then only how much of it
/// is done has to be said.
fn shares<'a>(
    changes: &[(&'a str, &Change)],
    all: &[(f64, Named<'a>)],
) -> Option<(Named<'a>, Vec<(f64, f64)>)> {
    let like = |(p, v): &(&str, Value)| changes.iter().any(|(q, c)| p == q && v.is_like(&c.rest));
    if !all.iter().all(|(_, look)| look.iter().all(like)) {
        return None;
    }
    let rest: Vec<f64> = changes
        .iter()
        .flat_map(|(_, c)| c.rest.numbers.iter().copied())
        .collect();
    let flat = |look: &Named| -> Vec<f64> {
        look.iter()
            .flat_map(|(_, v)| v.numbers.iter().copied())
            .collect()
    };
    let off = |look: &Named| -> f64 {
        flat(look)
            .iter()
            .zip(&rest)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
    };
    let far = all.iter().max_by(|a, b| off(&a.1).total_cmp(&off(&b.1)))?;
    let way: Vec<f64> = flat(&far.1).iter().zip(&rest).map(|(a, b)| a - b).collect();
    let (main, length) = way
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))?;
    let mut out = Vec::new();
    for (y, look) in all {
        let numbers = flat(look);
        let share = (numbers[main] - rest[main]) / length;
        for (i, n) in numbers.iter().enumerate() {
            if (rest[i] + way[i] * share - n).abs() > (way[i].abs() * 0.03).max(0.02) {
                return None;
            }
        }
        // What a share of one hundredth is has to be small, too.
        out.push((*y, (share * 1000.0).round() / 1000.0));
    }
    Some((far.1.clone(), out))
}

/// One motion for all sizes where they agree.
fn agreed(plays: Vec<(u32, Option<Play>)>, in_pixels: bool) -> Vec<(u32, Option<Play>)> {
    let first = plays.last().and_then(|(_, p)| p.clone());
    let Some(mut one) = first else { return plays };
    let all: Vec<&Play> = plays.iter().filter_map(|(_, p)| p.as_ref()).collect();
    let near = match in_pixels {
        true => 50.0,
        false if all.iter().any(|p| p.is_exact) => EXACT,
        false => NEAR,
    };
    if all.len() < plays.len() {
        return plays;
    }
    // Where a page is shorter, something that moves with its pixels comes less far.
    let far = |p: &&Play| p.places().last().copied().unwrap_or_default();
    let longest = all.iter().copied().max_by(|a, b| far(a).total_cmp(&far(b)));
    if let Some(longest) = longest.filter(|l| in_pixels && all.iter().all(|p| p.is_part_of(l))) {
        return vec![(0, Some(longest.clone()))];
    }
    if !all.iter().all(|p| p.agrees(&one, near)) {
        return plays;
    }
    one.settle(&all);
    vec![(0, Some(one))]
}

impl Play {
    pub fn places(&self) -> Vec<f64> {
        match &self.course {
            Way::Steps(all) | Way::Looks(all) => all.iter().map(|(at, _)| *at).collect(),
            Way::Shares(all) => all.iter().map(|(at, _)| *at).collect(),
        }
    }

    /// Does a longer motion do the same as far as this one goes?
    fn is_part_of(&self, longer: &Play) -> bool {
        let (Way::Shares(own), Way::Shares(all)) = (&self.course, &longer.course) else {
            return false;
        };
        self.goes_on == longer.goes_on
            && same_look(&self.from, &longer.from)
            && self.to.keys().eq(longer.to.keys())
            && self.to.iter().all(|(name, to)| {
                let (Some(from), Some(other)) = (self.from.get(name), longer.from.get(name)) else {
                    return false;
                };
                let ends = [from, to, other, &longer.to[name]].map(|v| Value::parse(v));
                if !ends.iter().all(|v| v.is_like(&ends[0])) {
                    return false;
                }
                let [from, to, other, end] = ends;
                let mix = |a: &Value, b: &Value, share: f64| {
                    let pairs = a.numbers.iter().zip(&b.numbers);
                    let numbers = pairs.map(|(a, b)| a + (b - a) * share).collect();
                    Value {
                        form: a.form.clone(),
                        numbers,
                    }
                };
                let near = (other.distance(&end) * 0.01).max(0.002);
                own.iter().all(|(at, share)| {
                    let there = mix(&other, &end, share_at(all, *at));
                    mix(&from, &to, *share).distance(&there) <= near
                })
            })
    }

    /// Do two motions do the same at the same places?
    pub fn agrees(&self, other: &Play, near: f64) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() <= near;
        let back = match (self.back, other.back) {
            (Some(Back::At(a)), Some(Back::At(b))) => close(a, b),
            (Some(a), Some(b)) => a == b,
            (a, b) => a.is_none() && b.is_none(),
        };
        if !back
            || self.once != other.once
            || (self.holds, self.goes_on) != (other.holds, other.goes_on)
            || !same_look(&self.from, &other.from)
            || !same_look(&self.to, &other.to)
        {
            return false;
        }
        match (&self.course, &other.course) {
            (Way::Steps(a), Way::Steps(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|((x, a), (y, b))| close(*x, *y) && same_look(a, b))
            }
            (Way::Looks(a), Way::Looks(b)) => a == b,
            (Way::Shares(a), Way::Shares(b)) => {
                // A little earlier or later, or a little more or less.
                let fits = |a: &[(f64, f64)], b: &[(f64, f64)]| {
                    a.iter().all(|(at, is)| {
                        [-near, 0.0, near]
                            .iter()
                            .any(|d| (share_at(b, at + d) - is).abs() <= 0.06)
                            || {
                                let (x, y) = (share_at(b, at - near), share_at(b, at + near));
                                (x.min(y)..=x.max(y)).contains(is)
                            }
                    })
                };
                fits(a, b) && fits(b, a)
            }
            _ => false,
        }
    }

    /// The middle of several motions that agree.
    fn settle(&mut self, all: &[&Play]) {
        let many = all.len() as f64;
        if !matches!(self.course, Way::Steps(_)) {
            return;
        }
        let places: Vec<Vec<f64>> = all.iter().map(|p| p.places()).collect();
        if let Way::Steps(steps) = &mut self.course {
            for (i, (at, _)) in steps.iter_mut().enumerate() {
                *at = places.iter().map(|p| p[i]).sum::<f64>() / many;
            }
        }
        if let Some(Back::At(back)) = &mut self.back {
            let at = |p: &&Play| match p.back {
                Some(Back::At(at)) => Some(at),
                _ => None,
            };
            *back = all.iter().filter_map(at).sum::<f64>() / many;
        }
    }
}

/// The share of a course at a place.
fn share_at(all: &[(f64, f64)], at: f64) -> f64 {
    let next = all.partition_point(|(x, _)| *x <= at);
    let (Some(from), to) = (all.get(next.saturating_sub(1)), all.get(next)) else {
        return 0.0;
    };
    match to {
        Some(to) if next > 0 => from.1 + (to.1 - from.1) * (at - from.0) / (to.0 - from.0),
        _ => from.1,
    }
}

fn same_look(a: &Look, b: &Look) -> bool {
    let near = |(x, y): (&String, &String)| x == y || Value::parse(x).is_near(&Value::parse(y));
    a.len() == b.len() && a.keys().eq(b.keys()) && a.values().zip(b.values()).all(near)
}

/// The names in use, so that no two things go by one.
#[derive(Default)]
struct Taken(BTreeSet<String>);

impl Taken {
    fn name(&mut self, choices: &[String]) -> String {
        for name in choices {
            if self.0.insert(name.clone()) {
                return name.clone();
            }
        }
        let last = &choices[choices.len() - 1];
        let mut number = 2;
        while !self.0.insert(format!("{last}-{number}")) {
            number += 1;
        }
        format!("{last}-{number}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::motion::Track;

    /// Elements that stand at `tops` and appear between two looks at the page.
    fn found(tops: &[f64], down: &[f64], up: &[f64]) -> Vec<(f64, Option<Back>, bool)> {
        let place = |top: &f64| Place {
            top: *top,
            window: 900.0,
        };
        let seen = Seen {
            places: tops.iter().map(place).enumerate().collect(),
            end: None,
            has: (0..tops.len()).collect(),
        };
        let mut changes = Changes::new();
        for (node, (down, up)) in down.iter().zip(up).enumerate() {
            let track = Track {
                node,
                property: "opacity".into(),
                down: vec![(0.0, "0".into()), (*down, "1".into())],
                up: vec![(*up, "0".into())],
                delay: 0,
                duration: 400,
                kept: false,
            };
            let change = Change::of(&track, true, 20_000.0).unwrap();
            let sizes = BTreeMap::from([(1440, change)]);
            changes.insert((node, "opacity".into(), 0), sizes);
        }
        measure_together(&[(1440, seen)], &mut changes);
        let all = changes.into_values().map(|mut sizes| {
            let change = sizes.remove(&1440).unwrap();
            let Course::Steps(steps) = &change.course else {
                panic!("{change:?}")
            };
            (steps[0].0, change.back, change.is_exact)
        });
        all.collect()
    }

    #[test]
    fn several_elements_say_better_where_a_place_is() {
        // Each appears 865 pixels below the top of the window and goes away 950 below it.
        let tops = [4069.0, 7968.0, 10510.0];
        let down = [3250.0, 7150.0, 9650.0];
        let up = [3066.0, 6966.0, 9466.0];
        for ((at, back, is_exact), top) in found(&tops, &down, &up).into_iter().zip(tops) {
            assert!(is_exact);
            assert!((860.0..=868.0).contains(&(top - at)), "{}", top - at);
            let Some(Back::At(back)) = back else {
                panic!("it goes away further up")
            };
            assert!((944.0..=1002.0).contains(&(top - back)));
        }
        // One that appears elsewhere: no place fits all of them, so each keeps its own.
        let down = [3250.0, 7350.0, 9650.0];
        let own = found(&tops, &down, &up);
        assert!(own.iter().all(|(.., is_exact)| !is_exact));
        assert_eq!(own[0].0, 3225.0);
    }
}
