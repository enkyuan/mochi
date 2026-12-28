use super::*;

type Files = BTreeMap<String, Vec<u8>>;
/// Its address, its namespace, its markup and its component files.
type Given<'a> = (&'a str, &'a str, &'a str, &'a [(&'a str, &'a str)]);

/// A project of pages, each with the markup of its page file and its own component files.
fn project(pages: &[Given<'_>]) -> (Files, Vec<(String, String, String)>) {
    let mut files = Files::new();
    let mut plans = Vec::new();
    for (path, ns, jsx, own) in pages {
        let component = format!("{}Page", crate::semantic::components::pascal(ns));
        let imports: String = (own.iter())
            .map(|(file, text)| {
                let name = text.split("export function ").nth(1).unwrap();
                let name = name.split('(').next().unwrap();
                format!("import {{ {name} }} from '@/components/{ns}/{file}'\n")
            })
            .collect();
        let page = format!(
            "// A page\n{imports}\nexport function {component}() {{\n  return (\n    <>\n{jsx}\n    </>\n  )\n}}\n"
        );
        files.insert(format!("src/pages/{ns}.tsx"), page.into());
        for (file, text) in *own {
            let file = format!("src/components/{ns}/{file}.tsx");
            files.insert(file, (*text).to_owned().into());
        }
        plans.push(((*path).to_owned(), (*ns).to_owned(), component));
    }
    (files, plans)
}

fn lay_out(pages: &[Given<'_>]) -> (Files, Report) {
    let (mut files, plans) = project(pages);
    let doc = Doc::from_html("");
    let pages: Vec<Page<'_>> = (plans.iter())
        .map(|(path, ns, component)| Page {
            ns,
            path,
            component,
            doc: &doc,
        })
        .collect();
    let report = outline(&mut files, &pages).unwrap();
    (files, report)
}

fn text(files: &Files, path: &str) -> String {
    let all: Vec<&String> = files.keys().collect();
    let file = files
        .get(path)
        .unwrap_or_else(|| panic!("no {path} in {all:?}"));
    String::from_utf8(file.clone()).unwrap()
}

const NAV: &str = r#"
<header className="p-4">
  <nav aria-label="Main">
    <a href="/">Home</a>
    <a HERE1 href="/pay">Pay</a>
    <a HERE2 href="/request">Request</a>
  </nav>
</header>"#;

fn nav(here: usize) -> String {
    let said = r#"aria-current="page" className="underline active""#;
    let of = |n: usize| {
        if n == here {
            said
        } else {
            r#"className="underline""#
        }
    };
    NAV.replace("HERE1", of(1)).replace("HERE2", of(2))
}

/// A link that has other classes on its own page has them by itself.
#[test]
fn the_current_link_may_look_quite_different() {
    let nav = |here: usize| {
        let of = |n: usize| {
            if n == here {
                "text-red"
            } else {
                "text-ink hover:text-red"
            }
        };
        (NAV.replace("HERE1", &format!("className=\"p-2 {}\"", of(1))))
            .replace("HERE2", &format!("className=\"p-2 {}\"", of(2)))
    };
    let main = |t: &str| format!("<main><h2>{t}</h2><p>One</p><p>Two</p></main>");
    let pages = [
        nav(0) + &main("Us"),
        nav(1) + &main("Pay"),
        nav(2) + &main("Ask"),
    ];
    let (files, report) = lay_out(&[
        ("/", "home", &pages[0], &[]),
        ("/pay", "pay", &pages[1], &[]),
        ("/request", "request", &pages[2], &[]),
    ]);
    assert!(
        report.shared[0].ends_with("site-header.tsx"),
        "{:?}",
        report.shared
    );
    let header = text(&files, "src/components/shared/site-header.tsx");
    assert!(
        header.contains("isCurrent('/pay') ? 'p-2 text-red' : 'p-2 text-ink hover:text-red'"),
        "{header}"
    );
}

/// The header is one file, and the link in it says where it is by itself.
#[test]
fn a_header_of_several_pages_is_one_file_that_knows_the_current_link() {
    let body = |t: &str| {
        format!("<main><section><h2>{t}</h2><p>One</p><p>Two</p><p>Three</p></section></main>")
    };
    let one = nav(1) + &body("Pay people");
    let two = nav(2) + &body("Ask for money");
    let (files, report) = lay_out(&[
        ("/pay", "pay", &one, &[]),
        ("/request/", "request", &two, &[]),
    ]);
    let header = text(&files, "src/components/shared/site-header.tsx");
    assert_eq!(report.shared, ["src/components/shared/site-header.tsx"]);
    assert!(
        header.contains("const isCurrent = useIsCurrent()"),
        "{header}"
    );
    assert!(
        header.contains("aria-current={isCurrent('/pay') ? 'page' : undefined}"),
        "{header}"
    );
    assert!(
        header.contains("isCurrent('/request') ? 'underline active' : 'underline'"),
        "{header}"
    );
    assert!(files.contains_key("src/lib/use-is-current.ts"));
    for page in ["pay", "request"] {
        let page = text(&files, &format!("src/pages/{page}.tsx"));
        assert!(
            page.contains("<SiteHeader />") && !page.contains("<nav"),
            "{page}"
        );
        assert!(
            page.contains("from '@/components/shared/site-header'"),
            "{page}"
        );
    }
    assert!(text(&files, "src/pages/pay.tsx").contains("<PayPeopleSection />"));
}

fn card(title: &str, extra: &str, more: &str) -> String {
    format!(
        "<article className=\"flex rounded p-4 shadow{extra}\"><img alt=\"\" src=\"/{title}.png\" /><h3 className=\"text-lg\">{title}</h3><p className=\"mt-2\">About {title}</p>{more}</article>"
    )
}

/// What differs between the blocks is a prop, what only some have is one that can be left out.
#[test]
fn blocks_that_are_nearly_the_same_are_one_component_with_props() {
    let cards = [
        card("One", "", ""),
        card("Two", " bg-red-500", ""),
        card(
            "Three",
            "",
            "<a className=\"underline\" href=\"/three\">Read</a>",
        ),
        card("Four", "", ""),
    ];
    let page = format!(
        "<main><section><h2>Offers</h2>{}</section></main>",
        cards.concat()
    );
    let (files, report) = lay_out(&[("/", "home", &page, &[])]);
    assert_eq!(
        report.repeated,
        BTreeMap::from([("OffersCard".to_owned(), 4)])
    );
    let card = text(&files, "src/components/home/offers-card.tsx");
    for line in [
        "  className?: string\n",
        "  src: string\n",
        "  title: string\n",
        "  children?: ReactNode\n",
        "className={`flex rounded p-4 shadow ${className}`}",
        "className = ''",
        "import type { ReactNode } from 'react'",
    ] {
        assert!(card.contains(line), "{line} in\n{card}");
    }
    let all: String = files.values().map(|b| String::from_utf8_lossy(b)).collect();
    assert_eq!(all.matches("<article").count(), 1);
    assert_eq!(all.matches("<OffersCard").count(), 4);
    assert!(all.contains("className=\"bg-red-500\""));
}

/// No file is longer than a reader takes in at once, a drawing included.
#[test]
fn long_pages_and_drawings_are_split() {
    let section = |s: usize| {
        let rows: String = (0..60)
            .map(|i| format!("<p id=\"p{s}-{i}\">Row {s} {i}<br /></p>"))
            .collect();
        format!(
            "<section><h2>Part number {}</h2><div>{rows}</div></section>",
            ["one", "two", "three"][s]
        )
    };
    let paths: String = (0..400)
        .map(|i| format!("<path d=\"M {i} 0 V 2\" />"))
        .collect();
    let page = format!(
        "<main>{}{}{}<svg viewBox=\"0 0 9 9\">{paths}</svg></main>",
        section(0),
        section(1),
        section(2)
    );
    let (files, report) = lay_out(&[("/", "home", &page, &[])]);
    assert_eq!(report.long, BTreeMap::new());
    for (path, bytes) in &files {
        let lines = String::from_utf8_lossy(bytes).lines().count();
        assert!(lines <= LONGEST, "{path} has {lines}");
    }
    let page = text(&files, "src/pages/home.tsx");
    assert!(page.contains("<PartNumberOneSection />"), "{page}");
}

const MENU: &str = "import { useState } from 'react'
import { Menu } from '@/components/ui/menu'

type Props = {
  label: string
}

export function SiteMenu({ label }: Props) {
  const [open, setOpen] = useState(false)
  return (
    <Menu.Root open={open} onOpenChange={setOpen}>
      <Menu.Trigger>{label}</Menu.Trigger>
      <a href=\"/LINK\">There</a>
      {open ? <p>Shown</p> : null}
    </Menu.Root>
  )
}
";

/// Components that the emitters wrote for each page: the same ones are one file, another one of
/// the same name gets a name of its own, on every page that shows it.
#[test]
fn components_of_the_same_name_are_shared_or_renamed() {
    let (same, other) = (MENU.replace("LINK", "a"), MENU.replace("LINK", "b"));
    let jsx = "<main><SiteMenu label=\"Menu\" /></main>";
    let (files, report) = lay_out(&[
        ("/", "home", jsx, &[("site-menu", &other)]),
        ("/a1", "blog", jsx, &[("site-menu", &same)]),
        ("/b1", "themes", jsx, &[("site-menu", &same)]),
    ]);
    let shared = text(&files, "src/components/shared/site-menu.tsx");
    assert!(
        shared.contains("href=\"/a\"") && shared.contains("useState(false)"),
        "{shared}"
    );
    let own = text(&files, "src/components/home/home-site-menu.tsx");
    assert!(
        own.contains("export function HomeSiteMenu(") && own.contains("href=\"/b\""),
        "{own}"
    );
    assert!(text(&files, "src/pages/home.tsx").contains("<HomeSiteMenu label=\"Menu\" />"));
    for page in ["blog", "themes"] {
        let page = text(&files, &format!("src/pages/{page}.tsx"));
        assert!(
            page.contains("import { SiteMenu } from '@/components/shared/site-menu'"),
            "{page}"
        );
    }
    assert_eq!(report.moved.len(), 3);
}

/// Markup that reads what its component keeps goes with it, or is handed it by its type.
#[test]
fn what_a_block_reads_from_its_component_is_handed_to_it() {
    const TAGS: &[&str] = &[
        "p",
        "pre",
        "h4",
        "h5",
        "h6",
        "dl",
        "ul",
        "ol",
        "address",
        "blockquote",
        "fieldset",
    ];
    let inner: String = ([
        "b", "i", "u", "s", "em", "small", "code", "sub", "sup", "mark", "q",
    ]
    .iter())
    .map(|t| format!("\n<{t}>x</{t}>\n"))
    .collect();
    let rows: String = TAGS
        .iter()
        .map(|t| format!("<{t}>{inner}</{t}>\n"))
        .collect();
    let menu = MENU.replace(
        "<p>Shown</p>",
        &format!("<div><div onClick={{() => setOpen(false)}}>{rows}</div><div>{rows}</div></div>"),
    );
    let (files, _) = lay_out(&[(
        "/",
        "home",
        "<main><SiteMenu label=\"M\" /></main>",
        &[("site-menu", &menu)],
    )]);
    let part = files.iter().find(|(p, b)| {
        p.starts_with("src/components/home/")
            && !p.ends_with("/site-menu.tsx")
            && String::from_utf8_lossy(b).contains("setOpen(false)")
    });
    let (_, part) = part.expect("a part that closes the menu");
    let part = String::from_utf8_lossy(part);
    assert!(
        part.contains("setOpen: React.Dispatch<React.SetStateAction<boolean>>"),
        "{part}"
    );
    assert!(text(&files, "src/components/home/site-menu.tsx").contains("setOpen={setOpen}"));
}

/// Texts that JSX would read otherwise are the same after they are written.
#[test]
fn what_is_written_reads_back() {
    let jsx = r#"<p title={'a "b" \'c\''}>{' '}one <b>two</b>{' '}{'{three}'} {"four\nfive"} &amp; six{'  '}<i>{'seven '}</i>{"`${x}`"}</p>
      <pre style={{ color: 'red' } as React.CSSProperties} hidden>{'<a>\\n'}</pre>
      <input defaultValue="" {...{ 'x-y': 'z' }} />"#;
    let source = format!("export function A() {{\n  return (\n    <>\n{jsx}\n    </>\n  )\n}}\n");
    let first = tree::parse(&source).unwrap();
    let written = print::code(&first.body, 0);
    let again = tree::parse(&written).unwrap();
    assert_eq!(written, print::code(&again.body, 0));
    let said = |s: &Source| {
        s.body
            .elements()
            .flat_map(|e| e.texts())
            .collect::<String>()
    };
    assert_eq!(said(&first), said(&again));
    assert!(
        said(&first).starts_with(" one two {three} four\nfive & six  seven `${x}`"),
        "{:?}",
        said(&first)
    );
}

/// A block that is made wrong does not get into a project.
#[test]
fn the_proof_notices_every_change() {
    let page = format!(
        "<main>{}{}{}</main>",
        card("One", "", ""),
        card("Two", "", ""),
        card("Three", "", "")
    );
    let (files, plans) = project(&[("/", "home", &page, &[])]);
    let doc = Doc::from_html("");
    let (path, ns, component) = &plans[0];
    let pages = [Page {
        ns,
        path,
        component,
        doc: &doc,
    }];
    let modules = load(&files, &pages).unwrap();
    let proof = proof::Pages::new(&modules);
    let changes: [&dyn Fn(&mut Element); 4] = [
        &|e| e.attrs.retain(|a| a.name != "alt"),
        &|e| {
            if e.tag == "h3" {
                e.attrs[0].value = Value::Str("text-xl".into());
            }
        },
        &|e| {
            if e.tag == "article" {
                e.children.swap(0, 1);
            }
        },
        &|e| {
            if e.tag == "HomeCard" {
                e.attrs.pop();
            }
        },
    ];
    for (i, change) in std::iter::once(None)
        .chain(changes.iter().map(Some))
        .enumerate()
    {
        let mut world = World {
            modules: modules.clone(),
            imported: BTreeMap::new(),
            hints: &|_| names::Hint::default(),
            contents: Vec::new(),
            report: Report::default(),
        };
        world.find_repeats();
        assert!(world.modules.iter().any(|m| m.name == "HomeCard"));
        if let Some(change) = change {
            world
                .modules
                .iter_mut()
                .for_each(|m| m.each_mut(&mut |e| change(e)));
        }
        assert_eq!(proof.check(&world).is_ok(), i == 0, "change {i}");
    }
}

/// A project that the pass cannot read stays as it was.
#[test]
fn files_stay_as_they_are_when_something_is_not_understood() {
    let (mut files, plans) =
        project(&[("/", "home", "<main data-mochi-node=\"0:1\">Hi</main>", &[])]);
    files.insert(
        "src/components/home/odd.tsx".into(),
        "export function (".into(),
    );
    let before = files.clone();
    let doc = Doc::from_html("");
    let (path, ns, component) = &plans[0];
    let pages = [Page {
        ns,
        path,
        component,
        doc: &doc,
    }];
    assert!(outline(&mut files, &pages).is_err());
    assert_eq!(files, before);
    without_marks(&mut files);
    assert!(text(&files, "src/pages/home.tsx").contains("<main>Hi</main>"));
}

#[test]
fn names_say_what_a_block_is() {
    let of = |jsx: &str| {
        let page = format!(
            "<main>{jsx}<section><h2>Other things here</h2><p>a</p><p>b</p><p>c</p></section></main>"
        );
        let (files, _) = lay_out(&[("/", "home", &page, &[])]);
        let page = text(&files, "src/pages/home.tsx");
        page.split("<main>")
            .nth(1)
            .unwrap()
            .trim()
            .split([' ', '/'])
            .next()
            .unwrap()[1..]
            .to_owned()
    };
    let more = "<p>a</p><p>b</p><p>c</p>";
    for (jsx, name) in [
        (
            format!("<section><h2>What’s new</h2>{more}</section>"),
            "WhatNewSection",
        ),
        (
            format!("<section><h2>05 What it takes</h2>{more}</section>"),
            "WhatItTakesSection",
        ),
        (
            format!(
                "<section><p>December 10, 2026</p><h2>The web framework for sites that need it</h2>{more}</section>"
            ),
            "WebFrameworkSection",
        ),
        (
            format!("<section aria-label=\"Our GitHub sponsors\">{more}</section>"),
            "OurGitHubSponsorsSection",
        ),
        (
            format!("<section><p>Page 1 of 17</p>{more}</section>"),
            "HomeSection",
        ),
        (format!("<footer>{more}</footer>"), "SiteFooter"),
    ] {
        assert_eq!(of(&jsx), name);
    }
    assert_eq!(
        names::page("articles-commercial-intelligence-with-infinite-memory"),
        "CommercialIntelligence"
    );
    assert_eq!(names::page("pay"), "Pay");
}

/// A header that holds one component is still written once.
#[test]
fn a_short_header_is_shared_too() {
    let sheet = (
        "nav-sheet",
        "export function NavSheet() {\n  return (\n    <div className=\"menu\">\n      <a href=\"/\">Home</a>\n    </div>\n  )\n}\n",
    );
    let page = |t: &str| format!("<header><NavSheet /></header><main><h1>{t}</h1></main>");
    let (home, pay) = (page("Us"), page("Pay"));
    let (files, report) = lay_out(&[
        ("/", "home", &home, &[sheet]),
        ("/pay", "pay", &pay, &[sheet]),
    ]);
    let pages = [
        text(&files, "src/pages/home.tsx"),
        text(&files, "src/pages/pay.tsx"),
    ];
    assert!(
        pages.iter().all(|p| !p.contains("<header")),
        "{report:?}\n{}",
        pages[0]
    );
}

#[test]
fn classes_that_many_elements_have_are_said_once() {
    let card = |n: usize, classes: &str| format!("<li className=\"{classes}\">Card {n}</li>");
    let long = "flex w-90 shrink-0 flex-col gap-4 rounded-sm p-8";
    let items: String = (0..3).map(|n| card(n, long)).collect();
    let (markup, short) = (format!("<ul>{items}</ul>"), card(3, "p-4"));
    let source = format!("function A() {{ return <div>{markup}{short}</div> }}");
    let parsed = tree::parse(&source).unwrap();
    let mut root = parsed.body.elements().next().unwrap().clone();
    let said = named_classes(&mut root);
    assert_eq!(said, [("liClassName".to_owned(), long.to_owned())]);
    let written = print::element(&root, 0);
    assert_eq!(written.matches("className={liClassName}").count(), 3);
    assert!(written.contains("className=\"p-4\""), "{written}");
}

/// Two footers that are laid out differently say the same things from one file.
#[test]
fn what_two_footers_say_is_written_once() {
    let out = r#"rel="noopener" target="_blank""#;
    let links = |item: &dyn Fn(&str) -> String| {
        [
            item(r#"href="/articles">Articles<"#),
            item(&format!("href=\"https://jobs.example/\" {out}>Join Us<")),
            item(r#"href="mailto:us@example.com">Contact<"#),
        ]
        .concat()
    };
    let logo = r#"<img alt="Garden" src="/logo.svg" width="620" DATA />"#;
    let logo = |own: &str| logo.replace("DATA", own);
    let plain = format!(
        "<footer className=\"p-4\"><nav>{}</nav>{}<span>Copyright 2026 Garden</span></footer>",
        links(&|a| format!("<a className=\"underline\" {a}/a>")),
        logo("className=\"w-full\"")
    );
    let panel = format!(
        "<div className=\"grid\"><div><div>{}</div></div><ul>{}</ul><p><b className=\"m-0\">Copyright 2026 Garden</b></p></div>",
        logo("className=\"order-1\" data-motion=\"rise\""),
        links(&|a| format!("<li className=\"m-0\"><a className=\"py-4\" {a}/a></li>"))
    );
    let footer = |name: &str, markup: &str| {
        format!("export function {name}() {{\n  return (\n    {markup}\n  )\n}}\n")
    };
    let panel = footer("HomeFooterPanel", &panel);
    let plain = footer("SiteFooter", &plain);
    let own = [("home-footer-panel", panel.as_str())];
    let other = [("site-footer", plain.as_str())];
    let main = |t: &str| format!("<main><h1>{t}</h1></main>");
    let (files, report) = lay_out(&[
        ("/", "home", &(main("Us") + "<HomeFooterPanel />"), &own),
        ("/pay", "pay", &(main("Pay") + "<SiteFooter />"), &other),
        ("/ask", "ask", &(main("Ask") + "<SiteFooter />"), &other),
    ]);
    assert_eq!(report.contents, ["src/data/shared/footer-content.ts"]);
    let said = text(&files, "src/data/shared/footer-content.ts");
    for line in [
        "export const footerContent = {",
        "  articles: { href: '/articles', children: 'Articles' },",
        "    target: '_blank',\n    children: 'Join Us',\n  },",
        "  gardenImage: { alt: 'Garden', src: '/logo.svg', width: '620' },",
        "  copyright2026Garden: 'Copyright 2026 Garden',",
        "} as const",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    let plain = text(&files, "src/components/shared/site-footer.tsx");
    let panel = text(&files, "src/components/home/home-footer-panel.tsx");
    for file in [&plain, &panel] {
        assert!(file.contains("import { footerContent } from '@/data/shared/footer-content'"));
        assert!(
            !file.contains("Join Us") && !file.contains("logo.svg"),
            "{file}"
        );
        assert!(
            file.contains("{footerContent.copyright2026Garden}"),
            "{file}"
        );
    }
    let link = "<a className=\"py-4\" {...footerContent.joinUs} />";
    assert!(panel.contains(link), "{panel}");
    assert!(
        panel.contains("className=\"order-1\" data-motion=\"rise\" {...footerContent.gardenImage}")
    );

    // Parts that share a link or two are not two of a kind.
    let more = |n: usize| format!("<p>Text {n}</p><p>Words {n}</p><p>More {n}</p>");
    let part = |name: &str, n: usize| {
        let link = "<a href=\"/articles\">Articles</a><a href=\"/pay\">Pay now</a>";
        footer(name, &format!("<div>{link}{}</div>", more(n)))
    };
    let (one, two) = (part("NewsPanel", 1), part("ShopPanel", 2));
    let (_, report) = lay_out(&[
        (
            "/",
            "home",
            "<main><NewsPanel /></main>",
            &[("news-panel", &one)],
        ),
        (
            "/pay",
            "pay",
            "<main><ShopPanel /></main>",
            &[("shop-panel", &two)],
        ),
    ]);
    assert!(report.contents.is_empty(), "{:?}", report.contents);
}

/// The links of a header, a menu and a footer have one file, though the header and the footer say
/// little else that is the same.
#[test]
fn links_of_the_header_and_the_footer_are_written_once() {
    let link = |own: &str| {
        let all = [("/news", "News"), ("/jobs", "Jobs"), ("/help", "Help")];
        let one =
            |(to, name): &(&str, &str)| format!("<a className=\"{own}\" href=\"{to}\">{name}</a>");
        all.iter().map(one).collect::<String>()
    };
    let part = |name: &str, markup: &str| {
        format!("export function {name}() {{\n  return (\n    {markup}\n  )\n}}\n")
    };
    let legal = "<span>All rights reserved</span><b>12 High Street</b><i>Call us today</i>";
    let header = part(
        "SiteHeader",
        &format!("<header><nav>{}</nav></header>", link("p-1")),
    );
    let menu = part("MenuSheet", &format!("<div><ul>{}</ul></div>", link("p-2")));
    let footer = |name: &str, own: &str| {
        part(
            name,
            &format!("<footer><div>{}</div><p>{legal}</p></footer>", link(own)),
        )
    };
    let (wide, small) = (footer("WideFooter", "p-3"), footer("SmallFooter", "p-4"));
    let page = "<SiteHeader /><MenuSheet /><main><h1>Us</h1></main><WideFooter /><SmallFooter />";
    let own = [
        ("site-header", header.as_str()),
        ("menu-sheet", menu.as_str()),
        ("wide-footer", wide.as_str()),
        ("small-footer", small.as_str()),
    ];
    let (files, report) = lay_out(&[("/", "home", page, &own)]);
    assert_eq!(report.contents, ["src/data/home/home-content.ts"]);
    let said = text(&files, "src/data/home/home-content.ts");
    assert_eq!(said.matches("href: '/news'").count(), 1, "{said}");
    let twice = files.iter().filter(|(path, bytes)| {
        path.starts_with("src/components") && String::from_utf8_lossy(bytes).contains("/news")
    });
    assert_eq!(twice.count(), 0);
}
