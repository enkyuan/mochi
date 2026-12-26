//! The files a page refers to: `url(..)` in styles; `src`, `srcset` and `poster` in markup.
use crate::{
    evidence::{Attribute, Capture, Content, Node, operated::Operated},
    mirror::same_site,
    semantic::{ir::ascii_ws, project::head},
};
use cssparser::{Delimiter, ParseError, Parser, Token};
use std::{collections::BTreeSet, path::Path};
use url::{Position, Url};

/// `css` with the address in every `url(..)` replaced by what `f` answers; `None` keeps it. Found
/// with the CSS tokenizer (nested blocks, at-rules and functions included), never by matching
/// text. The answer goes between the quotes as it is, so it must not contain any.
pub fn map_css(css: &str, f: impl FnMut(&str) -> Option<String>) -> String {
    map(css, true, f)
}

fn map(css: &str, imports: bool, mut f: impl FnMut(&str) -> Option<String>) -> String {
    fn walk(
        parser: &mut Parser<'_>,
        css: &str,
        imports: bool,
        f: &mut dyn FnMut(&str) -> Option<String>,
        out: &mut Vec<(usize, usize, String)>,
    ) {
        loop {
            let start = parser.position().byte_index();
            let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
                break;
            };
            match token {
                Token::UnquotedUrl(url) => {
                    if let Some(new) = f(&url) {
                        let quote = if new.contains(['(', ')', '\'', ' ']) {
                            "\""
                        } else {
                            ""
                        };
                        let new = format!("url({quote}{new}{quote})");
                        out.push((start, parser.position().byte_index(), new));
                    }
                }
                Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                    let _ = parser.parse_nested_block(|p| {
                        p.skip_whitespace();
                        let start = p.position().byte_index();
                        if let Ok(Token::QuotedString(url)) = p.next().cloned()
                            && let Some(new) = f(&url)
                        {
                            let quote = &css[start..=start];
                            let new = format!("{quote}{new}{quote}");
                            out.push((start, p.position().byte_index(), new));
                        }
                        Ok::<(), ParseError<()>>(())
                    });
                }
                Token::Function(_)
                | Token::ParenthesisBlock
                | Token::SquareBracketBlock
                | Token::CurlyBracketBlock => {
                    let _ = parser.parse_nested_block(|p| {
                        walk(p, css, imports, f, out);
                        Ok::<(), ParseError<()>>(())
                    });
                }
                Token::AtKeyword(name)
                    if !imports
                        && ["import", "namespace"]
                            .iter()
                            .any(|n| name.eq_ignore_ascii_case(n)) =>
                {
                    let _ = parser.parse_until_after(Delimiter::Semicolon, |p| {
                        while p.next().is_ok() {}
                        Ok::<(), ParseError<()>>(())
                    });
                }
                _ => {}
            }
        }
    }
    let mut out = String::new();
    // Most rules name no file.
    if !css
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"url("))
    {
        return css.to_owned();
    }
    let mut found = Vec::new();
    walk(&mut Parser::new(css), css, imports, &mut f, &mut found);
    let mut last = 0;
    for (start, end, new) in found {
        out.push_str(&css[last..start]);
        out.push_str(&new);
        last = end;
    }
    out.push_str(&css[last..]);
    out
}

/// Every picture, font or other file that a stylesheet names with `url(..)`, as written. Not the
/// stylesheets it imports, nor the names of namespaces.
pub fn css_urls(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    map(css, false, |url| {
        out.push(url.to_owned());
        None
    });
    out
}

/// The WHATWG `srcset` candidates: a URL is a run of non-whitespace characters (so a data URI
/// keeps its comma), trailing commas end a candidate without a descriptor, and a descriptor runs
/// to the next comma outside parentheses.
pub fn parse_srcset(value: &str) -> Vec<(&str, &str)> {
    let b = value.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] == b',' || ascii_ws(b[i] as char)) {
            i += 1;
        }
        let start = i;
        while i < b.len() && !ascii_ws(b[i] as char) {
            i += 1;
        }
        if start == i {
            break;
        }
        let mut url = &value[start..i];
        let mut descriptor = "";
        if url.ends_with(',') {
            url = url.trim_end_matches(',');
        } else {
            let d0 = i;
            let mut depth = 0usize;
            while i < b.len() {
                match b[i] {
                    b'(' => depth += 1,
                    b')' => depth = depth.saturating_sub(1),
                    b',' if depth == 0 => break,
                    _ => {}
                }
                i += 1;
            }
            descriptor = value[d0..i].trim_matches(|c: char| ascii_ws(c));
        }
        if !url.is_empty() {
            out.push((url, descriptor));
        }
    }
    out
}

/// The address `raw` names at `base`, when it is one to fetch: not a fragment, not inline data.
fn at(base: &Url, raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with('#') {
        return None;
    }
    let mut url = base.join(raw).ok()?;
    url.set_fragment(None);
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// `css` with every address made independent of where the text stands, so that a rule can move to
/// another file: root-relative on the site of `page`, absolute elsewhere.
pub fn rebase_css(css: &str, base: &Url, page: &Url) -> String {
    map_css(css, |raw| {
        let url = at(base, raw)?;
        let fragment = raw
            .split_once('#')
            .map_or(String::new(), |(_, f)| format!("#{f}"));
        let new = if same_site(&url, page) {
            format!("{}{fragment}", &url[Position::BeforePath..])
        } else {
            format!("{url}{fragment}")
        };
        (new != raw).then_some(new)
    })
}

/// The pictures, fonts and media a captured page shows or could show: every size a `srcset`
/// offers, every file its stylesheets name. Of fonts on other hosts, which often come as a
/// hundred files for one family, only those the browser loaded.
pub fn in_capture(capture: &Capture) -> BTreeSet<Url> {
    let mut out = BTreeSet::new();
    let Ok(page) = Url::parse(&capture.url) else {
        return out;
    };
    let base = Url::parse(&capture.metadata.base_url).unwrap_or_else(|_| page.clone());
    out.extend(in_nodes(&capture.nodes, &base));
    let loaded: BTreeSet<&str> = capture.resources.iter().map(|r| r.url.as_str()).collect();
    for sheet in &capture.stylesheets {
        let Ok(base) = Url::parse(&sheet.base_url) else {
            continue;
        };
        for rule in sheet.rules.iter().chain(&sheet.text_source) {
            let font = rule.trim_start().starts_with("@font-face");
            for url in css_urls(rule).iter().filter_map(|url| at(&base, url)) {
                if !font || same_site(&url, &page) || loaded.contains(url.as_str()) {
                    out.insert(url);
                }
            }
        }
    }
    out
}

fn in_nodes(nodes: &[Node], base: &Url) -> BTreeSet<Url> {
    let mut out = BTreeSet::new();
    for node in nodes {
        let Content::Element {
            tag, attributes, ..
        } = &node.content
        else {
            continue;
        };
        let icon = tag == "link"
            && attributes.iter().any(|a| {
                a.name == "rel" && a.value.split_whitespace().any(|r| r.ends_with("icon"))
            });
        for a in attributes {
            match (tag.as_str(), a.name.as_str()) {
                ("img" | "source" | "video" | "audio" | "input", "src")
                | ("video", "poster")
                | ("image" | "use" | "feImage", "href" | "xlink:href") => {
                    out.extend(at(base, &a.value));
                }
                ("link", "href") if icon => out.extend(at(base, &a.value)),
                ("img" | "source", "srcset") => {
                    let sizes = parse_srcset(&a.value);
                    out.extend(sizes.iter().filter_map(|(url, _)| at(base, url)));
                }
                (_, "style") => {
                    let urls = css_urls(&a.value);
                    out.extend(urls.iter().filter_map(|url| at(base, url)));
                }
                _ => {}
            }
        }
    }
    out
}

/// The files that the page shows once its controls are operated.
pub fn in_states(capture: &Capture, operated: &Operated) -> BTreeSet<Url> {
    let Ok(base) = Url::parse(&capture.metadata.base_url) else {
        return BTreeSet::new();
    };
    let mut out = in_nodes(&operated.nodes, &base);
    // An attribute that changed, on the element it belongs to.
    for change in operated.states.iter().flat_map(|s| &s.changed) {
        let own = change.node.checked_sub(capture.nodes.len());
        let node = match own {
            Some(own) => operated.nodes.get(own),
            None => capture.nodes.get(change.node),
        };
        if let (Some(node), Some(value)) = (node, &change.after) {
            let mut node = node.clone();
            if let Content::Element { attributes, .. } = &mut node.content {
                *attributes = vec![Attribute {
                    name: change.attribute.clone(),
                    namespace: None,
                    value: value.clone(),
                }];
            }
            out.extend(in_nodes(&[node], &base));
        }
    }
    out
}

/// The icons of a saved page: links in its head, which a snapshot does not carry.
pub fn icons(capture_dir: &Path, page: &Url, base: &Url) -> BTreeSet<Url> {
    let head = head::read(capture_dir, page).map(|html| head::parse(&html));
    let icons = head.iter().flat_map(|head| &head.icons);
    icons
        .filter_map(|icon| at(base, icon.get("href")?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSS: &str = r#"
            @import url("https://fonts.test/css2?family=A;B") screen;
            @namespace svg url(http://www.w3.org/2000/svg);
            /* url(commented.png) */
            @font-face { font-family: A; src: url("/fonts/a.woff2") format("woff2"), url(/fonts/a.woff); }
            .x { background: image-set(url(a.png) 1x, url('b.png') 2x); content: "url(not-this.png)"; }
            @media (min-width: 1px) { .y { background: url( "c.svg" ) } }
        "#;

    #[test]
    fn css_urls_come_from_tokens_not_text() {
        assert_eq!(
            css_urls(CSS),
            ["/fonts/a.woff2", "/fonts/a.woff", "a.png", "b.png", "c.svg"]
        );
    }

    #[test]
    fn a_replaced_address_keeps_everything_around_it() {
        let new = map_css(CSS, |url| {
            url.strip_suffix(".png")
                .map(|stem| format!("/new/{stem}.png"))
        });
        assert_eq!(
            new,
            CSS.replace("url(a.png)", "url(/new/a.png)")
                .replace("url('b.png')", "url('/new/b.png')")
        );
        // A class name carries its value without spaces.
        assert_eq!(
            map_css("hover:[mask:url('/a.svg')_no-repeat]", |_| Some(
                "/b.svg".into()
            )),
            "hover:[mask:url('/b.svg')_no-repeat]"
        );
        assert_eq!(
            map_css("url(a)", |_| Some("/b (1).png".into())),
            "url(\"/b (1).png\")"
        );
    }

    #[test]
    fn a_moved_rule_names_the_same_files() {
        let page = Url::parse("https://www.site.test/blog/post").unwrap();
        let rebase = |base: &str, css: &str| rebase_css(css, &Url::parse(base).unwrap(), &page);
        for (base, css, want) in [
            (
                "https://site.test/css/main.css?v=2",
                "a{b:url(\"../img/a.png?x=1\")}",
                "a{b:url(\"/img/a.png?x=1\")}",
            ),
            (
                "https://site.test/css/main.css",
                "url(sprite.svg#icon) url(https://site.test/z.png)",
                "url(/css/sprite.svg#icon) url(/z.png)",
            ),
            (
                "https://cdn.test/lib/a.css",
                "url(/f.woff2) url(//other.test/g.woff2)",
                "url(https://cdn.test/f.woff2) url(https://other.test/g.woff2)",
            ),
        ] {
            assert_eq!(rebase(base, css), want);
        }
        for kept in [
            "url(#clip)",
            "url(data:image/png;base64,AA)",
            "url(\"\")",
            "url(/a.png)",
        ] {
            assert_eq!(rebase("https://site.test/css/main.css", kept), kept);
        }
    }
}
