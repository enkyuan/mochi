//! Copies of the pictures, fonts and media that a page takes from other hosts, so that a rebuilt
//! page does not depend on them. Nothing else is taken: no scripts, no stylesheets, no pages.
use crate::{
    mirror::{self, MirrorReport},
    pace,
    responses::{self, Responses},
    trackers,
};
use anyhow::{Result, ensure};
use reqwest::{blocking::Client, header, redirect::Policy};
use std::{collections::BTreeSet, io::Read, path::Path, time::Duration};
use url::{Host, Url};

const MAX_FILES: usize = 2_000;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
/// As a browser asks for a picture: image services answer with the format it prefers.
const ACCEPT: &str =
    "image/avif,image/webp,image/apng,image/svg+xml,image/*,font/*,video/*,audio/*,*/*;q=0.8";

/// Copy what `urls` name into the mirror at `site` of the site at `base`, `jobs` at a time. What
/// cannot be copied is listed in `report.failures` and stays a link to its host.
pub fn copy(
    base: &Url,
    site: &Path,
    urls: BTreeSet<Url>,
    jobs: usize,
    report: &mut MirrorReport,
) -> Result<()> {
    // A page from the internet has no business with the network of whoever copies it.
    let private_too = is_private(base);
    let allowed = move |url: &Url| private_too || !is_private(url);
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("mochi/0.2")
        .redirect(Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else if !allowed(attempt.url()) {
                attempt.error("redirect to a private address refused")
            } else {
                attempt.follow()
            }
        }))
        .build()?;
    let mut urls: Vec<Url> = urls
        .into_iter()
        .filter(|url| !mirror::same_site(url, base) && !trackers::is_tracker(url))
        .collect();
    // Large files last: the limit on the total should not cost a page its pictures.
    urls.sort_by_key(|url| {
        [".mp4", ".webm", ".mov"]
            .iter()
            .any(|e| url.path().ends_with(e))
    });
    let mut index = Responses::load(site)?;
    let mut total = 0;
    let mut fail = |url: &Url, error: anyhow::Error| {
        let error = format!("not copied from its host: {error:#}");
        report
            .failures
            .push(serde_json::json!({"url": url, "error": error}));
    };
    for (i, batch) in urls.chunks(jobs).enumerate() {
        if i * jobs >= MAX_FILES || total >= MAX_TOTAL {
            for url in batch {
                fail(
                    url,
                    anyhow::anyhow!("limit for files from other hosts reached"),
                );
            }
            continue;
        }
        let answers = mirror::parallel(batch, |url| {
            ensure!(allowed(url), "private address");
            download(&client, url, base)
        });
        for (url, answer) in batch.iter().zip(answers) {
            match answer {
                Ok((bytes, content_type)) => {
                    total += bytes.len() as u64;
                    mirror::keep(site, &mut index, base, url, &bytes, content_type)?;
                    report.external_fetched += 1;
                }
                Err(error) => fail(url, error),
            }
        }
    }
    index.save(site)
}

fn download(client: &Client, url: &Url, base: &Url) -> Result<(Vec<u8>, String)> {
    let referer = format!("{}/", base.origin().ascii_serialization());
    let response = pace::shared().send(url, || {
        client
            .get(url.clone())
            .header(header::ACCEPT, ACCEPT)
            .header(header::REFERER, &referer)
    })?;
    let status = response.status();
    ensure!(status.is_success(), "HTTP {status}");
    let content_type = response.headers().get(header::CONTENT_TYPE);
    let content_type = content_type
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let mut bytes = Vec::new();
    response
        .take(mirror::MAX_BODY + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= mirror::MAX_BODY,
        "response exceeds 64 MiB"
    );
    let extension = responses::extension(&content_type, &bytes);
    ensure!(
        extension.is_some_and(responses::is_media),
        "not a picture, font or media file ({content_type:?})"
    );
    if extension == Some("svg")
        && let Some(reason) = crate::export::svg_hazard(&bytes)
    {
        anyhow::bail!("unsafe SVG: {reason}");
    }
    Ok((bytes, content_type))
}

fn is_private(url: &Url) -> bool {
    let v4 = |ip: std::net::Ipv4Addr| {
        let [a, b, ..] = ip.octets();
        ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.is_broadcast()
            // Between a provider and its customers.
            || (a == 100 && (64..128).contains(&b))
    };
    match url.host() {
        Some(Host::Ipv4(ip)) => v4(ip),
        Some(Host::Ipv6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback()
                || ip.is_unspecified()
                || first & 0xfe00 == 0xfc00
                || first & 0xffc0 == 0xfe80
                || ip.to_ipv4_mapped().is_some_and(v4)
        }
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            !name.contains('.')
                || [".localhost", ".local", ".internal", ".home.arpa"]
                    .iter()
                    .any(|end| name.ends_with(end))
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_address_is_told_from_a_public_one() {
        for (url, private) in [
            ("http://localhost/a.png", true),
            ("http://printer/a.png", true),
            ("http://nas.local/a.png", true),
            ("http://metadata.google.internal./a", true),
            ("http://127.0.0.1:8080/a.png", true),
            ("http://192.168.1.1/a.png", true),
            ("http://169.254.169.254/latest", true),
            ("http://100.100.1.1/", true),
            ("http://[::1]/a.png", true),
            ("http://[fd00::1]/a.png", true),
            ("http://[::ffff:10.0.0.1]/a.png", true),
            // The same address in other notations.
            ("http://2130706433/a.png", true),
            ("https://cdn.example/a.png", false),
            ("https://93.184.216.34/a.png", false),
            ("https://[2606:4700::1111]/a.png", false),
        ] {
            assert_eq!(is_private(&Url::parse(url).unwrap()), private, "{url}");
        }
    }
}
