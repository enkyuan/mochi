//! What was recorded of one property (`evidence::motion::Track`), as what a script would say:
//! steps that are taken at a place, or a value that follows the scrolling.
use super::value::{Value, alike};
use crate::evidence::motion::Track;

/// How far apart the places are that were looked at (`src/operate/scroll.js`).
const STEP: f64 = 50.0;
const FIRST: [f64; 4] = [2.0, 12.0, 28.0, 50.0];
/// A change that is shorter was there at once: looking takes time too.
const AT_ONCE: u32 = 150;
/// What begins later than this after the page came to a place has another reason, unless the way
/// up takes it back at that place.
const TOO_LATE: u32 = 3000;
/// How far the page is scrolled from one change to the next, on average, where that is no beat:
/// looking at so many places takes several seconds.
const RARE: f64 = 1000.0;

/// The place that was looked at before this one.
fn before(y: f64) -> f64 {
    match FIRST.iter().position(|f| *f >= y) {
        Some(0) => 0.0,
        Some(i) => FIRST[i - 1],
        None => ((y - 1.0) / STEP).floor() * STEP,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Course {
    Steps(Vec<(f64, Value)>),
    /// Places and values, with a straight way from one to the next.
    Follows(Vec<(f64, Value)>),
}

/// Where a step is taken back on the way up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Back {
    At(f64),
    /// Wherever the page is scrolled up: a header that hides on the way down.
    Up,
}

#[derive(Debug, Clone)]
pub struct Change {
    pub rest: Value,
    pub course: Course,
    /// Where the first step is taken back, when that is elsewhere.
    pub back: Option<Back>,
    pub once: bool,
    pub delay: u32,
    pub duration: u32,
    /// An animation keeps the look when it is over.
    pub holds: bool,
    /// Nobody sees it alone, see [`Change::settled`].
    pub is_quiet: bool,
    /// It goes on from the look that steps before it end with, see [`Change::all`].
    pub goes_on: bool,
    /// The places where something changed: what changes at the same ones belongs together.
    pub places: Vec<u32>,
    /// Between which places its only step is taken, and between which it is taken back.
    pub taken: Option<(f64, f64)>,
    pub undone: Option<(f64, f64)>,
    /// Others that do the same say more exactly where that is.
    pub is_exact: bool,
}

/// What `none` is as a matrix.
const STILL: &str = "matrix(1, 0, 0, 1, 0, 0)";

impl Change {
    /// A `transform` that comes to do nothing. It is not `none`: the browser sets the text of such
    /// an element at other fractions of a pixel. It belongs to what else changes there.
    fn settled(track: &Track) -> Option<Change> {
        let is_nothing = |(_, v): &(f64, String)| v == "none" || v == STILL;
        let (_, first) = track.down.first()?;
        let (y, _) = track.down.iter().find(|(_, v)| v == STILL)?;
        if track.property != "transform" || first != "none" || !track.down.iter().all(is_nothing) {
            return None;
        }
        let place = (before(*y) + y) / 2.0;
        Some(Change {
            rest: Value::parse("none"),
            course: Course::Steps(vec![(place, Value::parse("translateY(0px)"))]),
            back: None,
            once: true,
            delay: 0,
            duration: 0,
            holds: false,
            is_quiet: true,
            goes_on: false,
            places: vec![*y as u32],
            taken: None,
            undone: None,
            is_exact: false,
        })
    }

    /// What appears when it comes into sight and fades with the scrolling later on changes for two
    /// reasons: the steps have times and ways back of their own, and what follows has none.
    pub fn all(track: &Track, back: bool, bottom: f64) -> Vec<Change> {
        let apart = Change::apart(track, back).and_then(|(steps, follows)| {
            let steps = Change::of(&steps, back, bottom)?;
            let follows = Change::of(&follows, back, bottom)?;
            let is_so = matches!(steps.course, Course::Steps(_))
                && matches!(follows.course, Course::Follows(_));
            is_so.then(|| {
                let follows = Change {
                    goes_on: true,
                    delay: 0,
                    duration: 0,
                    ..follows
                };
                vec![steps, follows]
            })
        });
        apart.unwrap_or_else(|| Change::of(track, back, bottom).into_iter().collect())
    }

    /// The track up to where it begins to follow the scrolling, and from there.
    fn apart(track: &Track, back: bool) -> Option<(Track, Track)> {
        let Track { down, up, .. } = track;
        // An animation that keeps the look is more than what follows could say.
        if track.kept || back && up.is_empty() {
            return None;
        }
        let begins = (2..down.len()).find(|i| before(down[*i].0) == down[*i - 1].0)? - 1;
        let between = &down.get(begins.checked_sub(1).filter(|i| *i > 0)?)?.1;
        let is_between = |(_, v): &(f64, String)| Value::parse(v).is_near(&Value::parse(between));
        let undone = up.iter().rposition(is_between).map(|i| i + 1);
        let undone = undone.or(up.is_empty().then_some(0))?;
        let part = |down: &[(f64, String)], up: &[(f64, String)]| Track {
            down: down.to_vec(),
            up: up.to_vec(),
            ..track.clone()
        };
        Some((
            part(&down[..begins], &up[undone..]),
            part(&down[begins - 1..], &up[..undone]),
        ))
    }

    /// `None` for what nobody would see. `back`: the page was scrolled back to its top as well,
    /// from `bottom`.
    pub fn of(track: &Track, back: bool, bottom: f64) -> Option<Change> {
        if let Some(change) = Change::settled(track) {
            return Some(change);
        }
        let texts: Vec<&str> = (track.down.iter().chain(&track.up))
            .map(|(_, v)| v.as_str())
            .collect();
        let mut values = alike(&track.property, &texts);
        let up_values = values.split_off(track.down.len());
        let mut down: Vec<(f64, Value)> =
            (track.down.iter().map(|(y, _)| *y)).zip(values).collect();
        down.dedup_by(|b, a| a.1.is_near(&b.1) && a.1 == b.1);
        let rest = down.first()?.1.clone();
        let least = match track.property.as_str() {
            "opacity" | "stroke-opacity" | "fill-opacity" => 0.1,
            _ => 0.01,
        };
        let seen = |v: &Value| !v.is_like(&rest) || v.distance(&rest) >= least;
        if !down.iter().any(|(_, v)| seen(v)) {
            return None;
        }
        // What goes back and forth between the same looks beats, wherever the page is, unless the
        // way up takes each of these changes back where it was made. Nothing beats so slowly that
        // the page is scrolled a long way in between.
        let again = |i: &usize| {
            let [first, between, last] = [2, 1, 0].map(|n| &down[*i - n].1);
            last.is_near(first) && !between.is_near(first) && !between.is_near(last)
        };
        let is_rare =
            down.len() > 2 && down[down.len() - 1].0 - down[1].0 >= RARE * (down.len() - 2) as f64;
        if (2..down.len()).filter(again).count() > 2
            && !is_rare
            && !is_taken_back(&down, &track.up, &up_values)
        {
            return None;
        }
        if track.delay > TOO_LATE && !is_taken_back(&down, &track.up, &up_values) {
            return None;
        }
        settle(&mut down);
        let is_next = |i: usize| i > 1 && before(down[i].0) == down[i - 1].0;
        let in_a_row = (0..down.len()).filter(|i| is_next(*i)).count();
        let mixes = down.iter().all(|(_, v)| !v.numbers.is_empty());
        let one = down.iter().all(|(_, v)| v.is_like(&rest));
        let follows = mixes && (in_a_row > 1 || (one && in_a_row == 1 && track.duration < AT_ONCE));
        let places = down[1..].iter().map(|(y, _)| *y as u32).collect();
        let goes_back = !track.up.is_empty();
        let mut change = Change {
            once: back && !goes_back && !follows,
            rest,
            back: None,
            delay: if track.delay < AT_ONCE {
                0
            } else {
                track.delay
            },
            duration: if track.duration < 60 {
                0
            } else {
                track.duration
            },
            holds: track.kept,
            is_quiet: false,
            goes_on: false,
            places,
            taken: None,
            undone: None,
            is_exact: false,
            course: Course::Steps(Vec::new()),
        };
        if follows {
            change.course = Course::Follows(simple(samples(&down)));
            return Some(change);
        }
        let mut steps: Vec<(f64, Value)> = Vec::new();
        for (y, value) in down.into_iter().skip(1) {
            steps.push(((before(y) + y) / 2.0, value));
        }
        if let [_] = steps.as_slice() {
            let to = f64::from(change.places[0]);
            change.taken = Some((before(to), to));
        }
        // On the way back it changed between `y` and the place before, 100 pixels further down.
        if let ([step], Some((y, _))) = (steps.as_mut_slice(), track.up.first())
            && up_values.first().is_some_and(|v| *v != step.1)
        {
            let (from, to) = change.taken?;
            let (up_from, up_to) = (*y, *y + 2.0 * STEP);
            change.undone = Some((up_from, up_to));
            let (low, high) = (from.max(up_from), to.min(up_to));
            if low <= high {
                step.0 = (low + high) / 2.0;
            } else if up_to + 2.0 * STEP >= bottom && to + 8.0 * STEP < bottom {
                change.back = Some(Back::Up);
            } else {
                change.back = Some(Back::At((up_from + up_to) / 2.0));
            }
        }
        change.course = Course::Steps(steps);
        Some(change)
    }

    pub fn last(&self) -> &Value {
        let (Course::Steps(stops) | Course::Follows(stops)) = &self.course;
        stops.last().map_or(&self.rest, |(_, v)| v)
    }
}

/// Does the way up undo every change of the way down, about where it was made?
fn is_taken_back(down: &[(f64, Value)], up: &[(f64, String)], values: &[Value]) -> bool {
    down.windows(2).all(|pair| {
        let [(_, was), (y, _)] = pair else {
            return true;
        };
        // On the way up it changed between a place and the one before, 100 pixels further down.
        let is_here = |up: f64| up <= y + STEP && before(*y) <= up + 3.0 * STEP;
        (up.iter().zip(values)).any(|((up, _), v)| is_here(*up) && v.is_near(was))
    })
}

/// A step that was looked at a moment too early is one with what came after it.
fn settle(down: &mut Vec<(f64, Value)>) {
    let mut i = 1;
    while i + 1 < down.len() {
        let first = i == 1 || before(down[i].0) != down[i - 1].0;
        let next = before(down[i + 1].0) == down[i].0;
        let last = down
            .get(i + 2)
            .is_none_or(|(y, _)| before(*y) != down[i + 1].0);
        let (was, is, then) = (&down[i - 1].1, &down[i].1, &down[i + 1].1);
        let near =
            is.is_like(then) && is.is_like(was) && is.distance(then) <= 0.1 * was.distance(then);
        if first && next && last && near {
            let then = down.remove(i + 1).1;
            down[i].1 = then;
        }
        i += 1;
    }
}

/// With the places where a value still was what it had been.
fn samples(down: &[(f64, Value)]) -> Vec<(f64, Value)> {
    let mut out: Vec<(f64, Value)> = Vec::new();
    for (y, value) in down {
        if let Some((last, was)) = out.last()
            && *last < before(*y)
        {
            let was = was.clone();
            out.push((before(*y), was));
        }
        out.push((*y, value.clone()));
    }
    // Before it begins, it is at rest.
    let far = out[0].1.distance(&out[out.len() - 1].1);
    let stays = |a: &Value, b: &Value| a.is_like(b) && a.distance(b) <= (far * 0.0002).max(0.0001);
    while out.len() > 2 && stays(&out[0].1, &out[1].1) {
        out.remove(0);
    }
    while out.len() > 2 && stays(&out[out.len() - 1].1, &out[out.len() - 2].1) {
        out.pop();
    }
    out
}

/// Without the places that lie on the way between others.
fn simple(all: Vec<(f64, Value)>) -> Vec<(f64, Value)> {
    let mut runs: Vec<Vec<(f64, Value)>> = Vec::new();
    for one in all {
        match runs.last_mut() {
            Some(run) if run[0].1.is_like(&one.1) => run.push(one),
            _ => runs.push(vec![one]),
        }
    }
    runs.into_iter().flat_map(simple_run).collect()
}

fn simple_run(all: Vec<(f64, Value)>) -> Vec<(f64, Value)> {
    let ranges: Vec<f64> = (0..all[0].1.numbers.len())
        .map(|n| {
            let of =
                |f: fn(f64, f64) -> f64, from| all.iter().map(|(_, v)| v.numbers[n]).fold(from, f);
            of(f64::max, f64::MIN) - of(f64::min, f64::MAX)
        })
        .collect();
    // Some pixels, or what cannot be seen of a share.
    let allowed: Vec<f64> = (ranges.iter())
        .map(|r| {
            if *r > 10.0 {
                (r * 0.005).clamp(2.0, 3.0)
            } else {
                (r * 0.03).max(0.002)
            }
        })
        .collect();
    let mut keep = vec![false; all.len()];
    keep[0] = true;
    keep[all.len() - 1] = true;
    let mut open = vec![(0, all.len() - 1)];
    while let Some((from, to)) = open.pop() {
        let mut worst = (1.0, None);
        for i in from + 1..to {
            let share = (all[i].0 - all[from].0) / (all[to].0 - all[from].0);
            for (n, allowed) in allowed.iter().enumerate() {
                let (a, b) = (all[from].1.numbers[n], all[to].1.numbers[n]);
                let off = (a + (b - a) * share - all[i].1.numbers[n]).abs() / allowed;
                if off > worst.0 {
                    worst = (off, Some(i));
                }
            }
        }
        if let (_, Some(i)) = worst {
            keep[i] = true;
            open.extend([(from, i), (i, to)]);
        }
    }
    let mut keep = keep.into_iter();
    let mut all = all;
    all.retain(|_| keep.next() == Some(true));
    all
}

/// The value of a course at a place.
pub fn at(stops: &[(f64, Value)], y: f64) -> Value {
    let next = stops.partition_point(|(at, _)| *at <= y);
    let Some((to, target)) = stops.get(next) else {
        return stops[stops.len() - 1].1.clone();
    };
    let Some((from, value)) = next.checked_sub(1).map(|i| &stops[i]) else {
        return target.clone();
    };
    if !value.is_like(target) {
        return value.clone();
    }
    let share = (y - from) / (to - from);
    let pairs = value.numbers.iter().zip(&target.numbers);
    Value {
        form: value.form.clone(),
        numbers: pairs.map(|(a, b)| a + (b - a) * share).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(property: &str, down: &[(f64, &str)], up: &[(f64, &str)], duration: u32) -> Track {
        let own = |all: &[(f64, &str)]| all.iter().map(|(y, v)| (*y, (*v).to_owned())).collect();
        Track {
            node: 1,
            property: property.into(),
            down: own(down),
            up: own(up),
            delay: 80,
            duration,
            kept: false,
        }
    }

    fn said(stops: &[(f64, Value)]) -> Vec<(f64, String)> {
        stops.iter().map(|(y, v)| (*y, v.text())).collect()
    }

    #[test]
    fn a_transform_that_does_nothing_belongs_to_what_else_changes() {
        let of = |v| {
            Change::of(
                &track("transform", &[(0.0, "none"), (250.0, v)], &[], 0),
                true,
                9e3,
            )
        };
        let change = of(STILL).unwrap();
        assert!(change.is_quiet && change.once);
        assert_eq!(change.places, [250]);
        assert_eq!(change.last().text(), "translateY(0px)");
        assert!(!of("matrix(1, 0, 0, 1, 0, 8)").unwrap().is_quiet);
    }

    #[test]
    fn what_shows_and_hides_at_the_same_places_does_not_beat() {
        let down = [
            (0.0, "0"),
            (2550.0, "1"),
            (7850.0, "0"),
            (8550.0, "1"),
            (10700.0, "0"),
        ];
        // It hesitated once.
        let up = [
            (10626.0, "1"),
            (8526.0, "0"),
            (7726.0, "1"),
            (2726.0, "0"),
            (2626.0, "1"),
            (2526.0, "0"),
        ];
        let of = |up| Change::of(&track("opacity", &down, up, 0), true, 12000.0);
        let Course::Steps(steps) = of(&up).unwrap().course else {
            panic!("it is taken in steps")
        };
        let places = [(2525.0, "1"), (7825.0, "0"), (8525.0, "1"), (10675.0, "0")];
        assert_eq!(said(&steps), places.map(|(y, v)| (y, v.to_owned())));
        // So far apart it is no beat, even where the way back changes it elsewhere.
        let elsewhere = [(9900.0, "1"), (8526.0, "0"), (5000.0, "1"), (1200.0, "0")];
        assert!(of(&elsewhere).is_some());
        // Closer together, it has one of its own then, or without a way back.
        let close = down.map(|(y, value)| (y / 4.0, value));
        let of = |up| Change::of(&track("opacity", &close, up, 0), true, 12000.0);
        assert!(of(&[]).is_none());
        assert!(of(&elsewhere.map(|(y, value)| (y / 4.0, value))).is_none());
    }

    #[test]
    fn the_last_of_a_long_row_belongs_to_its_place() {
        let of = |up| {
            let shown = track("opacity", &[(0.0, "0"), (4450.0, "1")], up, 480);
            let late = Track {
                delay: 3049,
                ..shown
            };
            Change::of(&late, true, 12000.0).map(|change| change.delay)
        };
        assert_eq!(of(&[(4326.0, "0")]), Some(3049));
        assert_eq!(of(&[(900.0, "0")]), None);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn a_step_is_where_both_ways_agree() {
        let change = Change::of(
            &track(
                "opacity",
                &[(0.0, "0"), (2100.0, "1")],
                &[(1966.0, "0")],
                400,
            ),
            true,
            9000.0,
        );
        let change = change.unwrap();
        let Course::Steps(steps) = &change.course else {
            panic!("{change:?}")
        };
        assert_eq!(said(steps), [(2058.0, "1".to_owned())]);
        assert_eq!((change.back, change.once, change.delay), (None, false, 0));
        let far = track(
            "opacity",
            &[(0.0, "0"), (2100.0, "1")],
            &[(1500.0, "0")],
            400,
        );
        assert_eq!(
            Change::of(&far, true, 9000.0).unwrap().back,
            Some(Back::At(1550.0))
        );
        let stays = Change::of(
            &track("opacity", &[(0.0, "0"), (2100.0, "1")], &[], 400),
            true,
            9000.0,
        );
        assert!(stays.unwrap().once);
    }

    #[test]
    fn what_appears_and_fades_later_changes_for_two_reasons() {
        let down = [
            (0.0, "0"),
            (9650.0, "1"),
            (10200.0, "0.97"),
            (10250.0, "0.77"),
            (10300.0, "0.46"),
            (10350.0, "0.17"),
            (10400.0, "0"),
        ];
        let up = [
            (10366.0, "0.09"),
            (10266.0, "0.67"),
            (10166.0, "1"),
            (9366.0, "0"),
        ];
        let fades = track("opacity", &down, &up, 400);
        let [appears, follows] = &Change::all(&fades, true, 12000.0)[..] else {
            panic!("two of them")
        };
        let Course::Steps(steps) = &appears.course else {
            panic!("{appears:?}")
        };
        assert_eq!(said(steps), [(9625.0, "1".to_owned())]);
        // It disappears further up than it appeared.
        assert_eq!(appears.back, Some(Back::At(9416.0)));
        assert_eq!((appears.duration, appears.places.len()), (400, 1));
        let Course::Follows(stops) = &follows.course else {
            panic!("{follows:?}")
        };
        assert_eq!(stops[0], (10150.0, Value::parse("1")));
        assert_eq!(stops[stops.len() - 1], (10400.0, Value::parse("0")));
        assert!(follows.goes_on && !appears.goes_on);
        // Nothing is known of a way back: it is left in one piece.
        let one = track("opacity", &down, &[], 400);
        assert_eq!(Change::all(&one, true, 12000.0).len(), 1);
        let kept = Track {
            kept: true,
            ..fades
        };
        assert_eq!(Change::all(&kept, true, 12000.0).len(), 1);
    }

    #[test]
    fn a_step_seen_too_early_is_still_one() {
        let down = [(0.0, "0px 12px"), (2250.0, "0px 0.2px"), (2300.0, "none")];
        let change = Change::of(&track("translate", &down, &[], 100), false, 9000.0).unwrap();
        let Course::Steps(steps) = &change.course else {
            panic!("{change:?}")
        };
        assert_eq!(said(steps), [(2225.0, "0px 0px".to_owned())]);
    }

    #[test]
    fn what_changes_everywhere_follows() {
        let down: Vec<(f64, String)> = (0..=10)
            .map(|i| {
                (
                    1000.0 + 50.0 * f64::from(i),
                    format!("{}", 1.0 - 0.1 * f64::from(i)),
                )
            })
            .collect();
        let mut down: Vec<(f64, &str)> = down.iter().map(|(y, v)| (*y, v.as_str())).collect();
        down[0] = (0.0, "1");
        let change = Change::of(&track("opacity", &down, &[], 0), true, 9000.0).unwrap();
        let Course::Follows(stops) = &change.course else {
            panic!("{change:?}")
        };
        assert_eq!(
            said(stops),
            [(1000.0, "1".to_owned()), (1500.0, "0".to_owned())]
        );
        assert_eq!(at(stops, 1250.0).text(), "0.5");
        assert!(!change.once);
    }

    #[test]
    fn a_slow_way_is_no_beat_and_reaches_its_end() {
        let down: Vec<(f64, String)> = (0..=100)
            .map(|i| (50.0 * f64::from(i), format!("{}px", 14.4 * f64::from(i))))
            .collect();
        let down: Vec<(f64, &str)> = down.iter().map(|(y, v)| (*y, v.as_str())).collect();
        let change = Change::of(&track("width", &down, &[], 0), true, 5000.0).unwrap();
        let Course::Follows(stops) = &change.course else {
            panic!("{change:?}")
        };
        assert_eq!(stops[stops.len() - 1].0, 5000.0);
        assert_eq!(change.last().text(), "1440px");
        let beats: Vec<(f64, &str)> = (0..8)
            .map(|i| (500.0 * f64::from(i), ["0", "1"][i as usize % 2]))
            .collect();
        assert!(Change::of(&track("opacity", &beats, &[], 0), true, 5000.0).is_none());
    }

    #[test]
    fn a_header_that_comes_back_on_the_way_up() {
        let hides = track(
            "translate",
            &[(0.0, "none"), (150.0, "0px -64px")],
            &[(4850.0, "none")],
            200,
        );
        let change = Change::of(&hides, true, 5000.0).unwrap();
        assert_eq!((change.back, change.once), (Some(Back::Up), false));
    }

    #[test]
    fn what_nobody_sees_is_no_change() {
        assert!(
            Change::of(
                &track("opacity", &[(0.0, "0.95"), (50.0, "1")], &[], 0),
                true,
                9000.0,
            )
            .is_none()
        );
    }
}
