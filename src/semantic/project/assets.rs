//! Assets the assembled project serves: images, media and fonts that the emitted markup or the
//! captured stylesheets reference, copied from the capture's mirrored `site/` into `public/`. A
//! file keeps the path its URL has, unless that path does not name it: one of several answers to
//! a query string, or a file from another host ([`responses::public_name`]). Every copy is
//! recorded with its source, size and SHA-256; everything left behind is listed with the reason.
use crate::{
    mirror,
    references::map_css,
    responses::{self, Responses},
    util,
};
use anyhow::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use url::Url;

const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
/// Everything copied is held in memory until the project is written.
const MAX_TOTAL_BYTES: u64 = 768 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct AssetEntry {
    /// Where the project serves it (`/assets/logo.svg`).
    pub public_path: String,
    /// The URL the capture referenced.
    pub url: String,
    /// Path of the mirrored file relative to the capture directory.
    pub source: String,
    pub bytes: u64,
    pub sha256: String,
    /// What referenced it: `route:/pay`, `css:styles.css`.
    pub referenced_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetSkip {
    pub url: String,
    pub reason: String,
    pub referenced_by: String,
}

/// Files to write (project path, bytes), provenance rows, and what was not copied.
pub type Finished = (Vec<(String, Vec<u8>)>, Vec<AssetEntry>, Vec<AssetSkip>);

pub struct Assets {
    site: PathBuf,
    /// The capture directory, for provenance paths.
    root: PathBuf,
    origin: Url,
    responses: Responses,
    /// By public path.
    found: RefCell<BTreeMap<String, AssetEntry>>,
    /// Public path of each copied file.
    public: RefCell<BTreeMap<PathBuf, String>>,
    data: RefCell<BTreeMap<String, Vec<u8>>>,
    total: std::cell::Cell<u64>,
    skipped: RefCell<Vec<AssetSkip>>,
}

fn is_remote_scheme(raw: &str) -> bool {
    let lower = raw.trim_start().to_ascii_lowercase();
    lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
        || lower.starts_with('#')
}

impl Assets {
    pub fn new(capture_dir: &Path, origin: &Url) -> Result<Assets> {
        let site = capture_dir.join("site");
        Ok(Assets {
            responses: Responses::load(&site)?,
            site,
            root: capture_dir.to_path_buf(),
            origin: origin.clone(),
            found: RefCell::new(BTreeMap::new()),
            public: RefCell::new(BTreeMap::new()),
            data: RefCell::new(BTreeMap::new()),
            total: std::cell::Cell::new(0),
            skipped: RefCell::new(Vec::new()),
        })
    }

    /// The path the project serves `raw` from, when the capture holds the file; records the use.
    /// `None` leaves the reference as written (external, missing or not a file).
    pub fn resolve(&self, raw: &str, base: &Url, referrer: &str) -> Option<String> {
        let raw = raw.trim();
        if raw.is_empty() || is_remote_scheme(raw) {
            return None;
        }
        let mut url = base.join(raw).ok()?;
        // The answer for this size was not captured; the picture it is made from may be.
        if self.responses.find(&url, &self.origin).is_none()
            && mirror::same_site(&url, &self.origin)
            && url.path() == "/_next/image"
            && let Some((_, source)) = url.query_pairs().find(|(k, _)| k == "url")
        {
            url = self.origin.join(&source).ok()?;
        }
        let skip = |reason: &str| {
            self.skipped.borrow_mut().push(AssetSkip {
                url: url.to_string(),
                reason: reason.to_owned(),
                referenced_by: referrer.to_owned(),
            });
            None
        };
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let stored = self.responses.find(&url, &self.origin);
        if stored.is_none() && !mirror::same_site(&url, &self.origin) {
            return skip("served from another host, and the capture holds no copy");
        }
        let mut bare = url.clone();
        bare.set_query(None);
        bare.set_fragment(None);
        let plain = mirror::output_path(&self.site, &bare, false);
        let path = match stored {
            Some(stored) => Responses::path(&self.site, stored),
            None => plain
                .as_ref()
                .map_err(|e| anyhow::anyhow!("{e}"))
                .and_then(|p| util::checked_path(&self.site, p)),
        };
        let Ok(path) = path else {
            return skip("path escapes the mirror or cannot be mapped");
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            return skip("not present in the capture's mirror");
        };
        if !meta.is_file() {
            return skip("not a file in the mirror");
        }
        if meta.len() > MAX_ASSET_BYTES {
            return skip("larger than 64 MiB");
        }
        if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("html" | "htm")
        ) {
            return skip("an HTML document, not an asset");
        }
        let mut found = self.found.borrow_mut();
        if let Some(public) = self.public.borrow().get(&path) {
            if let Some(entry) = found.get_mut(public)
                && !entry.referenced_by.iter().any(|r| r == referrer)
            {
                entry.referenced_by.push(referrer.to_owned());
            }
            return Some(public.clone());
        }
        // The path of the URL, when it is this file's own and says what the file is.
        let own = plain.is_ok_and(|p| p == path);
        let mut public = match stored {
            Some(stored) if !own || !responses::names_its_type(url.path()) => {
                responses::public_name(&url, stored, &self.origin)
            }
            _ => {
                let rel = path.strip_prefix(&self.site).ok()?;
                let segments = rel.components().map(|c| {
                    percent_encoding::utf8_percent_encode(&c.as_os_str().to_string_lossy(), SEGMENT)
                        .to_string()
                });
                format!("/{}", segments.collect::<Vec<_>>().join("/"))
            }
        };
        if self.total.get() + meta.len() > MAX_TOTAL_BYTES {
            drop(found);
            return skip("the total of copied assets would exceed 768 MiB");
        }
        let Ok(bytes) = std::fs::read(&path) else {
            drop(found);
            return skip("unreadable");
        };
        self.total.set(self.total.get() + bytes.len() as u64);
        let sha256 = hex(&Sha256::digest(&bytes));
        if found.contains_key(&public) {
            let (stem, ext) = public.rsplit_once('.').unwrap_or((&public, ""));
            let dot = if ext.is_empty() { "" } else { "." };
            public = format!("{stem}-{}{dot}{ext}", &sha256[..8]);
        }
        self.public
            .borrow_mut()
            .insert(path.clone(), public.clone());
        found.insert(
            public.clone(),
            AssetEntry {
                public_path: public.clone(),
                url: if stored.is_some() { &url } else { &bare }.to_string(),
                source: path
                    .strip_prefix(&self.root)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                bytes: bytes.len() as u64,
                sha256,
                referenced_by: vec![referrer.to_owned()],
            },
        );
        self.data.borrow_mut().insert(public.clone(), bytes);
        Some(public)
    }

    /// `css` with every `url(..)` the capture holds a file for pointing at the project's copy.
    pub fn rewrite_css(&self, css: &str, base: &Url, referrer: &str) -> String {
        map_css(css, |raw| {
            let new = self.local(raw, base, referrer)?;
            (new != raw).then_some(new)
        })
    }

    /// The same inside a class name, where `_` stands for a space.
    pub fn rewrite_class(&self, class: &str, base: &Url, referrer: &str) -> String {
        map_css(class, |raw| {
            let new = self.local(raw, base, referrer)?;
            (new != raw).then(|| new.replace('_', "\\_"))
        })
    }

    /// [`Assets::resolve`], with the fragment `raw` may have: `sprite.svg#icon`.
    fn local(&self, raw: &str, base: &Url, referrer: &str) -> Option<String> {
        let new = self.resolve(raw, base, referrer)?;
        Some(match raw.split_once('#') {
            Some((_, fragment)) => format!("{new}#{fragment}"),
            None => new,
        })
    }

    /// Copy the recorded assets: `(path under the project, bytes)`, plus the provenance rows.
    pub fn finish(self) -> Finished {
        let found = self.found.into_inner();
        let mut data = self.data.into_inner();
        let mut files = Vec::new();
        for e in found.values() {
            if let Some(bytes) = data.remove(&e.public_path) {
                files.push((format!("public{}", decode(&e.public_path)), bytes));
            }
        }
        let mut skipped = self.skipped.into_inner();
        skipped.sort_by(|a, b| (&a.url, &a.referenced_by).cmp(&(&b.url, &b.referenced_by)));
        skipped.dedup_by(|a, b| a.url == b.url && a.referenced_by == b.referenced_by);
        (files, found.into_values().collect(), skipped)
    }
}

/// Characters kept as they are in a served path segment.
const SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn decode(public: &str) -> String {
    percent_encoding::percent_decode_str(public)
        .decode_utf8_lossy()
        .into_owned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_resolve_to_the_mirrored_file_or_stay_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site");
        std::fs::create_dir_all(site.join("assets/img")).unwrap();
        std::fs::write(site.join("assets/img/a b.png"), b"png").unwrap();
        std::fs::write(site.join("page.html"), b"<html>").unwrap();
        let base = Url::parse("https://x.test/blog/post").unwrap();
        let a = Assets::new(dir.path(), &Url::parse("https://x.test/").unwrap()).unwrap();
        // Relative and absolute spellings of one file give one public path and one copy.
        assert_eq!(
            a.resolve("../assets/img/a%20b.png?v=3", &base, "route:/blog/post")
                .as_deref(),
            Some("/assets/img/a%20b.png")
        );
        assert_eq!(
            a.resolve("https://x.test/assets/img/a%20b.png", &base, "css:s.css")
                .as_deref(),
            Some("/assets/img/a%20b.png")
        );
        // Not resolvable here: other host, missing, data URI, an HTML page, a traversal attempt.
        assert_eq!(a.resolve("https://cdn.test/b.png", &base, "r"), None);
        assert_eq!(a.resolve("/assets/missing.png", &base, "r"), None);
        assert_eq!(a.resolve("data:image/png;base64,AAAA", &base, "r"), None);
        assert_eq!(a.resolve("/page.html", &base, "r"), None);
        assert_eq!(a.resolve("/../../etc/passwd", &base, "r"), None);
        let (files, entries, skipped) = a.finish();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "public/assets/img/a b.png");
        assert_eq!(files[0].1, b"png");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].referenced_by, ["route:/blog/post", "css:s.css"]);
        assert_eq!(entries[0].sha256.len(), 64);
        let reasons: Vec<&str> = skipped.iter().map(|s| s.reason.as_str()).collect();
        assert!(
            reasons.iter().any(|r| r.contains("another host")),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(|r| r.contains("not present")),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(|r| r.contains("HTML document")),
            "{reasons:?}"
        );
    }

    #[test]
    fn answers_to_a_query_and_files_from_other_hosts_get_a_name_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site");
        std::fs::create_dir_all(site.join(".mochi-responses/cdn.test/u")).unwrap();
        let base = Url::parse("https://x.test/blog/").unwrap();
        let mut index = Responses::default();
        for (url, file, body) in [
            ("/_image?href=/a.png&w=9", "_image-01.webp", "a at 9"),
            (
                "/_image?href=/a.png&w=9&q=2",
                "_image-02.webp",
                "a at 9, better",
            ),
            ("/_image?href=/b.png&w=9", "_image-03.webp", "b at 9"),
            ("/logo.svg?v=1", "logo.svg", "logo"),
            ("/logo.svg?v=2", "logo-04.svg", "new logo"),
            (
                "https://cdn.test/u/7?s=64",
                ".mochi-responses/cdn.test/u/7-05.png",
                "seven",
            ),
        ] {
            std::fs::write(site.join(file), body).unwrap();
            let stored = responses::Stored {
                file: file.into(),
                content_type: String::new(),
                sha256: String::new(),
            };
            index.record(&base.join(url).unwrap(), &base, stored);
        }
        index.save(&site).unwrap();
        std::fs::write(site.join("hero.png"), "the original").unwrap();
        // The site answers with and without `www`.
        let a = Assets::new(dir.path(), &Url::parse("https://www.x.test/").unwrap()).unwrap();
        let served = |raw: &str| a.resolve(raw, &base, "r").unwrap_or_default();
        assert_eq!(served("/_image?href=/a.png&w=9"), "/a-9w.webp");
        assert_eq!(served("/_image?href=/b.png&w=9"), "/b-9w.webp");
        let better = served("/_image?href=/a.png&w=9&q=2");
        assert!(
            better.starts_with("/a-9w-") && better.ends_with(".webp"),
            "{better}"
        );
        assert_eq!(served("/_image?href=/c.png&w=9"), "");
        assert_eq!(served("/logo.svg?v=1"), "/logo.svg");
        assert!(served("/logo.svg?v=2").starts_with("/logo-"));
        assert_eq!(served("/_next/image?url=%2Fhero.png&w=640"), "/hero.png");
        assert_eq!(served(&"/_next/image?url=".repeat(4000)), "");
        assert_eq!(
            served("https://cdn.test/u/7?s=64"),
            "/external/cdn.test/u/7-64w.png"
        );
        // Styles follow, and nothing else in them changes.
        assert_eq!(
            a.rewrite_css(
                "a{b:url(\"/_image?href=/a.png&w=9\");c:url(#d) url(/no.png)}",
                &base,
                "r"
            ),
            "a{b:url(\"/a-9w.webp\");c:url(#d) url(/no.png)}"
        );
        std::fs::write(site.join("a_b.svg"), "sprite").unwrap();
        assert_eq!(
            a.rewrite_class("hover:[mask:url('https://x.test/a\\_b.svg#i')]", &base, "r"),
            "hover:[mask:url('/a\\_b.svg#i')]"
        );
        let (files, _, _) = a.finish();
        let body = |path: &str| {
            let (_, bytes) = files.iter().find(|(p, _)| p == path).unwrap();
            String::from_utf8(bytes.clone()).unwrap()
        };
        assert_eq!(body("public/a-9w.webp"), "a at 9");
        assert_eq!(body(&format!("public{better}")), "a at 9, better");
        assert_eq!(body("public/external/cdn.test/u/7-64w.png"), "seven");
    }
}
