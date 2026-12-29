//! What scrolling a captured page does (`src/operate/scroll.rs`), stored beside the snapshot of
//! the page: `reconstruction/motion/<snapshot file name>`.
use super::{operated::Source, *};

/// The most looks and canvases of one page.
const MAX_TRACKS: usize = 20_000;
const MAX_CANVASES: usize = 64;
const MAX_MOVING: usize = 64;
/// The most shapes and frames of a drawing that moves.
const MAX_PARTS: usize = 400;
const MAX_FRAMES: usize = 4000;
/// What a page can add to a drawing.
const SHAPES: [&str; 7] = [
    "path", "circle", "ellipse", "line", "rect", "polyline", "polygon",
];
/// The attributes that say where a shape is. Everything else that moves is a style.
const GEOMETRY: [&str; 16] = [
    "d",
    "points",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "width",
    "height",
    "transform",
];

/// The codes of the issues that say why nothing is known of a page.
pub const FAILED: &str = "not_scrolled";
pub const INSIDE: &str = "scrolls_inside";

/// A page at one size, scrolled from its top to its end and back.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub schema_version: u32,
    pub url: String,
    pub viewport: Viewport,
    /// SHA-256 of the snapshot file whose node numbers are used.
    pub snapshot_sha256: String,
    pub source: Source,
    /// How far the page was scrolled, in pixels, and whether that is its end.
    pub bottom: f64,
    pub whole: bool,
    /// It was scrolled back to its top too: what never went back stays for good.
    pub back: bool,
    pub tracks: Vec<Track>,
    /// Where the elements of the tracks stand, and those around them, with the page at its top.
    pub boxes: Vec<Place>,
    pub canvases: Vec<Canvas>,
    /// Drawings (`<svg>`) that a script goes on moving, whether somebody scrolls or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moving: Vec<Moving>,
    /// Properties that change all the time, whether somebody scrolls or not. They are left out.
    pub restless: usize,
    pub issues: Vec<Issue>,
}

/// A property of an element, or a custom property that a script writes on it, wherever it
/// changed: how far the page was scrolled, and the value once everything had come to rest.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub node: usize,
    pub property: String,
    /// On the way down. The first one is the value at the top.
    pub down: Vec<(f64, String)>,
    /// On the way back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub up: Vec<(f64, String)>,
    /// Milliseconds from the scrolling until it begins to change, and until it has changed.
    pub delay: u32,
    pub duration: u32,
    /// An animation keeps the value when it is over, above what any rule says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub node: usize,
    pub top: f64,
    pub height: f64,
    pub position: String,
}

/// What a canvas showed: as shapes, or as a picture where shapes cannot say it.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Canvas {
    pub node: usize,
    /// In pixels of the page.
    pub width: f64,
    pub height: f64,
    /// Most of it moves by itself: this is one moment of it.
    pub alive: bool,
    /// What it showed at different places of the page.
    pub frames: Vec<Frame>,
    /// A picture as a `data:` address.
    pub picture: Option<String>,
    /// Why there are no shapes: what it was drawn with.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub y: f64,
    #[serde(rename = "frame")]
    pub shapes: Vec<Shape>,
}

/// A path with its paint.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    pub alpha: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<String>,
    pub path: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Part {
    /// Middle and radius.
    Circle { circle: [f64; 3] },
    Line {
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closed: bool,
    },
}

/// A drawing that goes on moving, and how that repeats.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Moving {
    /// The `<svg>`; `None` for one that the page added.
    pub node: Option<usize>,
    /// How far the page was scrolled when it began.
    pub y: f64,
    /// None where nobody found out how it repeats.
    pub parts: Vec<MovingPart>,
}

/// What a shape does from when the page was scrolled to where its drawing begins to move. It comes to
/// the end of its frames, waits, and goes on where it was at `from`, once every so many milliseconds.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MovingPart {
    pub node: Option<usize>,
    /// For a shape that the page added.
    pub own: Option<Own>,
    /// The attributes that change, and `style opacity` for a style.
    pub names: Vec<String>,
    pub from: f64,
    pub every: f64,
    /// Milliseconds, and the value of each name.
    pub frames: Vec<(f64, Vec<String>)>,
}

/// A shape that a script adds to a drawing.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    /// What it is added to.
    pub inside: usize,
    pub tag: String,
    /// The attributes that make it look as it does.
    pub look: BTreeMap<String, String>,
}

impl MovingPart {
    fn is_sound(&self, is_element: &impl Fn(usize) -> bool) -> bool {
        let word = |name: &str| {
            let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            !name.is_empty()
                && name.len() <= 100
                && name.chars().all(is_plain)
                && !name.to_ascii_lowercase().starts_with("on")
        };
        let moves = |name: &String| match name.strip_prefix("style ") {
            Some(style) => word(style),
            None => GEOMETRY.contains(&name.as_str()),
        };
        let own = match (&self.node, &self.own) {
            (Some(node), None) => is_element(*node),
            (None, Some(own)) => {
                is_element(own.inside)
                    && SHAPES.contains(&own.tag.as_str())
                    && own.look.keys().all(|name| word(name))
                    && own.look.values().all(|v| v.len() <= MAX_VALUE / 16)
            }
            _ => false,
        };
        let mut before = f64::NEG_INFINITY;
        let frames = self.frames.iter().all(|(at, values)| {
            let later = at.is_finite() && *at >= before;
            before = *at;
            let short = values.iter().all(|v| v.len() <= MAX_VALUE / 16);
            later && short && values.len() == self.names.len()
        });
        let times = self.from.is_finite() && self.every.is_finite() && self.every >= 50.0;
        let count = (1..=MAX_FRAMES).contains(&self.frames.len());
        own && frames && times && count && !self.names.is_empty() && self.names.iter().all(moves)
    }
}

pub(crate) fn is_element(capture: &Capture, node: usize) -> bool {
    let node = capture.nodes.get(node);
    node.is_some_and(|n| matches!(n.content, Content::Element { .. }))
}

impl Motion {
    /// Where what scrolling a page does is kept.
    pub fn path(snapshot: &Path) -> Option<std::path::PathBuf> {
        Some(Path::new("reconstruction/motion").join(snapshot.file_name()?))
    }

    /// Leave out what is too much, and say so: the rest is still worth having.
    pub(crate) fn fit(&mut self, is_element: impl Fn(usize) -> bool) -> Result<()> {
        let count = |m: &Motion| m.tracks.len() + m.canvases.len() + m.moving.len();
        let had = count(self);
        self.tracks.retain(|t| {
            let mut values = t.down.iter().chain(&t.up);
            is_element(t.node) && values.all(|(_, v)| v.len() <= MAX_VALUE / 16)
        });
        self.tracks.truncate(MAX_TRACKS);
        self.canvases.retain(|c| is_element(c.node));
        self.canvases.truncate(MAX_CANVASES);
        self.moving.retain(|m| m.node.is_some_and(&is_element));
        self.moving.truncate(MAX_MOVING);
        for moving in &mut self.moving {
            // Half of a drawing that moves looks worse than one that stands still.
            let sound = moving.parts.iter().all(|p| p.is_sound(&is_element));
            if !sound || moving.parts.len() > MAX_PARTS {
                moving.parts.clear();
            }
        }
        // Pictures and shapes take the most.
        while serde_json::to_vec(self)?.len() as u64 > MAX_BYTES - 4096 {
            let size = |c: &Canvas| serde_json::to_vec(c).map_or(0, |c| c.len());
            let largest = (0..self.canvases.len()).max_by_key(|i| size(&self.canvases[*i]));
            match largest {
                Some(largest) => drop(self.canvases.remove(largest)),
                None if !self.moving.is_empty() => drop(self.moving.pop()),
                None => self.tracks.truncate(self.tracks.len() / 2),
            }
        }
        let left_out = had - count(self);
        if left_out > 0 {
            self.issues.push(Issue {
                code: "too_much".into(),
                detail: format!(
                    "{left_out} changes, canvases and moving drawings of the page are left out"
                ),
                node: None,
            });
        }
        Ok(())
    }

    /// Check the file against the snapshot it is stored for.
    pub fn check(&self, capture: &Capture, sha256: &str) -> Result<()> {
        ensure!(self.schema_version == 1, "unsupported version of motion");
        ensure!(
            self.snapshot_sha256 == sha256,
            "the page was scrolled for another snapshot (recaptured since?)"
        );
        ensure!(
            self.url == capture.url && self.viewport == capture.viewport,
            "motion disagrees with its snapshot"
        );
        ensure!(
            self.tracks.len() <= MAX_TRACKS
                && self.boxes.len() <= MAX_NODES
                && self.canvases.len() <= MAX_CANVASES
                && self.moving.len() <= MAX_MOVING
                && self.issues.len() <= 32,
            "motion limit exceeded"
        );
        let is_element = |node: usize| is_element(capture, node);
        let nodes = (self.tracks.iter().map(|t| t.node))
            .chain(self.boxes.iter().map(|b| b.node))
            .chain(self.canvases.iter().map(|c| c.node))
            .chain(self.moving.iter().filter_map(|m| m.node));
        for node in nodes {
            ensure!(is_element(node), "motion names node {node}, no element");
        }
        for track in &self.tracks {
            ensure!(
                !track.down.is_empty() && !track.property.is_empty(),
                "a track without a value"
            );
            let values = track.down.iter().chain(&track.up);
            for (y, value) in values {
                ensure!(
                    y.is_finite() && *y >= 0.0 && value.len() <= MAX_VALUE,
                    "invalid value in a track"
                );
            }
        }
        for moving in &self.moving {
            let sound = moving.parts.iter().all(|p| p.is_sound(&is_element));
            ensure!(
                sound && moving.y.is_finite() && moving.parts.len() <= MAX_PARTS,
                "invalid shape in a drawing that moves"
            );
        }
        for canvas in &self.canvases {
            ensure!(
                canvas
                    .picture
                    .as_ref()
                    .is_none_or(|p| p.starts_with("data:image/")),
                "the picture of a canvas is none"
            );
        }
        Ok(())
    }

    /// What scrolling the page of a snapshot does, if somebody looked.
    pub fn load(root: &Path, snapshot: &Path, capture: &Capture) -> Result<Option<Motion>> {
        let relative = Motion::path(snapshot).context("snapshot file name")?;
        let path = util::checked_path(root, &root.join(relative))?;
        if !path.is_file() {
            return Ok(None);
        }
        let (_, digest) = load_with_digest(root, snapshot)?;
        read(&path, capture, &digest).map(Some)
    }
}

fn read(path: &Path, capture: &Capture, digest: &str) -> Result<Motion> {
    let name = || format!("{}", path.display());
    let bytes = bounded_read(path, MAX_BYTES).with_context(name)?;
    let motion: Motion = serde_json::from_slice(&bytes).with_context(name)?;
    motion.check(capture, digest).with_context(name)?;
    Ok(motion)
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub file: String,
    pub source: Source,
    pub tracks: usize,
    pub canvases: usize,
    pub whole: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<String>,
}

/// Validate every motion file of a capture against its snapshot.
pub(super) fn inventory(root: &Path, captures: &[PageSummary]) -> Result<Vec<Summary>> {
    let directory = util::checked_path(root, &root.join("reconstruction/motion"))?;
    if !directory.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in directory.read_dir()? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") {
            files.push(path);
            ensure!(files.len() <= 1000, "motion file limit exceeded");
        }
    }
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let path = util::checked_path(root, &path)?;
        let name = path.file_name().context("motion file name")?;
        let snapshot = Path::new("reconstruction/pages").join(name);
        ensure!(
            captures.iter().any(|c| Path::new(&c.snapshot) == snapshot),
            "{}: motion has no snapshot",
            path.display()
        );
        let (capture, digest) = load_with_digest(root, &snapshot)?;
        let motion = read(&path, &capture, &digest)?;
        out.push(Summary {
            file: path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/"),
            source: motion.source,
            tracks: motion.tracks.len(),
            canvases: motion.canvases.len(),
            whole: motion.whole,
            issues: motion.issues.into_iter().map(|i| i.code).collect(),
        });
    }
    Ok(out)
}

/// Write what scrolling a page does, in place of what was seen before.
pub(crate) fn write(root: &Path, snapshot: &Path, motion: &Motion) -> Result<()> {
    let relative = Motion::path(snapshot).context("snapshot file name")?;
    let bytes = serde_json::to_vec(motion)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "motion exceeds 16 MiB");
    let path = util::checked_path(root, &root.join(&relative))?;
    if path.exists() {
        util::atomic_replace(&path, &bytes)
    } else {
        write_new(root, &relative, &bytes).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_too_much_is_left_out_and_the_rest_stays() {
        let track = |node: usize, value: String| Track {
            node,
            property: "opacity".into(),
            down: vec![(0.0, value)],
            up: Vec::new(),
            delay: 0,
            duration: 0,
            kept: false,
        };
        let canvas = |node: usize| Canvas {
            node,
            width: 1.0,
            height: 1.0,
            alive: false,
            frames: Vec::new(),
            picture: Some("x".repeat(if node == 3 { 17 << 20 } else { 10 })),
            why: None,
        };
        let mut motion = Motion {
            schema_version: 1,
            url: String::new(),
            viewport: "375x812".parse().unwrap(),
            snapshot_sha256: String::new(),
            source: Source::Live,
            bottom: 0.0,
            whole: true,
            back: true,
            tracks: vec![
                track(1, "0".into()),
                track(2, "0".into()),
                track(1, "0".repeat(MAX_VALUE)),
            ],
            boxes: Vec::new(),
            canvases: (3..=70).map(canvas).collect(),
            moving: Vec::new(),
            restless: 0,
            issues: Vec::new(),
        };
        motion.fit(|node| node != 2).unwrap();
        assert_eq!(motion.tracks.len(), 1);
        assert_eq!(motion.canvases.len(), MAX_CANVASES - 1);
        assert_eq!(motion.canvases[0].node, 4);
        assert_eq!(motion.issues[0].code, "too_much");
    }

    #[test]
    fn a_drawing_stands_still_if_one_of_its_shapes_makes_no_sense() {
        let part = |node: Option<usize>, own: Option<Own>, name: &str| MovingPart {
            node,
            own,
            names: vec![name.into(), "style opacity".into()],
            from: 0.0,
            every: 4000.0,
            frames: vec![
                (0.0, vec!["1".into(), "0".into()]),
                (900.0, vec!["2".into(), "1".into()]),
            ],
        };
        let own = |tag: &str, name: &str| Own {
            inside: 1,
            tag: tag.into(),
            look: BTreeMap::from([(name.to_string(), "1".to_string())]),
        };
        let is_sound = |part: MovingPart| part.is_sound(&|node| node == 1);
        assert!(is_sound(part(Some(1), None, "d")));
        assert!(is_sound(part(None, Some(own("circle", "fill")), "cx")));
        assert!(!is_sound(part(Some(2), None, "d")));
        assert!(!is_sound(part(Some(1), None, "onclick")));
        assert!(!is_sound(part(None, None, "d")));
        assert!(!is_sound(part(None, Some(own("script", "fill")), "x")));
        assert!(!is_sound(part(None, Some(own("circle", "onload")), "cx")));
        let mut backwards = part(Some(1), None, "d");
        backwards.frames.reverse();
        assert!(!is_sound(backwards));
        let mut short = part(Some(1), None, "d");
        short.frames[1].1.pop();
        assert!(!is_sound(short));
    }
}
