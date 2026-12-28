//! What an element keeps in its `style` attribute. A page writes there what belongs to one element
//! alone: how far a bar reaches, when an item comes in, the dashes of a line. Where such a value
//! has no name among the utilities it says more where it was.
use super::super::css;
use super::classes::{Speller, expand};
use super::contained::When;
use super::layers::{Layer, Widths};
use super::tailwind;
use std::collections::BTreeSet;

/// The utilities without what the attribute says as well, and what is left of the attribute.
/// `looks`: the element at every width, in every state and behind every gate.
pub fn keep(
    attribute: &str,
    utilities: &[String],
    looks: &[&Layer],
    speller: &Speller,
) -> (Vec<String>, String) {
    let normal = &speller.normal;
    let mut declared = css::parse_declarations(attribute);
    // The last one of a name is in force.
    let names: Vec<String> = declared.iter().map(|d| d.name.clone()).collect();
    let mut at = 0..;
    declared.retain(|d| {
        at.next()
            .is_some_and(|at| !names[at + 1..].contains(&d.name))
    });
    // The parts of each that the attribute alone decides, whatever happens on the page.
    let whole: Vec<(BTreeSet<String>, String)> = declared
        .iter()
        .filter(|d| !d.important && !d.name.starts_with("--tw-"))
        .filter_map(|d| {
            let value = d.raw.clone().unwrap_or_else(|| d.value_css());
            let value = value.trim();
            let parts = normal.lowered(&d.name, value);
            let constant = parts.iter().all(|(atom, value)| {
                let has = |l: &&&Layer| l.decls.contains_key(atom);
                let there = looks.iter().filter(has).count();
                let same = |l: &&Layer| {
                    let own = l.decls.get(atom);
                    own.is_none_or(|own| normal.same(atom, own, value))
                };
                (there == 0 || there == looks.len()) && looks.iter().all(same)
            });
            let atoms: BTreeSet<String> = parts.into_iter().map(|(atom, _)| atom).collect();
            (constant && !value.is_empty()).then(|| (atoms, format!("{}: {value}", d.name)))
        })
        .collect();
    if whole.is_empty() {
        return (utilities.to_vec(), String::new());
    }
    let parts_of = |class: &String| -> Option<(bool, BTreeSet<String>)> {
        let parsed = tailwind::parse_class(class)?;
        let plain = parsed.widths == Widths::default()
            && parsed.state.is_none()
            && parsed.when == When::default()
            && parsed.pseudo.is_none();
        let atoms = expand(parsed.body, &speller.theme)
            .filter(|_| plain)?
            .iter()
            .flat_map(|(p, _)| normal.names(p))
            .filter(|atom| !atom.starts_with("--tw-"))
            .collect();
        Some((parsed.body.contains('['), atoms))
    };
    let parts: Vec<_> = utilities.iter().map(parts_of).collect();
    let stays = whole.iter().filter(|(atoms, _)| {
        let unnamed = |(in_brackets, of): &(bool, BTreeSet<String>)| {
            *in_brackets && !of.is_empty() && of.is_subset(atoms)
        };
        parts.iter().flatten().any(unnamed)
    });
    let stays: Vec<&(BTreeSet<String>, String)> = stays.collect();
    let said = |part: &Option<(bool, BTreeSet<String>)>| {
        let atoms = part.as_ref().map(|(_, atoms)| atoms);
        atoms.is_some_and(|of| !of.is_empty() && stays.iter().any(|(all, _)| of.is_subset(all)))
    };
    let rest = utilities.iter().zip(&parts).filter(|(_, part)| !said(part));
    let style: Vec<&str> = stays.iter().map(|(_, text)| text.as_str()).collect();
    (
        rest.map(|(class, _)| class.clone()).collect(),
        style.join("; "),
    )
}

#[cfg(test)]
mod tests {
    use super::super::classes::tests::speller;
    use super::*;

    #[test]
    fn a_style_stays_where_it_was_if_nothing_changes_it_and_no_utility_names_it() {
        let speller = speller("", Some(4.0));
        let look = |css: &[(&str, &str)]| {
            let mut layer = Layer::default();
            for (p, v) in css {
                layer.decls.insert((*p).into(), (*v).into());
            }
            layer
        };
        let utilities = ["w-[37.5%]".to_owned(), "flex".to_owned()];
        let rest = look(&[("width", "37.5%"), ("display", "flex")]);
        let kept =
            |looks: &[&Layer]| keep("width: 37.5%; display: flex", &utilities, looks, &speller);
        let (classes, style) = kept(&[&rest, &rest]);
        assert_eq!(
            (classes, style.as_str()),
            (vec!["flex".to_owned()], "width: 37.5%")
        );
        // On hover it is another: an attribute would win over that.
        let hover = look(&[("width", "50%"), ("display", "flex")]);
        assert_eq!(kept(&[&rest, &hover]), (utilities.to_vec(), String::new()));
    }
}
