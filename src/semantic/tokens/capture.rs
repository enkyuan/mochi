//! Read-only view of a captured page snapshot (`reconstruction/pages/*.json`).
//!
//! Deliberately independent of `crate::evidence`'s capture model: the tokens pipeline only
//! needs the element tree, the computed-style maps and the CSSOM rule texts, and it never
//! writes to the capture. No integrity validation of snapshots is done here; the report records
//! the SHA-256 of every snapshot file it read so the input is identifiable. Scrolled-state files
//! are the exception: they are read with `evidence::ScrolledState::read`, so this reader and
//! `mochi check-evidence` apply the same format, origin, truncation and provenance rules.

use super::selector::{Dom, Tri};
use super::styles::align::number_of;
use crate::evidence::operated::Recorded;
use crate::evidence::{self, ScrolledAgainst, ScrolledOrigin, ScrolledState};
use crate::references::rebase_css;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use url::Url;

#[derive(Debug, Deserialize)]
struct RawViewport {
    width: u32,
    height: u32,
}

#[derive(Debug, Deserialize)]
struct RawAttr {
    name: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct RawControl {
    checked: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct RawBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
struct RawNode {
    parent: Option<usize>,
    kind: String,
    tag: Option<String>,
    attributes: Option<Vec<RawAttr>>,
    style: Option<usize>,
    pseudo: Option<BTreeMap<String, usize>>,
    value: Option<String>,
    control: Option<RawControl>,
    #[serde(default)]
    bounds: Option<RawBounds>,
}

#[derive(Debug, Deserialize)]
struct RawStyles {
    strings: Vec<String>,
    maps: Vec<Vec<[usize; 2]>>,
}

#[derive(Debug, Deserialize)]
struct RawSheet {
    href: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    media: String,
    #[serde(default)]
    rules: Vec<String>,
    #[serde(default)]
    text_source: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawMetadata {
    #[serde(default)]
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct RawSurface {
    kind: String,
    #[serde(default)]
    css: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawSnapshot {
    url: String,
    viewport: RawViewport,
    color_scheme: String,
    #[serde(default)]
    metadata: RawMetadata,
    nodes: Vec<RawNode>,
    styles: RawStyles,
    stylesheets: Vec<RawSheet>,
    #[serde(default)]
    surfaces: BTreeMap<String, RawSurface>,
    #[serde(default)]
    animation_states: BTreeMap<String, serde_json::Value>,
    /// The names of an older Tailwind have made way (see [`names_make_way`]).
    #[serde(skip)]
    made_way: bool,
}

#[derive(Debug, Clone)]
pub struct Element {
    pub parent: Option<usize>,
    pub tag: String,
    pub attributes: Vec<(String, String)>,
    /// Computed style of the element.
    pub style: usize,
    /// Computed style per pseudo-element key without colons (`before`, `after`).
    pub pseudo: BTreeMap<String, usize>,
    pub checked: Option<bool>,
    /// The box in the page: x, y, width, height. `None` for an element without an area.
    pub bounds: Option<[f64; 4]>,
}

#[derive(Debug, Clone)]
pub struct SheetRef {
    /// Index into [`Corpus::sheets`].
    pub sheet: usize,
    pub media: String,
    pub disabled: bool,
}

/// One captured page state: element tree, computed styles and the ordered sheets.
#[derive(Debug)]
pub struct Snapshot {
    pub label: String,
    pub file: PathBuf,
    pub sha256: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub color_scheme: String,
    /// `nodes[i]` is `None` for text nodes (indices stay aligned with the capture). Those from
    /// `recorded.at_rest` on exist only in a state, and are no children of what they stand in.
    pub nodes: Vec<Option<Element>>,
    /// What operating the controls showed (see [`Snapshot::attach_recorded`]).
    pub recorded: Arc<Recorded>,
    /// By node after those at rest: the state that adds it.
    state_of: Vec<usize>,
    /// Indices of element nodes with non-whitespace text children, for `:empty`.
    has_text: Vec<bool>,
    /// Non-whitespace text of the element's own.
    has_ink: Vec<bool>,
    children: Vec<Vec<usize>>,
    /// By node: a number for all the text in it.
    pub said: Vec<u64>,
    pub styles: Vec<BTreeMap<String, String>>,
    pub sheets: Vec<SheetRef>,
    /// Shadow/frame surfaces whose subtree is not covered by document stylesheets.
    pub shadow_roots: Vec<usize>,
    /// Elements the capture lists under `animation_states` (a running or finished animation was
    /// sampled): their computed values may be mid-flight and are not cascade values.
    pub animated: std::collections::BTreeSet<usize>,
    /// Scrolled end state measured in a real browser (`reconstruction/scrolled/<page file>`, see
    /// `scripts/tokens/collect-scrolled-state.js`), for the elements shown at the end of the
    /// scroll: node -> `(property, at load, after scrolling)`.
    pub scrolled: Scrolled,
    /// Entries of that file that did not match an element of this snapshot.
    pub scrolled_unmatched: usize,
    /// Where that file was measured (`source.kind`: live or replay; unknown when the file
    /// predates the field); `None` without a file.
    pub scrolled_source: Option<ScrolledOrigin>,
    /// Where the page is, and where the addresses in its attributes start from.
    page: Option<Url>,
    document: Option<Url>,
    made_way: bool,
}

/// Properties of elements that differ between load and the end of a full scroll.
pub type Scrolled = std::collections::HashMap<usize, Vec<(String, String, String)>>;

/// A stylesheet deduplicated across snapshots.
#[derive(Debug)]
pub struct SheetSource {
    pub href: Option<String>,
    pub texts: Vec<String>,
    pub from_text_source: bool,
    pub sha256: String,
}

#[derive(Debug, Default)]
pub struct Corpus {
    pub sheets: Vec<SheetSource>,
    pub snapshots: Vec<Snapshot>,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Tailwind 4 registers its `--tw-*` properties with types. A site made with an older Tailwind
/// keeps other values in the same names (`--tw-gradient-from: #211f2f var(…)`), and the browser
/// drops them in a project where the new one registers a color. The names of such a site make way.
pub fn names_make_way<'a>(mut rules: impl Iterator<Item = &'a String> + Clone) -> bool {
    let registers = |rule: &String| rule.contains("@property --tw-");
    rules.clone().any(|rule| rule.contains("--tw-")) && !rules.any(registers)
}

/// `css` with those names out of the way. The names of classes (`.\[--tw-ring-color\:red\]`) and
/// of files are not among them: the markup and the site go on using them.
pub fn make_way(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("--tw-") {
        out.push_str(&rest[..at]);
        rest = &rest[at + "--tw-".len()..];
        let mut before = out.chars().rev();
        let starts = before
            .next()
            .is_none_or(|c| c.is_whitespace() || "{};:(,".contains(c))
            && before.next() != Some('\\')
            && !out.ends_with("url(");
        out.push_str(if starts { "--tw-site-" } else { "--tw-" });
    }
    out + rest
}

/// `opacity: 0.998405` in two digits: more of them only say when a script was looked at.
fn whole_opacity(css: &str) -> String {
    let mut parts = css.split("opacity:");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let from = part.len() - part.trim_start().len();
        let number = |c: char| c.is_ascii_digit() || c == '.';
        let to = part[from..].find(|c| !number(c));
        let to = to.map_or(part.len(), |to| from + to);
        out.push_str("opacity:");
        out.push_str(&part[..from]);
        out.push_str(&two_digits(&part[from..to]));
        out.push_str(&part[to..]);
    }
    out
}

fn two_digits(number: &str) -> String {
    match number.parse::<f64>() {
        Ok(n) if number.len() > 4 => format!("{}", (n * 100.0).round() / 100.0),
        _ => number.to_owned(),
    }
}

fn parse(bytes: &[u8]) -> Result<RawSnapshot> {
    let mut raw: RawSnapshot = serde_json::from_slice(bytes)?;
    let sheets = raw.stylesheets.iter();
    if names_make_way(sheets.flat_map(|s| s.rules.iter().chain(&s.text_source))) {
        let sheets = raw.stylesheets.iter_mut();
        let nodes = raw.nodes.iter_mut().flat_map(|n| n.attributes.iter_mut());
        sheets
            .flat_map(|s| s.rules.iter_mut().chain(&mut s.text_source))
            .chain(raw.surfaces.values_mut().flat_map(|s| &mut s.css))
            .chain(&mut raw.styles.strings)
            .chain(
                nodes
                    .flatten()
                    .filter(|a| a.name.eq_ignore_ascii_case("style"))
                    .map(|a| &mut a.value),
            )
            .filter(|css| css.contains("--tw-"))
            .for_each(|css| *css = make_way(css));
        raw.made_way = true;
    }
    Ok(raw)
}

/// `css` with its relative addresses starting from the page.
fn rebase(css: &str, base: &Url, page: Option<&Url>) -> String {
    match page {
        Some(page) => rebase_css(css, base, page),
        None => css.to_owned(),
    }
}

/// An attribute as the selectors see it.
fn attribute(
    name: &str,
    value: &str,
    (document, page): (Option<&Url>, Option<&Url>),
) -> (String, String) {
    let name = name.to_ascii_lowercase();
    let value = match document {
        Some(base) if name == "style" => rebase(value, base, page),
        _ => value.to_owned(),
    };
    (name, value)
}

impl Corpus {
    /// Load every `reconstruction/pages/*.json` snapshot below a capture directory.
    pub fn load(capture_dir: &Path) -> Result<Corpus> {
        let pages = capture_dir.join("reconstruction").join("pages");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&pages)
            .with_context(|| format!("read {}", pages.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        files.sort();
        if files.is_empty() {
            bail!("no snapshots in {}", pages.display());
        }
        let mut corpus = Corpus::default();
        let mut by_hash: BTreeMap<String, usize> = BTreeMap::new();
        // Scrolled-state files name the clone manifest they were measured for.
        let manifest_sha256 = std::fs::read(capture_dir.join("manifest.json"))
            .ok()
            .map(|bytes| hex(&Sha256::digest(&bytes)));
        for file in files {
            let bytes = std::fs::read(&file).with_context(|| format!("read {}", file.display()))?;
            let sha256 = hex(&Sha256::digest(&bytes));
            let raw = parse(&bytes).with_context(|| format!("parse {}", file.display()))?;
            let label = file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            // The live measurement, else the replay one (`mochi serve`), never both.
            let scrolled = capture_dir.join("reconstruction").join("scrolled");
            let name = file.file_name().unwrap_or_default();
            let live = scrolled.join(name);
            let (scrolled_file, replay) = if live.is_file() {
                (live, false)
            } else {
                (scrolled.join("replay").join(name), true)
            };
            corpus.add(raw, label, file, sha256, &mut by_hash)?;
            if let Ok(bytes) = std::fs::read(&scrolled_file)
                && let Some(snapshot) = corpus.snapshots.last_mut()
            {
                let against = ScrolledAgainst {
                    replay,
                    url: &snapshot.url,
                    viewport: (snapshot.width, snapshot.height),
                    snapshot_sha256: &snapshot.sha256,
                    manifest_sha256: manifest_sha256.as_deref(),
                };
                let state = ScrolledState::read(&bytes, &against)
                    .with_context(|| format!("read {}", scrolled_file.display()))?;
                snapshot.attach_scrolled(&state);
            }
        }
        Ok(corpus)
    }

    /// Add one snapshot from JSON bytes (fixtures and tests; `load` is the normal entry).
    pub fn add_json(&mut self, label: &str, bytes: &[u8]) -> Result<()> {
        let raw = parse(bytes)?;
        let mut by_hash: BTreeMap<String, usize> = BTreeMap::new();
        for (i, s) in self.sheets.iter().enumerate() {
            by_hash.insert(s.sha256.clone(), i);
        }
        let sha = hex(&Sha256::digest(bytes));
        self.add(
            raw,
            label.to_string(),
            PathBuf::from(label),
            sha,
            &mut by_hash,
        )
    }

    fn add(
        &mut self,
        raw: RawSnapshot,
        label: String,
        file: PathBuf,
        sha256: String,
        by_hash: &mut BTreeMap<String, usize>,
    ) -> Result<()> {
        // Rules leave the file they are written for: a relative address would then name another one.
        let page = Url::parse(&raw.url).ok();
        let document = Url::parse(&raw.metadata.base_url).ok().or(page.clone());
        let mut sheets = Vec::new();
        for sheet in &raw.stylesheets {
            // CSSOM rule texts are authoritative; text_source is only the fallback for
            // sheets whose rules could not be read.
            let (texts, from_text_source) = if sheet.rules.is_empty() {
                match &sheet.text_source {
                    Some(text) => (vec![text.clone()], true),
                    None => (Vec::new(), false),
                }
            } else {
                (sheet.rules.clone(), false)
            };
            let texts = match sheet.base_url.as_deref().map(Url::parse) {
                Some(Ok(base)) => {
                    let page = page.as_ref();
                    texts.iter().map(|t| rebase(t, &base, page)).collect()
                }
                _ => texts,
            };
            let mut hasher = Sha256::new();
            hasher.update(sheet.href.as_deref().unwrap_or("").as_bytes());
            for text in &texts {
                hasher.update((text.len() as u64).to_le_bytes());
                hasher.update(text.as_bytes());
            }
            let digest = hex(&hasher.finalize());
            let index = *by_hash.entry(digest.clone()).or_insert_with(|| {
                self.sheets.push(SheetSource {
                    href: sheet.href.clone(),
                    texts,
                    from_text_source,
                    sha256: digest,
                });
                self.sheets.len() - 1
            });
            sheets.push(SheetRef {
                sheet: index,
                media: sheet.media.clone(),
                disabled: sheet.disabled,
            });
        }
        // Compact style maps; every index is validated, the capture is untrusted input.
        let string_count = raw.styles.strings.len();
        let mut styles: Vec<BTreeMap<String, String>> = Vec::with_capacity(raw.styles.maps.len());
        for map in &raw.styles.maps {
            let mut out = BTreeMap::new();
            for [k, v] in map {
                if *k >= string_count || *v >= string_count {
                    bail!("style string index out of range in {}", file.display());
                }
                out.insert(
                    raw.styles.strings[*k].clone(),
                    raw.styles.strings[*v].clone(),
                );
            }
            if let Some(opacity) = out.get_mut("opacity") {
                *opacity = two_digits(opacity);
            }
            styles.push(out);
        }
        let mut nodes = Vec::with_capacity(raw.nodes.len());
        let mut children = vec![Vec::new(); raw.nodes.len()];
        let mut has_text = vec![false; raw.nodes.len()];
        let mut has_ink = vec![false; raw.nodes.len()];
        let mut said = vec![0u64; raw.nodes.len()];
        for (index, node) in raw.nodes.iter().enumerate() {
            // Nodes are in document order: a parent always precedes its children. Anything
            // else (out-of-range or cyclic parents) is a corrupt capture, not something to walk.
            if let Some(parent) = node.parent
                && parent >= index
            {
                bail!(
                    "node {index} in {} has parent {parent} that does not precede it",
                    file.display()
                );
            }
            match node.kind.as_str() {
                "element" => {
                    let style = node.style.context("element without style")?;
                    if style >= styles.len() {
                        bail!("style index out of range in {}", file.display());
                    }
                    if let Some(parent) = node.parent {
                        children[parent].push(index);
                    }
                    let mut pseudo = BTreeMap::new();
                    for (k, v) in node.pseudo.iter().flatten() {
                        if *v >= styles.len() {
                            bail!(
                                "pseudo-element style index out of range in {}",
                                file.display()
                            );
                        }
                        pseudo.insert(k.trim_start_matches(':').to_string(), *v);
                    }
                    nodes.push(Some(Element {
                        parent: node.parent,
                        tag: node.tag.clone().unwrap_or_default().to_ascii_lowercase(),
                        attributes: node
                            .attributes
                            .iter()
                            .flatten()
                            .map(|a| {
                                let from = (document.as_ref(), page.as_ref());
                                let (name, value) = attribute(&a.name, &a.value, from);
                                match name.as_str() {
                                    "style" => (name, whole_opacity(&value)),
                                    _ => (name, value),
                                }
                            })
                            .collect(),
                        style,
                        pseudo,
                        checked: node.control.as_ref().and_then(|c| c.checked),
                        bounds: (node.bounds.as_ref())
                            .filter(|b| b.width > 0.0 && b.height > 0.0)
                            .map(|b| [b.x, b.y, b.width, b.height]),
                    }));
                }
                _ => {
                    if let (Some(parent), Some(text)) = (node.parent, &node.value) {
                        // Browsers still treat whitespace-only text as content for :empty.
                        if !text.is_empty() {
                            has_text[parent] = true;
                        }
                        if !text.trim().is_empty() {
                            has_ink[parent] = true;
                            said[index] = number_of(text);
                        }
                    }
                    nodes.push(None);
                }
            }
        }
        for (index, node) in raw.nodes.iter().enumerate().rev() {
            if let Some(parent) = node.parent {
                said[parent] = said[parent].wrapping_add(said[index]);
            }
        }
        // Element children only: keep the list of element ids per parent.
        let children: Vec<Vec<usize>> = children
            .into_iter()
            .map(|list| list.into_iter().filter(|&i| nodes[i].is_some()).collect())
            .collect();
        let shadow_roots = raw
            .surfaces
            .iter()
            .filter(|(_, s)| s.kind == "shadow" || !s.css.is_empty())
            .filter_map(|(k, _)| k.parse().ok())
            .collect();
        self.snapshots.push(Snapshot {
            label,
            file,
            sha256,
            url: raw.url,
            width: raw.viewport.width,
            height: raw.viewport.height,
            color_scheme: raw.color_scheme,
            recorded: Arc::new(Recorded::none(nodes.len())),
            state_of: Vec::new(),
            nodes,
            has_text,
            has_ink,
            children,
            said,
            styles,
            sheets,
            shadow_roots,
            animated: raw
                .animation_states
                .keys()
                .filter_map(|k| k.parse().ok())
                .collect(),
            scrolled: Scrolled::new(),
            scrolled_unmatched: 0,
            scrolled_source: None,
            page,
            document,
            made_way: raw.made_way,
        });
        Ok(())
    }
}

impl Snapshot {
    pub fn element(&self, node: usize) -> Option<&Element> {
        self.nodes.get(node).and_then(Option::as_ref)
    }

    pub fn elements(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.as_ref().map(|_| i))
    }

    /// Match the `changed` elements of a scrolled-state file (read and checked by
    /// `ScrolledState::read`, see `scripts/tokens/collect-scrolled-state.js`) to this
    /// snapshot's by their child path below `<body>` (verifying the tag and first class); entries
    /// that do not match are counted. Only elements the file lists as `shown` (visible at the end
    /// of the scroll and in the page's flow) are kept: one that is hidden again, under a faded-out
    /// ancestor or in a pinned layer does not start in its end state.
    pub fn attach_scrolled(&mut self, state: &ScrolledState) {
        self.scrolled_source = Some(state.origin());
        let shown: std::collections::HashSet<&str> =
            state.shown.iter().map(String::as_str).collect();
        let body = self
            .elements()
            .find(|&n| self.element(n).is_some_and(|e| e.tag == "body"));
        let Some(body) = body else {
            return;
        };
        for (path, tag, class, diff) in &state.changed {
            let mut node = Some(body);
            for step in path.split('.') {
                node = step
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| node.and_then(|n| self.element_children(n).get(i).copied()));
            }
            let matched = node.filter(|&n| {
                self.tag(n) == tag
                    && (class.is_empty()
                        || self
                            .attr(n, "class")
                            .is_some_and(|c| c.split_whitespace().next() == Some(class.as_str())))
            });
            let Some(n) = matched else {
                self.scrolled_unmatched += 1;
                continue;
            };
            if !shown.contains(path.as_str()) {
                continue;
            }
            let props: Vec<(String, String, String)> = diff
                .iter()
                .map(|(p, (load, end))| (p.clone(), load.clone(), end.clone()))
                .collect();
            self.scrolled.insert(n, props);
        }
    }

    /// Add what operating the controls showed. The numbers are those of this snapshot.
    pub fn attach_recorded(&mut self, recorded: Arc<Recorded>) {
        if recorded.nodes.is_empty() && recorded.states.is_empty() {
            return;
        }
        let make_way = |css: &String| match self.made_way && css.contains("--tw-") {
            true => make_way(css),
            false => css.clone(),
        };
        let from = (self.document.as_ref(), self.page.as_ref());
        let roots: BTreeSet<usize> = recorded.roots().collect();
        let count = recorded.at_rest + recorded.nodes.len();
        self.children.resize(count, Vec::new());
        self.has_text.resize(count, false);
        self.has_ink.resize(count, false);
        for (id, node) in (recorded.at_rest..).zip(&recorded.nodes) {
            let parent = node.parent.unwrap_or(0);
            self.nodes.push(match &node.content {
                evidence::Content::Element {
                    tag,
                    attributes,
                    style,
                    pseudo,
                    control,
                    bounds,
                    ..
                } => {
                    if !roots.contains(&id) {
                        self.children[parent].push(id);
                    }
                    let attributes = attributes.iter().map(|a| {
                        let (name, value) = attribute(&a.name, &a.value, from);
                        let value = match name.as_str() {
                            "style" => make_way(&value),
                            _ => value,
                        };
                        (name, value)
                    });
                    let pseudo = pseudo.iter();
                    Some(Element {
                        parent: node.parent,
                        tag: tag.to_ascii_lowercase(),
                        attributes: attributes.collect(),
                        style: *style,
                        pseudo: pseudo
                            .map(|(k, v)| (k.trim_start_matches(':').to_string(), *v))
                            .collect(),
                        checked: control.as_ref().and_then(|c| c.checked),
                        bounds: (bounds.width > 0.0 && bounds.height > 0.0).then_some([
                            bounds.x,
                            bounds.y,
                            bounds.width,
                            bounds.height,
                        ]),
                    })
                }
                evidence::Content::Text { value } => {
                    if !roots.contains(&id) {
                        self.has_text[parent] |= !value.is_empty();
                        self.has_ink[parent] |= !value.trim().is_empty();
                    }
                    None
                }
            });
        }
        self.styles.extend(recorded.styles.iter().map(|style| {
            let style = style.iter();
            style.map(|(k, v)| (make_way(k), make_way(v))).collect()
        }));
        self.state_of = recorded.state_of();
        self.recorded = recorded;
    }

    /// The state that adds a node; `None` for one that is there at rest.
    pub fn added_by(&self, node: usize) -> Option<usize> {
        Some(self.state_of[node.checked_sub(self.recorded.at_rest)?])
    }

    /// The width of the page at which the element was seen.
    pub fn seen_at(&self, node: usize) -> u32 {
        self.added_by(node)
            .map_or(self.width, |state| self.recorded.widths[state])
    }

    /// The elements of the page as nobody has touched it.
    pub fn resting(&self) -> impl Iterator<Item = usize> + '_ {
        self.elements().take_while(|n| *n < self.recorded.at_rest)
    }

    /// Does the element have non-whitespace text of its own?
    pub fn has_own_text(&self, node: usize) -> bool {
        self.has_ink.get(node).copied().unwrap_or(false)
    }

    pub fn computed(&self, node: usize) -> Option<&BTreeMap<String, String>> {
        self.element(node).map(|e| &self.styles[e.style])
    }

    /// Has the element a box? Not below `display: none`.
    pub fn is_displayed(&self, node: usize) -> bool {
        let mut up = std::iter::successors(Some(node), |&n| self.parent(n));
        !up.any(|n| {
            let display = self.computed(n).and_then(|c| c.get("display"));
            display.is_some_and(|d| d == "none")
        })
    }

    pub fn root_font_size_px(&self) -> Option<f64> {
        let root = self
            .elements()
            .find(|&i| self.nodes[i].as_ref().is_some_and(|e| e.parent.is_none()))?;
        let value = self.computed(root)?.get("font-size")?;
        value.strip_suffix("px")?.parse().ok()
    }
}

impl Dom for Snapshot {
    fn tag(&self, node: usize) -> &str {
        self.element(node).map_or("", |e| e.tag.as_str())
    }
    fn attr(&self, node: usize, name: &str) -> Option<&str> {
        self.element(node)?
            .attributes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    fn parent(&self, node: usize) -> Option<usize> {
        self.element(node)?.parent
    }
    fn element_children(&self, node: usize) -> &[usize] {
        self.children.get(node).map_or(&[], Vec::as_slice)
    }
    fn is_empty(&self, node: usize) -> bool {
        self.element_children(node).is_empty() && !self.has_text.get(node).copied().unwrap_or(false)
    }
    fn state(&self, node: usize, name: &str) -> Tri {
        let has = |attr: &str| self.attr(node, attr).is_some();
        let tag = self.tag(node);
        let form_control = matches!(tag, "input" | "select" | "textarea" | "button");
        match name {
            "checked" => match (tag, self.element(node).and_then(|e| e.checked)) {
                ("input" | "option", Some(value)) => value.into(),
                ("input" | "option", None) => Tri::Unknown,
                _ => Tri::No,
            },
            "disabled" => (form_control && has("disabled")).into(),
            "enabled" => (form_control && !has("disabled")).into(),
            "required" => (form_control && has("required")).into(),
            "optional" => (form_control && !has("required")).into(),
            "open" => (matches!(tag, "details" | "dialog") && has("open")).into(),
            // A resting snapshot: nothing is hovered, focused or pressed.
            "hover" | "active" | "focus" | "focus-visible" | "focus-within" => Tri::No,
            _ => Tri::Unknown,
        }
    }
}
