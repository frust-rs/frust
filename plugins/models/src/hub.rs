//! A blocking Hugging Face Hub client: search, repository file listings and file URLs.
//!
//! Requests go through `ureq` on a TLS connector this module owns: rustls on the ring provider
//! with the bundled Mozilla roots, so no platform verifier is consulted on any target.
//!
//! Redirects are followed here rather than by the agent, so every hop passes the same checks
//! as the first URL: it must be `https://`, or plain `http://` when the first URL was on a
//! loopback address and the hop is too, and at most 5 hops are followed. The access token is
//! attached only to a request whose first URL has the base URL's scheme, host and port, and only
//! on hops that have them too: a request that starts on a third-party server never carries it,
//! even when a redirect lands on the Hub, and a CDN never sees it. A token is never sent to a
//! plain-`http://` base URL off loopback. See the README's "Downloading" section.
//!
//! Every call here blocks. The public entry points refuse the platform UI thread with
//! [`ModelsError::UiThread`] where the platform has one to refuse; see `refuse_ui_thread`.

use std::fmt;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use ureq::http::Response;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout,
    TcpConnector, Transport, TransportAdapter,
};
use ureq::{Agent, Body};

use crate::error::{HubError, ModelsError};

/// The public Hub.
pub const HUB_URL: &str = "https://huggingface.co";

const USER_AGENT: &str = concat!("frust-models/", env!("CARGO_PKG_VERSION"));
const JSON_LIMIT: u64 = 64 * 1024 * 1024;
const EXCERPT_LIMIT: usize = 256;
const MAX_TREE_PAGES: usize = 64;
/// Redirect hops followed for one request.
const MAX_REDIRECTS: usize = 5;

/// Refuses a blocking call on the platform UI thread with [`ModelsError::UiThread`].
///
/// On iOS and macOS the UI thread is the main thread, tested with `MainThreadMarker` as the
/// sibling platform plugins do. On Android it is the main `Looper`, tested through
/// `frust_plugin::android::with_jni_env`; without a JNI environment the call is refused with
/// [`ModelsError::Unsupported`], as the sibling plugins refuse it. Other targets refuse nothing.
#[cfg(target_vendor = "apple")]
pub(crate) fn refuse_ui_thread() -> Result<(), ModelsError> {
    if objc2::MainThreadMarker::new().is_some() {
        return Err(ModelsError::UiThread);
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub(crate) fn refuse_ui_thread() -> Result<(), ModelsError> {
    use jni::{jni_sig, jni_str};

    fn unavailable(what: &str) -> ModelsError {
        log::warn!("frust-models: UI-thread check failed: {what}");
        ModelsError::Unsupported("the Android UI-thread check is unavailable".to_owned())
    }

    let checked = frust_plugin::android::with_jni_env(|env, _context| {
        let on_ui_thread = (|| {
            let looper = env.find_class(jni_str!("android/os/Looper"))?;
            let mine = env
                .call_static_method(
                    &looper,
                    jni_str!("myLooper"),
                    jni_sig!("()Landroid/os/Looper;"),
                    &[],
                )?
                .l()?;
            let main = env
                .call_static_method(
                    &looper,
                    jni_str!("getMainLooper"),
                    jni_sig!("()Landroid/os/Looper;"),
                    &[],
                )?
                .l()?;
            env.is_same_object(&mine, &main)
        })();
        if on_ui_thread.is_err() && env.exception_check() {
            env.exception_clear();
        }
        on_ui_thread
    });
    match checked {
        Ok(Ok(true)) => Err(ModelsError::UiThread),
        Ok(Ok(false)) => Ok(()),
        Ok(Err(err)) => Err(unavailable(&err.to_string())),
        Err(err) => Err(unavailable(&err.to_string())),
    }
}

#[cfg(not(any(target_vendor = "apple", target_os = "android")))]
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn refuse_ui_thread() -> Result<(), ModelsError> {
    Ok(())
}

/// Checks `url` against the scheme policy for a request whose first URL had `first`'s origin:
/// `https://` always, plain `http://` only when both are loopback addresses.
fn check_hop(first: &Origin, url: &str) -> Result<(), HubError> {
    match Origin::parse(url) {
        Some(target) if target.scheme == "https" => Ok(()),
        Some(target) if target.scheme == "http" && first.is_loopback() && target.is_loopback() => {
            Ok(())
        }
        _ => Err(HubError::InsecureUrl),
    }
}

/// Checks the first URL of a request: `https://`, or plain `http://` on a loopback address.
pub(crate) fn check_url(url: &str) -> Result<(), HubError> {
    let first = Origin::parse(url).ok_or(HubError::InsecureUrl)?;
    check_hop(&first, url)
}

/// The absolute URL a `Location` header names, resolved against the URL that answered.
fn resolve_location(current: &str, location: &str) -> Option<String> {
    let location = location.trim();
    let (scheme, rest) = current.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    let has_scheme = location.split_once("://").is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    if has_scheme {
        return Some(location.to_owned());
    }
    if let Some(net_path) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{net_path}"));
    }
    if location.starts_with('/') {
        return Some(format!("{scheme}://{authority}{location}"));
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    if location.starts_with('?') {
        return Some(format!("{scheme}://{authority}{path}{location}"));
    }
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    Some(format!("{scheme}://{authority}{dir}{location}"))
}

/// Whether a repository asks users to accept terms before downloading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Gated {
    /// Open to everyone.
    #[default]
    No,
    /// Access is granted automatically once the terms are accepted.
    Auto,
    /// The owner approves each request.
    Manual,
}

/// Sort order of a search, always descending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum HubSort {
    /// Most downloaded first.
    #[default]
    Downloads,
    /// Most liked first.
    Likes,
    /// Most recently modified first.
    LastModified,
    /// Trending first.
    Trending,
}

impl HubSort {
    fn as_query(self) -> &'static str {
        match self {
            Self::Downloads => "downloads",
            Self::Likes => "likes",
            Self::LastModified => "lastModified",
            Self::Trending => "trendingScore",
        }
    }
}

/// What to search the Hub for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    /// Free-text query matched against repository ids.
    pub query: Option<String>,
    /// Restrict to one author or organisation.
    pub author: Option<String>,
    /// Restrict to a tag, for example `gguf` or `onnx`.
    pub filter: Option<String>,
    /// Maximum number of results.
    pub limit: u32,
    /// Result order.
    pub sort: HubSort,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            query: None,
            author: None,
            filter: None,
            limit: 20,
            sort: HubSort::Downloads,
        }
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubModel {
    /// `author/repo`.
    pub id: String,
    /// Repository owner.
    pub author: Option<String>,
    /// Access gating.
    pub gated: Gated,
    /// Recent download count.
    pub downloads: u64,
    /// Like count.
    pub likes: u64,
    /// RFC 3339 time of the last commit.
    pub last_modified: Option<String>,
    /// Repository file paths.
    pub files: Vec<String>,
}

/// One file of a repository at a revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubFile {
    /// Path inside the repository, `/`-separated.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256 for files stored in LFS; small files carry none.
    pub sha256: Option<String>,
}

/// Blocking Hub client. Cheap to clone; clones share one connection pool.
///
/// [`search`](Self::search), [`files`](Self::files), [`bundle_size`](Self::bundle_size),
/// [`request_for`](Self::request_for) and [`request_for_main`](Self::request_for_main) wait on
/// the network: call them from a worker thread such as `frust::spawn_blocking`, never from a component's handler or `build`. On iOS
/// and macOS a call on the main thread fails with [`ModelsError::UiThread`].
/// `DownloadTracker::start_hub` in `frust_models::api` is the non-blocking path for a component.
#[derive(Clone)]
pub struct HubClient {
    agent: Agent,
    base_url: String,
    token: Option<String>,
}

impl fmt::Debug for HubClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HubClient")
            .field("base_url", &self.base_url)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

impl HubClient {
    /// A client for the public Hub without a token.
    pub fn new() -> Result<Self, ModelsError> {
        let config = Agent::config_builder()
            .http_status_as_error(false)
            // Redirects are followed by `HubClient::get` so each hop is checked.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .user_agent(USER_AGENT)
            .build();
        let connector =
            ().chain(ConnectProxyConnector::default())
                .chain(TcpConnector::default())
                .chain(RingTlsConnector::new()?);
        Ok(Self {
            agent: Agent::with_parts(config, connector, DefaultResolver::default()),
            base_url: HUB_URL.to_owned(),
            token: None,
        })
    }

    /// Uses `token` as a bearer token for requests to the Hub origin. It is never logged.
    ///
    /// A token with a plain-`http://` base URL off loopback is refused at request time with
    /// [`HubError::InsecureUrl`], so it never travels in clear text.
    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.token = token.filter(|t| !t.is_empty());
        self
    }

    /// Points the client at another Hub-compatible server, for example a local test server.
    pub fn with_base_url(mut self, base_url: String) -> Self {
        self.base_url = base_url.trim_end_matches('/').to_owned();
        self
    }

    /// The server this client talks to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Searches repositories. Returns one page of at most `options.limit` results.
    ///
    /// Blocks on the network; see the type's documentation for the UI-thread rule.
    pub fn search(&self, options: &SearchOptions) -> Result<Vec<HubModel>, ModelsError> {
        refuse_ui_thread()?;
        let mut query = vec![
            ("sort", options.sort.as_query().to_owned()),
            ("direction", "-1".to_owned()),
            ("limit", options.limit.to_string()),
            ("full", "true".to_owned()),
        ];
        for (key, value) in [
            ("search", &options.query),
            ("author", &options.author),
            ("filter", &options.filter),
        ] {
            if let Some(value) = value {
                query.push((key, value.clone()));
            }
        }
        let url = format!("{}/api/models", self.base_url);
        let (body, _) = self.get_json(&url, &query)?;
        let raw: Vec<RawModel> = parse_json(&body)?;
        Ok(raw.into_iter().map(RawModel::into_model).collect())
    }

    /// Lists every file of `repo` at `revision`, following the listing's pagination.
    ///
    /// A `Link: rel="next"` page off the base URL's scheme, host and port fails with
    /// [`HubError::CrossOriginPage`]. Blocks on the network; see the type's documentation for
    /// the UI-thread rule.
    pub fn files(&self, repo: &str, revision: &str) -> Result<Vec<HubFile>, ModelsError> {
        let entries = self.tree(repo, revision)?;
        Ok(entries
            .into_iter()
            .filter_map(RawTreeEntry::into_file)
            .collect())
    }

    /// The total size in bytes of `paths` in `repo` at `revision`, as the repository listing
    /// declares them, so an app can show how big a download is before starting it. A path named
    /// twice counts twice. A path missing from the listing is [`HubError::NotFound`], and one
    /// listed without a size is [`HubError::Json`].
    ///
    /// Blocks on the listing request and refuses the UI thread like [`HubClient::files`].
    pub fn bundle_size(
        &self,
        repo: &str,
        revision: &str,
        paths: &[&str],
    ) -> Result<u64, ModelsError> {
        let entries = self.tree(repo, revision)?;
        let mut total = 0u64;
        for path in paths {
            let entry = entries
                .iter()
                .find(|e| e.is_file() && e.path == *path)
                .ok_or(HubError::NotFound)?;
            let size = entry
                .declared_size()
                .ok_or_else(|| HubError::Json(format!("no size listed for {path}")))?;
            total = total
                .checked_add(size)
                .ok_or_else(|| HubError::Json("listed sizes overflow".into()))?;
        }
        Ok(total)
    }

    /// Every entry of the listing of `repo` at `revision`, following its pagination.
    fn tree(&self, repo: &str, revision: &str) -> Result<Vec<RawTreeEntry>, ModelsError> {
        refuse_ui_thread()?;
        check_repo(repo)?;
        let mut url = Some(format!(
            "{}/api/models/{repo}/tree/{}",
            self.base_url,
            encode_segment(revision)
        ));
        let mut query = vec![("recursive", "true".to_owned())];
        let mut entries = Vec::new();
        let mut pages = 0;
        while let Some(next) = url.take() {
            pages += 1;
            if pages > MAX_TREE_PAGES {
                return Err(HubError::Json("file listing has too many pages".into()).into());
            }
            let (body, link) = self.get_json(&next, &query)?;
            query.clear();
            let raw: Vec<RawTreeEntry> = parse_json(&body)?;
            entries.extend(raw);
            url = link.as_deref().and_then(next_link);
            if let Some(next) = &url
                && !self.same_origin_as_base(next)
            {
                return Err(HubError::CrossOriginPage.into());
            }
        }
        Ok(entries)
    }

    /// The download URL of `path` in `repo` at `revision`.
    pub fn resolve_url(&self, repo: &str, revision: &str, path: &str) -> String {
        let path = path
            .split('/')
            .map(encode_segment)
            .collect::<Vec<_>>()
            .join("/");
        format!(
            "{}/{repo}/resolve/{}/{path}",
            self.base_url,
            encode_segment(revision)
        )
    }

    /// Whether `url` has the scheme, host and port of the base URL.
    fn same_origin_as_base(&self, url: &str) -> bool {
        match (Origin::parse(url), Origin::parse(&self.base_url)) {
            (Some(target), Some(hub)) => target == hub,
            _ => false,
        }
    }

    /// Sends a GET to `url` and follows at most [`MAX_REDIRECTS`] redirects, checking each hop
    /// before connecting to it. `Range` is sent on every hop when `range_from` is set. The
    /// token is sent only when `url` itself is on the base URL's origin, and then only on hops
    /// to that origin, so a redirect cannot pull the token off a third-party request.
    pub(crate) fn get(
        &self,
        url: &str,
        query: &[(&str, String)],
        range_from: Option<u64>,
    ) -> Result<Response<Body>, HubError> {
        self.get_with_validator(url, query, range_from, None)
            .map(|(response, _)| response)
    }

    /// [`get`](Self::get) that can also send `If-Range`, and says which origin answered.
    ///
    /// `if_range` is `(origin, validator)`: the validator goes only on hops whose origin is
    /// `origin`, because it came from a response of that origin and means nothing, and leaks
    /// a little, anywhere else. When no hop was on it (a CDN host that changed), that is logged
    /// once at debug level; the expected digest is then what guards the resume. The returned
    /// string is the origin (`scheme://host:port`) of the response that was returned, the one
    /// that serves the bytes.
    pub(crate) fn get_with_validator(
        &self,
        url: &str,
        query: &[(&str, String)],
        range_from: Option<u64>,
        if_range: Option<(&str, &str)>,
    ) -> Result<(Response<Body>, String), HubError> {
        self.follow(Method::Get, url, query, range_from, if_range)
    }

    /// [`get`](Self::get) as a `HEAD`: the same URL, redirect and token rules, no body.
    pub(crate) fn head(&self, url: &str) -> Result<Response<Body>, HubError> {
        self.follow(Method::Head, url, &[], None, None)
            .map(|(response, _)| response)
    }

    /// The redirect loop behind [`get_with_validator`](Self::get_with_validator) and
    /// [`head`](Self::head).
    fn follow(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, String)],
        range_from: Option<u64>,
        if_range: Option<(&str, &str)>,
    ) -> Result<(Response<Body>, String), HubError> {
        if self.token.is_some() {
            check_url(&self.base_url)?;
        }
        let first = Origin::parse(url).ok_or(HubError::InsecureUrl)?;
        let bearer = self.token.is_some() && self.same_origin_as_base(url);
        let mut current = url.to_owned();
        let mut query = query;
        let mut hops = 0;
        let mut validator_sent = false;
        loop {
            check_hop(&first, &current)?;
            let attach = bearer && self.same_origin_as_base(&current);
            let validator = if_range
                .filter(|(origin, _)| Origin::parse(&current).is_some_and(|o| o.key() == *origin))
                .map(|(_, value)| value);
            validator_sent |= validator.is_some();
            let response = self.send(method, &current, query, range_from, validator, attach)?;
            let Some(location) = redirect_location(&response) else {
                let origin = Origin::parse(&current).map(|o| o.key()).unwrap_or_default();
                if let Some((stored, _)) = if_range
                    && !validator_sent
                {
                    log::debug!(
                        "If-Range not sent: the validator came from {stored}, the file is now \
                         served by {origin}; the expected digest guards this resume"
                    );
                }
                return Ok((response, origin));
            };
            if hops == MAX_REDIRECTS {
                return Err(HubError::TooManyRedirects);
            }
            hops += 1;
            current = resolve_location(&current, &location).ok_or(HubError::InsecureUrl)?;
            query = &[];
        }
    }

    /// One request without following redirects. `attach` says whether the bearer token goes on
    /// this hop; the caller decides, from the request's first URL and this hop's origin.
    fn send(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, String)],
        range_from: Option<u64>,
        if_range: Option<&str>,
        attach: bool,
    ) -> Result<Response<Body>, HubError> {
        let mut request = match method {
            Method::Get => self.agent.get(url),
            // `identity`: the length asked for is the file's, not a compressed body's.
            Method::Head => self.agent.head(url).header("Accept-Encoding", "identity"),
        };
        for (key, value) in query {
            request = request.query(*key, value);
        }
        if let Some(from) = range_from {
            request = request.header("Range", format!("bytes={from}-"));
            if let Some(validator) = if_range {
                request = request.header("If-Range", validator);
            }
        }
        if let Some(token) = &self.token
            && attach
        {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request
            .call()
            .map_err(|err| HubError::Transport(err.to_string()))
    }

    fn get_json(
        &self,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<(Vec<u8>, Option<String>), ModelsError> {
        let mut response = self.get(url, query, None)?;
        check_status(&mut response)?;
        let link = header(&response, "link");
        let body = response
            .body_mut()
            .with_config()
            .limit(JSON_LIMIT)
            .read_to_vec()
            .map_err(|err| HubError::Transport(err.to_string()))?;
        Ok((body, link))
    }
}

/// The request methods this client sends.
#[derive(Debug, Clone, Copy)]
enum Method {
    Get,
    Head,
}

/// The `Location` of a redirect response; `None` for any other response.
fn redirect_location(response: &Response<Body>) -> Option<String> {
    matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308)
        .then(|| header(response, "location"))
        .flatten()
}

pub(crate) fn header(response: &Response<Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// Maps a non-success status to its [`HubError`]. 2xx and 3xx pass.
pub(crate) fn check_status(response: &mut Response<Body>) -> Result<(), HubError> {
    let code = response.status().as_u16();
    if code < 400 {
        return Ok(());
    }
    Err(match code {
        401 => HubError::Unauthorized {
            gated: header(response, "x-error-code").as_deref() == Some("GatedRepo"),
        },
        403 => HubError::Forbidden,
        404 => HubError::NotFound,
        429 => HubError::RateLimited {
            retry_after: retry_after(response),
        },
        _ => HubError::Status {
            code,
            body_excerpt: excerpt(response),
        },
    })
}

/// The wait a response's `Retry-After` asks for; `None` when absent or unreadable.
pub(crate) fn retry_after(response: &Response<Body>) -> Option<Duration> {
    header(response, "retry-after").and_then(|v| parse_retry_after(&v, SystemTime::now()))
}

/// Reads a `Retry-After` value: whole seconds (a number too large for `u64` saturates) or an
/// HTTP date, which gives the time from `now` until then, zero for a date already past.
fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Duration::from_secs(value.parse().unwrap_or(u64::MAX)));
    }
    let date = UNIX_EPOCH.checked_add(Duration::from_secs(parse_http_date(value)?))?;
    Some(date.duration_since(now).unwrap_or_default())
}

/// Seconds since the Unix epoch of an HTTP date in any of the three forms RFC 9110 names:
/// `Sun, 06 Nov 1994 08:49:37 GMT`, `Sunday, 06-Nov-94 08:49:37 GMT` and
/// `Sun Nov  6 08:49:37 1994`. The weekday is not checked.
fn parse_http_date(value: &str) -> Option<u64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let fields: Vec<&str> = value.split_ascii_whitespace().collect();
    let (day, month, year, time) = match fields[..] {
        [_, day, month, year, time, "GMT"] => (day, month, year.parse::<u64>().ok()?, time),
        [_, date, time, "GMT"] => {
            let mut parts = date.split('-');
            let (day, month) = (parts.next()?, parts.next()?);
            let year = parts.next()?.parse::<u64>().ok().filter(|y| *y < 100)?;
            let century = if year < 70 { 2000 } else { 1900 };
            (day, month, century + year, time)
        }
        [_, month, day, time, year] => (day, month, year.parse::<u64>().ok()?, time),
        _ => return None,
    };
    let day = day.parse::<u64>().ok().filter(|d| (1..=31).contains(d))?;
    let month = MONTHS.iter().position(|m| *m == month)? as u64 + 1;
    if !(1970..=9999).contains(&year) {
        return None;
    }
    let mut clock = time.split(':').map(|part| part.parse::<u64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    if clock.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days since the epoch in the proleptic Gregorian calendar, counting years from March.
    let year = if month <= 2 { year - 1 } else { year };
    let year_of_era = year % 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = year / 400 * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn excerpt(response: &mut Response<Body>) -> String {
    let mut bytes = Vec::with_capacity(EXCERPT_LIMIT);
    let _ = response
        .body_mut()
        .as_reader()
        .take(EXCERPT_LIMIT as u64)
        .read_to_end(&mut bytes);
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    while text.len() > EXCERPT_LIMIT {
        text.pop();
    }
    text
}

fn parse_json<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, ModelsError> {
    serde_json::from_slice(body).map_err(|err| HubError::Json(err.to_string()).into())
}

/// The `rel="next"` target of a `Link` header.
fn next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (target, params) = part.split_once(';')?;
        let is_next = params
            .split(';')
            .any(|p| matches!(p.trim(), "rel=\"next\"" | "rel=next"));
        let target = target.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| target.to_owned())
    })
}

fn check_repo(repo: &str) -> Result<(), ModelsError> {
    let valid_part = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match repo.split_once('/') {
        Some((owner, name)) if valid_part(owner) && valid_part(name) => Ok(()),
        _ => Err(ModelsError::InvalidModelId(format!(
            "{repo:?}: repository id must be `author/repo`"
        ))),
    }
}

/// Percent-encodes everything but RFC 3986 unreserved characters.
fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Scheme, host and port of a URL, compared to decide where the token may go.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) scheme: String,
    pub(crate) host: String,
    port: u16,
}

impl Origin {
    pub(crate) fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        let authority = rest.split(['/', '?', '#']).next()?;
        let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (host, after) = v6.split_once(']')?;
            (host, after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let default_port = match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        };
        let port = match port {
            Some(p) => p.parse().ok()?,
            None => default_port,
        };
        if host.is_empty() {
            return None;
        }
        Some(Self {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
        })
    }

    /// `scheme://host:port`, the form a resume sidecar stores to say where a validator came from.
    pub(crate) fn key(&self) -> String {
        format!("{}://{}:{}", self.scheme, self.host, self.port)
    }

    pub(crate) fn is_loopback(&self) -> bool {
        self.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

#[derive(Deserialize)]
struct RawModel {
    id: String,
    author: Option<String>,
    #[serde(default)]
    gated: serde_json::Value,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    likes: u64,
    #[serde(rename = "lastModified")]
    last_modified: Option<String>,
    #[serde(default)]
    siblings: Vec<RawSibling>,
}

#[derive(Deserialize)]
struct RawSibling {
    rfilename: String,
}

impl RawModel {
    fn into_model(self) -> HubModel {
        let gated = match &self.gated {
            serde_json::Value::String(s) if s == "auto" => Gated::Auto,
            serde_json::Value::String(_) | serde_json::Value::Bool(true) => Gated::Manual,
            _ => Gated::No,
        };
        HubModel {
            author: self
                .author
                .or_else(|| self.id.split_once('/').map(|(a, _)| a.to_owned())),
            id: self.id,
            gated,
            downloads: self.downloads,
            likes: self.likes,
            last_modified: self.last_modified,
            files: self.siblings.into_iter().map(|s| s.rfilename).collect(),
        }
    }
}

#[derive(Deserialize)]
struct RawTreeEntry {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    path: String,
    size: Option<u64>,
    lfs: Option<RawLfs>,
}

#[derive(Deserialize)]
struct RawLfs {
    oid: String,
    size: Option<u64>,
}

impl RawTreeEntry {
    fn is_file(&self) -> bool {
        self.kind.as_deref().is_none_or(|k| k == "file")
    }

    /// The content's size: the LFS object's, else the entry's own.
    fn declared_size(&self) -> Option<u64> {
        self.lfs.as_ref().and_then(|l| l.size).or(self.size)
    }

    fn into_file(self) -> Option<HubFile> {
        if !self.is_file() {
            return None;
        }
        let size = self.declared_size().unwrap_or(0);
        Some(HubFile {
            path: self.path,
            size,
            sha256: self.lfs.map(|l| l.oid.to_ascii_lowercase()),
        })
    }
}

/// Wraps an https connection in rustls with this crate's own client config.
#[derive(Debug)]
struct RingTlsConnector {
    config: Arc<rustls::ClientConfig>,
}

impl RingTlsConnector {
    fn new() -> Result<Self, ModelsError> {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|err| HubError::Transport(format!("tls config: {err}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self {
            config: Arc::new(config),
        })
    }
}

impl<In: Transport> Connector<In> for RingTlsConnector {
    type Out = Either<In, RingTlsTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details.uri.host().ok_or(ureq::Error::Tls("missing host"))?;
        let host = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        let name = rustls::pki_types::ServerName::try_from(host)
            .map_err(|_| ureq::Error::Tls("invalid dns name"))?
            .to_owned();
        let mut conn = rustls::ClientConnection::new(self.config.clone(), name)?;
        let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock)?;
        Ok(Some(Either::B(RingTlsTransport {
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            stream: rustls::StreamOwned { conn, sock },
        })))
    }
}

struct RingTlsTransport {
    buffers: LazyBuffers,
    stream: rustls::StreamOwned<rustls::ClientConnection, TransportAdapter>,
}

impl fmt::Debug for RingTlsTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RingTlsTransport").finish_non_exhaustive()
    }
}

impl Transport for RingTlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_parsing_and_comparison() {
        let hub = Origin::parse("https://huggingface.co").unwrap();
        assert_eq!(
            hub,
            Origin::parse("https://HuggingFace.co:443/a/b?c").unwrap()
        );
        assert_ne!(
            hub,
            Origin::parse("https://cdn-lfs.huggingface.co/x").unwrap()
        );
        assert_ne!(hub, Origin::parse("http://huggingface.co/x").unwrap());
        assert_ne!(
            Origin::parse("http://127.0.0.1:1/").unwrap(),
            Origin::parse("http://127.0.0.1:2/").unwrap()
        );
        assert!(Origin::parse("http://[::1]:8080/x").unwrap().is_loopback());
        assert!(Origin::parse("http://127.0.0.1/x").unwrap().is_loopback());
        assert!(
            !Origin::parse("http://localhost.example.com/")
                .unwrap()
                .is_loopback()
        );
        assert!(Origin::parse("ftp://example.com/").is_none());
        assert_eq!(
            Origin::parse("https://user:pw@example.com/").unwrap().host,
            "example.com"
        );
    }

    #[test]
    fn hop_policy() {
        let loopback = Origin::parse("http://127.0.0.1:8080/x").unwrap();
        let public = Origin::parse("https://huggingface.co/x").unwrap();
        assert!(check_hop(&public, "https://cdn.example.com/a").is_ok());
        assert!(check_hop(&loopback, "http://127.0.0.1:9/a").is_ok());
        assert!(check_hop(&loopback, "https://cdn.example.com/a").is_ok());
        assert_eq!(
            check_hop(&loopback, "http://cdn.example.com/a"),
            Err(HubError::InsecureUrl)
        );
        assert_eq!(
            check_hop(&public, "http://127.0.0.1:9/a"),
            Err(HubError::InsecureUrl)
        );
        assert_eq!(
            check_hop(&public, "file:///etc/passwd"),
            Err(HubError::InsecureUrl)
        );
    }

    #[test]
    fn locations_resolve_against_the_answering_url() {
        let at = "https://hub.example/a/b/c?x=1";
        assert_eq!(
            resolve_location(at, "https://cdn.example/f").as_deref(),
            Some("https://cdn.example/f")
        );
        assert_eq!(
            resolve_location(at, "//cdn.example/f").as_deref(),
            Some("https://cdn.example/f")
        );
        assert_eq!(
            resolve_location(at, "/api/resolve-cache/f").as_deref(),
            Some("https://hub.example/api/resolve-cache/f")
        );
        assert_eq!(
            resolve_location(at, "d?y=2").as_deref(),
            Some("https://hub.example/a/b/d?y=2")
        );
        assert_eq!(
            resolve_location(at, "?y=2").as_deref(),
            Some("https://hub.example/a/b/c?y=2")
        );
        assert_eq!(
            resolve_location("http://127.0.0.1:9", "f").as_deref(),
            Some("http://127.0.0.1:9/f")
        );
    }

    #[test]
    fn a_token_never_goes_to_a_plain_http_base_off_loopback() {
        let client = HubClient::new()
            .unwrap()
            .with_base_url("http://hub.example".into())
            .with_token(Some("hf_secret".into()));
        assert_eq!(
            client.get("https://cdn.example/f", &[], None).err(),
            Some(HubError::InsecureUrl)
        );
    }

    #[test]
    fn retry_after_forms() {
        // 1994-11-06 08:49:37 UTC.
        const AT: u64 = 784_111_777;
        let now = UNIX_EPOCH + Duration::from_secs(AT - 90);
        let parse = |v| parse_retry_after(v, now);
        assert_eq!(parse(" 7 "), Some(Duration::from_secs(7)));
        assert_eq!(
            parse("99999999999999999999999"),
            Some(Duration::from_secs(u64::MAX))
        );
        for date in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
        ] {
            assert_eq!(parse(date), Some(Duration::from_secs(90)), "{date}");
        }
        assert_eq!(parse("Sat, 05 Nov 1994 08:49:37 GMT"), Some(Duration::ZERO));
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(
            parse_http_date("Tue, 29 Feb 2028 12:00:00 GMT"),
            Some(1_835_438_400)
        );
        for bad in [
            "",
            "-1",
            "1.5",
            "soon",
            "Sun, 06 Nov 1994 08:49:37 CET",
            "Sun, 32 Nov 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 24:00:00 GMT",
            "Sun, 06 Foo 1994 08:49:37 GMT",
            "Sun, 06 Nov 99999999999 08:49:37 GMT",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn link_header_next() {
        let link = "<https://huggingface.co/api/models?cursor=abc>; rel=\"next\"";
        assert_eq!(
            next_link(link).as_deref(),
            Some("https://huggingface.co/api/models?cursor=abc")
        );
        assert_eq!(next_link("<https://x/>; rel=\"prev\""), None);
    }

    #[test]
    fn resolve_url_encodes_revision_and_path() {
        let client = HubClient::new().unwrap();
        assert_eq!(
            client.resolve_url("acme/tiny", "refs/pr/1", "onnx/model v2.onnx"),
            "https://huggingface.co/acme/tiny/resolve/refs%2Fpr%2F1/onnx/model%20v2.onnx"
        );
    }

    #[test]
    fn debug_redacts_token() {
        let client = HubClient::new()
            .unwrap()
            .with_token(Some("hf_secret".into()));
        let text = format!("{client:?}");
        assert!(!text.contains("hf_secret"));
        assert!(text.contains("redacted"));
    }

    #[test]
    fn repo_ids_are_checked() {
        assert!(check_repo("acme/tiny-1.0").is_ok());
        assert!(check_repo("acme").is_err());
        assert!(check_repo("acme/../x").is_err());
        assert!(check_repo("acme/a/b").is_err());
    }
}
