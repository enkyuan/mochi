//! `mochi semantic`: analyze one captured page and write the report and, with
//! `--emit`, the Base UI based TSX project fragment; with `--page-model`, the page model of
//! every captured page. Never changes the default export output; the output directory must
//! not exist.
use super::{analyze_page, emit, ir::Doc, report};
use anyhow::{Context, Result, bail, ensure};
use clap::Args as ClapArgs;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, ClapArgs)]
pub struct Args {
    /// A capture directory (the one holding `manifest.json`, `site/` and `reconstruction/`).
    pub capture: PathBuf,
    /// Output directory (must not exist): `report.json`, `report.md` and, with --emit, `project/`.
    #[arg(short, long)]
    pub out: PathBuf,
    /// Page index in the capture manifest.
    #[arg(long, default_value_t = 0)]
    pub page: usize,
    /// Viewport of the page evidence to use, e.g. `1440x900` (default: the widest captured; with
    /// --page-model, every captured viewport).
    #[arg(long)]
    pub viewport: Option<String>,
    /// Do not read the original script bundles (DOM and ARIA evidence only).
    #[arg(long)]
    pub no_js: bool,
    /// Also write the TSX project fragment (`components/ui`, compositions, data).
    #[arg(long)]
    pub emit: bool,
    /// Assemble a complete TanStack Start project from every captured route (routes, root
    /// document, head, components, data, assets and fonts with provenance, provisional styles).
    #[arg(long, conflicts_with_all = ["emit", "no_js"])]
    pub assemble: bool,
    /// With --assemble: the framework of the project. Only tanstack-start is implemented; any
    /// other value fails before anything is read or written.
    #[arg(
        long,
        value_enum,
        default_value = "tanstack-start",
        requires = "assemble"
    )]
    pub framework: super::project::Framework,
    /// With --assemble: do not run the tokens pipeline (the project then has no stylesheet).
    #[arg(long, requires = "assemble", conflicts_with = "captured_css")]
    pub no_tokens: bool,
    /// Instead of emitting anything: compare each captured route with the HTML the assembled
    /// project server-rendered for it (a directory of `<route ns>.html`) and write the structural
    /// report (`structure.json`, `structure.md`) to --out.
    #[arg(long, conflicts_with_all = ["emit", "assemble", "no_js"])]
    pub structure_diff: Option<PathBuf>,
    /// Instead of emitting anything: write the page model (`mochi.page-model/1`) of every
    /// captured page and viewport to --out, as `pages/<evidence file name>` and `index.json`.
    #[arg(long, conflicts_with_all = ["emit", "assemble", "no_js", "structure_diff"])]
    pub page_model: bool,
    /// With --assemble: keep the captured class names and import the captured stylesheets
    /// instead of translating each element's styles into Tailwind utilities.
    #[arg(long, requires = "assemble")]
    pub captured_css: bool,
    /// With --assemble, --structure-diff or --page-model: use at most this many routes.
    #[arg(long)]
    pub routes: Option<usize>,
}

fn manifest_pages(capture: &Path) -> Result<Vec<serde_json::Value>> {
    let mut manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(capture.join("manifest.json")).context("reading capture manifest.json")?,
    )?;
    match manifest["pages"].take() {
        serde_json::Value::Array(pages) => Ok(pages),
        _ => bail!("manifest has no pages"),
    }
}

/// The evidence files of one manifest page, one per captured viewport.
fn evidence_files(page: &serde_json::Value) -> Result<Vec<&str>> {
    Ok(page["source_evidence"]
        .as_array()
        .context("page has no source_evidence")?
        .iter()
        .filter_map(|e| e.as_str())
        .collect())
}

fn page_evidence(args: &Args) -> Result<PathBuf> {
    let pages = manifest_pages(&args.capture)?;
    let page = pages
        .get(args.page)
        .with_context(|| format!("no page {} in the manifest", args.page))?;
    let evidence = evidence_files(page)?;
    let size = |p: &str| -> Option<(u32, u32)> {
        let stem = p.rsplit('/').next()?.strip_suffix(".json")?;
        let (w, h) = stem.rsplit_once('-')?.1.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    };
    let chosen = match &args.viewport {
        Some(v) => evidence
            .iter()
            .find(|p| p.ends_with(&format!("-{v}.json")))
            .with_context(|| format!("no evidence for viewport {v}: {evidence:?}"))?,
        None => evidence
            .iter()
            .max_by_key(|p| size(p).map(|s| s.0))
            .context("page has no evidence files")?,
    };
    Ok(PathBuf::from(chosen))
}

fn ensure_safe(path: &str) -> Result<()> {
    use std::path::Component;
    if path.is_empty()
        || !Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        bail!("refusing to write {path}");
    }
    Ok(())
}

fn write_project(args: &Args) -> Result<()> {
    let project = super::project::assemble(
        &args.capture,
        &super::project::Options {
            framework: args.framework,
            viewport: args.viewport.as_deref(),
            routes: args.routes,
            tokens: !args.no_tokens,
            styles: if args.captured_css {
                super::project::StyleSource::CapturedSheets
            } else {
                super::project::StyleSource::Translated
            },
        },
    )?;
    // Validate every path before touching the disk: a legitimate name such as `v1..2.png` is
    // fine, a parent or absolute component is not, and a refusal must not leave a half-written tree.
    for path in project.files.keys() {
        ensure_safe(path)?;
    }
    std::fs::create_dir_all(&args.out)?;
    let root = args.out.join("project");
    for (path, bytes) in &project.files {
        let target = root.join(path);
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::write(target, bytes)?;
    }
    let r = &project.report;
    println!(
        "Assembled {} route(s), {} files, {} assets ({} not copied), {} gap entries. Project: {}. Report: {}",
        r.routes.len(),
        r.files,
        r.assets.copied,
        r.assets.skipped.len(),
        r.gaps.len(),
        root.display(),
        root.join(".mochi/semantic/project.report.md").display()
    );
    Ok(())
}

/// One page model per manifest page and evidence file, under `pages/`, and `index.json` naming
/// each one's page, URL, viewport and evidence. Everything is built before anything is written.
fn write_page_models(args: &Args) -> Result<()> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut index = Vec::new();
    let mut schema = None;
    let pages = manifest_pages(&args.capture)?;
    for (page, entry) in pages
        .iter()
        .enumerate()
        .take(args.routes.unwrap_or(usize::MAX))
    {
        for evidence in evidence_files(entry)? {
            if let Some(v) = &args.viewport
                && !evidence.ends_with(&format!("-{v}.json"))
            {
                continue;
            }
            let name = evidence.rsplit('/').next().unwrap_or(evidence);
            ensure_safe(name)?;
            let file = format!("pages/{name}");
            let capture = crate::evidence::load(&args.capture, Path::new(evidence))
                .with_context(|| format!("loading {evidence}"))?;
            let model = Doc::from_capture(&capture)?.page_model();
            schema = Some(model.schema);
            index.push(serde_json::json!({
                "page": page,
                "url": model.url,
                "viewport": model.viewport,
                "evidence": evidence,
                "file": file,
            }));
            let bytes = serde_json::to_vec_pretty(&model)?;
            ensure!(
                files.insert(file, bytes).is_none(),
                "two evidence files are named {name}"
            );
        }
    }
    let Some(schema) = schema else {
        bail!(
            "no page evidence in the capture{}",
            args.viewport
                .as_ref()
                .map(|v| format!(" for viewport {v}"))
                .unwrap_or_default()
        );
    };
    let count = index.len();
    files.insert(
        "index.json".into(),
        serde_json::to_vec_pretty(&serde_json::json!({"schema": schema, "pages": index}))?,
    );
    for (path, bytes) in &files {
        let target = args.out.join(path);
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::write(target, bytes)?;
    }
    println!(
        "Wrote {count} page model(s). Index: {}",
        args.out.join("index.json").display()
    );
    Ok(())
}

pub fn run(args: Args) -> Result<()> {
    ensure!(
        !args.out.exists(),
        "output directory {} already exists",
        args.out.display()
    );
    if args.assemble {
        return write_project(&args);
    }
    if args.page_model {
        return write_page_models(&args);
    }
    if let Some(ssr) = &args.structure_diff {
        let routes = super::project::compare_structure(
            &args.capture,
            ssr,
            args.viewport.as_deref(),
            args.routes,
        )?;
        std::fs::create_dir_all(&args.out)?;
        std::fs::write(
            args.out.join("structure.json"),
            serde_json::to_vec_pretty(&routes)?,
        )?;
        let md = super::project::structure::markdown(&routes);
        std::fs::write(args.out.join("structure.md"), &md)?;
        println!("{md}");
        return Ok(());
    }
    let page = page_evidence(&args)?;
    let analysis = analyze_page(&args.capture, &page, !args.no_js)?;
    let emitted = if args.emit {
        emit::emit(&analysis, &emit::EmitOptions::default())
    } else {
        Default::default()
    };
    let rep = report::build(&analysis, emitted);
    let md = report::markdown(&analysis, &rep);
    for path in rep.emitted.files.keys() {
        ensure_safe(path)?;
    }
    std::fs::create_dir_all(&args.out)?;
    std::fs::write(
        args.out.join("report.json"),
        serde_json::to_vec_pretty(&rep)?,
    )?;
    std::fs::write(args.out.join("report.md"), md)?;
    for (path, text) in &rep.emitted.files {
        let target = args.out.join("project").join(path);
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::write(target, text)?;
    }
    let s = &rep.summary;
    println!(
        "{} controls: {} bound to a primitive ({} not Button), {} native links, {} unrecognized; {} patterns; {} components emitted. Report: {}",
        s.controls,
        s.recognized_controls,
        s.non_button_primitive_controls,
        s.native_links,
        s.unrecognized_controls,
        s.patterns,
        s.emitted_components,
        args.out.join("report.md").display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::project::{Framework, StyleSource, supported};
    use clap::{Parser, ValueEnum};

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: Args,
    }

    #[test]
    fn every_unsupported_framework_and_style_pair_fails_before_anything_is_read_or_written() {
        let dir = tempfile::tempdir().unwrap();
        // No manifest: a refusal that read the capture would fail on the missing file instead.
        let capture = dir.path().join("capture");
        let mut refused = 0;
        for framework in Framework::value_variants() {
            for (styles, flags) in [
                (StyleSource::Translated, &[][..]),
                (StyleSource::CapturedSheets, &["--captured-css"][..]),
            ] {
                if supported(*framework, styles).is_ok() {
                    continue;
                }
                refused += 1;
                let out = dir.path().join(format!("{framework}-{styles:?}"));
                let mut argv = vec![
                    "mochi-semantic".to_owned(),
                    capture.display().to_string(),
                    "--assemble".into(),
                    "--framework".into(),
                    framework.to_string(),
                    "-o".into(),
                    out.display().to_string(),
                ];
                argv.extend(flags.iter().map(|f| f.to_string()));
                let err = run(Cli::parse_from(argv).args).unwrap_err().to_string();
                assert!(
                    err.contains(&format!(
                        "--framework {framework} with {styles:?} styles is not implemented"
                    )),
                    "{err}"
                );
                assert!(!out.exists(), "{} was created", out.display());
            }
        }
        assert_eq!(
            refused, 6,
            "next, astro and sveltekit with either style source"
        );
    }

    #[test]
    fn the_framework_value_is_the_same_on_the_command_line_and_in_the_report() {
        for framework in Framework::value_variants() {
            let cli = framework.to_possible_value().unwrap();
            let json = serde_json::to_value(framework).unwrap();
            assert_eq!(json, cli.get_name(), "{framework:?}");
            assert_eq!(framework.to_string(), cli.get_name());
            assert_eq!(Framework::from_str(cli.get_name(), false), Ok(*framework));
        }
    }
}
