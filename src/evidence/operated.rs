//! What the controls of a captured page do when they are operated (`src/operate.rs`), stored
//! beside the snapshot of the page: `reconstruction/states/<snapshot file name>`.
use super::*;

/// The largest file, like a snapshot's.
const MAX_STATES: usize = 1000;

/// The controls of one page at one size, and what each did.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Operated {
    pub schema_version: u32,
    pub url: String,
    pub viewport: Viewport,
    /// SHA-256 of the snapshot file whose node numbers are used.
    pub snapshot_sha256: String,
    pub source: Source,
    /// Nodes that are not in the snapshot. Their numbers go on after those of the snapshot.
    pub nodes: Vec<Node>,
    #[serde(with = "compact")]
    pub styles: Vec<BTreeMap<String, String>>,
    pub states: Vec<State>,
    /// Controls a visitor sees that were not operated, or not clicked.
    pub skipped: Vec<Skipped>,
    pub issues: Vec<Issue>,
}

/// Where the controls were operated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// On the site, while it was captured.
    Live,
    /// On the copy of the site in the capture.
    Replay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// What hovering the control does. It lasts while the pointer is there.
    Hover,
    /// What clicking it leaves when the pointer has gone.
    Click,
}

/// What one control did. Nodes are named by number, those of the snapshot first.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub control: usize,
    pub action: Action,
    /// The state that has to be there first: the control stands in what that one shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<usize>,
    /// The outermost nodes that were added. One that moved is added in its new place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<Added>,
    /// The outermost nodes that were taken away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<Changed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<NewText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<Checked>,
    /// The box of the control at that moment.
    pub bounds: Bounds,
    pub ends: Ends,
    /// The control closes what `within` shows, and does nothing else that could be seen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closes: bool,
    /// What the control put on the clipboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<String>,
    /// The address the control leads to. It was not opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// Requests to the site that were not sent, because they could change something there: what
    /// the control shows without their answers may not be what a visitor sees.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<String>,
    /// Changes beside nodes the snapshot does not have.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unplaced: usize,
    /// The snapshot of another page with the same header or footer, on which this was seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_on: Option<String>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Added {
    pub node: usize,
    /// The node after it; `None` for the last one in its parent.
    pub before: Option<usize>,
}

/// An attribute of an element, `None` where it is absent. `:popover-open` and `:modal` stand for
/// what a page can only tell from the pseudo-classes of these names.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Changed {
    pub node: usize,
    pub attribute: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewText {
    pub node: usize,
    pub before: String,
    pub after: String,
}

/// A radio button or a checkbox.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Checked {
    pub node: usize,
    pub value: bool,
}

/// How the page came back to what it was.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ends {
    /// The pointer left.
    Leave,
    /// The same control was clicked again.
    Again,
    Escape,
    /// Another control was clicked: another tab, or a button that closes a dialog.
    By(usize),
    /// A click beside it.
    Outside,
    /// By itself, so many milliseconds after the click.
    Itself(u64),
    /// It did not.
    Never,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Skipped {
    pub control: usize,
    pub why: String,
    /// The snapshot in which the same control was operated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<SameAs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SameAs {
    /// File name of the snapshot.
    pub snapshot: String,
    pub control: usize,
}

impl State {
    /// Every number of a node in the state.
    pub fn nodes_mut(&mut self) -> impl Iterator<Item = &mut usize> {
        let by = match &mut self.ends {
            Ends::By(node) => Some(node),
            _ => None,
        };
        std::iter::once(&mut self.control)
            .chain(
                (self.added.iter_mut())
                    .flat_map(|a| std::iter::once(&mut a.node).chain(&mut a.before)),
            )
            .chain(&mut self.removed)
            .chain(self.changed.iter_mut().map(|c| &mut c.node))
            .chain(self.texts.iter_mut().map(|t| &mut t.node))
            .chain(self.checked.iter_mut().map(|c| &mut c.node))
            .chain(by)
    }

    /// Does the state consist of nothing but where the control leads or what it copies?
    pub fn leaves_the_page_alone(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.changed.is_empty()
            && self.texts.is_empty()
            && self.checked.is_empty()
    }
}

/// What tells a node from its siblings; `keyOf` in `src/operate.js` says the same of a live one.
pub(crate) fn key(node: &Node) -> String {
    match &node.content {
        Content::Text { value } => {
            let words: Vec<&str> = value.split_whitespace().collect();
            words.join(" ").chars().take(40).collect()
        }
        Content::Element { attributes, .. } => {
            let value = |name: &str| {
                let found = attributes.iter().find(|a| a.name == name);
                found.map_or("", |a| a.value.as_str())
            };
            ["id", "class", "role", "href", "src", "name"]
                .map(value)
                .join("|")
        }
    }
}

fn tag(node: &Node) -> Option<&str> {
    match &node.content {
        Content::Element { tag, .. } => Some(tag),
        Content::Text { .. } => None,
    }
}

/// Which node of `b` every node of `a` is, for two snapshots of one page or of two pages of a
/// site: from the root down, children agree by place when their tags do, otherwise in the longest
/// common order of their keys.
pub fn correspond(a: &[Node], b: &[Node]) -> Vec<Option<usize>> {
    let below = |nodes: &[Node]| {
        let mut below = vec![Vec::new(); nodes.len()];
        for (id, node) in nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                below[parent].push(id);
            }
        }
        below
    };
    let mut out = vec![None; a.len()];
    let (below_a, below_b) = (below(a), below(b));
    let mut stack = Vec::new();
    if let (Some(x), Some(y)) = (a.first(), b.first())
        && tag(x) == tag(y)
    {
        stack.push((0, 0));
    }
    while let Some((x, y)) = stack.pop() {
        out[x] = Some(y);
        let (was, is) = (&below_a[x], &below_b[y]);
        let mut pairs = was.iter().zip(is);
        if was.len() == is.len() && pairs.all(|(&i, &j)| tag(&a[i]) == tag(&b[j])) {
            stack.extend(was.iter().copied().zip(is.iter().copied()));
            continue;
        }
        let keys = |nodes: &[Node], ids: &[usize]| -> Vec<(Option<String>, String)> {
            let key = |&id: &usize| (tag(&nodes[id]).map(str::to_owned), key(&nodes[id]));
            ids.iter().map(key).collect()
        };
        let common = common(&keys(a, was), &keys(b, is));
        stack.extend(common.into_iter().map(|(i, j)| (was[i], is[j])));
    }
    out
}

/// The longest common subsequence, as pairs of places. Very long lists only agree by place.
fn common<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    if a.len() * b.len() > 1_000_000 {
        let same = |i: &usize| a[*i] == b[*i];
        return (0..a.len().min(b.len()))
            .filter(same)
            .map(|i| (i, i))
            .collect();
    }
    let mut table = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The custom properties an inline style sets.
fn custom_properties(style: &str) -> impl Iterator<Item = (String, String)> {
    let declarations = crate::semantic::tokens::css::parse_declarations(style).into_iter();
    let own = declarations.filter(|d| d.name.starts_with("--"));
    own.map(|d| (d.name.clone(), d.value_css().trim().to_owned()))
}

/// The words in a node and all it holds, without the space between them.
fn words_in(nodes: &[&Node], children: &BTreeMap<usize, Vec<usize>>, node: usize) -> String {
    let mut out = String::new();
    let mut stack = vec![node];
    while let Some(id) = stack.pop() {
        if let Content::Text { value } = &nodes[id].content {
            out.extend(value.chars().filter(|c| !c.is_whitespace()));
        }
        stack.extend(children.get(&id).into_iter().flatten().rev());
    }
    out
}

impl Operated {
    /// A script that takes over a part of the page when it is first needed writes the control
    /// once more, beside what that shows. A control that says the same in the same place is the
    /// one there was: neither taken away nor added.
    fn leave_out_stand_ins(&mut self, capture: &Capture) {
        let base = capture.nodes.len();
        let all: Vec<&Node> = capture.nodes.iter().chain(&self.nodes).collect();
        let mut children: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (id, node) in all.iter().enumerate() {
            if let Some(parent) = node.parent {
                children.entry(parent).or_default().push(id);
            }
        }
        let tag = |id: usize| match &all[id].content {
            Content::Element { tag, .. } => Some(tag),
            _ => None,
        };
        let holds = |outer: usize, inner: usize| {
            std::iter::successors(Some(inner), |n| all[*n].parent).any(|n| n == outer)
        };
        let mut gone: BTreeSet<usize> = BTreeSet::new();
        let mut kept: Vec<(usize, usize, usize)> = Vec::new();
        for (index, state) in self.states.iter().enumerate() {
            let Some(&old) = (state.removed.iter()).find(|r| holds(**r, state.control)) else {
                continue;
            };
            let said = words_in(&all, &children, old);
            let is_new = |id: usize| {
                all[id].parent == all[old].parent
                    && tag(id) == tag(old)
                    && words_in(&all, &children, id) == said
            };
            let mut same = state.added.iter().map(|a| a.node).filter(|n| is_new(*n));
            if let (Some(new), None) = (same.next(), same.next())
                && !said.is_empty()
                && state.added.len() > 1
            {
                gone.insert(new);
                kept.push((index, old, new));
            }
        }
        if gone.is_empty() {
            return;
        }
        // Everything in the new one goes with it, and what that did.
        for (own, node) in all.iter().enumerate().skip(base) {
            if node.parent.is_some_and(|p| gone.contains(&p)) {
                gone.insert(own);
            }
        }
        let parents: Vec<Option<usize>> = all.iter().map(|n| n.parent).collect();
        for (state, old, new) in kept {
            let state = &mut self.states[state];
            state.removed.retain(|r| *r != old);
            // Those that came before the new one stand before the old one.
            let place = state.added.iter().position(|a| a.node == new);
            let (sooner, rest) = state.added.split_at_mut(place.unwrap_or(0));
            let next = rest.first().and_then(|a| a.before);
            for added in sooner {
                if added.before == next && parents[added.node] == parents[old] {
                    added.before = Some(old);
                }
            }
        }
        let mut numbers: Vec<Option<usize>> = (0..base).map(Some).collect();
        let mut next = base..;
        numbers.extend((base..all.len()).map(|id| match gone.contains(&id) {
            true => None,
            false => next.next(),
        }));
        let mut own = base..;
        self.nodes
            .retain(|_| own.next().is_some_and(|id| numbers[id].is_some()));
        for node in &mut self.nodes {
            node.parent = node.parent.and_then(|p| numbers[p]);
        }
        let mut places: Vec<Option<usize>> = Vec::new();
        let states = std::mem::take(&mut self.states);
        for mut state in states {
            let there = numbers[state.control].is_some();
            let within = state.within.map(|outer| places[outer]);
            if !there || within == Some(None) {
                places.push(None);
                continue;
            }
            state.within = within.flatten();
            let is_there = |id: &usize| numbers[*id].is_some();
            state.added.retain(|a| is_there(&a.node));
            state.removed.retain(is_there);
            state.changed.retain(|c| is_there(&c.node));
            state.texts.retain(|t| is_there(&t.node));
            state.checked.retain(|c| is_there(&c.node));
            for added in &mut state.added {
                added.before = added.before.filter(is_there);
            }
            for id in state.nodes_mut() {
                *id = numbers[*id].unwrap_or(*id);
            }
            places.push(Some(self.states.len()));
            self.states.push(state);
        }
    }

    /// A script can set a custom property around the place of what it is about to show, and leave
    /// it there: it is in no change then. What is shown gets the value it had.
    fn keep_inherited(&mut self, capture: &Capture) {
        let roots: BTreeSet<usize> = (self.states.iter())
            .flat_map(|s| s.added.iter().map(|a| a.node))
            .collect();
        let base = capture.nodes.len();
        for root in roots {
            let own = root - base;
            // The nearest value of each, as the page at rest has it.
            let mut set: BTreeMap<String, String> = BTreeMap::new();
            let mut at = self.nodes[own].parent;
            while let Some(node) = at.and_then(|id| capture.nodes.get(id)) {
                if let Content::Element { attributes, .. } = &node.content {
                    let style = attributes.iter().find(|a| a.name == "style");
                    for (name, value) in style.iter().flat_map(|a| custom_properties(&a.value)) {
                        set.entry(name).or_insert(value);
                    }
                }
                at = node.parent;
            }
            let Content::Element {
                attributes, style, ..
            } = &mut self.nodes[own].content
            else {
                continue;
            };
            let Some(style) = self.styles.get(*style) else {
                continue;
            };
            let given = attributes.iter().position(|a| a.name == "style");
            let mut text = given.map_or(String::new(), |at| attributes[at].value.clone());
            let its: BTreeSet<String> = custom_properties(&text).map(|(name, _)| name).collect();
            for (name, value) in set.iter().filter(|(name, _)| !its.contains(*name)) {
                let Some(then) = style.get(name).map(|v| v.trim()) else {
                    continue;
                };
                if then != value && !then.is_empty() && !then.contains([';', '{', '}']) {
                    let end = text.trim_end().trim_end_matches(';').len();
                    text.truncate(end);
                    let sign = if text.is_empty() { "" } else { "; " };
                    text.push_str(&format!("{sign}{name}: {then}"));
                }
            }
            match given {
                Some(at) => attributes[at].value = text,
                None if !text.is_empty() => attributes.push(Attribute {
                    name: "style".into(),
                    namespace: None,
                    value: text,
                }),
                None => {}
            }
        }
    }

    /// A script tells the styles how high the window is, in a custom property such as `--vh`:
    /// the height of it, less what lies over it, or a hundredth. Written in units of the window
    /// it is right for every window.
    fn follow_the_window(&mut self) {
        let height = f64::from(self.viewport.height);
        let of_window = |(name, value): (String, String)| -> Option<(String, String)> {
            let pixels: f64 = value.strip_suffix("px")?.parse().ok()?;
            let is_height = name.trim_start_matches('-').rsplit('-').next() == Some("vh");
            let less = height - pixels;
            let then = if (pixels * 100.0 - height).abs() < 0.01 {
                "1dvh".to_owned()
            } else if less.abs() < 0.01 {
                "100dvh".to_owned()
            } else if less > 0.0 && less * 2.0 < height {
                format!("calc(100dvh - {less}px)")
            } else {
                return None;
            };
            is_height.then_some((name, then))
        };
        for node in &mut self.nodes {
            let Content::Element { attributes, .. } = &mut node.content else {
                continue;
            };
            let Some(style) = attributes.iter_mut().find(|a| a.name == "style") else {
                continue;
            };
            let own: Vec<_> = custom_properties(&style.value)
                .filter_map(of_window)
                .collect();
            for (name, then) in own {
                let kept = crate::semantic::tokens::css::parse_declarations(&style.value);
                let kept = kept.into_iter().filter(|d| d.name != name);
                let kept = kept.map(|d| format!("{}: {}", d.name, d.value_css().trim()));
                let all: Vec<String> = kept.chain([format!("{name}: {then}")]).collect();
                style.value = all.join("; ");
            }
        }
    }

    /// A drawing can bring a stylesheet of its own (`<style>.a { fill: blue }</style>`), which is
    /// not kept. Its shapes say their colours themselves then; any rule of the page still wins.
    fn keep_drawn_colours(&mut self, capture: &Capture) {
        let rules: Vec<&str> = (capture.stylesheets.iter())
            .flat_map(|s| s.rules.iter().map(String::as_str))
            .collect();
        let base = capture.nodes.len();
        let mut more: Vec<(usize, Attribute)> = Vec::new();
        for (own, node) in self.nodes.iter().enumerate() {
            let Content::Element {
                namespace,
                attributes,
                style,
                ..
            } = &node.content
            else {
                continue;
            };
            let attribute = |name: &str| attributes.iter().find(|a| a.name == name);
            let Some(class) = attribute("class").filter(|_| namespace.ends_with("/svg")) else {
                continue;
            };
            let around = node.parent.and_then(|p| p.checked_sub(base));
            let around = around.and_then(|p| match &self.nodes[p].content {
                Content::Element { style, .. } => self.styles.get(*style),
                Content::Text { .. } => None,
            });
            let (Some(own_style), Some(around)) = (self.styles.get(*style), around) else {
                continue;
            };
            let mut classes = class.value.split_whitespace();
            if classes.any(|c| rules.iter().any(|r| r.contains(c))) {
                continue;
            }
            for name in ["fill", "stroke"] {
                let (Some(is), given) = (own_style.get(name), attribute(name)) else {
                    continue;
                };
                if given.is_none() && around.get(name) != Some(is) {
                    let attribute = Attribute {
                        name: name.into(),
                        namespace: None,
                        value: is.clone(),
                    };
                    more.push((own, attribute));
                }
            }
        }
        for (own, attribute) in more {
            if let Content::Element { attributes, .. } = &mut self.nodes[own].content {
                attributes.push(attribute);
            }
        }
    }

    /// The states of one control and of the controls it shows, for another page. `base`: the
    /// number of nodes in the snapshot of this one; `there`: where one of them is on the other
    /// page. New nodes are numbered from `first`, `within` counts from the first state returned.
    /// `None` when something is touched that is not there.
    pub(crate) fn of_control(
        &self,
        base: usize,
        control: usize,
        first: usize,
        there: impl Fn(usize) -> Option<usize>,
    ) -> Option<(Vec<Node>, Vec<State>)> {
        let roots: BTreeSet<usize> = (self.states.iter())
            .flat_map(|s| s.added.iter().map(|a| a.node))
            .collect();
        // The outermost added node each one is in.
        let mut outermost: Vec<usize> = Vec::with_capacity(self.nodes.len());
        for (own, node) in self.nodes.iter().enumerate() {
            let id = base + own;
            let parent = node.parent.and_then(|p| p.checked_sub(base));
            let within = parent.filter(|_| !roots.contains(&id));
            outermost.push(within.map_or(id, |p| outermost[p]));
        }
        let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
        let mut places: BTreeMap<usize, usize> = BTreeMap::new();
        let (mut nodes, mut states) = (Vec::new(), Vec::new());
        for (index, state) in self.states.iter().enumerate() {
            let within = match state.within {
                None if state.control == control => None,
                Some(outer) if places.contains_key(&outer) => Some(places[&outer]),
                _ => continue,
            };
            for (own, node) in self.nodes.iter().enumerate() {
                if !state.added.iter().any(|a| a.node == outermost[own]) {
                    continue;
                }
                let parent = node.parent?;
                let parent = match numbers.get(&parent) {
                    Some(parent) => *parent,
                    None => there(parent).filter(|_| parent < base)?,
                };
                numbers.insert(base + own, first + nodes.len());
                nodes.push(Node {
                    parent: Some(parent),
                    content: node.content.clone(),
                });
            }
            let mut state = state.clone();
            state.within = within;
            for id in state.nodes_mut() {
                *id = match *id < base {
                    true => there(*id)?,
                    false => *numbers.get(id)?,
                };
            }
            places.insert(index, states.len());
            states.push(state);
        }
        Some((nodes, states))
    }

    /// Where the states of a snapshot are kept.
    pub fn path(snapshot: &Path) -> Option<std::path::PathBuf> {
        Some(Path::new("reconstruction/states").join(snapshot.file_name()?))
    }

    /// Check the file against the snapshot it is stored for.
    pub fn check(&self, capture: &Capture, sha256: &str) -> Result<()> {
        ensure!(
            self.schema_version == 1,
            "unsupported version of operated states"
        );
        ensure!(
            self.snapshot_sha256 == sha256,
            "the controls were operated for another snapshot (recaptured since?)"
        );
        ensure!(
            self.url == capture.url && self.viewport == capture.viewport,
            "operated states disagree with their snapshot"
        );
        let base = capture.nodes.len();
        let total = base + self.nodes.len();
        ensure!(
            total <= MAX_NODES
                && self.styles.len() <= 4096
                && self.states.len() <= MAX_STATES
                && self.skipped.len() <= MAX_NODES
                && self.issues.len() <= 32,
            "operated-state limit exceeded"
        );
        for style in &self.styles {
            fields(style)?;
        }
        let node = |id: usize| match id.checked_sub(base) {
            None => capture.nodes.get(id),
            Some(own) => self.nodes.get(own),
        };
        let is_element =
            |id: usize| node(id).is_some_and(|n| matches!(n.content, Content::Element { .. }));
        let mut depths = vec![0; total];
        for id in 0..total {
            let Some(parent) = node(id).and_then(|n| n.parent) else {
                ensure!(id == 0, "an added node has no parent");
                continue;
            };
            ensure!(
                parent < id && is_element(parent),
                "invalid parent of an added node"
            );
            depths[id] = depths[parent] + 1;
            ensure!(depths[id] <= 256, "source depth limit exceeded");
        }
        for own in &self.nodes {
            own.content.validate(self.styles.len())?;
        }
        // Every added node belongs to the state that added its outermost one.
        let mut roots = BTreeSet::new();
        let added = self.states.iter().flat_map(|s| &s.added);
        let all: BTreeSet<usize> = added.map(|a| a.node).collect();
        for (index, state) in self.states.iter().enumerate() {
            ensure!(
                state.within.is_none_or(|outer| outer < index),
                "a state is within a later one"
            );
            ensure!(
                !state.closes || state.within.is_some() && state.leaves_the_page_alone(),
                "a control closes nothing"
            );
            let mut copy = state.clone();
            ensure!(
                copy.nodes_mut().all(|id| *id < total),
                "a state names a node that does not exist"
            );
            ensure!(is_element(state.control), "a state has no control");
            for added in &state.added {
                let parent = |id: usize| node(id).and_then(|n| n.parent);
                // One that is there before the state: none stands before itself in the end.
                let is_there = |id: usize| !all.contains(&id) || roots.contains(&id);
                ensure!(
                    added.before.is_none_or(|next| is_there(next)
                        && parent(next).is_some()
                        && parent(next) == parent(added.node)),
                    "an added node does not stand before its sibling"
                );
            }
            for added in &state.added {
                ensure!(
                    added.node >= base && roots.insert(added.node),
                    "a node is added twice"
                );
            }
            let attributes = state.changed.iter().all(|c| {
                is_element(c.node)
                    && !c.attribute.is_empty()
                    && c.attribute.len() <= 1024
                    && [&c.before, &c.after]
                        .into_iter()
                        .flatten()
                        .all(|v| v.len() <= MAX_VALUE)
            });
            let texts = state.texts.iter().all(|t| {
                !is_element(t.node) && t.before.len() <= MAX_VALUE && t.after.len() <= MAX_VALUE
            });
            let told = [&state.copied, &state.left].into_iter().flatten();
            ensure!(
                attributes
                    && texts
                    && state.checked.iter().all(|c| is_element(c.node))
                    && told.chain(&state.refused).all(|v| v.len() <= MAX_VALUE)
                    && state.refused.len() <= 32,
                "invalid change in an operated state"
            );
            state.bounds.validate()?;
        }
        for (own, node) in self.nodes.iter().enumerate() {
            ensure!(
                node.parent.is_some_and(|p| p >= base) || roots.contains(&(base + own)),
                "an added node belongs to no state"
            );
        }
        for skipped in &self.skipped {
            ensure!(
                skipped.control < total && skipped.why.len() <= 256,
                "invalid control that was not operated"
            );
        }
        for issue in &self.issues {
            ensure!(
                !issue.code.is_empty() && issue.code.len() <= 64 && issue.detail.len() <= 2048,
                "invalid source issue"
            );
        }
        Ok(())
    }
}

/// What operating the controls of a page showed, in the numbers of one of its snapshots.
#[derive(Debug, Default, Clone)]
pub struct Recorded {
    /// How many nodes the snapshot has: those of the page at rest.
    pub at_rest: usize,
    /// Nodes that exist only in a state, numbered on from the snapshot's.
    pub nodes: Vec<Node>,
    /// Their computed styles, numbered on from the snapshot's.
    pub styles: Vec<BTreeMap<String, String>>,
    pub states: Vec<State>,
    /// By state: the width of the page it was seen at.
    pub widths: Vec<u32>,
    /// By state and node: something the control changes that was out of sight and out of the flow
    /// of the page before, at the size the state was seen at. Only for those of another size: the
    /// snapshot itself says it of the others.
    pub aloft_and_away: BTreeSet<(usize, usize)>,
    /// Were the controls of the page operated, at any size? None of them may have done anything.
    pub operated: bool,
    /// The children of every node that a state adds to or takes from, before it does.
    around: BTreeMap<usize, Vec<usize>>,
}

/// Is a node of a snapshot out of the flow of the page, and nowhere a visitor sees it?
fn is_aloft_and_away(capture: &Capture, node: usize) -> bool {
    let parts = |id: usize| match &capture.nodes[id].content {
        Content::Element { style, bounds, .. } => Some((capture.styles.get(*style)?, bounds)),
        _ => None,
    };
    let Some((style, bounds)) = parts(node) else {
        return false;
    };
    let is = |style: &BTreeMap<String, String>, name: &str, value: &str| {
        style.get(name).is_some_and(|v| v == value)
    };
    let aloft = is(style, "position", "fixed") || is(style, "position", "absolute");
    let (width, height) = (
        f64::from(capture.viewport.width),
        f64::from(capture.viewport.height),
    );
    let beside = bounds.x >= width
        || bounds.x + bounds.width <= 0.0
        || bounds.y + bounds.height <= 0.0
        || is(style, "position", "fixed") && bounds.y >= height;
    let unseen = |id: usize| {
        parts(id).is_some_and(|(style, _)| {
            is(style, "display", "none")
                || is(style, "opacity", "0")
                || is(style, "visibility", "hidden")
        })
    };
    let mut around = std::iter::successors(Some(node), |n| capture.nodes[*n].parent);
    aloft && (beside || bounds.width < 1.0 || bounds.height < 1.0 || around.any(unseen))
}

/// The snapshot recorded states are told in the numbers of.
pub struct Rest {
    /// The parent of each node.
    pub parents: Vec<Option<usize>>,
    /// How many styles it has.
    pub styles: usize,
}

impl Recorded {
    /// Nothing, for a snapshot with so many nodes.
    pub fn none(at_rest: usize) -> Recorded {
        Recorded {
            at_rest,
            ..Default::default()
        }
    }

    /// The states of a snapshot, and of each control that only another size of the page shows,
    /// as far as what it touches is in this one too.
    pub fn load(root: &Path, snapshot: &Path, capture: &Capture) -> Result<Recorded> {
        let mut out = Recorded::none(capture.nodes.len());
        let rest = Rest {
            parents: capture.nodes.iter().map(|n| n.parent).collect(),
            styles: capture.styles.len(),
        };
        let own = Operated::path(snapshot).context("snapshot file name")?;
        let root = root.canonicalize()?;
        let directory = util::checked_path(&root, &root.join("reconstruction/states"))?;
        if !directory.is_dir() {
            return Ok(out);
        }
        if util::checked_path(&root, &root.join(&own))?.is_file()
            && let Some(operated) = load(&root, snapshot)?
        {
            out.operated = true;
            out.append(
                &rest,
                (operated.nodes, operated.styles, operated.states),
                operated.viewport.width,
            );
        }
        // `page-00003-768x1024.json`: the page, then the size.
        let page = |name: &Path| Some(name.file_stem()?.to_str()?.rsplit_once('-')?.0.to_owned());
        let mut others = Vec::new();
        let mut files = directory.read_dir()?.collect::<std::io::Result<Vec<_>>>()?;
        files.sort_by_key(|file| file.file_name());
        for file in files {
            let path = file.path();
            let name = path.file_name().map(Path::new).unwrap_or(&path);
            if path.extension().is_some_and(|e| e == "json")
                && own.file_name() != Some(name.as_os_str())
                && page(name).is_some()
                && page(name) == page(&own)
            {
                let snapshot = Path::new("reconstruction/pages").join(name);
                if let Some(operated) = load(&root, &snapshot)? {
                    out.operated = true;
                    let (other, _) = load_with_digest(&root, &snapshot)?;
                    if other.color_scheme == capture.color_scheme {
                        others.push((operated, other));
                    }
                }
            }
        }
        others.sort_by_key(|(operated, _)| std::cmp::Reverse(operated.viewport.width));
        for (operated, other) in others {
            let there = correspond(&other.nodes, &capture.nodes);
            out.join(&rest, operated, &there, |node| {
                is_aloft_and_away(&other, node)
            });
        }
        Ok(out)
    }

    /// Take over what the controls did at another size of the page. `there`: which node of this
    /// snapshot every node of that one is.
    /// `away`: is one of the nodes of that snapshot out of sight there, and out of the flow?
    fn join(
        &mut self,
        rest: &Rest,
        operated: Operated,
        there: &[Option<usize>],
        away: impl Fn(usize) -> bool,
    ) {
        let mut known: BTreeSet<usize> = self.states.iter().map(|s| s.control).collect();
        let (mut nodes, mut states) = (Vec::new(), Vec::new());
        let place = |id: usize| there.get(id).copied().flatten();
        for state in operated.states.iter().filter(|s| s.within.is_none()) {
            let Some(control) = place(state.control).filter(|c| known.insert(*c)) else {
                continue;
            };
            debug_assert!(control < self.at_rest);
            let first = self.at_rest + self.nodes.len() + nodes.len();
            if let Some((more, did)) = operated.of_control(there.len(), state.control, first, place)
            {
                let index = states.len();
                let own = state.changed.iter().map(|c| c.node);
                let own = own.filter(|n| *n < there.len() && away(*n));
                let at = self.states.len() + index;
                self.aloft_and_away
                    .extend(own.filter_map(place).map(|n| (at, n)));
                nodes.extend(more);
                states.extend(did.into_iter().map(|mut state| {
                    state.within = state.within.map(|outer| index + outer);
                    state
                }));
            }
        }
        if !states.is_empty() {
            let width = operated.viewport.width;
            self.append(rest, (nodes, operated.styles, states), width);
        }
    }

    /// Add states whose nodes are numbered on from those there are. Their styles and what they
    /// are `within` count from their own first one.
    pub fn append(
        &mut self,
        rest: &Rest,
        (nodes, styles, states): (Vec<Node>, Vec<BTreeMap<String, String>>, Vec<State>),
        width: u32,
    ) {
        let first_style = rest.styles + self.styles.len();
        let first_state = self.states.len();
        self.nodes.extend(nodes.into_iter().map(|mut node| {
            if let Content::Element { style, pseudo, .. } = &mut node.content {
                *style += first_style;
                pseudo.values_mut().for_each(|style| *style += first_style);
            }
            node
        }));
        self.styles.extend(styles);
        self.widths.extend(states.iter().map(|_| width));
        self.states.extend(states.into_iter().map(|mut state| {
            state.within = state.within.map(|outer| first_state + outer);
            state
        }));
        let roots: BTreeSet<usize> = self.roots().collect();
        let parent = |id: usize| match id.checked_sub(self.at_rest) {
            None => *rest.parents.get(id)?,
            Some(own) => self.nodes.get(own)?.parent,
        };
        let touched: BTreeSet<usize> = (self.states.iter())
            .flat_map(|s| s.added.iter().map(|a| a.node).chain(s.removed.clone()))
            .filter_map(parent)
            .collect();
        let mut around: BTreeMap<usize, Vec<usize>> =
            touched.into_iter().map(|id| (id, Vec::new())).collect();
        for id in (0..self.at_rest + self.nodes.len()).filter(|id| !roots.contains(id)) {
            if let Some(children) = parent(id).and_then(|p| around.get_mut(&p)) {
                children.push(id);
            }
        }
        self.around = around;
    }

    /// The outermost nodes the states add.
    pub fn roots(&self) -> impl Iterator<Item = usize> + '_ {
        let added = self.states.iter().flat_map(|s| &s.added);
        added.map(|a| a.node)
    }

    /// By node after those at rest: the state that adds it.
    pub fn state_of(&self) -> Vec<usize> {
        let of_root: BTreeMap<usize, usize> = (self.states.iter().enumerate())
            .flat_map(|(index, s)| s.added.iter().map(move |a| (a.node, index)))
            .collect();
        let mut out: Vec<usize> = Vec::with_capacity(self.nodes.len());
        for (own, node) in self.nodes.iter().enumerate() {
            let state = of_root.get(&(self.at_rest + own)).copied();
            // A node that is no root comes after its parent.
            let parent = node.parent.and_then(|p| p.checked_sub(self.at_rest));
            out.push(state.or(parent.map(|p| out[p])).unwrap_or(0));
        }
        out
    }

    /// A state and those it is within, the outermost first.
    pub fn chain(&self, state: usize) -> Vec<usize> {
        let outer = |s: &usize| self.states[*s].within;
        let mut out: Vec<usize> = std::iter::successors(Some(state), outer).collect();
        out.reverse();
        out
    }

    /// The children of every node that these states add to or take from, texts among them.
    pub fn children(&self, states: &[usize]) -> BTreeMap<usize, Vec<usize>> {
        let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let parent = |id: usize| {
            let holds = |(_, children): &(&usize, &Vec<usize>)| children.contains(&id);
            match id.checked_sub(self.at_rest) {
                Some(own) => self.nodes[own].parent,
                None => self.around.iter().find(holds).map(|(parent, _)| *parent),
            }
        };
        for state in states.iter().map(|s| &self.states[*s]) {
            for id in &state.removed {
                if let Some(parent) = parent(*id) {
                    let list = out.entry(parent).or_insert_with(|| self.at(parent));
                    list.retain(|child| child != id);
                }
            }
            // Several that stand before the same one are in the order of the page.
            for added in &state.added {
                if let Some(parent) = parent(added.node) {
                    let list = out.entry(parent).or_insert_with(|| self.at(parent));
                    let next = |child: &usize| Some(*child) == added.before;
                    let at = list.iter().position(next).unwrap_or(list.len());
                    list.insert(at, added.node);
                }
            }
        }
        out
    }

    fn at(&self, parent: usize) -> Vec<usize> {
        self.around.get(&parent).cloned().unwrap_or_default()
    }
}

/// Read and check the states of a snapshot; `None` when its controls were not operated.
pub fn load(root: &Path, snapshot: &Path) -> Result<Option<Operated>> {
    let root = root.canonicalize()?;
    let relative = Operated::path(snapshot).context("snapshot file name")?;
    let path = util::checked_path(&root, &root.join(&relative))?;
    if !path.is_file() {
        return Ok(None);
    }
    let (capture, digest) = load_with_digest(&root, snapshot)?;
    let mut operated = read(&path, &capture, &digest)?;
    operated.leave_out_stand_ins(&capture);
    operated.keep_inherited(&capture);
    operated.follow_the_window();
    operated.keep_drawn_colours(&capture);
    Ok(Some(operated))
}

fn read(path: &Path, capture: &Capture, digest: &str) -> Result<Operated> {
    let name = || format!("{}", path.display());
    let bytes = bounded_read(path, MAX_BYTES).with_context(name)?;
    let operated: Operated = serde_json::from_slice(&bytes).with_context(name)?;
    operated.check(capture, digest).with_context(name)?;
    Ok(operated)
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub file: String,
    pub source: Source,
    pub states: usize,
    pub added_nodes: usize,
    pub skipped: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<String>,
}

/// Validate every states file of a capture against its snapshot.
pub(super) fn inventory(root: &Path, captures: &[PageSummary]) -> Result<Vec<Summary>> {
    let directory = util::checked_path(root, &root.join("reconstruction/states"))?;
    if !directory.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in directory.read_dir()? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") {
            files.push(path);
            ensure!(files.len() <= 1000, "operated-state file limit exceeded");
        }
    }
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let path = util::checked_path(root, &path)?;
        let name = path.file_name().context("operated-state file name")?;
        let snapshot = Path::new("reconstruction/pages").join(name);
        ensure!(
            captures.iter().any(|c| Path::new(&c.snapshot) == snapshot),
            "{}: operated states have no snapshot",
            path.display()
        );
        let (capture, digest) = load_with_digest(root, &snapshot)?;
        let operated = read(&path, &capture, &digest)?;
        out.push(Summary {
            file: path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/"),
            source: operated.source,
            states: operated.states.len(),
            added_nodes: operated.nodes.len(),
            skipped: operated.skipped.len(),
            issues: operated.issues.into_iter().map(|i| i.code).collect(),
        });
    }
    Ok(out)
}

/// Write the states of a snapshot, in place of older ones.
pub(crate) fn write(root: &Path, snapshot: &Path, operated: &Operated) -> Result<String> {
    let relative = Operated::path(snapshot).context("snapshot file name")?;
    let bytes = serde_json::to_vec(operated)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "operated states exceed 16 MiB"
    );
    let path = util::checked_path(root, &root.join(&relative))?;
    if path.exists() {
        util::atomic_replace(&path, &bytes)?;
    } else {
        write_new(root, &relative, &bytes)?;
    }
    Ok(relative.to_string_lossy().replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn text(parent: usize, value: &str) -> Value {
        json!({"parent": parent, "kind": "text", "value": value})
    }

    fn element(parent: Option<usize>, tag: &str, attributes: Value) -> Value {
        let attributes: Vec<Value> = (attributes.as_object().unwrap().iter())
            .map(|(name, value)| json!({"name": name, "namespace": null, "value": value}))
            .collect();
        json!({"parent": parent, "kind": "element", "tag": tag, "namespace": "", "attributes": attributes,
            "style": 0, "pseudo": {}, "control": null, "bounds": bounds()})
    }

    fn bounds() -> Value {
        json!({"x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0})
    }

    fn nodes(nodes: Vec<Value>) -> Vec<Node> {
        serde_json::from_value(Value::Array(nodes)).unwrap()
    }

    fn capture(list: Vec<Value>) -> Capture {
        let capture = json!({"schema_version": 1, "url": "https://example.test/",
            "metadata": {"title": "", "base_url": "https://example.test/", "lang": "", "doctype": "html", "canonical": null, "meta": []},
            "viewport": {"width": 100, "height": 100}, "color_scheme": "light", "state": "initial", "scope": "light-dom-cssom-before-after",
            "nodes": list, "styles": [{}], "stylesheets": [], "fonts": [], "resources": [], "screenshot": null,
            "complete": true, "issues": []});
        serde_json::from_value(capture).unwrap()
    }

    /// A header with a button that shows a menu with a button in it that shows one more thing.
    fn page() -> Vec<Value> {
        vec![
            element(None, "html", json!({})),
            element(Some(0), "header", json!({"class": "bar"})),
            element(Some(1), "button", json!({"class": "opens"})),
            text(2, "More"),
            element(Some(0), "main", json!({})),
        ]
    }

    fn operated(capture: &Capture) -> Operated {
        let state = |control: usize, node: usize, within: Value| {
            json!({"control": control, "action": "click", "within": within, "bounds": bounds(), "ends": "again",
                "added": [{"node": node, "before": null}],
                "changed": [{"node": control, "attribute": "aria-expanded", "before": null, "after": "true"}]})
        };
        serde_json::from_value(
            json!({"schema_version": 1, "url": capture.url, "viewport": capture.viewport,
            "snapshot_sha256": "digest", "source": "live", "styles": {"strings": [], "maps": [[]]},
            "nodes": [
                element(Some(1), "div", json!({"class": "menu"})),
                element(Some(5), "button", json!({})),
                element(Some(5), "p", json!({})),
                text(7, "Deep"),
            ],
            "states": [state(2, 5, json!(null)), state(6, 7, json!(0))],
            "skipped": [], "issues": []}),
        )
        .unwrap()
    }

    #[test]
    fn states_agree_with_their_snapshot_or_are_refused() {
        let capture = capture(page());
        let good = || operated(&capture);
        good().check(&capture, "digest").unwrap();
        let refused = |change: &dyn Fn(&mut Operated), why: &str| {
            let mut bad = good();
            change(&mut bad);
            let error = bad.check(&capture, "digest").unwrap_err();
            assert!(format!("{error:#}").contains(why), "{why}: {error:#}");
        };
        assert!(good().check(&capture, "other").is_err());
        refused(&|o| o.url = "https://example.test/b".into(), "disagree");
        refused(&|o| o.states[0].control = 9, "does not exist");
        refused(&|o| o.states[0].control = 3, "no control");
        refused(&|o| o.states[1].within = Some(1), "within a later one");
        refused(&|o| o.states[1].added[0].node = 5, "added twice");
        refused(
            &|o| o.states[0].added[0].before = Some(4),
            "before its sibling",
        );
        // Two that stand before each other: whoever puts them in order would never end.
        let paragraph = nodes(vec![element(Some(1), "p", json!({}))]).remove(0);
        refused(
            &|o| {
                o.nodes.push(paragraph.clone());
                let before = |node, next| Added {
                    node,
                    before: Some(next),
                };
                o.states[0].added = vec![before(5, 9), before(9, 5)];
            },
            "before its sibling",
        );
        refused(&|o| o.states[0].added.clear(), "belongs to no state");
        refused(&|o| o.states[0].closes = true, "closes nothing");
        refused(&|o| o.nodes[1].parent = Some(8), "invalid parent");
        refused(&|o| o.nodes[2].parent = Some(3), "invalid parent");
        refused(&|o| o.states[0].bounds.width = -1.0, "");
    }

    #[test]
    fn two_pages_agree_by_place_and_by_what_tells_siblings_apart() {
        let a = nodes(page());
        assert_eq!(correspond(&a, &a), (0..5).map(Some).collect::<Vec<_>>());
        // Another page of the site has a notice before the same header.
        let mut b = page();
        b.insert(1, element(Some(0), "div", json!({"class": "notice"})));
        for node in &mut b[2..] {
            let parent = node["parent"].as_u64().unwrap();
            node["parent"] = json!(if parent == 0 { 0 } else { parent + 1 });
        }
        assert_eq!(
            correspond(&a, &nodes(b)),
            [Some(0), Some(2), Some(3), Some(4), Some(5)]
        );
    }

    /// A script that takes over a search field writes its button once more, beside the window.
    #[test]
    fn a_control_that_is_written_once_more_is_the_one_there_was() {
        let capture = capture(page());
        let search = |text_of: &str| -> Operated {
            let added = |node: usize, before: Value| json!({"node": node, "before": before});
            serde_json::from_value(
                json!({"schema_version": 1, "url": capture.url, "viewport": capture.viewport,
                "snapshot_sha256": "digest", "source": "live", "styles": {"strings": [], "maps": [[]]},
                "nodes": [
                    element(Some(1), "p", json!({})),
                    element(Some(1), "button", json!({"class": "opens now"})),
                    text(6, text_of),
                    element(Some(0), "div", json!({"class": "window"})),
                    element(Some(8), "input", json!({})),
                ],
                "states": [{"control": 2, "action": "click", "bounds": bounds(), "ends": "escape",
                    "added": [added(5, json!(null)), added(6, json!(null)), added(8, json!(null))],
                    "removed": [2],
                    "changed": [{"node": 0, "attribute": "class", "before": null, "after": "still"}]}],
                "skipped": [], "issues": []}),
            )
            .unwrap()
        };
        let mut same = search(" More ");
        same.check(&capture, "digest").unwrap();
        same.leave_out_stand_ins(&capture);
        same.check(&capture, "digest").unwrap();
        let state = &same.states[0];
        assert!(state.removed.is_empty());
        let added: Vec<_> = state.added.iter().map(|a| (a.node, a.before)).collect();
        assert_eq!(added, [(5, Some(2)), (6, None)]);
        let parents: Vec<_> = same.nodes.iter().map(|n| n.parent).collect();
        assert_eq!(parents, [Some(1), Some(0), Some(6)]);
        // One that says something else took its place.
        let mut other = search("Less");
        other.leave_out_stand_ins(&capture);
        assert_eq!((other.states[0].removed.len(), other.nodes.len()), (1, 5));
    }

    /// A script sets the height of the window on the element around a menu, once and for all.
    #[test]
    fn what_a_control_shows_keeps_the_custom_properties_it_had() {
        let mut list = page();
        list[1] = element(
            Some(0),
            "header",
            json!({"style": "--high: 0px; --wide: 5px; color: red"}),
        );
        let capture = capture(list);
        let mut states = operated(&capture);
        let seen = [("--high", "900px"), ("--wide", "5px"), ("color", "blue")];
        states.styles = vec![
            seen.map(|(name, value)| (name.to_owned(), value.to_owned()))
                .into(),
        ];
        states.keep_inherited(&capture);
        let style = |node: &Node| match &node.content {
            Content::Element { attributes, .. } => {
                let own = attributes.iter().find(|a| a.name == "style");
                own.map(|a| a.value.clone())
            }
            Content::Text { .. } => None,
        };
        let styles: Vec<_> = states.nodes.iter().map(style).collect();
        assert_eq!(styles[0].as_deref(), Some("--high: 900px"));
        // The menu in it has it from there.
        assert!(styles[1..].iter().all(Option::is_none), "{styles:?}");
    }

    #[test]
    fn the_height_of_the_window_is_the_one_of_every_window() {
        let capture = capture(page());
        let mut states = operated(&capture);
        states.viewport.height = 900;
        let given =
            "--app-vh: 9px; top: 9px; --vh: 836px; --bar-vh: 40px; --high: 900px; --full-vh: 900px";
        states.nodes[0] = nodes(vec![element(Some(1), "div", json!({"style": given}))]).remove(0);
        states.follow_the_window();
        let Content::Element { attributes, .. } = &states.nodes[0].content else {
            unreachable!()
        };
        let style = &attributes[0].value;
        let all: BTreeMap<&str, &str> = (style.split("; "))
            .filter_map(|d| d.split_once(": "))
            .collect();
        let want = [
            ("--app-vh", "1dvh"),
            ("--bar-vh", "40px"),
            ("--full-vh", "100dvh"),
            ("--high", "900px"),
            ("--vh", "calc(100dvh - 64px)"),
            ("top", "9px"),
        ];
        assert_eq!(all.into_iter().collect::<Vec<_>>(), want);
    }

    /// `<style>.cls-1 { fill: blue }</style>` in a drawing that a control shows.
    #[test]
    fn a_drawing_with_a_stylesheet_of_its_own_keeps_its_colours() {
        let drawn = |rule: &str| -> Vec<Option<String>> {
            let mut capture = capture(page());
            let sheet = json!([{"href": null, "base_url": capture.url, "disabled": false, "media": "", "rules": [rule], "readable": true}]);
            capture.stylesheets = serde_json::from_value(sheet).unwrap();
            let mut states = operated(&capture);
            let mut shape = |parent: usize, tag: &str, style: usize, attributes: Value| {
                let mut node = element(Some(parent), tag, attributes);
                node["namespace"] = json!("http://www.w3.org/2000/svg");
                node["style"] = json!(style);
                states.nodes.extend(nodes(vec![node]));
            };
            shape(5, "svg", 0, json!({}));
            shape(9, "path", 1, json!({"class": "cls-1"}));
            shape(9, "path", 1, json!({"class": "cls-1", "fill": "red"}));
            shape(9, "path", 0, json!({"class": "cls-1"}));
            let style = |fill: &str| BTreeMap::from([("fill".to_owned(), fill.to_owned())]);
            states.styles = vec![style("black"), style("blue")];
            states.keep_drawn_colours(&capture);
            let fill = |n: &Node| match &n.content {
                Content::Element { attributes, .. } => {
                    let own = attributes.iter().find(|a| a.name == "fill");
                    own.map(|a| a.value.clone())
                }
                Content::Text { .. } => None,
            };
            states.nodes[4..].iter().map(fill).collect()
        };
        let own = |fill: &str| Some(fill.to_owned());
        assert_eq!(
            drawn(".x { top: 0 }"),
            [None, own("blue"), own("red"), None]
        );
        assert_eq!(
            drawn(".cls-1 { fill: blue }"),
            [None, None, own("red"), None]
        );
    }

    #[test]
    fn what_a_control_does_is_taken_over_to_another_page() {
        let capture = capture(page());
        let operated = operated(&capture);
        // There the header stands three nodes later, and the page has twenty.
        let there = |id: usize| (id < 4).then_some(if id == 0 { 0 } else { id + 3 });
        let (nodes, states) = operated.of_control(5, 2, 20, there).unwrap();
        let parents: Vec<_> = nodes.iter().map(|n| n.parent.unwrap()).collect();
        assert_eq!(parents, [4, 20, 20, 22]);
        assert_eq!((states[0].control, states[0].added[0].node), (5, 20));
        let inside = &states[1];
        assert_eq!(
            (inside.within, inside.control, inside.added[0].node),
            (Some(0), 21, 22)
        );
        // Something that is not on the other page: nothing is taken over.
        assert!(
            operated
                .of_control(5, 2, 20, |id| (id != 1).then_some(id))
                .is_none()
        );
        // The second state alone belongs to a control that the first one shows.
        let (_, states) = operated.of_control(5, 6, 20, there).unwrap();
        assert!(states.is_empty());
    }

    /// The page at two sizes. Its button shows a menu at both, and the narrow one has a second
    /// button.
    #[test]
    fn a_page_has_the_states_of_what_only_another_size_of_it_shows() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["pages", "states"] {
            std::fs::create_dir_all(dir.path().join("reconstruction").join(folder)).unwrap();
        }
        let store = |width: u32, change: &dyn Fn(&mut Vec<Value>, &mut Operated)| {
            let mut list = page();
            list.push(element(Some(1), "button", json!({"class": "drawer"})));
            let mut states = operated(&capture(list.clone()));
            // The numbers go on after one more node.
            let shift = |id: usize| if id < 5 { id } else { id + 1 };
            for node in &mut states.nodes {
                node.parent = node.parent.map(shift);
            }
            for state in &mut states.states {
                state.nodes_mut().for_each(|id| *id = shift(*id));
            }
            change(&mut list, &mut states);
            let mut capture = capture(list);
            (capture.viewport.width, capture.viewport.height) = (width, 800);
            if width < 900 {
                let hidden = [("position", "fixed"), ("visibility", "hidden")];
                let hidden = hidden.map(|(name, value)| (name.to_owned(), value.to_owned()));
                capture.styles = vec![hidden.into()];
            }
            states.viewport = capture.viewport.clone();
            let snapshot = format!("reconstruction/pages/page-00000-{width}x800.json");
            let bytes = serde_json::to_vec(&capture).unwrap();
            states.snapshot_sha256 = fingerprint(&bytes);
            std::fs::write(dir.path().join(&snapshot), bytes).unwrap();
            let path = Operated::path(Path::new(&snapshot)).unwrap();
            std::fs::write(dir.path().join(path), serde_json::to_vec(&states).unwrap()).unwrap();
            (snapshot, capture)
        };
        let (wide, capture) = store(900, &|_, _| {});
        store(400, &|_, states| {
            let mut drawer = states.states[0].clone();
            drawer.control = 5;
            drawer.added.clear();
            drawer.added.push(Added {
                node: 10,
                before: None,
            });
            drawer.changed[0].node = 5;
            states.states.push(drawer);
            let mut only_here = states.nodes[0].clone();
            only_here.parent = Some(4);
            states.nodes.push(only_here);
            // Its header is out of sight there until then.
            let header = Changed {
                node: 1,
                ..states.states[2].changed[0].clone()
            };
            states.states[2].changed.push(header);
        });
        let recorded = Recorded::load(dir.path(), Path::new(&wide), &capture).unwrap();
        assert!(recorded.operated);
        assert_eq!((recorded.at_rest, recorded.nodes.len()), (6, 5));
        assert_eq!(recorded.widths, [900, 900, 400]);
        let away: Vec<_> = recorded.aloft_and_away.iter().copied().collect();
        assert_eq!(away, [(2, 1), (2, 5)]);
        let controls: Vec<_> = recorded.states.iter().map(|s| s.control).collect();
        assert_eq!(controls, [2, 7, 5]);
        assert_eq!(recorded.states[2].added[0].node, 10);
        assert_eq!(recorded.nodes[4].parent, Some(4));
        assert_eq!(recorded.state_of(), [0, 0, 1, 1, 2]);
        assert_eq!(recorded.chain(1), [0, 1]);
        // Each keeps the styles of the size it was seen at.
        let styles = recorded.nodes.iter().filter_map(|n| match &n.content {
            Content::Element { style, .. } => Some(*style),
            Content::Text { .. } => None,
        });
        assert_eq!(styles.collect::<Vec<_>>(), [1, 1, 1, 2]);
        assert_eq!(recorded.styles.len(), 2);
    }

    #[test]
    fn what_stands_in_a_node_while_a_control_is_operated() {
        let rest = Rest {
            parents: vec![None, Some(0), Some(1), Some(1), Some(1)],
            styles: 1,
        };
        let item = |parent: usize| element(Some(parent), "li", json!({}));
        let state = |added: Value, removed: Value, within: Value| -> State {
            serde_json::from_value(json!({"control": 0, "action": "click", "bounds": bounds(),
                "ends": "again", "added": added, "removed": removed, "within": within}))
            .unwrap()
        };
        let mut recorded = Recorded::none(5);
        recorded.append(
            &rest,
            (
                nodes(vec![item(1), item(1), item(1), item(5)]),
                vec![BTreeMap::new()],
                vec![
                    state(
                        json!([{"node": 5, "before": 3}, {"node": 6, "before": 3}, {"node": 7, "before": null}]),
                        json!([4]),
                        json!(null),
                    ),
                    state(json!([{"node": 8, "before": null}]), json!([]), json!(0)),
                ],
            ),
            800,
        );
        let children = recorded.children(&[0]);
        assert_eq!(children[&1], [2, 5, 6, 3, 7]);
        assert_eq!(recorded.children(&recorded.chain(1))[&5], [8]);
        assert!(recorded.children(&[]).is_empty());
    }
}
