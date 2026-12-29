//! Writes the motions of all pages: one name for elements that move alike, on whichever page.
use super::course::Back;
use super::scenes::Scene;
use super::{Drawn, Found, Look, Moves, Moving, NEAR, Play, Taken, Way, shapes, value};
use crate::evidence::motion::{Canvas, MovingPart, Part, Shape};
use crate::semantic::components::words;
use crate::semantic::emit::{prop_key, style_key, ts_string_lit as ts_string};
use crate::semantic::ir::{Doc, NodeId};
use crate::semantic::project::outline::names::classes;
use anyhow::{Context, Result};
use base64::Engine;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};

const SCROLL: &str = include_str!("scroll.ts");
const MOTION: &str = include_str!("motion.ts");
const DRAWING: &str = include_str!("drawing.ts");
const SHAPES: &str = include_str!("shapes.ts");
const MOVING: &str = include_str!("moving.ts");
/// The most lines of a file, with room for its head.
const LINES: usize = 270;

#[derive(Default)]
pub struct Written {
    pub files: BTreeMap<String, Vec<u8>>,
    pub pages: Vec<PageWritten>,
}

/// What a page needs for its motions.
#[derive(Default, Clone)]
pub struct PageWritten {
    pub attributes: Vec<(NodeId, String, String)>,
    /// Files for the pictures of a page, with the `media` that each is for.
    pub sources: Vec<(NodeId, String, String)>,
    pub imports: Vec<String>,
    pub hooks: Vec<String>,
}

/// Elements that move alike.
struct Group {
    scene: Option<String>,
    plays: Vec<(u32, Option<Play>)>,
    members: Vec<(usize, NodeId, u32)>,
    durations: Vec<u32>,
    /// The places of each element, where only these differ.
    places: Vec<(usize, NodeId, Vec<f64>)>,
}

impl Group {
    /// The only motion of the group, with the width from which it is there.
    fn only(&self) -> Option<(u32, &Play)> {
        let mut there = self
            .plays
            .iter()
            .filter_map(|(w, p)| Some((*w, p.as_ref()?)));
        there.next().filter(|_| there.next().is_none())
    }
}

/// From so many on, motions that only differ in their places are one, and the elements say where.
const PLACED: usize = 3;

/// A list of links that shows which part of a page is read has a motion for each of them, all the
/// same but for the places.
fn placed(groups: Vec<Group>) -> Vec<Group> {
    let steps = |g: &Group| match g.only() {
        Some((
            width,
            Play {
                course: Way::Steps(steps),
                from,
                back: None,
                once,
                holds,
                ..
            },
        )) => Some((width, from.clone(), (*once, *holds), steps.clone())),
        _ => None,
    };
    let is_same = |a: &Group, b: &Group| {
        let (Some((w, from, once, x)), Some((v, other, too, y))) = (steps(a), steps(b)) else {
            return false;
        };
        let looks = x.iter().zip(&y).all(|((_, a), (_, b))| a == b);
        a.scene == b.scene && a.scene.is_some() && (w, once) == (v, too) && from == other && looks
    };
    // An element can only say the places of one motion.
    let mut times: BTreeMap<(usize, NodeId), usize> = BTreeMap::new();
    for (page, node, _) in groups.iter().flat_map(|g| &g.members) {
        *times.entry((*page, *node)).or_default() += 1;
    }
    let alone = |g: &Group| {
        g.members
            .iter()
            .all(|(page, node, _)| times[&(*page, *node)] == 1)
    };
    let mut kinds: Vec<Vec<Group>> = Vec::new();
    for group in groups {
        let known = kinds
            .iter_mut()
            .find(|k| alone(&k[0]) && alone(&group) && is_same(&k[0], &group));
        match known {
            Some(kind) => kind.push(group),
            None => kinds.push(vec![group]),
        }
    }
    let mut out = Vec::new();
    for mut kind in kinds {
        if kind.len() < PLACED {
            out.append(&mut kind);
            continue;
        }
        // The one with the most looks says all of them.
        let long = |g: &Group| steps(g).map_or(0, |s| s.3.len());
        kind.sort_by_key(|g| std::cmp::Reverse(long(g)));
        let places = |g: &Group| -> Vec<(usize, NodeId, Vec<f64>)> {
            let at: Vec<f64> = steps(g)
                .into_iter()
                .flat_map(|s| s.3)
                .map(|(at, _)| at)
                .collect();
            g.members
                .iter()
                .map(|(page, node, _)| (*page, *node, at.clone()))
                .collect()
        };
        let places = kind.iter().flat_map(places).collect();
        let mut kind = kind.into_iter();
        if let Some(mut one) = kind.next() {
            for mut other in kind {
                one.members.append(&mut other.members);
                one.durations.append(&mut other.durations);
            }
            one.places = places;
            out.push(one);
        }
    }
    out
}

/// Without the widths that say nothing new: nothing before the first, or the same as before.
fn tidy(mut group: Group) -> Group {
    group.plays.dedup_by(|next, before| next.1 == before.1);
    let nothing = group.plays.iter().take_while(|(_, p)| p.is_none()).count();
    group.plays.drain(..nothing);
    group
}

/// `pages`: the name of each page in paths, and its document. `from`: the width from which a page
/// looks as it was captured at a width.
pub fn write(
    pages: &[(&str, &Doc)],
    mut found: Vec<Found>,
    from: &dyn Fn(usize, u32) -> u32,
) -> Result<Written> {
    let mut out = Written {
        pages: vec![PageWritten::default(); pages.len()],
        ..Written::default()
    };
    let scenes = name_scenes(pages, &found);
    for ((page, node), name) in &scenes {
        out.pages[*page]
            .attributes
            .push((*node, "data-scene".into(), name.clone()));
    }
    let scene_name = |page: usize, node: NodeId, scene: Scene| match scene {
        Scene::Page => Some("page".to_owned()),
        Scene::WholePage => Some("whole-page".to_owned()),
        Scene::Element(scene) if scene == node => None,
        Scene::Element(scene) => Some(scenes[&(page, scene)].clone()),
    };
    let mut groups: Vec<Group> = Vec::new();
    for moves in found.iter_mut().flat_map(|f| std::mem::take(&mut f.moves)) {
        let Moves {
            page,
            node,
            scene,
            mut plays,
            delay,
            duration,
        } = moves;
        for (width, _) in &mut plays {
            *width = from(page, *width);
        }
        let scene = scene_name(page, node, scene);
        let near = match scene.as_deref() {
            Some("page") => 50.0,
            Some("whole-page") => 0.02,
            _ => NEAR,
        };
        let known = groups.iter_mut().find(|g| {
            let close =
                |a: u32, b: u32| a.abs_diff(b) <= 200 || (a.min(b) > 0 && a.max(b) < 2 * a.min(b));
            g.scene == scene && close(g.durations[0], duration) && alike(&g.plays, &plays, near)
        });
        let group = match known {
            Some(group) => {
                let is_exact = |plays: &[(u32, Option<Play>)]| {
                    plays.iter().flat_map(|(_, p)| p).any(|p| p.is_exact)
                };
                if is_exact(&plays) && !is_exact(&group.plays) {
                    group.plays = plays;
                }
                group
            }
            None => {
                groups.push(Group {
                    scene,
                    plays,
                    members: Vec::new(),
                    durations: Vec::new(),
                    places: Vec::new(),
                });
                groups.last_mut().context("a group")?
            }
        };
        group.members.push((page, node, delay));
        group.durations.push(duration);
    }
    let mut taken = Taken::default();
    let groups = placed(groups);
    let mut groups: Vec<Group> = groups.into_iter().map(tidy).collect();
    let mut names: BTreeMap<(usize, NodeId), (Vec<String>, u32)> = BTreeMap::new();
    let mut of_page: Vec<Vec<String>> = vec![Vec::new(); pages.len()];
    let mut shared: Vec<String> = Vec::new();
    let mut shares: BTreeSet<usize> = BTreeSet::new();
    // The ones that many elements have get the short names.
    groups.sort_by_key(|g| std::cmp::Reverse(g.members.len()));
    for group in &mut groups {
        let Some(verb) = group
            .plays
            .iter()
            .rev()
            .find_map(|(_, p)| p.as_ref().map(verb))
        else {
            continue;
        };
        let mut choices = vec![verb.clone()];
        if let Some(scene) = group.scene.as_deref().filter(|s| *s != "whole-page") {
            choices.push(format!("{scene}-{verb}"));
        }
        let name = taken.name(&choices);
        let parts = parts_of(group.scene.as_deref());
        for (page, node, at) in &group.places {
            let at: Vec<String> = at.iter().map(|at| place(*at, parts)).collect();
            let attributes = &mut out.pages[*page].attributes;
            attributes.push((*node, "data-motion-at".into(), at.join(" ")));
        }
        for (page, node, delay) in &group.members {
            let own = names.entry((*page, *node)).or_default();
            own.0.push(name.clone());
            own.1 = own.1.max(*delay);
        }
        group.durations.sort_unstable();
        let duration = group.durations[group.durations.len() / 2];
        let text = definition(&name, group, duration);
        let on: BTreeSet<usize> = group.members.iter().map(|m| m.0).collect();
        if on.len() > 1 {
            shared.push(text);
            shares.extend(on);
        } else {
            of_page[group.members[0].0].push(text);
        }
    }
    for ((page, node), (names, delay)) in names {
        let attributes = &mut out.pages[page].attributes;
        attributes.push((node, "data-motion".into(), names.join(" ")));
        if delay > 0 {
            attributes.push((node, "data-motion-delay".into(), delay.to_string()));
        }
    }
    let mut taken = Taken::default();
    let mut drawings: Vec<Vec<String>> = vec![Vec::new(); pages.len()];
    for drawn in found.iter().flat_map(|f| &f.drawn) {
        let (ns, doc) = pages[drawn.page];
        let name = taken.name(&[canvas_name(doc, drawn.node)]);
        let scene = drawn.scene.map_or(Scene::Page, Scene::Element);
        let scene = scene_name(drawn.page, drawn.node, scene);
        let text = draw(
            &name,
            ns,
            drawn,
            scene,
            &|w| from(drawn.page, w),
            &mut out.files,
        )?;
        drawings[drawn.page].push(text);
        out.pages[drawn.page]
            .attributes
            .push((drawn.node, "data-drawing".into(), name));
    }
    let mut taken_moving = Taken::default();
    let mut moving: Vec<Vec<String>> = vec![Vec::new(); pages.len()];
    for one in found.iter().flat_map(|f| &f.moving) {
        let (ns, doc) = pages[one.page];
        let name = taken_moving.name(&[canvas_name(doc, one.node)]);
        let scene = one.scene.map_or(Scene::Page, Scene::Element);
        let scene = scene_name(one.page, one.node, scene).context("the scene of a drawing")?;
        let from = |width: u32| from(one.page, width);
        let widths = &found[one.page].widths;
        let text = keep_moving((&name, ns), doc, one, &scene, widths, &from, &mut out.files)?;
        moving[one.page].push(text);
        out.pages[one.page]
            .attributes
            .push((one.node, "data-moving".into(), name));
    }
    for (page, found) in found.iter().enumerate() {
        for (picture, sizes) in &found.pictures {
            let mut sizes: Vec<_> = sizes.iter().map(|(w, f)| (from(page, *w), f)).collect();
            sizes.dedup_by(|next, before| next.1 == before.1);
            for (i, (start, files)) in sizes.iter().enumerate() {
                let Some(files) = files else { continue };
                let least = (i > 0).then(|| format!("(min-width: {start}px)"));
                let most = sizes.get(i + 1).map(|(next, _)| next.saturating_sub(1));
                let most = most.map(|most| format!("(max-width: {most}px)"));
                let media: Vec<String> = least.into_iter().chain(most).collect();
                let source = (*picture, media.join(" and "), files.clone());
                out.pages[page].sources.push(source);
            }
        }
    }
    // Before the motions, which start from the shapes that a window of this size has.
    for (page, (ns, doc)) in pages.iter().enumerate() {
        let shaped = &found[page].shaped;
        if shaped.is_empty() {
            continue;
        }
        let mut drawings = Vec::new();
        for one in shaped {
            let name = taken.name(&[canvas_name(doc, one.node)]);
            let sizes = one.sizes.iter().map(|(w, shapes)| (from(page, *w), shapes));
            drawings.push((name.clone(), sizes.collect()));
            out.pages[page]
                .attributes
                .push((one.node, "data-shapes".into(), name));
        }
        out.files.insert(
            format!("src/data/{ns}-shapes.json"),
            shapes::json(&drawings).into_bytes(),
        );
        out.files
            .insert("src/lib/shapes.ts".into(), SHAPES.as_bytes().to_vec());
        out.files
            .insert("src/lib/scroll.ts".into(), SCROLL.as_bytes().to_vec());
        let page = &mut out.pages[page];
        page.imports
            .push("import { useShapes } from '@/lib/shapes'".into());
        page.imports
            .push(format!("import shapes from '@/data/{ns}-shapes.json'"));
        page.hooks.push("useShapes(shapes)".into());
    }
    let any_motion = !shared.is_empty() || of_page.iter().any(|m| !m.is_empty());
    let any_drawing = drawings.iter().any(|d| !d.is_empty());
    let any_moving = moving.iter().any(|m| !m.is_empty());
    let mut put = |path: &str, text: String| {
        out.files.insert(path.into(), text.into_bytes());
    };
    if any_motion || any_drawing || any_moving {
        put("src/lib/scroll.ts", SCROLL.into());
    }
    if any_motion {
        put("src/lib/motion.ts", MOTION.into());
    }
    if any_drawing {
        put("src/lib/drawing.ts", DRAWING.into());
    }
    if any_moving {
        put("src/lib/moving.ts", MOVING.into());
        put("src/lib/shapes.ts", SHAPES.into());
    }
    const TYPES: &str = "import type { Motions } from '@/lib/motion'\n";
    if !shared.is_empty() {
        put(
            "src/motion/shared.ts",
            format!(
                "{TYPES}\n/** What moves on several pages. */\nexport const shared: Motions = {{\n{}}}\n",
                shared.concat()
            ),
        );
    }
    for (page, ((ns, _), motions)) in pages.iter().zip(&of_page).enumerate() {
        let has_motion = !motions.is_empty() || shares.contains(&page);
        let drawn = &drawings[page];
        let moved = &moving[page];
        if !has_motion && drawn.is_empty() && moved.is_empty() {
            continue;
        }
        let mut head = String::new();
        let mut body = String::new();
        let mut what = Vec::new();
        if !drawn.is_empty() {
            head.push_str("import type { Drawn } from '@/lib/drawing'\n");
            what.push("drawings");
            body.push_str(&format!("\n/** What the canvases show. */\nexport const drawings: Record<string, Drawn> = {{\n{}}}\n", drawn.concat()));
        }
        if !moved.is_empty() {
            head.push_str("import type { Moving } from '@/lib/moving'\n");
            what.push("moving");
            body.push_str(&format!("\n/** What goes on moving in the drawings. */\nexport const moving: Record<string, Moving> = {{\n{}}}\n", moved.concat()));
        }
        if has_motion {
            head.push_str(TYPES);
            what.push("motions");
            let mut parts = Vec::new();
            if shares.contains(&page) {
                head.push_str("import { shared } from './shared'\n");
                parts.push("  ...shared,\n".to_owned());
            }
            for (i, part) in split(motions, body.lines().count()).into_iter().enumerate() {
                if i == 0 {
                    parts.push(part.concat());
                    continue;
                }
                // What does not fit in a file is in another one.
                let file = format!("{ns}-{}", i + 1);
                let name = format!("more{}", if i == 1 { String::new() } else { i.to_string() });
                head.push_str(&format!("import {{ {name} }} from './{file}'\n"));
                parts.push(format!("  ...{name},\n"));
                let text = format!(
                    "{TYPES}\n/** More of what moves on the page, see `./{ns}`. */\nexport const {name}: Motions = {{\n{}}}\n",
                    part.concat()
                );
                put(&format!("src/motion/{file}.ts"), text);
            }
            body.push_str(&format!("\n/** What scrolling the page does. */\nexport const motions: Motions = {{\n{}}}\n", parts.concat()));
        }
        put(&format!("src/motion/{ns}.ts"), format!("{head}{body}"));
        let page = &mut out.pages[page];
        if !drawn.is_empty() {
            page.imports
                .push("import { useDrawings } from '@/lib/drawing'".into());
            page.hooks.push("useDrawings(drawings)".into());
        }
        if !moved.is_empty() {
            page.imports
                .push("import { useMoving } from '@/lib/moving'".into());
            page.hooks.push("useMoving(moving)".into());
        }
        if has_motion {
            page.imports
                .push("import { useMotion } from '@/lib/motion'".into());
            page.hooks.push("useMotion(motions)".into());
        }
        page.imports.push(format!(
            "import {{ {} }} from '@/motion/{ns}'",
            what.join(", ")
        ));
    }
    Ok(out)
}

/// `before`: the lines that the first file has already.
fn split(motions: &[String], before: usize) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = vec![Vec::new()];
    let mut lines = before;
    for motion in motions {
        let own = motion.lines().count();
        if lines + own > LINES && lines > 0 {
            out.push(Vec::new());
            lines = 0;
        }
        lines += own;
        if let Some(last) = out.last_mut() {
            last.push(motion.clone());
        }
    }
    out
}

fn alike(a: &[(u32, Option<Play>)], b: &[(u32, Option<Play>)], near: f64) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((x, a), (y, b))| {
            x == y
                && match (a, b) {
                    (Some(a), Some(b)) => a.agrees(b, near),
                    (a, b) => a.is_none() && b.is_none(),
                }
        })
}

// ----- names ----------------------------------------------------------------------------------

/// The last word or two of the class that says what an element is, or its tag.
fn own_name(doc: &Doc, node: NodeId) -> (String, Vec<String>) {
    let node = doc.node(node);
    let id = node.attrs.get("id").into_iter().cloned();
    let known = classes(node.classes.iter())
        .into_iter()
        .chain(classes(id.collect::<Vec<_>>().iter()));
    for class in known {
        let last = class.rsplit("__").next().unwrap_or(&class);
        let short = words(last.split("--").next().unwrap_or(last));
        let long = words(&class);
        if !short.is_empty() && short.len() <= 4 {
            return (class.clone(), vec![short.join("-"), long.join("-")]);
        }
    }
    let tag = match node.tag.as_str() {
        "" | "div" | "span" => "block",
        tag => tag,
    };
    (String::new(), vec![words(tag).join("-")])
}

fn canvas_name(doc: &Doc, node: NodeId) -> String {
    let around = || {
        doc.ancestors(node)
            .map(|n| own_name(doc, n))
            .find(|(class, _)| !class.is_empty())
    };
    let (class, names) = own_name(doc, node);
    let name = match class.is_empty() {
        true => around().map_or(names[0].clone(), |(_, names)| names[0].clone()),
        false => names[0].clone(),
    };
    match name.strip_suffix("-canvas") {
        Some(short) => short.to_owned(),
        None => name,
    }
}

/// Elements of one class go by one name; `closest` has to find the right one from inside.
fn name_scenes(pages: &[(&str, &Doc)], found: &[Found]) -> BTreeMap<(usize, NodeId), String> {
    let all = |page: usize| {
        let found = &found[page];
        let element = |scene: Scene| match scene {
            Scene::Element(node) => Some(node),
            Scene::Page | Scene::WholePage => None,
        };
        let moves = found.moves.iter().map(move |m| (m.node, element(m.scene)));
        let drawn = found.drawn.iter().map(|d| (d.node, d.scene));
        let moving = found.moving.iter().map(|m| (m.node, m.scene));
        moves
            .chain(drawn)
            .chain(moving)
            .filter_map(|(node, scene)| Some((node, scene.filter(|s| *s != node)?)))
    };
    // `page` is where a page starts, `whole-page` all of it.
    let mut taken = Taken(["page", "whole-page"].map(str::to_owned).into());
    let mut of_class: BTreeMap<String, String> = BTreeMap::new();
    let mut out: BTreeMap<(usize, NodeId), String> = BTreeMap::new();
    for (page, (_, doc)) in pages.iter().enumerate() {
        let scenes: BTreeSet<NodeId> = all(page).map(|(_, scene)| scene).collect();
        for scene in &scenes {
            let (class, choices) = own_name(doc, *scene);
            let name = match of_class.get(&class).filter(|_| !class.is_empty()) {
                Some(name) => name.clone(),
                None => taken.name(&choices),
            };
            of_class.insert(class, name.clone());
            out.insert((page, *scene), name);
        }
        for (node, scene) in all(page) {
            let name = out[&(page, scene)].clone();
            let nearest = std::iter::once(node)
                .chain(doc.ancestors(node))
                .find(|n| out.get(&(page, *n)) == Some(&name));
            if nearest != Some(scene) {
                out.insert((page, scene), taken.name(&[name]));
            }
        }
    }
    out
}

/// What a motion does, in a word.
fn verb(play: &Play) -> String {
    let numbers = |look: &Look, name: &str| look.get(name).map(|v| value::Value::parse(v).numbers);
    let grows = |name: &str| -> Option<bool> {
        let (from, to) = (numbers(&play.from, name)?, numbers(&play.to, name)?);
        (from != to).then(|| to.iter().sum::<f64>() > from.iter().sum::<f64>())
    };
    let has = |name: &str| play.to.contains_key(name);
    // One that comes from nowhere does nothing.
    let transform = match play.from.contains_key("transform") {
        true => play.to.get("transform").map_or("", String::as_str),
        false => "",
    };
    let scales = has("scale") || transform.starts_with("scale");
    let moves = has("translate") || transform.starts_with("translate");
    let word = match grows("opacity") {
        _ if has("stroke-dashoffset") || has("stroke-dasharray") => "draw",
        Some(true) if scales => "grow",
        Some(true) if moves => "rise",
        Some(true) => "fade-in",
        Some(false) => "fade-out",
        None if scales => match grows("scale").or(grows("transform")) {
            Some(false) => "shrink",
            _ => "grow",
        },
        None if moves
            || has("transform")
            || has("cx")
            || has("cy")
            || has("top")
            || has("left") =>
        {
            "move"
        }
        None if has("opacity") => "blink",
        None if has("visibility") => match play.to["visibility"].as_str() {
            "visible" => "appear",
            _ => "disappear",
        },
        None if has("d") => "reshape",
        None if has("width") || has("height") => "resize",
        None if play
            .to
            .keys()
            .any(|p| p.contains("color") || p == "fill" || p == "stroke") =>
        {
            "tint"
        }
        None => {
            let own = play.to.keys().find_map(|p| p.strip_prefix("--"));
            let own = own.map(|p| words(p).join("-")).filter(|w| !w.is_empty());
            return own.unwrap_or_else(|| "change".into());
        }
    };
    word.to_owned()
}

// ----- code -----------------------------------------------------------------------------------

fn look(look: &Look) -> String {
    look_with(look, &value::colours)
}

/// A look that is mixed with others: number by number, so its colours stay numbers.
fn mixed(look: &Look) -> String {
    look_with(look, &str::to_owned)
}

fn look_with(look: &Look, written: &dyn Fn(&str) -> String) -> String {
    let value = |v: &String| match v.parse::<f64>() {
        Ok(_) => v.clone(),
        Err(_) => ts_string(&written(v)),
    };
    let all: Vec<String> = look
        .iter()
        .map(|(p, v)| format!("{}: {}", style_key(p), value(v)))
        .collect();
    format!("{{ {} }}", all.join(", "))
}

/// In how many parts a place is counted: pixels of the page, or hundredths of a window.
fn parts_of(scene: Option<&str>) -> f64 {
    match scene {
        Some("page") => 1.0,
        Some("whole-page") => 1000.0,
        _ => 100.0,
    }
}

fn place(at: f64, parts: f64) -> String {
    let at = (at * parts).round() / parts;
    format!("{}", if at == 0.0 { 0.0 } else { at })
}

/// Where the steps are taken at each width, if only that differs between the widths.
fn at_widths(group: &Group) -> Option<(&Play, Vec<(u32, &Play)>)> {
    let all: Option<Vec<(u32, &Play)>> = (group.plays.iter())
        .map(|(w, p)| Some((*w, p.as_ref()?)))
        .collect();
    let all = all.filter(|all| all.len() > 1 && all[0].0 == 0 && group.places.is_empty())?;
    let one = all[all.len() - 1].1;
    let steps = matches!(one.course, Way::Steps(_));
    let same = all.iter().all(|(_, p)| p.agrees(one, f64::INFINITY));
    (steps && same).then_some((one, all))
}

fn definition(name: &str, group: &Group, duration: u32) -> String {
    let key = prop_key(name);
    if let Some((one, widths)) = at_widths(group) {
        return format!(
            "  {key}: {{\n{}  }},\n",
            fields(one, &widths, group, duration, 4)
        );
    }
    if let [(0, Some(play))] = group.plays.as_slice() {
        return format!(
            "  {key}: {{\n{}  }},\n",
            fields(play, &[], group, duration, 4)
        );
    }
    let mut out = format!("  {key}: {{\n");
    for (width, play) in &group.plays {
        match play {
            Some(play) => out.push_str(&format!(
                "    {width}: {{\n{}    }},\n",
                fields(play, &[], group, duration, 6)
            )),
            None => out.push_str(&format!("    {width}: null,\n")),
        }
    }
    out.push_str("  },\n");
    out
}

/// `widths`: the same motion at every width, where it is at other places.
fn fields(
    play: &Play,
    widths: &[(u32, &Play)],
    group: &Group,
    duration: u32,
    indent: usize,
) -> String {
    let mut lines = Vec::new();
    let parts = parts_of(group.scene.as_deref());
    let by_width = |at: f64, of: &dyn Fn(&Play) -> Option<f64>| -> String {
        let all = widths
            .iter()
            .filter_map(|(w, p)| Some((*w, place(of(p)?, parts))));
        let mut all: Vec<(u32, String)> = all.collect();
        all.dedup_by(|next, before| next.1 == before.1);
        match all.as_slice() {
            [] => place(at, parts),
            [(_, one)] => one.clone(),
            all => {
                let all: Vec<String> = all.iter().map(|(w, at)| format!("{w}: {at}")).collect();
                format!("{{ {} }}", all.join(", "))
            }
        }
    };
    if let Some(scene) = &group.scene {
        lines.push(format!("scene: {}", ts_string(scene)));
    }
    if !play.from.is_empty() {
        let from = match play.course {
            Way::Steps(_) => look(&play.from),
            _ => mixed(&play.from),
        };
        lines.push(format!("from: {from}"));
    }
    let stops = |all: Vec<String>| -> String {
        let line = all.join(", ");
        if line.len() < 100 {
            return format!("[{line}]");
        }
        let pad = " ".repeat(indent);
        let all: Vec<String> = all.iter().map(|s| format!("{pad}  {s},\n")).collect();
        format!("[\n{}{pad}]", all.concat())
    };
    match &play.course {
        Way::Steps(all) => {
            let looks: Vec<String> = all.iter().map(|(_, l)| look(l)).collect();
            let all = all.iter().enumerate().map(|(i, (at, l))| {
                let at = by_width(*at, &|p| p.places().get(i).copied());
                format!("[{at}, {}]", look(l))
            });
            match group.places.is_empty() {
                true => lines.push(format!("steps: {}", stops(all.collect()))),
                false => lines.push(format!("looks: {}", stops(looks))),
            }
            if duration > 0 {
                lines.push(format!("duration: {duration}"));
            }
        }
        Way::Shares(all) => {
            lines.push(format!("to: {}", mixed(&play.to)));
            let all = all
                .iter()
                .map(|(at, share)| format!("[{}, {}]", place(*at, parts), value::short(*share)));
            lines.push(format!("scrub: {}", stops(all.collect())));
        }
        Way::Looks(all) => {
            let all = all
                .iter()
                .map(|(at, l)| format!("[{}, {}]", place(*at, parts), mixed(l)));
            lines.push(format!("scrub: {}", stops(all.collect())));
        }
    }
    if play.goes_on {
        lines.push("goesOn: true".into());
    }
    if let Some(back) = play.back {
        let at = |p: &Play| match p.back {
            Some(Back::At(at)) => Some(at),
            _ => None,
        };
        lines.push(match back {
            Back::At(back) => format!("back: {}", by_width(back, &at)),
            Back::Up => "back: 'up'".to_owned(),
        });
    }
    if play.once {
        lines.push("once: true".into());
    }
    if play.holds && duration > 0 && matches!(play.course, Way::Steps(_)) {
        lines.push("holds: true".into());
    }
    let pad = " ".repeat(indent);
    lines.iter().map(|l| format!("{pad}{l},\n")).collect()
}

// ----- canvases -------------------------------------------------------------------------------

/// The files of a canvas, and what the page says about them.
fn draw(
    name: &str,
    ns: &str,
    drawn: &Drawn,
    scene: Option<String>,
    from: &dyn Fn(u32) -> u32,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<String> {
    let mut sizes: Vec<(u32, String)> = Vec::new();
    let is_picture = |c: &Canvas| c.frames.is_empty();
    // A picture of a scene is of one moment: the widest one will do for windows of any size.
    let widest = &drawn.sizes[drawn.sizes.len() - 1].2;
    let same = |c: &Canvas| is_picture(c) && (c.width, c.height) == (widest.width, widest.height);
    let one = drawn.sizes.iter().all(|(_, _, c)| same(c));
    let taken = if one {
        &drawn.sizes[drawn.sizes.len() - 1..]
    } else {
        &drawn.sizes[..]
    };
    let mut follows = false;
    for (width, place, canvas) in taken {
        let file = match one {
            true => format!("drawings/{ns}-{name}"),
            false => format!("drawings/{ns}-{name}-{width}"),
        };
        let (path, bytes) = match &canvas.picture {
            Some(picture) if is_picture(canvas) => {
                let (head, data) = picture
                    .split_once(";base64,")
                    .context("the picture of a canvas")?;
                let kind = head
                    .strip_prefix("data:image/")
                    .context("the picture of a canvas")?;
                let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
                (format!("{file}.{kind}"), bytes)
            }
            _ => {
                follows |= canvas.frames.len() > 1;
                let frames: Vec<Json> = (canvas.frames.iter())
                    .zip(joined(canvas.frames.iter().map(|f| &f.shapes[..])))
                    .map(|(f, joins)| {
                        let at = (place.at(f.y) * 1000.0).round() / 1000.0;
                        json!({ "at": at, "shapes": shapes(&f.shapes, &joins) })
                    })
                    .collect();
                let all =
                    json!({ "width": canvas.width, "height": canvas.height, "frames": frames });
                (format!("{file}.json"), serde_json::to_vec(&all)?)
            }
        };
        files.insert(format!("public/{path}"), bytes);
        sizes.push((if one { 0 } else { from(*width) }, format!("/{path}")));
    }
    let mut out = format!("  {}: {{\n", prop_key(name));
    if let Some(scene) = scene.filter(|_| follows) {
        out.push_str(&format!("    scene: {},\n", ts_string(&scene)));
    }
    let sizes: Vec<String> = sizes
        .iter()
        .map(|(w, file)| format!("{w}: {}", ts_string(file)))
        .collect();
    let line = sizes.join(", ");
    match line.len() < 100 {
        true => out.push_str(&format!("    sizes: {{ {line} }},\n  }},\n")),
        false => {
            let sizes: Vec<String> = sizes.iter().map(|s| format!("      {s},\n")).collect();
            out.push_str(&format!(
                "    sizes: {{\n{}    }},\n  }},\n",
                sizes.concat()
            ));
        }
    }
    Ok(out)
}

// ----- drawings that go on moving -------------------------------------------------------------

/// Nobody stops where a drawing begins to move: it was seen up to 50 pixels later.
const LATE: f64 = 25.0;

/// The files of a drawing (`name`: its own, and that of its page), and what the page says about
/// them. `widths`: every size that the page was scrolled at.
fn keep_moving(
    (name, ns): (&str, &str),
    doc: &Doc,
    moving: &Moving,
    scene: &str,
    widths: &[u32],
    from: &dyn Fn(u32) -> u32,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<String> {
    let mut out = format!(
        "  {}: {{\n    scene: {},\n    sizes: {{\n",
        prop_key(name),
        ts_string(scene)
    );
    let mut before = false;
    for width in widths {
        let seen = moving.sizes.iter().find(|(w, ..)| w == width);
        let Some((_, place, seen)) = seen else {
            // What it does at the size before is not known for this one.
            if before {
                out.push_str(&format!("      {}: null,\n", from(*width)));
            }
            before = false;
            continue;
        };
        before = true;
        let path = format!("drawings/{ns}-{name}-moving-{width}.json");
        let parts: Vec<Json> = (seen.parts.iter())
            .map(|p| moving_part(doc, moving.node, p))
            .collect();
        files.insert(format!("public/{path}"), serde_json::to_vec(&parts)?);
        let at = place.at((seen.y - LATE).max(0.0));
        let at = (at * 1000.0).round() / 1000.0;
        let file = ts_string(&format!("/{path}"));
        out.push_str(&format!("      {}: [{at}, {file}],\n", from(*width)));
    }
    out.push_str("    },\n  },\n");
    Ok(out)
}

/// A shape as `moving.ts` reads it.
fn moving_part(doc: &Doc, drawing: NodeId, part: &MovingPart) -> Json {
    let mut out = json!({
        "names": part.names, "from": part.from, "every": part.every, "frames": part.frames,
    });
    if let Some(node) = part.node {
        out["shape"] = json!(shapes::name_in(doc, drawing, node));
    } else if let Some(own) = &part.own {
        let inside = shapes::name_in(doc, drawing, own.inside);
        out["added"] = json!({ "inside": inside, "tag": own.tag, "look": own.look });
    }
    out
}

/// What a shape is painted with, and whether its lines are closed.
fn paint_of(shape: &Shape) -> (Json, bool) {
    let mut paint = serde_json::Map::new();
    for (key, value) in [
        ("stroke", &shape.stroke),
        ("fill", &shape.fill),
        ("cap", &shape.cap),
    ] {
        if let Some(value) = value {
            paint.insert(key.into(), json!(value));
        }
    }
    if let Some(width) = shape.width {
        paint.insert("width".into(), json!((width * 100.0).round() / 100.0));
    }
    if shape.alpha < 1.0 {
        let alpha = (shape.alpha * 1000.0).round() / 1000.0;
        paint.insert("alpha".into(), json!(alpha));
    }
    let closed = (shape.path.iter()).any(|p| matches!(p, Part::Line { closed: true, .. }));
    (Json::Object(paint), closed)
}

/// Which shapes of each frame are one with the shape before. Frames in a row with as many shapes
/// agree on it: what is one in this frame and two in the next could not move from here to there.
fn joined<'a>(frames: impl Iterator<Item = &'a [Shape]>) -> Vec<Vec<bool>> {
    let mut all: Vec<Vec<bool>> = frames
        .map(|shapes| {
            let paints: Vec<(Json, bool)> = shapes.iter().map(paint_of).collect();
            (0..shapes.len())
                .map(|i| {
                    let is_dots =
                        |s: &Shape| (s.path.iter()).all(|part| matches!(part, Part::Circle { .. }));
                    // Seen through, two would look different over each other.
                    let merges = shapes[i].alpha >= 1.0 || is_dots(&shapes[i]);
                    i > 0 && merges && paints[i] == paints[i - 1]
                })
                .collect()
        })
        .collect();
    for run in all.chunk_by_mut(|a, b| a.len() == b.len()) {
        let both = |a: Vec<bool>, b: &Vec<bool>| a.iter().zip(b).map(|(a, b)| *a && *b).collect();
        let agreed = run[1..].iter().fold(run[0].clone(), both);
        run.fill(agreed);
    }
    all
}

/// The shapes as `drawing.ts` reads them; `joins`: which are one with the shape before.
fn shapes(all: &[Shape], joins: &[bool]) -> Vec<Json> {
    let mut out: Vec<(Json, bool, Vec<Json>, Vec<Json>)> = Vec::new();
    let number = |n: f64| json!((n * 100.0).round() / 100.0);
    for (shape, joins) in all.iter().zip(joins) {
        let (paint, closed) = paint_of(shape);
        let (mut lines, mut dots) = (Vec::new(), Vec::new());
        for part in &shape.path {
            match part {
                Part::Circle { circle } => {
                    dots.push(Json::Array(circle.iter().map(|n| number(*n)).collect()))
                }
                Part::Line { points, .. } => lines.push(Json::Array(
                    points.iter().flatten().map(|n| number(*n)).collect(),
                )),
            }
        }
        match out.last_mut().filter(|_| *joins) {
            Some((_, _, l, d)) => {
                l.append(&mut lines);
                d.append(&mut dots);
            }
            None => out.push((paint, closed, lines, dots)),
        }
    }
    let shape = |(mut paint, closed, lines, dots): (Json, bool, Vec<Json>, Vec<Json>)| {
        if closed {
            paint["closed"] = json!(true);
        }
        if !lines.is_empty() {
            paint["lines"] = Json::Array(lines);
        }
        if !dots.is_empty() {
            paint["dots"] = Json::Array(dots);
        }
        paint
    };
    out.into_iter().map(shape).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_that_move_into_each_other_join_the_same_shapes() {
        let dot = |alpha: f64, x: f64| {
            let shape =
                json!({ "fill": "#000", "alpha": alpha, "path": [{ "circle": [x, 1, 2] }] });
            serde_json::from_value::<Shape>(shape).unwrap()
        };
        let fading = [dot(0.5, 1.0), dot(0.7, 9.0)];
        let shown = [dot(1.0, 1.0), dot(1.0, 9.0)];
        let count = |frames: &[&[Shape]]| -> Vec<usize> {
            (frames.iter().zip(joined(frames.iter().copied())))
                .map(|(f, joins)| shapes(f, &joins).len())
                .collect()
        };
        assert_eq!(count(&[&shown, &shown]), [1, 1]);
        assert_eq!(count(&[&fading, &shown]), [2, 2]);
        assert_eq!(count(&[&fading[..1], &shown]), [1, 1]);
    }
}
