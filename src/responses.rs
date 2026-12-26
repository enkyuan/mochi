//! Which file of a mirrored site answers which address. The path of a URL does not say it when a
//! site answers by query string (`/_image?href=…&w=900`) or takes its pictures from other hosts,
//! so `site/.mochi-responses/index.json` lists every file the mirror fetched for a page.
use crate::{mirror, util};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use url::{Position, Url};

/// Files from other hosts, one directory per host.
pub const HOSTS: &str = ".mochi-responses/hosts";
/// Files of the site itself whose address is no file name.
pub const UNNAMED: &str = ".mochi-responses/files";
const INDEX: &str = ".mochi-responses/index.json";
const MAX_INDEX: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Stored {
    /// Relative to the site directory.
    pub file: String,
    pub content_type: String,
    /// Of the body as it was received.
    pub sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Responses {
    schema_version: u32,
    /// By path and query on the site itself, by the whole URL on other hosts.
    responses: BTreeMap<String, Stored>,
}

impl Default for Responses {
    fn default() -> Self {
        Responses {
            schema_version: 1,
            responses: BTreeMap::new(),
        }
    }
}

impl Responses {
    /// The index of a mirrored site; empty when it has none.
    pub fn load(site: &Path) -> Result<Responses> {
        let path = util::checked_path(site, &site.join(INDEX))?;
        if !path.exists() {
            return Ok(Responses::default());
        }
        ensure!(path.metadata()?.len() <= MAX_INDEX, "response index limit");
        let index: Responses =
            serde_json::from_slice(&std::fs::read(&path)?).context("read the response index")?;
        ensure!(index.schema_version == 1, "unsupported response index");
        Ok(index)
    }

    pub fn save(&self, site: &Path) -> Result<()> {
        if self.responses.is_empty() {
            return Ok(());
        }
        let path = util::checked_path(site, &site.join(INDEX))?;
        let directory = path.parent().context("missing index directory")?;
        std::fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.persist(path)?;
        Ok(())
    }

    /// `site`: any address on the mirrored site.
    pub fn find(&self, url: &Url, site: &Url) -> Option<&Stored> {
        self.responses.get(key(url, site))
    }

    pub fn record(&mut self, url: &Url, site: &Url, stored: Stored) {
        self.responses.insert(key(url, site).to_owned(), stored);
    }

    /// The file behind an entry. The index can come from elsewhere: it cannot name a file outside
    /// the site.
    pub fn path(site: &Path, stored: &Stored) -> Result<PathBuf> {
        util::checked_path(site, &site.join(&stored.file))
    }

    /// The file that answers an address on the mirrored site: the recorded one or, for a mirror
    /// made before there was an index, the one at its path.
    pub fn file(&self, site: &Path, url: &Url) -> Result<PathBuf> {
        match self.find(url, url) {
            Some(stored) => Self::path(site, stored),
            None => mirror::output_path(site, url, false),
        }
    }
}

fn key<'a>(url: &'a Url, site: &Url) -> &'a str {
    if mirror::same_site(url, site) {
        &url[Position::BeforePath..Position::AfterQuery]
    } else {
        &url[..Position::AfterQuery]
    }
}

/// Content type and extension of the files a page is made of; pictures, fonts and media first.
const TYPES: &[(&str, &str)] = &[
    ("image/avif", "avif"),
    ("image/webp", "webp"),
    ("image/png", "png"),
    ("image/apng", "png"),
    ("image/jpeg", "jpg"),
    ("image/jpg", "jpg"),
    ("image/gif", "gif"),
    ("image/svg+xml", "svg"),
    ("image/x-icon", "ico"),
    ("image/vnd.microsoft.icon", "ico"),
    ("image/bmp", "bmp"),
    ("font/woff2", "woff2"),
    ("application/font-woff2", "woff2"),
    ("application/x-font-woff2", "woff2"),
    ("font/woff", "woff"),
    ("application/font-woff", "woff"),
    ("application/x-font-woff", "woff"),
    ("font/ttf", "ttf"),
    ("application/x-font-ttf", "ttf"),
    ("font/otf", "otf"),
    ("application/x-font-opentype", "otf"),
    ("video/mp4", "mp4"),
    ("video/webm", "webm"),
    ("video/quicktime", "mov"),
    ("audio/mpeg", "mp3"),
    ("audio/ogg", "ogg"),
    ("audio/wav", "wav"),
    ("text/css", "css"),
    ("text/javascript", "js"),
    ("application/javascript", "js"),
    ("application/x-javascript", "js"),
    ("application/json", "json"),
    ("application/ld+json", "json"),
    ("application/manifest+json", "webmanifest"),
    ("application/wasm", "wasm"),
    ("application/pdf", "pdf"),
    ("application/xml", "xml"),
    ("text/xml", "xml"),
    ("text/plain", "txt"),
    ("text/html", "html"),
];
/// Extensions of pictures, fonts and media.
const MEDIA: &[&str] = &[
    "avif", "webp", "png", "jpg", "jpeg", "gif", "svg", "ico", "bmp", "woff2", "woff", "ttf",
    "otf", "mp4", "webm", "mov", "mp3", "ogg", "wav",
];

fn essence(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or("").trim()
}

fn of_type(content_type: &str) -> Option<&'static str> {
    let essence = essence(content_type);
    let known = TYPES.iter().find(|(t, _)| t.eq_ignore_ascii_case(essence));
    known.map(|(_, extension)| *extension)
}

/// Whether a server says nothing about a body with this type.
fn is_general(content_type: &str) -> bool {
    let essence = essence(content_type);
    essence.is_empty() || essence.to_ascii_lowercase().ends_with("/octet-stream")
}

/// Whether the type leaves it open that the body is a picture, a font or media.
pub fn may_be_media(content_type: &str) -> bool {
    is_general(content_type) || of_type(content_type).is_some_and(is_media)
}

/// The extension that says what a body is: by its content type, or by its first bytes where the
/// server gives only a general one.
pub fn extension(content_type: &str, bytes: &[u8]) -> Option<&'static str> {
    if let Some(extension) = of_type(content_type) {
        return Some(extension);
    }
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    let brand = |at: usize, name: &[u8]| bytes.get(at..at + name.len()) == Some(name);
    match () {
        () if !is_general(content_type) => None,
        () if starts(b"\x89PNG\r\n\x1a\n") => Some("png"),
        () if starts(b"\xff\xd8\xff") => Some("jpg"),
        () if starts(b"GIF8") => Some("gif"),
        () if starts(b"RIFF") && brand(8, b"WEBP") => Some("webp"),
        () if brand(4, b"ftypavif") => Some("avif"),
        () if starts(b"wOF2") => Some("woff2"),
        () if starts(b"wOFF") => Some("woff"),
        () if starts(b"OTTO") => Some("otf"),
        () if starts(b"\0\x01\0\0") => Some("ttf"),
        () => None,
    }
}

fn of_path(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or("");
    Some(name.rsplit_once('.')?.1.to_ascii_lowercase())
}

/// Whether the name of a file says what it is (`logo.svg`, not `_image` or `photo.php`).
pub fn names_its_type(path: &str) -> bool {
    of_path(path).is_some_and(|e| {
        matches!(e.as_str(), "jpeg" | "mjs" | "htm") || TYPES.iter().any(|(_, known)| *known == e)
    })
}

/// Whether a file with this extension is a picture, a font or media.
pub fn is_media(extension: &str) -> bool {
    MEDIA.contains(&extension)
}

/// Whether a server can go by the name of a picture, font or media file, which says how it is
/// sent. Browsers look into a WebP picture that is called `photo.jpg`; a file is only ever an SVG
/// document, which can hold scripts, when its name says so.
pub fn name_fits(path: &str, extension: &str) -> bool {
    of_path(path).is_some_and(|e| is_media(&e) && (e == "svg") == (extension == "svg"))
}

/// A place in a project for a response that its path does not name well enough. The answer of an
/// image service is named after the picture it was asked for and the size:
/// `/_image?href=/_astro/docs.webp&w=900&h=508` becomes `/_astro/docs-900x508.webp`. A file from
/// another host is under `/external/<host>/`. Only characters that need no escaping are used.
pub fn public_name(url: &Url, stored: &Stored, site: &Url) -> String {
    let query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.into_owned()))
        .collect();
    let source = query
        .iter()
        .filter(|(_, v)| v.contains('/'))
        .filter_map(|(_, v)| url.join(v).ok())
        .find(|u| matches!(u.scheme(), "http" | "https") && names_its_type(u.path()))
        .unwrap_or_else(|| url.clone());
    let number = |names: &[&str]| {
        let (_, value) = query.iter().find(|(k, v)| {
            names.contains(&k.as_str())
                && (1..=5).contains(&v.len())
                && v.bytes().all(|b| b.is_ascii_digit())
        })?;
        Some(value.as_str())
    };
    let width = number(&["w", "width", "size", "s"]);
    let size = match (width, number(&["h", "height"])) {
        (Some(w), Some(h)) => format!("-{w}x{h}"),
        (Some(w), None) => format!("-{w}w"),
        (None, Some(h)) => format!("-{h}h"),
        (None, None) => String::new(),
    };
    let clean = |segment: &str| {
        let decoded = percent_encoding::percent_decode_str(segment).decode_utf8_lossy();
        let mut out = String::new();
        for c in decoded.chars() {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '~') {
                out.push(c);
            } else if !out.is_empty() && !out.ends_with(['-', '.']) {
                out.push(if c == '.' { '.' } else { '-' });
            }
        }
        // Some services put a whole address or signature into one segment.
        out.truncate(if out.len() > 80 { 60 } else { 80 });
        out.trim_end_matches(['-', '.']).to_owned()
    };
    let mut segments: Vec<String> = source
        .path()
        .split('/')
        .map(clean)
        .filter(|s| !s.is_empty())
        .collect();
    let last = segments.pop().unwrap_or_else(|| "file".into());
    let stem = match last.rsplit_once('.') {
        Some((stem, _)) if names_its_type(&last) => stem,
        _ => &last,
    };
    let host = (!mirror::same_site(&source, site))
        .then(|| format!("/external/{}", clean(source.host_str().unwrap_or(""))));
    let mut out = host.unwrap_or_default();
    for segment in &segments {
        out.push('/');
        out.push_str(segment);
    }
    out.push_str(&format!("/{stem}{size}"));
    let ext = of_path(&stored.file).filter(|_| names_its_type(&stored.file));
    let typed = || extension(&stored.content_type, &[]).map(str::to_owned);
    if let Some(ext) = ext.or_else(typed) {
        out.push_str(&format!(".{ext}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(file: &str) -> Stored {
        Stored {
            file: file.into(),
            content_type: String::new(),
            sha256: String::new(),
        }
    }

    #[test]
    fn an_address_is_found_by_its_query_on_the_site_and_whole_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let site = Url::parse("https://www.a.test/page").unwrap();
        let url = |s: &str| site.join(s).unwrap();
        let mut index = Responses::load(dir.path()).unwrap();
        assert!(index.find(&site, &site).is_none());
        index.record(&url("/_image?w=1"), &site, stored("one.webp"));
        index.record(&url("https://cdn.test/a?b=1"), &site, stored("two.png"));
        index.save(dir.path()).unwrap();
        let index = Responses::load(dir.path()).unwrap();
        let file = |s: &str| index.find(&url(s), &site).map(|r| r.file.as_str());
        assert_eq!(file("/_image?w=1#x"), Some("one.webp"));
        assert_eq!(file("https://a.test/_image?w=1"), Some("one.webp"));
        assert_eq!(file("/_image?w=2"), None);
        assert_eq!(file("https://cdn.test/a?b=1"), Some("two.png"));
        assert_eq!(file("/a?b=1"), None);
        assert!(Responses::path(dir.path(), &stored("../secret")).is_err());
    }

    #[test]
    fn the_extension_comes_from_the_type_or_the_first_bytes() {
        for (kind, bytes, want) in [
            ("image/webp", &b""[..], Some("webp")),
            ("IMAGE/JPEG; charset=binary", b"", Some("jpg")),
            ("binary/octet-stream", b"\x89PNG\r\n\x1a\n...", Some("png")),
            ("", b"wOF2....", Some("woff2")),
            ("application/octet-stream", b"MZ", None),
            ("application/zip", b"\x89PNG\r\n\x1a\n", None),
        ] {
            assert_eq!(extension(kind, bytes), want, "{kind}");
        }
        assert!(names_its_type("/a/logo.SVG") && names_its_type("x.mjs"));
        assert!(!names_its_type("/_image") && !names_its_type("/a.b/photo.php"));
    }

    #[test]
    fn a_response_is_named_after_the_picture_and_its_size() {
        let site = Url::parse("https://a.test/").unwrap();
        for (url, file, want) in [
            (
                "/_image?href=%2F_astro%2Fdocs.BpqV.webp&w=900&h=508&f=webp",
                "_image-0123.webp",
                "/_astro/docs.BpqV-900x508.webp",
            ),
            (
                "/_next/image?url=https%3A%2F%2Fcdn.test%2Fa%20b%2Fc.png&w=640&q=75",
                "_next/image-0123.avif",
                "/external/cdn.test/a-b/c-640w.avif",
            ),
            (
                "https://avatars.test/u/622227?v=4&s=64",
                ".mochi-responses/hosts/avatars.test/u/622227-01.png",
                "/external/avatars.test/u/622227-64w.png",
            ),
            ("/photo.jpg?v=2", "photo-0123.jpg", "/photo.jpg"),
            (
                "/.hidden/%2e%2e%2Fx.php?id=1",
                "x-0123.gif",
                "/hidden/x.php.gif",
            ),
            ("/?id=1", "index-0123.png", "/file.png"),
        ] {
            let url = site.join(url).unwrap();
            assert_eq!(public_name(&url, &stored(file), &site), want);
        }
        let svg = Stored {
            content_type: "image/svg+xml".into(),
            ..stored("avatar/8")
        };
        let plain = site.join("/avatar/8").unwrap();
        assert_eq!(public_name(&plain, &svg, &site), "/avatar/8.svg");
        let long = site.join(&format!("/sig/{}?x", "aB3".repeat(90))).unwrap();
        assert!(public_name(&long, &stored("f.png"), &site).len() < 80);
    }
}
