//! Scrolls a captured page from its top to its end and back, and records what that does
//! (`evidence::motion`). The page is loaded once more for it, before anything was done to it.
use super::*;
use crate::evidence::motion::{self, Canvas, Motion, Moving, Place as Box, Track};

pub(super) const SCRIPT: &str = include_str!("scroll.js");
pub(super) const MOVING: &str = include_str!("moving.js");

/// What the page answers (`scroll.js`).
#[derive(Debug, Default, Deserialize)]
struct Seen {
    bottom: f64,
    whole: bool,
    /// It is no page that is scrolled, but something in it.
    inside: bool,
    back: bool,
    restless: usize,
    tracks: Vec<Track>,
    boxes: Vec<Box>,
    canvases: Vec<Canvas>,
    moving: Vec<Moving>,
}

impl Operator<'_> {
    /// Scroll one page at every size. Whatever goes wrong, the page stays captured.
    pub(super) fn scroll(&self, snapshots: &[String], door: &Door) -> usize {
        let mut changes = Vec::new();
        for snapshot in snapshots {
            let scrolled = evidence::load_with_digest(self.root, Path::new(snapshot))
                .and_then(|(capture, sha256)| self.scroll_at(snapshot, &capture, &sha256, door));
            match scrolled {
                Ok(motion) => {
                    let size = &motion.viewport;
                    changes.push(format!(
                        "{} at {}x{}{}",
                        motion.tracks.len() + motion.canvases.len() + motion.moving.len(),
                        size.width,
                        size.height,
                        if motion.whole {
                            ""
                        } else {
                            " (not to the end)"
                        }
                    ));
                }
                Err(error) => println!("    {snapshot}: not scrolled: {error:#}"),
            }
        }
        if let Some(first) = changes.first().and(snapshots.first()) {
            println!("    {first}: changes by scrolling {}", changes.join(", "));
        }
        changes.len()
    }

    fn scroll_at(
        &self,
        snapshot: &str,
        capture: &Capture,
        sha256: &str,
        door: &Door,
    ) -> Result<Motion> {
        let mut session = Session::new(self, door, snapshot, capture, sha256);
        session.scrolls = true;
        let seen = session.scrolled(self.options.scrolling);
        session.close();
        // What went wrong is kept as well: the page was scrolled, and nobody knows what it does.
        let (seen, failed) = match seen {
            Ok(seen) => (seen, None),
            Err(error) => (Seen::default(), Some(format!("{error:#}"))),
        };
        let mut motion = Motion {
            schema_version: 1,
            url: session.out.url,
            viewport: session.out.viewport,
            snapshot_sha256: session.out.snapshot_sha256,
            source: session.out.source,
            bottom: seen.bottom,
            whole: seen.whole,
            back: seen.back,
            tracks: seen.tracks,
            boxes: seen.boxes,
            canvases: seen.canvases,
            moving: seen.moving,
            restless: seen.restless,
            issues: Vec::new(),
        };
        let (code, detail) = match &failed {
            Some(why) => (motion::FAILED, why.clone()),
            None if seen.inside => (
                motion::INSIDE,
                "something in the page is scrolled instead of the page".to_owned(),
            ),
            None => (
                "not_to_the_end",
                format!("there was time for the first {} pixels only", motion.bottom),
            ),
        };
        if !motion.whole {
            motion.issues.push(issue(code, &detail));
        }
        motion.fit(|node| motion::is_element(capture, node))?;
        motion.check(capture, sha256)?;
        motion::write(self.root, Path::new(snapshot), &motion)?;
        ensure!(failed.is_none(), "{detail}");
        Ok(motion)
    }
}

impl Session<'_> {
    fn scrolled(&mut self, time: Duration) -> Result<Seen> {
        self.load()?;
        let milliseconds = time.as_millis();
        self.line()?.evaluate(&format!(
            "(mochiScroll.start(mochiOperate.numbers(), {milliseconds}), '')"
        ))?;
        // The way back may take a third more, and what goes on moving 100 seconds (`moving.js`).
        let end = Instant::now() + time * 3 / 2 + Duration::from_secs(150);
        loop {
            let answer = self
                .line()?
                .evaluate("(async()=>mochiOperate.say(await mochiScroll.wait(20000)))()")?;
            let seen: Option<Seen> = serde_json::from_str(&answer).context("scroll")?;
            if let Some(seen) = seen {
                return Ok(seen);
            }
            ensure!(Instant::now() < end, "scrolling the page takes too long");
        }
    }
}
