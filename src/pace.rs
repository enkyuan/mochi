//! The pace a site asks for, and the answers that are not what was asked for. Page visits and
//! downloads share one [`Pace`]: when a host answers "too many requests", everything meant for it
//! waits, and a host that keeps refusing is left alone instead of being asked again.
use anyhow::{Result, bail, ensure};
use headless_chrome::protocol::cdp::Network;
use reqwest::blocking::{RequestBuilder, Response};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};
use url::Url;

/// How often one address is asked for, and how many refusals in a row end a visit to a host.
pub(crate) const TRIES: u32 = 4;
/// The wait after a refusal that names none; each further one in a row takes three times as long.
const FIRST_WAIT: Duration = Duration::from_secs(5);
/// A host that asks for a longer wait than this is left alone.
const MAX_WAIT: Duration = Duration::from_secs(120);
/// All waits for one host together. A few addresses that always refuse must not hold up the rest.
const MAX_WAITED: Duration = Duration::from_secs(600);
/// How long a host that kept refusing is left alone, and at most one that asks for longer.
const REST: Duration = Duration::from_secs(600);
const MAX_REST: Duration = Duration::from_secs(24 * 3600);
/// Between two requests, once a host has refused one: at first, and at most.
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
    /// Nothing is sent before this.
    next: Option<Instant>,
    gap: Duration,
    /// When the last pause began: an answer to a request from before it is not another refusal.
    paused: Option<Instant>,
    refusals: u32,
    waited: Duration,
    /// Left alone until then, and why.
    closed: Option<(Instant, String)>,
}

pub(crate) struct Pace {
    hosts: Mutex<HashMap<String, Host>>,
    first_wait: Duration,
}

/// The pace of this process: a limit counts every request that comes from here.
pub(crate) fn shared() -> &'static Pace {
    static SHARED: LazyLock<Pace> = LazyLock::new(|| Pace::new(FIRST_WAIT));
    &SHARED
}

impl Pace {
    fn new(first_wait: Duration) -> Pace {
        Pace {
            hosts: Mutex::default(),
            first_wait,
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

    /// Ask a host that was left alone once more, for something else than it refused.
    pub fn reopen(&self, url: &Url) {
        self.with(url, |_, host| {
            host.closed = None;
            host.refusals = 0;
        });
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
    /// later, which the next [`Pace::turn`] does. An error when the answer is a bot check.
    pub fn refused(&self, url: &Url, sent: Instant, seen: &Seen) -> Result<bool> {
        let refused = seen.check.is_some() || seen.too_many();
        self.with(url, |name, host| {
            let now = Instant::now();
            if host.paused.is_some_and(|at| sent < at) {
                return;
            }
            if !refused {
                host.refusals = 0;
                return;
            }
            host.refusals += 1;
            let in_a_row = host.refusals >= TRIES;
            if let Some(vendor) = seen.check {
                if in_a_row {
                    let why = format!("{name} keeps answering with a bot check ({vendor})");
                    host.closed = Some((now + REST, why));
                }
                return;
            }
            let status = seen.status;
            let backoff = self.first_wait * 3u32.pow(host.refusals.min(TRIES) - 1);
            let wait = seen.retry_after.unwrap_or(backoff.min(MAX_WAIT));
            host.gap = (host.gap * 2).clamp(GAP.0, GAP.1);
            if wait > MAX_WAIT {
                let why = format!("{name} answers HTTP {status} and asks to wait {wait:?}");
                host.closed = Some((now + wait.min(MAX_REST), why));
            } else if in_a_row || host.waited + wait > MAX_WAITED {
                let why = format!("{name} keeps answering HTTP {status} (too many requests)");
                host.closed = Some((now + REST, why));
            } else {
                let wait = wait.max(host.gap);
                println!("  {name} answers HTTP {status}; waiting {wait:.0?}");
                host.paused = Some(now);
                host.waited += wait;
                host.next = Some(now + wait);
            }
        });
        if let Some(vendor) = seen.check {
            bail!("the site answered with a bot check ({vendor}), not with the page");
        }
        Ok(refused)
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
        in_rules = true;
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
        let pace = Pace::new(SHORT);
        let site = url("a.test");
        // Four requests are on their way when the first is refused.
        let sent: Vec<_> = (0..4).map(|_| pace.turn(&site).unwrap()).collect();
        for at in &sent {
            assert!(pace.refused(&site, *at, &answer(429, &[])).unwrap());
        }
        assert_eq!(pace.with(&site, |_, h| h.refusals), 1);
        let before = Instant::now();
        pace.turn(&url("b.test")).unwrap();
        assert!(before.elapsed() < SHORT, "another host does not wait");
        let at = pace.turn(&site).unwrap();
        assert!(at - before >= SHORT, "the refused host does");
        assert!(!pace.refused(&site, at, &answer(200, &[])).unwrap());
        assert_eq!(pace.with(&site, |_, h| h.refusals), 0);
        // From then on its requests go out one after the other.
        let first = pace.turn(&site).unwrap();
        assert!(pace.turn(&site).unwrap() - first >= GAP.0);
    }

    #[test]
    fn a_host_that_keeps_refusing_is_left_alone() {
        let pace = Pace::new(Duration::from_millis(1));
        let site = url("a.test");
        for _ in 0..TRIES {
            assert_eq!(pace.closed(&site), None);
            let at = pace.turn(&site).unwrap();
            assert!(pace.refused(&site, at, &answer(429, &[])).unwrap());
        }
        let why = pace.turn(&site).unwrap_err().to_string();
        assert_eq!(why, "a.test keeps answering HTTP 429 (too many requests)");
        assert_eq!(pace.closed(&site), Some(why));
        assert_eq!(pace.closed(&url("b.test")), None);
        pace.reopen(&site);
        pace.turn(&site).unwrap();
    }

    #[test]
    fn a_long_wait_is_not_waited_for() {
        let pace = Pace::new(SHORT);
        let site = url("a.test");
        let at = pace.turn(&site).unwrap();
        pace.refused(&site, at, &answer(503, &[("retry-after", "3600")]))
            .unwrap();
        assert_eq!(
            pace.turn(&site).unwrap_err().to_string(),
            "a.test answers HTTP 503 and asks to wait 3600s"
        );
        // An error status alone is an answer, not a request to come back.
        let site = url("b.test");
        let at = pace.turn(&site).unwrap();
        assert!(!pace.refused(&site, at, &answer(503, &[])).unwrap());
        // Nor is there a clock that counts this far.
        let forever = u64::MAX.to_string();
        let at = pace.turn(&site).unwrap();
        let _ = pace.refused(&site, at, &answer(429, &[("retry-after", &forever)]));
        assert!(pace.closed(&site).is_some());
    }

    #[test]
    fn a_bot_check_is_an_error_whatever_its_status() {
        let pace = Pace::new(SHORT);
        let site = url("a.test");
        for (status, header, vendor) in [
            (403, ("cf-mitigated", "challenge"), "Cloudflare"),
            (202, ("x-amzn-waf-action", "challenge"), "AWS WAF"),
            (405, ("x-amzn-waf-action", "captcha"), "AWS WAF"),
            (429, ("x-vercel-mitigated", "challenge"), "Vercel"),
        ] {
            assert_eq!(pace.closed(&site), None);
            let at = pace.turn(&site).unwrap();
            let error = pace.refused(&site, at, &answer(status, &[header]));
            assert_eq!(
                error.unwrap_err().to_string(),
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
            ("User-agent: *\nCrawl-delay: 86400", 30.0),
            ("User-agent: *\nCrawl-delay: -4", 0.0),
            ("User-agent: *\nCrawl-delay: NaN", 0.0),
        ] {
            assert_eq!(crawl_delay(robots).as_secs_f64(), want, "{robots}");
        }
    }
}
