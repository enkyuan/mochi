//! The pace a site asks for, and the answers that are not what was asked for. Page visits and
//! downloads share one [`Pace`]: when a host answers "too many requests", everything meant for it
//! waits. A host that refuses one address after the other is left alone; one address that is
//! always refused is given up without the rest.
use anyhow::{Result, bail, ensure};
use headless_chrome::protocol::cdp::Network;
use reqwest::blocking::{RequestBuilder, Response};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};
use url::Url;

/// How often one address is asked for.
pub(crate) const TRIES: u32 = 4;
/// A host that refuses so many different addresses, and answers none in between, is left alone.
const ADDRESSES: usize = 8;
/// The wait after a refusal that names none; each further one in a row takes three times as long.
const FIRST_WAIT: Duration = Duration::from_secs(5);
/// An address that asks for a longer wait than this is given up.
const MAX_WAIT: Duration = Duration::from_secs(120);
/// All waits for one host together. What is refused after that is given up at once: a few addresses
/// that are always refused must not hold up the rest.
const MAX_WAITED: Duration = Duration::from_secs(600);
/// How long a host that kept refusing is left alone, and at most one that asks for longer.
const REST: Duration = Duration::from_secs(600);
const MAX_REST: Duration = Duration::from_secs(24 * 3600);
/// Between two requests, once a host has refused one: at least, and at most. Every refusal doubles
/// it, every answer takes a fifth off.
const GAP: (Duration, Duration) = (Duration::from_millis(100), Duration::from_secs(5));

/// What an answer says about the request rather than about the page.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Seen {
    /// 0 when unknown.
    pub status: u16,
    retry_after: Option<Duration>,
    /// The bot check that answered instead of the site.
    check: Option<&'static str>,
}

impl Seen {
    fn read(status: u16, header: impl Fn(&str) -> Option<String>) -> Seen {
        let is = |name: &str, values: &[&str]| {
            header(name).is_some_and(|v| values.iter().any(|w| v.trim().eq_ignore_ascii_case(w)))
        };
        // The headers the vendors document for it. A check without one is an error status, or not
        // told apart from a page.
        // https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response
        let check = if is("cf-mitigated", &["challenge"]) {
            Some("Cloudflare")
        // https://docs.aws.amazon.com/waf/latest/developerguide/waf-captcha-and-challenge-actions.html
        } else if is("x-amzn-waf-action", &["challenge", "captcha"]) {
            Some("AWS WAF")
        } else if is("x-vercel-mitigated", &["challenge"]) {
            Some("Vercel")
        } else {
            None
        };
        Seen {
            status,
            retry_after: header("retry-after").and_then(|v| wait_of(&v, SystemTime::now())),
            check,
        }
    }

    pub fn download(response: &Response) -> Seen {
        Seen::read(response.status().as_u16(), |name| {
            Some(response.headers().get(name)?.to_str().ok()?.to_owned())
        })
    }

    pub fn visit(response: &Network::Response) -> Seen {
        Seen::read(response.status as u16, |name| {
            let headers = response.headers.0.as_ref()?.as_object()?;
            let (_, value) = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?;
            Some(value.as_str()?.to_owned())
        })
    }

    /// 503 means "later" only when it says when.
    fn too_many(&self) -> bool {
        self.status == 429 || (self.status == 503 && self.retry_after.is_some())
    }
}

/// `Retry-After`: seconds, or the date to wait for.
fn wait_of(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    match value.parse::<u64>() {
        Ok(seconds) => Some(Duration::from_secs(seconds)),
        Err(_) => Some(
            httpdate::parse_http_date(value)
                .ok()?
                .duration_since(now)
                .unwrap_or_default(),
        ),
    }
}

#[derive(Default)]
struct Host {
    /// Nothing is sent before this. No answer makes it earlier.
    next: Option<Instant>,
    gap: Duration,
    /// When it last refused: the answer to a request sent before says nothing new.
    refused: Option<Instant>,
    /// The addresses it refused since it last answered one, and the waits for them.
    in_a_row: HashSet<Url>,
    waits: u32,
    waited: Duration,
    /// Left alone until then, and why.
    closed: Option<(Instant, String)>,
}

pub(crate) struct Pace {
    hosts: Mutex<HashMap<String, Host>>,
    first_wait: Duration,
    gap: (Duration, Duration),
}

/// The pace of this process: a limit counts every request that comes from here.
pub(crate) fn shared() -> &'static Pace {
    static SHARED: LazyLock<Pace> = LazyLock::new(|| Pace::new(FIRST_WAIT, GAP));
    &SHARED
}

impl Pace {
    fn new(first_wait: Duration, gap: (Duration, Duration)) -> Pace {
        Pace {
            hosts: Mutex::default(),
            first_wait,
            gap,
        }
    }

    fn with<T>(&self, url: &Url, f: impl FnOnce(&str, &mut Host) -> T) -> T {
        let key = match (url.host_str().unwrap_or(""), url.port()) {
            (host, Some(port)) => format!("{host}:{port}"),
            (host, None) => host.to_owned(),
        };
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        f(&key, hosts.entry(key.clone()).or_default())
    }

    /// Why the host of `url` is left alone at the moment.
    pub fn closed(&self, url: &Url) -> Option<String> {
        self.with(url, |_, host| {
            let (until, why) = host.closed.as_ref()?;
            (Instant::now() < *until).then(|| why.clone())
        })
    }

    /// Whether the host refused this address, and has answered none since.
    pub fn refuses(&self, url: &Url) -> bool {
        self.with(url, |_, host| host.in_a_row.contains(url))
    }

    /// Ask the hosts that were left alone once more, for something else than they refused. What
    /// they last asked to wait still holds: up to [`MAX_WAITED`] it is waited for, as the files of
    /// a whole clone are worth more than one address, and one that asked for longer is left alone.
    pub fn reopen(&self) {
        let now = Instant::now();
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        for (name, host) in hosts.iter_mut() {
            let long = host.next.filter(|next| *next > now + MAX_WAITED);
            let left = host.next.map_or(Duration::ZERO, |next| next - now);
            if left > MAX_WAIT && long.is_none() {
                println!("  {name} is asked for the rest after the {left:.0?} that it asked for");
            }
            *host = Host {
                next: host.next,
                gap: host.gap,
                closed: long.zip(host.closed.take().map(|(_, why)| why)),
                ..Host::default()
            };
        }
    }

    /// Wait until the host may be asked again. An error when it is left alone.
    pub fn turn(&self, url: &Url) -> Result<Instant> {
        loop {
            if let Some(why) = self.closed(url) {
                bail!(why);
            }
            let wait = self.with(url, |_, host| {
                let now = Instant::now();
                match host.next {
                    Some(next) if next > now => Some(next - now),
                    _ => {
                        host.next = Some(now + host.gap);
                        None
                    }
                }
            });
            match wait {
                Some(wait) => std::thread::sleep(wait),
                None => return Ok(Instant::now()),
            }
        }
    }

    /// Take note of the answer to a request sent at `sent`. `true`: the host asks to come back
    /// later, which the next [`Pace::turn`] does. An error when the answer is a bot check, or when
    /// this address is not worth another wait.
    pub fn refused(&self, url: &Url, sent: Instant, seen: &Seen) -> Result<bool> {
        self.with(url, |name, host| {
            let now = Instant::now();
            let new = host.refused.is_none_or(|at| at <= sent);
            if seen.check.is_none() && !seen.too_many() {
                if new {
                    host.in_a_row.clear();
                    host.waits = 0;
                    if !host.gap.is_zero() {
                        host.gap = (host.gap * 4 / 5).max(self.gap.0);
                    }
                }
                return Ok(false);
            }
            if new {
                host.refused = Some(now);
                host.in_a_row.insert(url.clone());
            }
            let every = host.in_a_row.len() >= ADDRESSES;
            if let Some(vendor) = seen.check {
                if every {
                    let why = format!("{name} keeps answering with a bot check ({vendor})");
                    let until = host.next.max(Some(now + REST)).unwrap_or(now);
                    host.closed = Some((until, why));
                }
                bail!("the site answered with a bot check ({vendor}), not with the page");
            }
            let status = seen.status;
            if !new {
                // It counts as the refusal before, but it can ask for a longer wait.
                let Some(wait) = seen.retry_after else {
                    return Ok(true);
                };
                let until = now + wait.min(MAX_REST);
                let longer = until.saturating_duration_since(host.next.unwrap_or(now).max(now));
                if let Some((end, _)) = host.closed.as_mut().filter(|(end, _)| *end > now) {
                    *end = until.max(*end);
                    host.next = host.next.max(Some(until));
                } else if wait > MAX_WAIT {
                    bail!("{name} answers HTTP {status} and asks to wait {wait:?}");
                } else if host.waited + longer <= MAX_WAITED {
                    host.waited += longer;
                    host.next = host.next.max(Some(until));
                }
                return Ok(true);
            }
            let backoff = self.first_wait * 3u32.pow(host.waits.min(TRIES));
            let wait = seen.retry_after.unwrap_or(backoff.min(MAX_WAIT));
            host.gap = (host.gap * 2).clamp(self.gap.0, self.gap.1);
            let worth = host.waits + 1 < TRIES && host.waited + wait <= MAX_WAITED;
            if wait <= MAX_WAIT && worth && !every {
                let wait = wait.max(host.gap);
                println!("  {name} answers HTTP {status}; waiting {wait:.0?}");
                host.waits += 1;
                host.waited += wait;
                host.next = host.next.max(Some(now + wait));
                return Ok(true);
            }
            let why = if wait > MAX_WAIT {
                format!("{name} answers HTTP {status} and asks to wait {wait:?}")
            } else {
                format!("{name} keeps answering HTTP {status} (too many requests)")
            };
            if every {
                host.next = host.next.max(Some(now + wait.min(MAX_REST)));
                host.closed = Some((now + wait.clamp(REST, MAX_REST), why.clone()));
            }
            bail!(why)
        })
    }

    /// `request` at the pace of its host: the first answer that is not "too many requests".
    pub fn send(&self, url: &Url, request: impl Fn() -> RequestBuilder) -> Result<Response> {
        for _ in 0..TRIES {
            let sent = self.turn(url)?;
            let response = request().send()?;
            if !self.refused(url, sent, &Seen::download(&response))? {
                return Ok(response);
            }
        }
        self.gave_up(url)
    }

    /// The error for an address that was refused [`TRIES`] times.
    pub fn gave_up<T>(&self, url: &Url) -> Result<T> {
        let closed = self.closed(url);
        ensure!(closed.is_none(), closed.unwrap_or_default());
        bail!("HTTP 429 (too many requests), {TRIES} times")
    }
}

/// The lines of a `robots.txt` that say who may read what. Any other record, such as `Sitemap`, must
/// not end the group that it stands in (RFC 9309, 2.2.4); `robotstxt` lets it.
pub(crate) fn rules_of(robots: &str) -> String {
    // As `robotstxt` reads them, with the misspellings that it knows.
    const RULES: [&str; 10] = [
        "user-agent",
        "useragent",
        "user agent",
        "allow",
        "disallow",
        "dissallow",
        "dissalow",
        "disalow",
        "diasllow",
        "disallaw",
    ];
    let is_rule = |line: &&str| {
        let line = line.trim_start_matches('\u{feff}').trim_start();
        let line = line.to_ascii_lowercase();
        RULES.iter().any(|rule| line.starts_with(rule))
    };
    let lines: Vec<&str> = robots.split(['\n', '\r']).filter(is_rule).collect();
    lines.join("\n")
}

/// `Crawl-delay` of the robots rules that apply to mochi. Not part of the standard, so capped.
pub(crate) fn crawl_delay(robots: &str) -> Duration {
    let (mut own, mut any) = (None, None);
    let mut agents: Vec<String> = Vec::new();
    let mut in_rules = false;
    for line in robots.lines() {
        let line = line.split('#').next().unwrap_or("");
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        if key == "user-agent" {
            if std::mem::take(&mut in_rules) {
                agents.clear();
            }
            agents.push(value.to_ascii_lowercase());
            continue;
        }
        // Any other record, such as `Sitemap`, does not end the lines that say for whom it is.
        in_rules |= matches!(key.as_str(), "allow" | "disallow" | "crawl-delay");
        if key == "crawl-delay"
            && let Ok(seconds) = value.parse::<f64>()
        {
            for agent in &agents {
                match agent.as_str() {
                    "mochi" => own = own.or(Some(seconds)),
                    "*" => any = any.or(Some(seconds)),
                    _ => {}
                }
            }
        }
    }
    let seconds = own.or(any).filter(|s| *s > 0.0).unwrap_or(0.0);
    Duration::from_secs_f64(seconds.min(30.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(20);

    fn pace() -> Pace {
        Pace::new(SHORT, (SHORT / 10, SHORT / 5))
    }

    fn url(host: &str) -> Url {
        Url::parse(&format!("https://{host}/page")).unwrap()
    }
    fn answer(status: u16, headers: &[(&str, &str)]) -> Seen {
        Seen::read(status, |name| {
            let found = headers.iter().find(|(n, _)| *n == name)?;
            Some(found.1.to_owned())
        })
    }

    #[test]
    fn a_wait_is_read_as_seconds_or_as_a_date() {
        let now = httpdate::parse_http_date("Fri, 25 Dec 2026 10:00:00 GMT").unwrap();
        for (value, want) in [
            ("7", Some(7)),
            (" 0 ", Some(0)),
            ("Fri, 25 Dec 2026 10:01:30 GMT", Some(90)),
            ("Fri, 25 Dec 2026 09:00:00 GMT", Some(0)),
            ("soon", None),
            ("-3", None),
        ] {
            assert_eq!(
                wait_of(value, now),
                want.map(Duration::from_secs),
                "{value}"
            );
        }
    }

    #[test]
    fn one_refusal_pauses_every_worker_and_counts_once() {
        let pace = pace();
        let site = url("a.test");
        // Four requests are on their way when the first is refused.
        let sent: Vec<_> = (0..4).map(|_| pace.turn(&site).unwrap()).collect();
        for at in &sent {
            assert!(pace.refused(&site, *at, &answer(429, &[])).unwrap());
        }
        assert_eq!(pace.with(&site, |_, h| (h.waits, h.in_a_row.len())), (1, 1));
        let before = Instant::now();
        pace.turn(&url("b.test")).unwrap();
        assert!(before.elapsed() < SHORT, "another host does not wait");
        let at = pace.turn(&site).unwrap();
        assert!(at - before >= SHORT, "the refused host does");
        assert!(!pace.refused(&site, at, &answer(200, &[])).unwrap());
        assert_eq!(pace.with(&site, |_, h| (h.waits, h.in_a_row.len())), (0, 0));
        // From then on its requests go out one after the other, faster as long as it answers.
        let first = pace.turn(&site).unwrap();
        assert!(pace.turn(&site).unwrap() - first >= pace.gap.0);
        pace.with(&site, |_, h| h.gap = pace.gap.1);
        ask(&pace, &site, &answer(200, &[])).unwrap();
        let gap = pace.with(&site, |_, h| h.gap);
        assert!(pace.gap.0 < gap && gap < pace.gap.1, "{gap:?}");
    }

    /// Ask for one address until it is answered or given up; the reason for the latter.
    fn ask(pace: &Pace, url: &Url, seen: &Seen) -> Result<()> {
        for _ in 0..TRIES {
            let sent = pace.turn(url)?;
            if !pace.refused(url, sent, seen)? {
                return Ok(());
            }
        }
        pace.gave_up(url)
    }

    #[test]
    fn an_address_that_is_always_refused_is_given_up_without_the_rest() {
        let pace = pace();
        let site = url("a.test");
        let at = |path: &str| site.join(path).unwrap();
        for i in 0..ADDRESSES * 2 {
            let error = ask(&pace, &at(&format!("/api/{}", i % 3)), &answer(429, &[]));
            assert_eq!(
                error.unwrap_err().to_string(),
                "a.test keeps answering HTTP 429 (too many requests)"
            );
            assert!(pace.refuses(&at(&format!("/api/{}", i % 3))) && !pace.refuses(&at("/ok")));
            // Three pauses, which every request would sit through, then none for what follows.
            assert_eq!(pace.with(&site, |_, h| h.waits), TRIES - 1);
            if i % 3 == 2 {
                ask(&pace, &at("/ok"), &answer(200, &[])).unwrap();
            }
        }
        assert_eq!(pace.closed(&site), None);
    }

    #[test]
    fn a_host_that_refuses_one_address_after_the_other_is_left_alone() {
        let pace = pace();
        let (site, other) = (url("a.test"), url("www.a.test"));
        for host in [&site, &other] {
            for i in 0..ADDRESSES {
                assert_eq!(pace.closed(host), None, "{i}");
                let page = host.join(&format!("/{i}")).unwrap();
                ask(&pace, &page, &answer(429, &[])).unwrap_err();
            }
        }
        let why = pace.turn(&site).unwrap_err().to_string();
        assert_eq!(why, "a.test keeps answering HTTP 429 (too many requests)");
        assert_eq!(pace.closed(&site), Some(why));
        assert_eq!(pace.closed(&url("b.test")), None);
        pace.reopen();
        ask(&pace, &site, &answer(200, &[])).unwrap();
        ask(&pace, &other, &answer(200, &[])).unwrap();
    }

    #[test]
    fn a_host_is_asked_once_more_after_the_wait_it_named_last() {
        let pace = pace();
        let site = url("a.test");
        pace.with(&site, |_, h| h.waits = TRIES);
        let last = answer(429, &[("retry-after", "1")]);
        for i in 0..ADDRESSES {
            let page = site.join(&format!("/{i}")).unwrap();
            ask(&pace, &page, &last).unwrap_err();
        }
        assert!(pace.closed(&site).is_some());
        pace.reopen();
        let before = Instant::now();
        pace.turn(&site).unwrap();
        assert!(before.elapsed() > Duration::from_millis(900));
    }

    #[test]
    fn a_long_wait_is_not_waited_for() {
        let pace = pace();
        let site = url("a.test");
        let later = answer(503, &[("retry-after", "3600")]);
        let before = Instant::now();
        assert_eq!(
            ask(&pace, &site, &later).unwrap_err().to_string(),
            "a.test answers HTTP 503 and asks to wait 3600s"
        );
        ask(&pace, &site.join("/b").unwrap(), &answer(200, &[])).unwrap();
        assert!(before.elapsed() < Duration::from_secs(5));
        // An error status alone is an answer, not a request to come back.
        ask(&pace, &site, &answer(503, &[])).unwrap();
        // Nor is there a clock that counts this far.
        let forever = u64::MAX.to_string();
        for i in 0..ADDRESSES {
            let page = site.join(&format!("/{i}")).unwrap();
            ask(&pace, &page, &answer(429, &[("retry-after", &forever)])).unwrap_err();
        }
        assert!(pace.closed(&site).unwrap().contains("asks to wait"));
    }

    #[test]
    fn all_waits_together_have_an_end() {
        let pace = pace();
        let site = url("a.test");
        pace.with(&site, |_, h| h.waited = MAX_WAITED);
        let sent = pace.turn(&site).unwrap();
        let error = pace.refused(&site, sent, &answer(429, &[("retry-after", "1")]));
        assert!(error.unwrap_err().to_string().contains("keeps answering"));
        assert_eq!(pace.closed(&site), None);
        ask(&pace, &site, &answer(200, &[])).unwrap();
    }

    #[test]
    fn a_bot_check_is_an_error_whatever_its_status() {
        let pace = pace();
        let site = url("a.test");
        let checks = [
            (403, ("cf-mitigated", "challenge"), "Cloudflare"),
            (202, ("x-amzn-waf-action", "challenge"), "AWS WAF"),
            (405, ("x-amzn-waf-action", "captcha"), "AWS WAF"),
            (429, ("x-vercel-mitigated", "challenge"), "Vercel"),
        ];
        // Requests that were on their way together count once.
        let sent = pace.turn(&site).unwrap();
        for i in 0..ADDRESSES {
            let page = site.join(&format!("/at-once/{i}")).unwrap();
            let check = answer(403, &[("cf-mitigated", "challenge")]);
            pace.refused(&page, sent, &check).unwrap_err();
        }
        for i in 1..ADDRESSES {
            assert_eq!(pace.closed(&site), None, "{i}");
            let (status, header, vendor) = checks[i % checks.len()];
            let page = site.join(&format!("/{i}")).unwrap();
            assert_eq!(
                ask(&pace, &page, &answer(status, &[header]))
                    .unwrap_err()
                    .to_string(),
                format!("the site answered with a bot check ({vendor}), not with the page")
            );
        }
        assert!(pace.closed(&site).unwrap().contains("bot check"));
    }

    #[test]
    fn the_crawl_delay_is_the_one_of_the_rules_that_apply() {
        for (robots, want) in [
            ("", 0.0),
            (
                "User-agent: *\nDisallow: /x\nCrawl-delay: 2.5 # please",
                2.5,
            ),
            ("User-agent: other\nCrawl-delay: 9", 0.0),
            (
                "User-agent: *\nCrawl-delay: 9\n\nUser-agent: other\nUser-agent: Mochi\nCrawl-delay: 1",
                1.0,
            ),
            (
                "User-agent: mochi\nSitemap: /s.xml\nUser-agent: other\nCrawl-delay: 5",
                5.0,
            ),
            (
                "User-agent: mochi\nAllow: /\nUser-agent: other\nCrawl-delay: 5",
                0.0,
            ),
            ("User-agent: *\nCrawl-delay: 86400", 30.0),
            ("User-agent: *\nCrawl-delay: -4", 0.0),
            ("User-agent: *\nCrawl-delay: NaN", 0.0),
        ] {
            assert_eq!(crawl_delay(robots).as_secs_f64(), want, "{robots}");
        }
    }

    #[test]
    fn other_records_do_not_end_a_group_of_rules() {
        let allowed = |robots: &str| {
            robotstxt::DefaultMatcher::default().one_agent_allowed_by_robots(
                &rules_of(robots),
                "mochi",
                "https://a.test/a",
            )
        };
        for record in ["Sitemap: /s.xml", "Crawl-delay: 5", "Host: a.test", "# x"] {
            for end in ["\n", "\r\n", "\r"] {
                let lines = [
                    "\u{feff}User-agent: mochi",
                    record,
                    "User-agent: *",
                    "Disallow: /a",
                ];
                assert!(!allowed(&lines.join(end)), "{record} {end:?}");
            }
        }
        assert!(allowed(
            "User-agent: mochi\nDisallow: /b\nUser-agent: *\nDisallow: /a"
        ));
        assert!(!allowed("useragent mochi\n  Dissallow: /a"));
    }

    #[test]
    fn a_long_wait_that_a_host_asked_for_holds_when_it_is_reopened() {
        let pace = pace();
        let (long, over, other) = (url("a.test"), url("b.test"), url("c.test"));
        for (host, wait) in [(&long, "3600"), (&over, "1"), (&other, "300")] {
            for i in 0..ADDRESSES {
                pace.with(host, |_, h| h.waits = TRIES);
                let page = host.join(&format!("/{i}")).unwrap();
                ask(&pace, &page, &answer(429, &[("retry-after", wait)])).unwrap_err();
            }
            assert!(pace.closed(host).is_some());
        }
        // However often it is asked.
        for _ in 0..2 {
            pace.reopen();
            let why = pace.turn(&long).unwrap_err().to_string();
            assert_eq!(why, "a.test answers HTTP 429 and asks to wait 3600s");
            assert_eq!(pace.closed(&over), None);
            // Worth a wait, as it is the last.
            assert_eq!(pace.closed(&other), None);
            let left = pace.with(&other, |_, h| h.next.unwrap() - Instant::now());
            assert!(left > Duration::from_secs(295));
        }
        // A bot check that comes late does not end it sooner.
        let hour = answer(429, &[("retry-after", "3600")]);
        let late = Instant::now();
        for i in 0..ADDRESSES {
            let page = other.join(&format!("/{i}")).unwrap();
            pace.refused(&page, Instant::now(), &hour).unwrap_err();
        }
        let check = answer(403, &[("cf-mitigated", "challenge")]);
        pace.refused(&other, late, &check).unwrap_err();
        let end = pace.with(&other, |_, h| h.closed.clone().unwrap().0);
        assert!(end > Instant::now() + 5 * REST);
        // Once little of the wait is left, it is waited for.
        let soon = Instant::now() + Duration::from_millis(300);
        pace.with(&long, |_, h| h.next = Some(soon));
        pace.reopen();
        assert!(pace.turn(&long).unwrap() >= soon);
    }

    #[test]
    fn of_refusals_that_were_on_their_way_together_the_longest_wait_counts() {
        let pace = pace();
        let site = url("a.test");
        let sent = pace.turn(&site).unwrap();
        let asks = |wait: &str| answer(429, &[("retry-after", wait)]);
        let left = || pace.with(&site, |_, h| h.next.unwrap() - Instant::now());
        assert!(pace.refused(&site, sent, &asks("1")).unwrap());
        assert!(pace.refused(&site, sent, &asks("60")).unwrap());
        assert!(left() > Duration::from_secs(59));
        for less in [asks("2"), answer(429, &[])] {
            assert!(pace.refused(&site, sent, &less).unwrap());
            assert!(left() > Duration::from_secs(59));
        }
        let (waits, waited) = pace.with(&site, |_, h| (h.waits, h.waited));
        assert_eq!((waits, waited.as_secs()), (1, 60));
        // Nor does one to a request that was sent after the first refusal.
        assert!(pace.refused(&site, Instant::now(), &asks("1")).unwrap());
        assert!(left() > Duration::from_secs(59));
        // One that asks for too long is given up, and holds up nothing else.
        let error = pace.refused(&site, sent, &asks("300")).unwrap_err();
        assert!(error.to_string().contains("asks to wait 300s"));
        assert!(left() < Duration::from_secs(61));
        // Nor do they wait longer than all waits together may take.
        pace.with(&site, |_, h| h.waited = MAX_WAITED);
        assert!(pace.refused(&site, sent, &asks("120")).unwrap());
        assert!(left() < Duration::from_secs(61));
    }
}
