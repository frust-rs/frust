//! Resumable, verified downloads into the [`ModelStore`] on a plugin-owned thread.
//!
//! [`Downloader::start`] claims every target file of a [`DownloadRequest`], spawns one
//! `frust-models-dl` thread and returns at once. Per file the thread skips a finished file whose
//! manifest already records the expected SHA-256, otherwise hashes any `.part` left by an
//! earlier run and asks for the rest with `Range`; a `206` appends, a `200` restarts from zero.
//! The body is hashed as it is written, the size and then the SHA-256 are checked at the end,
//! and the part is promoted with [`ModelStore::finalize_file`]. A cancel keeps the part for a
//! later resume; a size or digest mismatch deletes it.
//!
//! Before the first file request the job compares what is left to fetch, plus a margin, with
//! the free space of the store's volume and fails with [`ModelsError::NotEnoughSpace`] when it
//! does not fit; a request with a file of unknown size is not checked. A file request answered
//! `429` or `503` is repeated, with the same range, after the wait `Retry-After` asks for (else
//! 2 s, doubling), held between 1 s and 300 s and announced as [`DownloadEvent::Waiting`]. The
//! sixth such answer for one file fails the download.
//!
//! A part file also gets a small resume sidecar holding the strong `ETag` (else the
//! `Last-Modified`) of the response that began it, or of the first `206` that extended a part
//! without one, with the URL and the origin that answered. A resume sends it as `If-Range` to
//! that origin only, so a file that changed upstream comes back whole as a `200` and restarts
//! from zero. A sidecar of another URL means the part came from elsewhere: it restarts from
//! zero too. No stored validator: resume as before.
//!
//! # Sink contract
//!
//! The sink runs on the download thread, never the caller's and never the UI thread. Every
//! event of one download arrives in order, and exactly one terminal event ([`DownloadEvent::Done`],
//! [`DownloadEvent::Cancelled`] or [`DownloadEvent::Error`]) ends it. Keep the sink short: hand
//! the event to the UI thread (a signal or channel) and return, because the transfer waits
//! while it runs.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::Body;
use ureq::http::Response;

use crate::error::{HubError, ModelsError};
use crate::hub::{HubClient, check_status, check_url, header, refuse_ui_thread, retry_after};
use crate::id::ModelId;
use crate::store::{Claim, LocalModel, ModelManifest, ModelSource, ModelStore};

const CHUNK: usize = 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const PROGRESS_BYTES: u64 = 1024 * 1024;
/// The least free space kept on top of the bytes to fetch; 1 percent of them when larger.
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;
/// `429` and `503` answers one file takes before the download fails.
const MAX_THROTTLED: u32 = 6;
/// How often a back-off wait looks for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(20);

/// What a job takes from its host and its clock, so a test can stand in for both.
#[derive(Debug, Clone, Copy)]
struct Tuning {
    /// Free bytes on the volume holding a path.
    available_bytes: fn(&Path) -> io::Result<u64>,
    /// The first wait when the server names none.
    base_delay: Duration,
    min_wait: Duration,
    max_wait: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            available_bytes: frust_paths::available_bytes,
            base_delay: Duration::from_secs(2),
            min_wait: Duration::from_secs(1),
            max_wait: Duration::from_secs(300),
        }
    }
}

impl Tuning {
    /// The wait before repeating a request that has been throttled `throttled` times.
    fn wait_for(&self, retry_after: Option<Duration>, throttled: u32) -> Duration {
        retry_after
            .unwrap_or_else(|| {
                let doublings = throttled.saturating_sub(1).min(31);
                self.base_delay.saturating_mul(1 << doublings)
            })
            .clamp(self.min_wait, self.max_wait)
    }
}

/// Receives the events of one download; see the module's sink contract.
pub type DownloadSink = Arc<dyn Fn(DownloadEvent) + Send + Sync>;

/// One file to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadItem {
    /// Where the file is stored.
    pub id: ModelId,
    /// Where it is fetched from: `https://`, or `http://` on a loopback address. Redirects
    /// must stay on `https://` (or loopback to loopback) and are followed at most 5 times.
    pub url: String,
    /// Recorded in the manifest.
    pub source: ModelSource,
    /// Expected size in bytes, when known.
    pub size: Option<u64>,
    /// Expected lowercase hex SHA-256, when known.
    pub sha256: Option<String>,
}

/// A set of files fetched as one download, for example a model and its tokenizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRequest {
    /// The files, fetched in order.
    pub items: Vec<DownloadItem>,
    /// Licence identifier recorded in every manifest.
    pub licence: Option<String>,
    /// Whether the expected digests come from the publisher. A manifest is marked verified only
    /// when this is set and its file had a digest to check.
    pub verified: bool,
    /// Upper bound on the bundle's total size in bytes.
    pub max_bytes: Option<u64>,
}

impl DownloadRequest {
    /// A single-file download of any URL. Only `https://` is accepted, or `http://` when the
    /// host is a loopback address; anything else is [`HubError::InsecureUrl`].
    ///
    /// Without a `size` the download is not checked against the free space before it starts,
    /// as for any request holding a file of unknown size; a full disk then fails it midway.
    pub fn from_url(
        url: impl Into<String>,
        id: ModelId,
        sha256: Option<String>,
        size: Option<u64>,
    ) -> Result<Self, ModelsError> {
        let url = url.into();
        check_url(&url)?;
        let verified = sha256.is_some();
        Ok(Self {
            items: vec![DownloadItem {
                id,
                source: ModelSource::Url { url: url.clone() },
                url,
                size,
                sha256,
            }],
            licence: None,
            verified,
            max_bytes: None,
        })
    }

    /// The declared size of the whole bundle in bytes, to show before a download starts.
    /// `None` when any file has no declared size (or the sizes overflow).
    pub fn total_size(&self) -> Option<u64> {
        self.items
            .iter()
            .try_fold(0u64, |total, item| total.checked_add(item.size?))
    }
}

impl HubClient {
    /// A download of `paths` from `repo` at `revision`, with sizes and SHA-256 digests taken
    /// from the repository listing. A path missing from the listing is [`HubError::NotFound`].
    ///
    /// Blocks on the listing request and refuses the UI thread like [`HubClient::files`]; a
    /// component uses `DownloadTracker::start_hub` instead.
    pub fn request_for(
        &self,
        repo: &str,
        revision: &str,
        paths: &[&str],
    ) -> Result<DownloadRequest, ModelsError> {
        refuse_ui_thread()?;
        let files = self.files(repo, revision)?;
        let mut items = Vec::with_capacity(paths.len());
        for path in paths {
            let file = files
                .iter()
                .find(|f| f.path == *path)
                .ok_or(HubError::NotFound)?;
            items.push(DownloadItem {
                id: ModelId::hub(repo, *path)?,
                url: self.resolve_url(repo, revision, path),
                source: ModelSource::HuggingFace {
                    repo: repo.to_owned(),
                    revision: revision.to_owned(),
                },
                size: Some(file.size),
                sha256: file.sha256.clone(),
            });
        }
        Ok(DownloadRequest {
            items,
            licence: None,
            verified: true,
            max_bytes: None,
        })
    }

    /// [`request_for`](Self::request_for) at the `main` revision. Blocks the same way.
    pub fn request_for_main(
        &self,
        repo: &str,
        paths: &[&str],
    ) -> Result<DownloadRequest, ModelsError> {
        refuse_ui_thread()?;
        self.request_for(repo, "main", paths)
    }
}

/// What a download reports to its sink. Byte counts cover the whole bundle.
#[derive(Debug)]
#[non_exhaustive]
pub enum DownloadEvent {
    /// The thread started. `total` is known when every file's size is; `resumed_from` counts
    /// bytes already on disk from finished files and partial downloads.
    Started {
        /// Bundle size in bytes, when known.
        total: Option<u64>,
        /// Bytes already present.
        resumed_from: u64,
        /// Number of files.
        files: usize,
    },
    /// Bytes on disk so far. Sent at most every 100 ms or 1 MiB, when a file completes and
    /// when a wait ends.
    Progress {
        /// Bytes on disk.
        bytes: u64,
        /// Bundle size in bytes, when known.
        total: Option<u64>,
        /// Average transfer rate of this run.
        bytes_per_sec: u64,
        /// Index of the file being fetched.
        file_index: usize,
    },
    /// The server answered `429` or `503`; the file is requested again after this wait.
    Waiting {
        /// The wait in seconds, rounded up.
        retry_in_secs: u64,
        /// How many such answers this file has had, from 1.
        attempt: u32,
        /// The HTTP status, 429 or 503.
        status: u16,
    },
    /// A file was received and is being checked.
    Verifying {
        /// Index of the file.
        file_index: usize,
    },
    /// Every file is stored, in request order.
    Done(Vec<LocalModel>),
    /// The download was cancelled. `bytes_kept` is what stays on disk for a resume, finished
    /// files included.
    Cancelled {
        /// Bytes kept on disk.
        bytes_kept: u64,
    },
    /// The download failed. Files finished before the failure stay stored.
    Error(ModelsError),
}

/// Starts downloads.
#[derive(Debug)]
pub struct Downloader;

impl Downloader {
    /// The size of the file at `url` before downloading it, from one `HEAD` request's
    /// `Content-Length`. `None` when the server names no length or refuses `HEAD` (`405`,
    /// `501`); any other error status is a [`HubError`].
    ///
    /// The URL and its redirects follow the rules of a download ([`DownloadItem::url`]). No
    /// token is sent. Blocks on the network and refuses the UI thread like
    /// [`HubClient::files`].
    pub fn probe_size(url: &str) -> Result<Option<u64>, ModelsError> {
        refuse_ui_thread()?;
        check_url(url)?;
        let mut response = HubClient::new()?.head(url)?;
        let code = response.status().as_u16();
        if matches!(code, 405 | 501) {
            return Ok(None);
        }
        check_status(&mut response)?;
        Ok((200..300)
            .contains(&code)
            .then(|| header(&response, "content-length"))
            .flatten()
            .and_then(|v| v.trim().parse().ok()))
    }

    /// Starts `request` on a new `frust-models-dl` thread and returns at once.
    ///
    /// Fails with [`ModelsError::Busy`] when another download or an import already targets one
    /// of its files (or the request names a file twice), and with [`HubError::InsecureUrl`] for
    /// a URL that is neither `https://` nor loopback `http://`.
    pub fn start(
        client: &HubClient,
        store: &ModelStore,
        request: DownloadRequest,
        sink: DownloadSink,
    ) -> Result<DownloadHandle, ModelsError> {
        Self::start_with(client, store, request, sink, Tuning::default())
    }

    fn start_with(
        client: &HubClient,
        store: &ModelStore,
        request: DownloadRequest,
        sink: DownloadSink,
        tuning: Tuning,
    ) -> Result<DownloadHandle, ModelsError> {
        for item in &request.items {
            check_url(&item.url)?;
        }
        let claim = Claim::acquire(request.items.iter().map(|i| store.path_for(&i.id)))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let mut request = request;
        for item in &mut request.items {
            item.sha256 = item.sha256.take().map(|s| s.trim().to_ascii_lowercase());
        }
        let job = Job {
            client: client.clone(),
            store: store.clone(),
            request,
            sink,
            cancel: cancel.clone(),
            tuning,
        };
        let thread = std::thread::Builder::new()
            .name("frust-models-dl".into())
            .spawn(move || job.run(claim))?;
        Ok(DownloadHandle { cancel, thread })
    }
}

/// A running download.
///
/// Dropping the handle does not stop the download; call [`cancel`](Self::cancel) for that.
pub struct DownloadHandle {
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<Result<Vec<LocalModel>, ModelsError>>,
}

impl std::fmt::Debug for DownloadHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadHandle")
            .field("finished", &self.thread.is_finished())
            .finish_non_exhaustive()
    }
}

impl DownloadHandle {
    /// Asks the download to stop at the next chunk, or at once when it waits to repeat a
    /// request. Partial files are kept.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Whether the download thread has exited.
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Blocks until the download ends. A cancelled download returns
    /// [`ModelsError::Cancelled`].
    ///
    /// On iOS and macOS a call on the main thread fails with [`ModelsError::UiThread`] at once;
    /// the download keeps running, as it does whenever the handle is dropped.
    pub fn wait(self) -> Result<Vec<LocalModel>, ModelsError> {
        refuse_ui_thread()?;
        self.thread
            .join()
            .unwrap_or_else(|_| Err(ModelsError::Storage("download thread panicked".into())))
    }
}

struct Progress {
    bytes: u64,
    totals: Vec<Option<u64>>,
    transferred: u64,
    started: Instant,
    last_emit: Instant,
    last_bytes: u64,
}

impl Progress {
    fn total(&self) -> Option<u64> {
        self.totals.iter().copied().sum()
    }

    fn known_total(&self) -> u64 {
        self.totals.iter().flatten().sum()
    }
}

/// The part file being filled, the hash of its bytes so far and its length.
struct PartState<'a> {
    file: &'a mut File,
    hasher: &'a mut Sha256,
    len: &'a mut u64,
}

struct Job {
    client: HubClient,
    store: ModelStore,
    request: DownloadRequest,
    sink: DownloadSink,
    cancel: Arc<AtomicBool>,
    tuning: Tuning,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

/// Parses `Content-Range: bytes <start>-<end>/<total>` or `bytes */<total>`.
fn content_range(value: &str) -> (Option<u64>, Option<u64>) {
    let Some(rest) = value.trim().strip_prefix("bytes ") else {
        return (None, None);
    };
    let Some((range, total)) = rest.split_once('/') else {
        return (None, None);
    };
    let start = range
        .split_once('-')
        .and_then(|(s, _)| s.trim().parse().ok());
    (start, total.trim().parse().ok())
}

/// The header a stored validator came from. Only validators of one kind are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum ValidatorKind {
    #[serde(rename = "etag")]
    ETag,
    #[serde(rename = "last_modified")]
    LastModified,
}

/// The validator of the response that started a part file, kept beside it.
#[derive(Debug, Serialize, Deserialize)]
struct ResumeRecord {
    /// The URL that was requested; a different URL means the part came from elsewhere.
    url: String,
    /// `scheme://host:port` of the response that served the bytes and gave the validator.
    origin: String,
    /// A strong `ETag`, else the `Last-Modified` value, verbatim.
    validator: String,
    /// Which of the two `validator` is.
    kind: ValidatorKind,
}

/// What the resume sidecar says about an existing part file.
enum PartOrigin {
    /// No readable record: resume without a validator.
    Unknown,
    /// The record of this URL.
    Recorded(ResumeRecord),
    /// A record of another URL: the part holds another file's bytes.
    Foreign,
}

/// The strong `ETag` and the `Last-Modified` of a response. A weak tag (`W/...`) is not kept:
/// it promises only equivalence, not the same bytes, and `If-Range` forbids it.
struct Validators {
    etag: Option<String>,
    last_modified: Option<String>,
}

impl Validators {
    fn of(response: &Response<Body>) -> Self {
        let read = |name| {
            header(response, name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        Self {
            etag: read("etag").filter(|v| !v.starts_with("W/") && !v.starts_with("w/")),
            last_modified: read("last-modified"),
        }
    }

    /// The one to store: the strong `ETag`, else the `Last-Modified`.
    fn preferred(self) -> Option<(ValidatorKind, String)> {
        match self {
            Self {
                etag: Some(tag), ..
            } => Some((ValidatorKind::ETag, tag)),
            Self {
                last_modified: Some(date),
                ..
            } => Some((ValidatorKind::LastModified, date)),
            _ => None,
        }
    }

    /// Whether the response names other bytes than `record`: only a validator of the record's
    /// kind is evidence, and a response without one proves nothing.
    fn contradict(&self, record: &ResumeRecord) -> bool {
        let same_kind = match record.kind {
            ValidatorKind::ETag => &self.etag,
            ValidatorKind::LastModified => &self.last_modified,
        };
        same_kind.as_ref().is_some_and(|v| *v != record.validator)
    }
}

/// Errors after which the partial file cannot be resumed.
fn discards_part(err: &ModelsError) -> bool {
    matches!(
        err,
        ModelsError::Hub(
            HubError::Integrity { .. } | HubError::SizeMismatch { .. } | HubError::TooLarge { .. }
        )
    )
}

impl Job {
    fn run(self, claim: Claim) -> Result<Vec<LocalModel>, ModelsError> {
        let started = Instant::now();
        let mut progress = Progress {
            bytes: 0,
            totals: vec![None; self.request.items.len()],
            transferred: 0,
            started,
            last_emit: started,
            last_bytes: 0,
        };
        let result = self.download_all(&mut progress);
        drop(claim);
        let event = match &result {
            Ok(models) => DownloadEvent::Done(models.clone()),
            Err(ModelsError::Cancelled) => DownloadEvent::Cancelled {
                bytes_kept: progress.bytes,
            },
            Err(err) => DownloadEvent::Error(err.duplicate()),
        };
        (self.sink)(event);
        result
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// The stored model for `item` when it can be reused as is.
    fn already_stored(&self, item: &DownloadItem) -> Option<LocalModel> {
        let model = self.store.get(&item.id)?;
        let manifest = model.manifest.as_ref()?;
        let size_ok = item.size.is_none_or(|s| s == model.size_bytes);
        let same = match &item.sha256 {
            Some(expected) => manifest.sha256.as_deref() == Some(expected.as_str()),
            None => manifest.source == item.source,
        };
        (size_ok && same).then_some(model)
    }

    /// Length of the part file worth resuming: none when it is longer than the expected size.
    fn usable_part_len(&self, item: &DownloadItem) -> u64 {
        let len = fs::metadata(self.store.part_path_for(&item.id)).map_or(0, |m| m.len());
        if item.size.is_some_and(|size| len > size) {
            0
        } else {
            len
        }
    }

    fn download_all(&self, p: &mut Progress) -> Result<Vec<LocalModel>, ModelsError> {
        let items = &self.request.items;
        let mut reused = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let stored = self.already_stored(item);
            match &stored {
                Some(model) => {
                    p.bytes += model.size_bytes;
                    p.totals[index] = Some(model.size_bytes);
                }
                None => {
                    p.bytes += self.usable_part_len(item);
                    p.totals[index] = item.size;
                }
            }
            reused.push(stored);
        }
        p.last_bytes = p.bytes;
        (self.sink)(DownloadEvent::Started {
            total: p.total(),
            resumed_from: p.bytes,
            files: items.len(),
        });
        self.check_known_total(p)?;
        self.check_free_space(&reused)?;
        let mut models = Vec::with_capacity(items.len());
        for (index, (item, stored)) in items.iter().zip(reused).enumerate() {
            match stored {
                Some(model) => models.push(model),
                None => models.push(self.fetch_file(index, item, p)?),
            }
        }
        Ok(models)
    }

    fn check_known_total(&self, p: &Progress) -> Result<(), HubError> {
        match self.request.max_bytes {
            Some(limit) if p.known_total() > limit => Err(HubError::TooLarge {
                limit,
                actual: p.known_total(),
            }),
            _ => Ok(()),
        }
    }

    /// Fails when the store's volume cannot take what is left to fetch. `stored` marks the
    /// files that are reused. Nothing is checked when a size is unknown or nothing is left, and
    /// a volume that cannot be asked does not block the download.
    fn check_free_space(&self, stored: &[Option<LocalModel>]) -> Result<(), ModelsError> {
        let mut remaining = 0u64;
        for (item, stored) in self.request.items.iter().zip(stored) {
            let Some(size) = item.size else {
                return Ok(());
            };
            if stored.is_none() {
                let left = size.saturating_sub(self.usable_part_len(item));
                remaining = remaining.saturating_add(left);
            }
        }
        if remaining == 0 {
            return Ok(());
        }
        let needed = remaining.saturating_add(SPACE_MARGIN.max(remaining.div_ceil(100)));
        match (self.tuning.available_bytes)(self.store.root()) {
            Ok(available) if needed > available => {
                Err(ModelsError::NotEnoughSpace { needed, available })
            }
            Ok(_) => Ok(()),
            Err(err) => {
                static LOGGED: Once = Once::new();
                LOGGED.call_once(|| {
                    log::warn!("cannot read the free space, downloading without the check: {err}");
                });
                Ok(())
            }
        }
    }

    fn fetch_file(
        &self,
        index: usize,
        item: &DownloadItem,
        p: &mut Progress,
    ) -> Result<LocalModel, ModelsError> {
        let part = self.store.part_path_for(&item.id);
        let filled = self.fill_part(index, item, &part, p);
        let (len, actual) = match filled {
            Ok(done) => done,
            Err(err) => {
                if discards_part(&err) {
                    let _ = fs::remove_file(&part);
                    self.store.remove_resume(&item.id);
                }
                return Err(err);
            }
        };
        let mismatch = match (item.size, &item.sha256) {
            (Some(expected), _) if expected != len => Some(HubError::SizeMismatch {
                expected,
                actual: len,
            }),
            (_, Some(expected)) if *expected != actual => Some(HubError::Integrity {
                expected: expected.clone(),
                actual: actual.clone(),
            }),
            _ => None,
        };
        if let Some(err) = mismatch {
            let _ = fs::remove_file(&part);
            self.store.remove_resume(&item.id);
            return Err(err.into());
        }
        let manifest = ModelManifest {
            source: item.source.clone(),
            size_bytes: len,
            verified: self.request.verified && item.sha256.is_some(),
            sha256: Some(actual),
            downloaded_at_unix: now_unix(),
            licence: self.request.licence.clone(),
        };
        self.store.finalize_file(&item.id, &manifest)
    }

    /// Brings the part file of `item` to its full length. Returns its length and SHA-256.
    fn fill_part(
        &self,
        index: usize,
        item: &DownloadItem,
        part: &Path,
        p: &mut Progress,
    ) -> Result<(u64, String), ModelsError> {
        if let Some(parent) = part.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(part)?;
        let mut len = self.usable_part_len(item);
        let mut resume = None;
        if len > 0 {
            match self.load_resume(item) {
                PartOrigin::Recorded(record) => resume = Some(record),
                PartOrigin::Unknown => {}
                PartOrigin::Foreign => {
                    p.bytes = p.bytes.saturating_sub(len);
                    len = 0;
                }
            }
        }
        if len == 0 {
            file.set_len(0)?;
            self.store.remove_resume(&item.id);
        }
        let mut hasher = Sha256::new();
        self.hash_existing(&mut file, &mut hasher, len)?;
        file.seek(SeekFrom::Start(len))?;
        if !(len > 0 && item.size == Some(len)) {
            let part = PartState {
                file: &mut file,
                hasher: &mut hasher,
                len: &mut len,
            };
            self.transfer(index, item, part, resume, p)?;
        }
        self.emit_progress(p, index, true);
        (self.sink)(DownloadEvent::Verifying { file_index: index });
        file.sync_all()?;
        Ok((len, to_hex(&hasher.finalize())))
    }

    fn hash_existing(
        &self,
        file: &mut File,
        hasher: &mut Sha256,
        len: u64,
    ) -> Result<(), ModelsError> {
        let mut buf = vec![0u8; CHUNK];
        let mut left = len;
        file.seek(SeekFrom::Start(0))?;
        while left > 0 {
            if self.is_cancelled() {
                return Err(ModelsError::Cancelled);
            }
            let want = usize::try_from(left).map_or(CHUNK, |l| l.min(CHUNK));
            file.read_exact(&mut buf[..want])?;
            hasher.update(&buf[..want]);
            left -= want as u64;
        }
        Ok(())
    }

    fn restart(
        file: &mut File,
        hasher: &mut Sha256,
        len: &mut u64,
        p: &mut Progress,
    ) -> Result<(), ModelsError> {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        *hasher = Sha256::new();
        p.bytes -= *len;
        *len = 0;
        Ok(())
    }

    /// Requests the rest of the part, with `resume`'s validator when it has one, and copies
    /// the body in; restarts from zero when the answer shows the part cannot be extended.
    fn transfer(
        &self,
        index: usize,
        item: &DownloadItem,
        part: PartState<'_>,
        mut resume: Option<ResumeRecord>,
        p: &mut Progress,
    ) -> Result<(), ModelsError> {
        let PartState { file, hasher, len } = part;
        let mut throttled = 0;
        for attempt in 1..=2 {
            let range_from = (*len > 0).then_some(*len);
            let if_range = resume
                .as_ref()
                .filter(|_| range_from.is_some())
                .map(|r| (r.origin.as_str(), r.validator.as_str()));
            let (mut response, origin) =
                self.request_file(index, item, range_from, if_range, &mut throttled, p)?;
            let code = response.status().as_u16();
            let range = header(&response, "content-range").map(|v| content_range(&v));
            let total = match (code, range_from) {
                (206, Some(from)) => {
                    let (start, total) = range.unwrap_or((None, None));
                    // A server that ignored `If-Range` still names the file it served.
                    let validators = Validators::of(&response);
                    let changed = resume
                        .as_ref()
                        .is_some_and(|r| origin == r.origin && validators.contradict(r));
                    if start != Some(from) || changed {
                        if attempt == 2 {
                            return Err(unexpected(code, "content range does not match"));
                        }
                        self.drop_resume(item, &mut resume);
                        Self::restart(file, hasher, len, p)?;
                        continue;
                    }
                    if resume.is_none() {
                        // Nothing protected the bytes already on disk; this response's
                        // validator protects the ones that follow from a later break.
                        self.save_resume(item, &origin, validators.preferred());
                    }
                    total
                }
                (200, _) => {
                    if *len > 0 {
                        Self::restart(file, hasher, len, p)?;
                    }
                    self.save_resume(item, &origin, Validators::of(&response).preferred());
                    header(&response, "content-length").and_then(|v| v.trim().parse().ok())
                }
                (416, Some(from)) => {
                    if range.and_then(|(_, total)| total) == Some(from) {
                        p.totals[index] = Some(from);
                        return Ok(());
                    }
                    if attempt == 2 {
                        return Err(unexpected(code, "range not satisfiable"));
                    }
                    self.drop_resume(item, &mut resume);
                    Self::restart(file, hasher, len, p)?;
                    continue;
                }
                _ => {
                    check_status(&mut response)?;
                    return Err(unexpected(code, "unexpected response"));
                }
            };
            if let Some(total) = total {
                if let Some(expected) = item.size
                    && expected != total
                {
                    return Err(HubError::SizeMismatch {
                        expected,
                        actual: total,
                    }
                    .into());
                }
                p.totals[index] = Some(total);
                self.check_known_total(p)?;
            }
            return self.copy_body(index, response, file, hasher, len, p);
        }
        Err(unexpected(0, "no usable response"))
    }

    /// Sends the file request and repeats it, unchanged, while the server answers `429` or
    /// `503`. `throttled` counts those answers over the whole file; at [`MAX_THROTTLED`] the
    /// answer is returned for the caller to fail with.
    fn request_file(
        &self,
        index: usize,
        item: &DownloadItem,
        range_from: Option<u64>,
        if_range: Option<(&str, &str)>,
        throttled: &mut u32,
        p: &mut Progress,
    ) -> Result<(Response<Body>, String), ModelsError> {
        loop {
            let (response, origin) =
                self.client
                    .get_with_validator(&item.url, &[], range_from, if_range)?;
            let status = response.status().as_u16();
            if !matches!(status, 429 | 503) {
                return Ok((response, origin));
            }
            *throttled += 1;
            if *throttled >= MAX_THROTTLED {
                return Ok((response, origin));
            }
            let wait = self.tuning.wait_for(retry_after(&response), *throttled);
            // The connection is not held through the wait.
            drop(response);
            (self.sink)(DownloadEvent::Waiting {
                retry_in_secs: wait.as_secs() + u64::from(wait.subsec_nanos() > 0),
                attempt: *throttled,
                status,
            });
            self.wait_unless_cancelled(wait)?;
            self.report_progress(p, index);
        }
    }

    fn wait_unless_cancelled(&self, wait: Duration) -> Result<(), ModelsError> {
        let started = Instant::now();
        loop {
            if self.is_cancelled() {
                return Err(ModelsError::Cancelled);
            }
            let left = wait.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(CANCEL_POLL));
        }
    }

    /// What the resume sidecar of `item` says about its part file. An unreadable record is
    /// deleted and the part resumes without a validator; a record of another URL is
    /// [`PartOrigin::Foreign`], and the caller discards the part with it.
    fn load_resume(&self, item: &DownloadItem) -> PartOrigin {
        let Ok(bytes) = fs::read(self.store.resume_path_for(&item.id)) else {
            return PartOrigin::Unknown;
        };
        match serde_json::from_slice::<ResumeRecord>(&bytes) {
            Ok(record) if record.url == item.url => PartOrigin::Recorded(record),
            Ok(_) => PartOrigin::Foreign,
            Err(err) => {
                log::debug!("ignoring unreadable resume sidecar of {}: {err}", item.id);
                self.store.remove_resume(&item.id);
                PartOrigin::Unknown
            }
        }
    }

    /// Records the validator of the response that starts or first extends a part file; none
    /// to record removes the sidecar so a stale one never meets a new part.
    fn save_resume(
        &self,
        item: &DownloadItem,
        origin: &str,
        validator: Option<(ValidatorKind, String)>,
    ) {
        let Some((kind, validator)) = validator else {
            self.store.remove_resume(&item.id);
            return;
        };
        let record = ResumeRecord {
            url: item.url.clone(),
            origin: origin.to_owned(),
            validator,
            kind,
        };
        let saved = serde_json::to_vec(&record)
            .map_err(std::io::Error::other)
            .and_then(|json| {
                frust_paths::atomic_write(&self.store.resume_path_for(&item.id), &json)
            });
        if let Err(err) = saved {
            log::warn!("cannot write resume sidecar: {err}");
            self.store.remove_resume(&item.id);
        }
    }

    fn drop_resume(&self, item: &DownloadItem, resume: &mut Option<ResumeRecord>) {
        self.store.remove_resume(&item.id);
        *resume = None;
    }

    fn copy_body(
        &self,
        index: usize,
        response: Response<Body>,
        file: &mut File,
        hasher: &mut Sha256,
        len: &mut u64,
        p: &mut Progress,
    ) -> Result<(), ModelsError> {
        let mut reader = response.into_body().into_reader();
        let mut buf = vec![0u8; CHUNK];
        loop {
            if self.is_cancelled() {
                file.flush()?;
                return Err(ModelsError::Cancelled);
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(HubError::Transport(err.to_string()).into()),
            };
            let after = p.bytes + n as u64;
            if let Some(limit) = self.request.max_bytes
                && after > limit
            {
                return Err(HubError::TooLarge {
                    limit,
                    actual: after,
                }
                .into());
            }
            file.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            *len += n as u64;
            p.bytes = after;
            p.transferred += n as u64;
            self.emit_progress(p, index, false);
        }
    }

    fn emit_progress(&self, p: &mut Progress, index: usize, file_done: bool) {
        let now = Instant::now();
        let due = now.duration_since(p.last_emit) >= PROGRESS_INTERVAL
            || p.bytes.saturating_sub(p.last_bytes) >= PROGRESS_BYTES;
        if due || (file_done && p.bytes != p.last_bytes) {
            self.report_progress(p, index);
        }
    }

    fn report_progress(&self, p: &mut Progress, index: usize) {
        let now = Instant::now();
        let elapsed = now.duration_since(p.started).as_secs_f64();
        let bytes_per_sec = if elapsed > 0.0 {
            (p.transferred as f64 / elapsed) as u64
        } else {
            0
        };
        p.last_emit = now;
        p.last_bytes = p.bytes;
        (self.sink)(DownloadEvent::Progress {
            bytes: p.bytes,
            total: p.total(),
            bytes_per_sec,
            file_index: index,
        });
    }
}

fn unexpected(code: u16, why: &str) -> ModelsError {
    HubError::Status {
        code,
        body_excerpt: why.to_owned(),
    }
    .into()
}

/// The integration tests' loopback server, for the tests here that need a crate-private seam.
#[cfg(test)]
#[allow(dead_code)]
#[path = "../tests/support/http_fixture.rs"]
mod http_fixture;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_forms() {
        assert_eq!(content_range("bytes 10-99/100"), (Some(10), Some(100)));
        assert_eq!(content_range("bytes */100"), (None, Some(100)));
        assert_eq!(content_range("bytes 0-9/*"), (Some(0), None));
        assert_eq!(content_range("items 0-1/2"), (None, None));
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(to_hex(&[0x00, 0xab, 0x7f]), "00ab7f");
    }

    #[test]
    fn url_policy() {
        assert!(check_url("https://example.com/x").is_ok());
        assert!(check_url("http://127.0.0.1:9/x").is_ok());
        assert!(check_url("http://[::1]:9/x").is_ok());
        assert_eq!(
            check_url("http://example.com/x"),
            Err(HubError::InsecureUrl)
        );
        assert_eq!(check_url("file:///etc/passwd"), Err(HubError::InsecureUrl));
    }

    #[test]
    fn waits_double_and_are_clamped() {
        let tuning = Tuning::default();
        let secs = Duration::from_secs;
        let waits: Vec<_> = (1..=5).map(|n| tuning.wait_for(None, n)).collect();
        assert_eq!(waits, [secs(2), secs(4), secs(8), secs(16), secs(32)]);
        assert_eq!(tuning.wait_for(Some(Duration::ZERO), 1), secs(1));
        assert_eq!(tuning.wait_for(Some(secs(7)), 4), secs(7));
        assert_eq!(tuning.wait_for(Some(secs(u64::MAX)), 1), secs(300));
        assert_eq!(tuning.wait_for(None, u32::MAX), secs(300));
    }

    mod limits {
        use super::super::http_fixture::{BLOB, Fixture};
        use super::*;
        use std::path::PathBuf;
        use std::sync::Mutex;
        use std::sync::atomic::AtomicUsize;

        const MIB: u64 = 1024 * 1024;

        struct Temp(PathBuf);

        impl Temp {
            fn new() -> Self {
                static COUNTER: AtomicUsize = AtomicUsize::new(0);
                let n = COUNTER.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir()
                    .join(format!("frust-models-limits-{}-{n}", std::process::id()));
                fs::create_dir_all(&dir).unwrap();
                Self(dir)
            }

            fn store(&self) -> ModelStore {
                ModelStore::with_root(self.0.clone()).unwrap()
            }
        }

        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        fn id() -> ModelId {
            "mirror/tiny/model.gguf".parse().unwrap()
        }

        fn request(fx: &Fixture, size: Option<u64>) -> DownloadRequest {
            DownloadRequest::from_url(format!("{}/blobs/{BLOB}", fx.cdn), id(), None, size).unwrap()
        }

        fn stage_part(store: &ModelStore, bytes: &[u8]) {
            let part = store.part_path_for(&id());
            fs::create_dir_all(part.parent().unwrap()).unwrap();
            fs::write(part, bytes).unwrap();
        }

        fn run(
            store: &ModelStore,
            request: DownloadRequest,
            tuning: Tuning,
        ) -> (Result<Vec<LocalModel>, ModelsError>, Vec<DownloadEvent>) {
            let events: Arc<Mutex<Vec<DownloadEvent>>> = Arc::default();
            let record = events.clone();
            let sink: DownloadSink = Arc::new(move |e| record.lock().unwrap().push(e));
            let client = HubClient::new().unwrap();
            let result = Downloader::start_with(&client, store, request, sink, tuning)
                .unwrap()
                .wait();
            let events = std::mem::take(&mut *events.lock().unwrap());
            (result, events)
        }

        fn with_space(available_bytes: fn(&Path) -> io::Result<u64>) -> Tuning {
            Tuning {
                available_bytes,
                ..Tuning::default()
            }
        }

        fn no_space(_: &Path) -> io::Result<u64> {
            Ok(0)
        }

        /// 2 MiB and the margin.
        fn room_for_two_mib(_: &Path) -> io::Result<u64> {
            Ok(2 * MIB + SPACE_MARGIN)
        }

        fn unanswerable(_: &Path) -> io::Result<u64> {
            Err(ErrorKind::Unsupported.into())
        }

        #[test]
        fn a_download_that_cannot_fit_fails_before_any_request() {
            let fx = Fixture::start();
            let tmp = Temp::new();
            let store = tmp.store();
            let req = request(&fx, Some(3 * MIB));
            let (result, events) = run(&store, req, with_space(room_for_two_mib));
            let expected = (3 * MIB + SPACE_MARGIN, 2 * MIB + SPACE_MARGIN);
            assert!(matches!(
                result,
                Err(ModelsError::NotEnoughSpace { needed, available })
                    if (needed, available) == expected
            ));
            assert!(matches!(
                events.last(),
                Some(DownloadEvent::Error(ModelsError::NotEnoughSpace { needed, available }))
                    if (*needed, *available) == expected
            ));
            assert!(fx.log().is_empty(), "{:?}", fx.log());
            let text = result.unwrap_err().to_string();
            assert!(text.contains(&expected.0.to_string()), "{text}");
            assert!(text.contains(&expected.1.to_string()), "{text}");
        }

        #[test]
        fn a_resumed_download_needs_only_the_remaining_bytes() {
            let fx = Fixture::start();
            let tmp = Temp::new();
            let store = tmp.store();
            stage_part(&store, &fx.file(BLOB).bytes[..MIB as usize]);
            let req = request(&fx, Some(3 * MIB));
            let (result, _) = run(&store, req, with_space(room_for_two_mib));
            let models = result.unwrap();
            assert_eq!(fs::read(&models[0].path).unwrap(), fx.file(BLOB).bytes);

            // A stored file needs nothing, whatever the volume says.
            let req = request(&fx, Some(3 * MIB));
            run(&store, req, with_space(no_space)).0.unwrap();
        }

        #[test]
        fn an_unknown_size_or_an_unanswerable_volume_skips_the_check() {
            let fx = Fixture::start();
            let tmp = Temp::new();
            let store = tmp.store();
            run(&store, request(&fx, None), with_space(no_space))
                .0
                .unwrap();
            store.remove(&id()).unwrap();
            let req = request(&fx, Some(3 * MIB));
            run(&store, req, with_space(unanswerable)).0.unwrap();
        }

        fn quick() -> Tuning {
            Tuning {
                base_delay: Duration::from_millis(200),
                min_wait: Duration::from_millis(1),
                ..Tuning::default()
            }
        }

        fn waits(events: &[DownloadEvent]) -> Vec<(u32, u16)> {
            events
                .iter()
                .filter_map(|e| match e {
                    DownloadEvent::Waiting {
                        attempt, status, ..
                    } => Some((*attempt, *status)),
                    _ => None,
                })
                .collect()
        }

        #[test]
        fn a_503_without_retry_after_waits_longer_each_time() {
            let fx = Fixture::start();
            let tmp = Temp::new();
            fx.script(503, &[]);
            fx.script(503, &[]);
            let (result, events) = run(&tmp.store(), request(&fx, None), quick());
            result.unwrap();
            assert_eq!(waits(&events), [(1, 503), (2, 503)]);
            let at: Vec<_> = fx.log().iter().map(|l| l.at).collect();
            assert_eq!(at.len(), 3);
            let (first, second) = (at[1] - at[0], at[2] - at[1]);
            assert!(first >= Duration::from_millis(200), "{first:?}");
            assert!(second >= Duration::from_millis(400), "{second:?}");
            assert!(second > first, "{first:?} then {second:?}");
        }

        #[test]
        fn the_sixth_503_fails_with_the_status_error() {
            let fx = Fixture::start();
            let tmp = Temp::new();
            for _ in 0..6 {
                fx.script(503, &[]);
            }
            let tuning = Tuning {
                base_delay: Duration::from_millis(1),
                ..quick()
            };
            let (result, events) = run(&tmp.store(), request(&fx, None), tuning);
            assert!(matches!(
                result,
                Err(ModelsError::Hub(HubError::Status { code: 503, .. }))
            ));
            assert_eq!(waits(&events).len(), 5);
            assert_eq!(fx.log().len(), 6);
        }
    }

    mod resume {
        use super::*;
        use std::collections::HashMap;
        use std::io::BufRead;
        use std::net::{SocketAddr, TcpListener, TcpStream};
        use std::path::PathBuf;
        use std::sync::atomic::AtomicUsize;
        use std::sync::{Mutex, Once};

        static COUNTER: AtomicUsize = AtomicUsize::new(0);

        struct Temp(PathBuf);

        impl Temp {
            fn new() -> Self {
                let n = COUNTER.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir()
                    .join(format!("frust-models-resume-{}-{n}", std::process::id()));
                fs::create_dir_all(&dir).unwrap();
                Self(dir)
            }
        }

        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        type Headers = HashMap<String, String>;

        /// What the loopback server knows about the one file it serves.
        struct Served {
            body: Vec<u8>,
            etag: Option<String>,
            last_modified: Option<String>,
            /// Send only this many body bytes, then close (a transfer that breaks).
            truncate_to: Option<usize>,
            /// Answer `If-Range` as RFC 9110 says; when false, ignore it.
            honour_if_range: bool,
        }

        struct Server {
            addr: SocketAddr,
            served: Arc<Mutex<Served>>,
            seen: Arc<Mutex<Vec<Headers>>>,
        }

        fn body_of(seed: u8, len: usize) -> Vec<u8> {
            (0..len).map(|i| (i as u8).wrapping_add(seed)).collect()
        }

        fn read_request(stream: &TcpStream) -> Option<Headers> {
            let mut reader = std::io::BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let mut headers = Headers::new();
            loop {
                line.clear();
                reader.read_line(&mut line).ok()?;
                let line = line.trim_end();
                if line.is_empty() {
                    return Some(headers);
                }
                let (k, v) = line.split_once(':')?;
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
            }
        }

        fn serve(served: Served) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let served = Arc::new(Mutex::new(served));
            let seen: Arc<Mutex<Vec<Headers>>> = Arc::default();
            let (state, log) = (served.clone(), seen.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let Some(headers) = read_request(&stream) else {
                        continue;
                    };
                    let s = state.lock().unwrap();
                    let current = s.etag.clone().or_else(|| s.last_modified.clone());
                    let mut from = headers
                        .get("range")
                        .and_then(|r| r.strip_prefix("bytes="))
                        .and_then(|r| r.strip_suffix('-'))
                        .and_then(|r| r.parse::<usize>().ok());
                    if s.honour_if_range
                        && let Some(v) = headers.get("if-range")
                        && Some(v) != current.as_ref()
                    {
                        from = None;
                    }
                    let total = s.body.len();
                    let (status, start) = match from {
                        Some(f) if f < total => (
                            format!(
                                "206 Partial Content\r\nContent-Range: bytes {f}-{}/{total}",
                                total - 1
                            ),
                            f,
                        ),
                        _ => ("200 OK".to_owned(), 0),
                    };
                    let mut head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        total - start
                    );
                    if let Some(e) = &s.etag {
                        head.push_str(&format!("ETag: {e}\r\n"));
                    }
                    if let Some(m) = &s.last_modified {
                        head.push_str(&format!("Last-Modified: {m}\r\n"));
                    }
                    head.push_str("\r\n");
                    let body = &s.body[start..];
                    let sent = s.truncate_to.map_or(body.len(), |t| t.min(body.len()));
                    // Recorded before the response goes out: a client is done as soon as
                    // it has `Content-Length` bytes, and the test then reads `seen`.
                    log.lock().unwrap().push(headers);
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body[..sent]);
                }
            });
            Server { addr, served, seen }
        }

        fn fixture(body: Vec<u8>, etag: Option<&str>, last_modified: Option<&str>) -> Server {
            serve(Served {
                body,
                etag: etag.map(str::to_owned),
                last_modified: last_modified.map(str::to_owned),
                truncate_to: None,
                honour_if_range: true,
            })
        }

        fn download(server: &Server, store: &ModelStore) -> Result<Vec<LocalModel>, ModelsError> {
            let url = format!("http://{}/m.onnx", server.addr);
            let id: ModelId = "ns/repo/m.onnx".parse().unwrap();
            let request = DownloadRequest::from_url(url, id, None, None).unwrap();
            let sink: DownloadSink = Arc::new(|_| {});
            let client = HubClient::new().unwrap();
            Downloader::start(&client, store, request, sink)?.wait()
        }

        fn id() -> ModelId {
            "ns/repo/m.onnx".parse().unwrap()
        }

        fn breaks_after(server: &Server, n: usize) {
            server.served.lock().unwrap().truncate_to = Some(n);
        }

        fn heals(server: &Server) {
            server.served.lock().unwrap().truncate_to = None;
        }

        #[test]
        fn unchanged_file_resumes_with_if_range_and_appends() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let body = body_of(1, 3000);
            let server = fixture(body.clone(), Some("\"v1\""), None);
            breaks_after(&server, 1200);
            assert!(download(&server, &store).is_err());
            assert_eq!(store.in_progress(), vec![(id(), 1200)]);
            heals(&server);
            let done = download(&server, &store).unwrap();
            assert_eq!(fs::read(&done[0].path).unwrap(), body);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[0].get("if-range"), None);
            assert_eq!(
                seen[1].get("range").map(String::as_str),
                Some("bytes=1200-")
            );
            assert_eq!(seen[1].get("if-range").map(String::as_str), Some("\"v1\""));
            assert_eq!(seen.len(), 2);
        }

        #[test]
        fn file_changed_between_attempts_restarts_and_ends_correct() {
            for honour in [true, false] {
                let tmp = Temp::new();
                let store = ModelStore::with_root(tmp.0.clone()).unwrap();
                let server = fixture(body_of(1, 3000), Some("\"v1\""), None);
                server.served.lock().unwrap().honour_if_range = honour;
                breaks_after(&server, 1000);
                assert!(download(&server, &store).is_err());
                let new_body = body_of(9, 3000);
                {
                    let mut s = server.served.lock().unwrap();
                    s.body = new_body.clone();
                    s.etag = Some("\"v2\"".into());
                    s.truncate_to = None;
                }
                let done = download(&server, &store).unwrap();
                assert_eq!(
                    fs::read(&done[0].path).unwrap(),
                    new_body,
                    "honour={honour}"
                );
                assert_eq!(done[0].manifest.as_ref().unwrap().size_bytes, 3000);
            }
        }

        #[test]
        fn weak_etag_is_not_used_and_last_modified_is() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let server = fixture(body_of(1, 2000), Some("W/\"weak\""), None);
            breaks_after(&server, 500);
            assert!(download(&server, &store).is_err());
            assert!(!store.resume_path_for(&id()).exists());
            heals(&server);
            download(&server, &store).unwrap();
            assert_eq!(server.seen.lock().unwrap()[1].get("if-range"), None);

            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let date = "Wed, 21 Oct 2026 07:28:00 GMT";
            let server = fixture(body_of(1, 2000), Some("W/\"weak\""), Some(date));
            breaks_after(&server, 500);
            assert!(download(&server, &store).is_err());
            heals(&server);
            server.served.lock().unwrap().etag = None;
            download(&server, &store).unwrap();
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[1].get("if-range").map(String::as_str), Some(date));
        }

        #[test]
        fn no_stored_validator_resumes_as_before() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let body = body_of(2, 2000);
            let server = fixture(body.clone(), None, None);
            let part = store.part_path_for(&id());
            fs::create_dir_all(part.parent().unwrap()).unwrap();
            fs::write(&part, &body[..700]).unwrap();
            let done = download(&server, &store).unwrap();
            assert_eq!(fs::read(&done[0].path).unwrap(), body);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[0].get("range").map(String::as_str), Some("bytes=700-"));
            assert_eq!(seen[0].get("if-range"), None);
        }

        #[test]
        fn sidecar_lifecycle() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let server = fixture(body_of(1, 2000), Some("\"v1\""), None);
            breaks_after(&server, 600);
            assert!(download(&server, &store).is_err());
            let sidecar = store.resume_path_for(&id());
            assert!(sidecar.exists());
            // Ignored by the store's listing.
            assert!(store.list().is_empty());
            assert_eq!(store.in_progress(), vec![(id(), 600)]);
            assert_eq!(store.total_bytes(), 0);
            // Removed on finalise.
            heals(&server);
            download(&server, &store).unwrap();
            assert!(!sidecar.exists());
            assert_eq!(store.list().len(), 1);
            // Removed with the model.
            fs::write(&sidecar, "{}").unwrap();
            store.remove(&id()).unwrap();
            assert!(!sidecar.exists());
        }

        fn write_record(store: &ModelStore, record: &ResumeRecord) {
            fs::write(
                store.resume_path_for(&id()),
                serde_json::to_vec(record).unwrap(),
            )
            .unwrap();
        }

        fn stage_part(store: &ModelStore, bytes: &[u8]) {
            let part = store.part_path_for(&id());
            fs::create_dir_all(part.parent().unwrap()).unwrap();
            fs::write(&part, bytes).unwrap();
        }

        fn origin_of(server: &Server) -> String {
            format!("http://127.0.0.1:{}", server.addr.port())
        }

        #[test]
        fn a_record_of_another_url_discards_the_part_and_restarts() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let body = body_of(3, 2000);
            let server = fixture(body.clone(), Some("\"v1\""), None);
            stage_part(&store, &body_of(77, 400));
            write_record(
                &store,
                &ResumeRecord {
                    url: format!("http://{}/other.onnx", server.addr),
                    origin: origin_of(&server),
                    validator: "\"v1\"".into(),
                    kind: ValidatorKind::ETag,
                },
            );
            let done = download(&server, &store).unwrap();
            assert_eq!(fs::read(&done[0].path).unwrap(), body);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[0].get("range"), None);
            assert_eq!(seen[0].get("if-range"), None);
            assert!(!store.resume_path_for(&id()).exists());
        }

        #[test]
        fn a_garbage_record_is_ignored_and_removed() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let body = body_of(5, 2000);
            let server = fixture(body.clone(), None, None);
            stage_part(&store, &body[..400]);
            fs::write(store.resume_path_for(&id()), b"not a record").unwrap();
            breaks_after(&server, 300);
            assert!(download(&server, &store).is_err());
            assert!(!store.resume_path_for(&id()).exists());
            assert_eq!(store.in_progress(), vec![(id(), 700)]);
            heals(&server);
            let done = download(&server, &store).unwrap();
            assert_eq!(fs::read(&done[0].path).unwrap(), body);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[0].get("range").map(String::as_str), Some("bytes=400-"));
            assert_eq!(seen[0].get("if-range"), None);
        }

        #[test]
        fn a_resume_without_a_record_records_the_206_validator() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let body = body_of(4, 3000);
            let server = fixture(body.clone(), Some("\"v1\""), None);
            stage_part(&store, &body[..700]);
            breaks_after(&server, 500);
            assert!(download(&server, &store).is_err());
            let record: ResumeRecord =
                serde_json::from_slice(&fs::read(store.resume_path_for(&id())).unwrap()).unwrap();
            assert_eq!(record.validator, "\"v1\"");
            assert_eq!(record.kind, ValidatorKind::ETag);
            let new_body = body_of(9, 3000);
            {
                let mut s = server.served.lock().unwrap();
                s.body = new_body.clone();
                s.etag = Some("\"v2\"".into());
                s.truncate_to = None;
            }
            let done = download(&server, &store).unwrap();
            assert_eq!(fs::read(&done[0].path).unwrap(), new_body);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[1].get("if-range").map(String::as_str), Some("\"v1\""));
        }

        /// A stored `Last-Modified`, then a resume whose `206` (If-Range ignored) carries `etag`
        /// and `last_modified`. Returns the requests the resume made and the stored bytes.
        fn resume_after_last_modified(
            etag: Option<&str>,
            last_modified: Option<&str>,
            new_body: Option<Vec<u8>>,
        ) -> (usize, Vec<u8>) {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let date = "Wed, 21 Oct 2026 07:28:00 GMT";
            let server = fixture(body_of(6, 2000), None, Some(date));
            server.served.lock().unwrap().honour_if_range = false;
            breaks_after(&server, 500);
            assert!(download(&server, &store).is_err());
            {
                let mut s = server.served.lock().unwrap();
                s.etag = etag.map(str::to_owned);
                s.last_modified = last_modified.map(str::to_owned);
                if let Some(body) = new_body {
                    s.body = body;
                }
                s.truncate_to = None;
            }
            let done = download(&server, &store).unwrap();
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[1].get("if-range").map(String::as_str), Some(date));
            (seen.len() - 1, fs::read(&done[0].path).unwrap())
        }

        #[test]
        fn a_stored_last_modified_is_compared_only_with_a_last_modified() {
            let date = "Wed, 21 Oct 2026 07:28:00 GMT";
            // Same date, and a strong tag the record never saw: no evidence, so it appends.
            let (requests, bytes) = resume_after_last_modified(Some("\"x\""), Some(date), None);
            assert_eq!((requests, bytes), (1, body_of(6, 2000)));
            // A strong tag and no date: still no evidence.
            let (requests, bytes) = resume_after_last_modified(Some("\"x\""), None, None);
            assert_eq!((requests, bytes), (1, body_of(6, 2000)));
            // Another date is evidence: it restarts and ends with the new file.
            let later = "Thu, 22 Oct 2026 07:28:00 GMT";
            let new_body = body_of(8, 2000);
            let (requests, bytes) =
                resume_after_last_modified(Some("\"x\""), Some(later), Some(new_body.clone()));
            assert_eq!((requests, bytes), (2, new_body));
        }

        /// Debug lines this crate logged in this test binary, from any thread.
        static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

        fn logged() -> std::sync::MutexGuard<'static, Vec<String>> {
            LOGGED.lock().unwrap_or_else(|e| e.into_inner())
        }

        struct Capture;

        impl log::Log for Capture {
            fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
                metadata.level() == log::Level::Debug
                    && metadata.target().starts_with("frust_models")
            }

            fn log(&self, record: &log::Record<'_>) {
                if self.enabled(record.metadata()) {
                    logged().push(record.args().to_string());
                }
            }

            fn flush(&self) {}
        }

        fn capture_logs() {
            static INSTALL: Once = Once::new();
            INSTALL.call_once(|| {
                log::set_logger(&Capture).unwrap();
                log::set_max_level(log::LevelFilter::Debug);
            });
        }

        #[test]
        fn a_validator_of_another_origin_is_withheld_and_logged_once() {
            capture_logs();
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let body = body_of(2, 2000);
            let server = fixture(body.clone(), Some("\"v1\""), None);
            stage_part(&store, &body[..400]);
            let stale = "http://127.0.0.1:1";
            write_record(
                &store,
                &ResumeRecord {
                    url: format!("http://{}/m.onnx", server.addr),
                    origin: stale.into(),
                    validator: "\"v1\"".into(),
                    kind: ValidatorKind::ETag,
                },
            );
            let done = download(&server, &store).unwrap();
            assert_eq!(fs::read(&done[0].path).unwrap(), body);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen[0].get("range").map(String::as_str), Some("bytes=400-"));
            assert_eq!(seen[0].get("if-range"), None);
            let served_by = origin_of(&server);
            let lines = logged().clone();
            let withheld = lines
                .iter()
                .filter(|l| l.contains("If-Range not sent") && l.contains(&served_by))
                .count();
            assert_eq!(withheld, 1, "{lines:?}");
        }

        #[test]
        fn a_discarded_part_takes_its_sidecar_with_it() {
            let tmp = Temp::new();
            let store = ModelStore::with_root(tmp.0.clone()).unwrap();
            let server = fixture(body_of(1, 2000), Some("\"v1\""), None);
            let url = format!("http://{}/m.onnx", server.addr);
            let request = DownloadRequest::from_url(url, id(), Some("0".repeat(64)), None).unwrap();
            let sink: DownloadSink = Arc::new(|_| {});
            let client = HubClient::new().unwrap();
            let err = Downloader::start(&client, &store, request, sink)
                .unwrap()
                .wait()
                .unwrap_err();
            assert!(matches!(err, ModelsError::Hub(HubError::Integrity { .. })));
            assert!(!store.part_path_for(&id()).exists());
            assert!(!store.resume_path_for(&id()).exists());
        }
    }
}
