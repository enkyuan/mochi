//! Styles of the assembled project: the computed author styles of every route translated into
//! Tailwind utilities and shared recipes (the `tokens` workstream's translation), one central
//! tokens file, the carried `@keyframes`/`@font-face`/`@property` rules and the recipes of all
//! routes in one stylesheet. The translation is per captured page; this module is what makes
//! several pages share one stylesheet without one page's recipe changing another's.
use super::routes::RoutePlan;
use crate::evidence::operated::Recorded;
use crate::semantic::tokens::css;
use crate::semantic::tokens::styles::classes::TRANSITION_DEFAULTS;
use crate::semantic::tokens::styles::names::Names;
use crate::semantic::tokens::styles::run::{HOOK, Source, StyleOptions, StylePlan, translate_page};
use crate::semantic::tokens::styles::switches::Controls;
use crate::semantic::tokens::styles::tailwind;
use crate::semantic::tokens::verify::theme_definitions;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Everything the translation of all routes contributes to the project.
pub struct Translation {
    /// One plan per route, in route order (class strings are keyed by capture node index).
    pub plans: Vec<StylePlan>,
    pub tokens_css: String,
    /// The site's rules for every element and for kinds of elements, in `@layer base`.
    pub base_css: String,
    pub at_rules_css: String,
    /// Names for values that the pages repeat.
    pub names_css: String,
    pub recipes_css: String,
    /// Statuses of the per-route static equality checks.
    pub statuses: Vec<(String, String)>,
    pub gaps: Vec<String>,
}

/// The controls the project rebuilds on a page, and what operating them showed.
pub struct Rebuilt {
    pub controls: Controls,
    pub recorded: Arc<Recorded>,
}

/// Translate every route (`plans[i].evidence` names the page snapshot, `rebuilt[i]` its controls). Recipe names are unique across routes; the first route's tokens
/// are the project's, and a later route whose tokens differ is a gap, not a silent second set.
pub fn translate_routes(
    capture_dir: &Path,
    plans: &[RoutePlan],
    rebuilt: Vec<Rebuilt>,
    tailwind_dir: Option<PathBuf>,
) -> Result<Translation> {
    // What names a control on one page may not bring it the look of an element of another one.
    let switches = rebuilt.iter().flat_map(|r| &r.controls.switches);
    let mut reserved: BTreeSet<String> = switches.filter_map(|s| s.called.clone()).collect();
    let mut out: Vec<StylePlan> = Vec::new();
    let mut gaps = Vec::new();
    let mut statuses = Vec::new();
    let mut tokens_css: Option<String> = None;
    let mut at_rules: Vec<String> = Vec::new();
    let mut at_seen: BTreeSet<String> = BTreeSet::new();
    let mut recipes: BTreeMap<String, String> = BTreeMap::new();
    let mut recipes_css = String::new();
    let options = StyleOptions::standard();
    let mut source = Source::load(capture_dir, &options.tokens)?;
    let pages: Vec<&Path> = plans.iter().map(|p| Path::new(&p.evidence)).collect();
    let base = source.base(&pages)?;
    for (plan, rebuilt) in plans.iter().zip(rebuilt) {
        let page = Path::new(&plan.evidence);
        let styles = translate_page(
            &mut source,
            &base,
            page,
            &StyleOptions {
                tailwind_dir: tailwind_dir.clone(),
                reserved_names: reserved.clone(),
                known_recipes: recipes.clone(),
                controls: rebuilt.controls,
                recorded: rebuilt.recorded,
                ..StyleOptions::standard()
            },
        )
        .with_context(|| format!("translating the styles of {}", plan.path))?;
        reserved.extend(styles.recipe_names.iter().cloned());
        let file = |name: &str| styles.files.get(name).cloned().unwrap_or_default();
        match &tokens_css {
            None => tokens_css = Some(file("src/styles/tokens.css")),
            Some(first) if *first != file("src/styles/tokens.css") => gaps.push(format!(
                "styles: the central tokens computed for {} differ from the first route's; only the first route's tokens file is emitted, so {} may reference a token that is not defined",
                plan.path, plan.path
            )),
            Some(_) => {}
        }
        // At-rules are carried verbatim from the sheets every page shares: one copy of each.
        for node in css::parse_sheet(&file("src/styles/at-rules.css")).nodes {
            let mut text = String::new();
            css::write_node(&node, 0, &mut text);
            if at_seen.insert(text.clone()) {
                at_rules.push(text);
            }
        }
        // A look that an earlier page has too is there already, under the same name.
        let new = |css: &&String| !recipes.contains_key(*css);
        let own: Vec<String> = (styles.recipes.keys().filter(new))
            .map(|css| css.replace(HOOK, &styles.recipes[css]))
            .collect();
        if !own.is_empty() {
            recipes_css.push_str(&format!("/* {} */\n{}\n", plan.path, own.concat()));
        }
        recipes.extend(styles.recipes.clone());
        statuses.push((plan.path.clone(), styles.report.status.to_owned()));
        out.push(styles);
    }
    let mut tokens_css = tokens_css.unwrap_or_default();
    tokens_css.push_str(&against_defaults(&tokens_css));
    let names = name_values(&mut out, &tokens_css, tailwind_dir, &mut gaps)?;
    Ok(Translation {
        plans: out,
        tokens_css,
        names_css: names.css(),
        base_css: base.css,
        at_rules_css: at_rules.join("\n"),
        recipes_css,
        statuses,
        gaps,
    })
}

/// Where Tailwind's own theme says something that the site does not.
fn against_defaults(tokens_css: &str) -> String {
    let site = theme_definitions(&css::parse_sheet(tokens_css));
    let sizes = [
        "xs", "sm", "base", "lg", "xl", "2xl", "3xl", "4xl", "5xl", "6xl", "7xl", "8xl", "9xl",
    ];
    let heights = sizes.iter().map(|s| format!("--text-{s}"));
    let heights = heights.filter(|size| site.contains_key(size));
    let lines: Vec<String> = TRANSITION_DEFAULTS
        .iter()
        .map(|(name, value)| ((*name).to_owned(), *value))
        .chain(heights.map(|size| (format!("{size}--line-height"), "initial")))
        .filter(|(name, _)| !site.contains_key(name))
        .map(|(name, value)| format!("  {name}: {value};\n"))
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\n/* Tailwind's defaults that the site does not have: a transition has no time of its own,\n * and a font size brings no line height. */\n@theme {{\n{}}}\n",
        lines.concat()
    )
}

/// Give the values that the pages repeat a name, and the classes these names.
fn name_values(
    plans: &mut [StylePlan],
    tokens_css: &str,
    tailwind_dir: Option<PathBuf>,
    gaps: &mut Vec<String>,
) -> Result<Names> {
    let Some(theme) = plans.first().map(|p| p.theme.clone()) else {
        return Ok(Names::default());
    };
    let site = theme_definitions(&css::parse_sheet(tokens_css));
    let pages = plans
        .iter()
        .map(|p| p.classes.values().map(String::as_str).collect());
    let mut names = Names::of(&pages.collect::<Vec<_>>(), &theme, &|name| {
        site.contains_key(name)
    });
    let dir = tailwind_dir.or_else(tailwind::locate);
    if let Some(dir) = dir.filter(|_| tailwind::bun_available()) {
        let theme_css = format!("{}\n{tokens_css}", tailwind::default_theme());
        let refused = names.check(&dir, &theme_css)?;
        if refused > 0 {
            gaps.push(format!(
                "styles: {refused} value(s) that the pages repeat keep their brackets: Tailwind writes something else for a name"
            ));
        }
    }
    for class in plans.iter_mut().flat_map(|p| p.classes.values_mut()) {
        *class = names.rename(class);
    }
    Ok(names)
}

/// Per-route files kept as evidence next to the provenance of the assets.
pub fn evidence_files(ns: &str, plan: &StylePlan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    for (name, text) in &plan.files {
        if name.starts_with("styles.") {
            files.insert(
                format!(".mochi/provenance/styles/{ns}.{name}"),
                text.clone(),
            );
        }
    }
    files
}
