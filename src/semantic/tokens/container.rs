//! `@container` conditions on the width of the element's container.
//!
//! Which container is meant and how wide it is, only the page can tell
//! ([`Dom::container`](super::selector::Dom::container)): a condition that asks for anything but
//! the width (`height`, `style()`, `scroll-state()`) is `Unknown`.

use super::css::{Component, Tok};
use super::media;
use super::selector::Tri;
use std::collections::BTreeSet;

/// The condition of one `@container`.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// Only containers of this name count.
    pub name: Option<String>,
    /// `None` when it asks for something else than the width.
    condition: Option<Vec<Component>>,
}

/// The condition as one on `width`; `None` when it is not only about that.
fn on_width(components: &[Component]) -> Option<Vec<Component>> {
    let one = |c: &Component| -> Option<Component> {
        Some(match c {
            Component::Paren(inner) => Component::Paren(on_width(inner)?),
            Component::Tok(Tok::Ident(name)) => {
                let name = name.to_ascii_lowercase().replace("inline-size", "width");
                let known = ["and", "or", "not", "width", "min-width", "max-width"];
                known.contains(&name.as_str()).then_some(())?;
                Component::Tok(Tok::Ident(name))
            }
            // The font size of the container is not looked up.
            Component::Tok(Tok::Dimension { unit, .. }) if unit.eq_ignore_ascii_case("em") => {
                return None;
            }
            Component::Tok(_) => c.clone(),
            _ => return None,
        })
    };
    components.iter().map(one).collect()
}

impl Query {
    pub fn parse(prelude: &[Component]) -> Query {
        let start = prelude.iter().position(|c| !c.is_whitespace());
        let rest = &prelude[start.unwrap_or(prelude.len())..];
        let name = rest.first().and_then(|c| c.ident());
        let name = name.filter(|n| !n.eq_ignore_ascii_case("not"));
        let rest = &rest[usize::from(name.is_some())..];
        let asks = rest.iter().any(|c| matches!(c, Component::Paren(_)));
        Query {
            name: name.map(str::to_owned),
            condition: on_width(rest).filter(|_| asks),
        }
    }

    /// Does it hold in a container that is `width` pixels wide? `root` is the font size of the
    /// page's root element.
    pub fn holds(&self, width: f64, root: f64) -> Tri {
        let Some(condition) = &self.condition else {
            return Tri::Unknown;
        };
        // As exact as the numbers of the condition were read.
        media::eval_width(condition, f64::from(width as f32), root)
    }

    /// The units of its lengths.
    pub fn units(&self) -> BTreeSet<String> {
        fn visit(components: &[Component], out: &mut BTreeSet<String>) {
            for c in components {
                match c {
                    Component::Paren(inner) => visit(inner, out),
                    Component::Tok(Tok::Dimension { unit, .. }) => {
                        out.insert(unit.to_ascii_lowercase());
                    }
                    _ => {}
                }
            }
        }
        let mut out = BTreeSet::new();
        visit(self.condition.as_deref().unwrap_or(&[]), &mut out);
        out
    }

    /// Widths at which the answer can change, in `parts` of a pixel: unlike a window, a container
    /// can be 458.67 pixels wide. With a `root` of 1 they are in `rem`, if every length is.
    pub fn thresholds(&self, root: f64, parts: u32) -> BTreeSet<u32> {
        fn visit(components: &[Component], root: f64, parts: f64, out: &mut BTreeSet<u32>) {
            for c in components {
                if let Component::Paren(inner) = c {
                    visit(inner, root, parts, out);
                } else if let Some(px) = media::length(c, root) {
                    // `<= t` flips just after t, `>= t` at t. The browser counts in 64ths of a
                    // pixel: one part more would be the same to it.
                    let at = (px * parts * 100.0).round() / 100.0;
                    for p in [at.ceil(), at.floor() + 2.0] {
                        if (1.0..=10_000_000.0).contains(&p) {
                            out.insert(p as u32);
                        }
                    }
                }
            }
        }
        let mut out = BTreeSet::new();
        visit(
            self.condition.as_deref().unwrap_or(&[]),
            root,
            f64::from(parts),
            &mut out,
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::css::parse_components;
    use super::*;

    fn query(text: &str) -> Query {
        Query::parse(&parse_components(text))
    }

    #[test]
    fn a_condition_on_the_width_is_decided_for_any_width() {
        let holds = |text: &str, width: f64| query(text).holds(width, 16.0);
        assert_eq!(holds("(min-width: 400px)", 400.0), Tri::Yes);
        assert_eq!(holds("(min-width: 400px)", 399.0), Tri::No);
        assert_eq!(holds("(width >= 28rem)", 448.0), Tri::Yes);
        assert_eq!(query("(width >= 28rem)").holds(448.0, 20.0), Tri::No);
        assert_eq!(holds("(inline-size > 30rem)", 480.0), Tri::No);
        assert_eq!(holds("not (min-width: 633px)", 632.0), Tri::Yes);
        assert_eq!(holds("(20rem <= width < 40rem)", 320.0), Tri::Yes);
        assert_eq!(
            holds("card (min-width: 1px) and (max-width: 9px)", 9.0),
            Tri::Yes
        );
        for unknown in [
            "(min-height: 1px)",
            "style(--x: 1)",
            "(min-width: 1px) and style(--x: 1)",
            "(orientation: landscape)",
            "(min-width: 10em)",
            "card",
        ] {
            assert_eq!(holds(unknown, 500.0), Tri::Unknown, "{unknown}");
        }
    }

    #[test]
    fn the_name_and_the_thresholds_are_read() {
        assert_eq!(query("card (width > 5px)").name.as_deref(), Some("card"));
        assert_eq!(query("not (width > 5px)").name, None);
        let at = |text: &str| {
            query(text)
                .thresholds(16.0, 100)
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(at("(width >= 28rem)"), [44_800, 44_802]);
        assert_eq!(at("(max-width: 600.5px)"), [60_050, 60_052]);
        assert_eq!(at("(width >= 599.01px)"), [59_901, 59_903]);
        assert_eq!(query("(width >= 599.01px)").holds(599.01, 16.0), Tri::Yes);
        assert_eq!(at("(height > 5px)"), [0; 0]);
        assert_eq!(
            query("(width > 28rem)").thresholds(1.0, 1000),
            [28_000, 28_002].into()
        );
        let units = query("not ((width < 2REM) or (width > 9px))").units();
        assert_eq!(units, ["px", "rem"].map(str::to_owned).into());
    }
}
