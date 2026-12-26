//! Async upscale jobs (R03).
//!
//! An upscale request is submitted once; the remote task id and status
//! are kept in a local JSON file (never the key or any image bytes), so
//! after a restart the job can still be queried and resumed. Submitting
//! the same request again is refused and sends no second POST. Statuses
//! cover queued, running, done, failed, timeout and cancelled; terminal
//! statuses never change, late or mismatched task answers are refused,
//! and a record is only queried on the service that created it. A submit
//! whose answer timed out, failed on the transport, was unreadable or
//! carried no task id keeps a record without a task id, so the request
//! is not posted again; the `Idempotency-Key` header is sent as well.
//! Tests use a replay transport and offline fixtures, never a real
//! service.

use crate::assistant::provider::{BaseUrl, ConfigError, Secret, Transport, TransportError};
use crate::net::{HttpRequest, HttpResponse};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The file jobs are persisted in, inside the store directory.
pub const STORE_FILE: &str = "upscale-jobs.json";
/// The store format this version reads and writes.
pub const STORE_VERSION: u32 = 1;
/// The API paths under the configured base URL.
const JOBS_PATH: &str = "/upscale/jobs";
/// The most characters a task id or a request text field may have.
const MAX_CHARS: usize = 128;
/// The largest enlargement factor a request may ask for.
const MAX_FACTOR: u32 = 16;

/// The state of one upscale job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    /// Waiting for the service to start the job.
    Queued,
    /// The service is enlarging the asset.
    Running,
    /// The enlarged asset is ready.
    Done,
    /// The service refused or could not finish the job.
    Failed,
    /// The service reported a timeout, or submit got no answer in time.
    Timeout,
    /// The job was cancelled (or the service reported it cancelled).
    Cancelled,
}

impl JobStatus {
    /// Every status, in lifecycle order.
    pub const ALL: [JobStatus; 6] = [
        JobStatus::Queued,
        JobStatus::Running,
        JobStatus::Done,
        JobStatus::Failed,
        JobStatus::Timeout,
        JobStatus::Cancelled,
    ];

    /// The status name stored on disk and returned by the service.
    pub fn as_str(self) -> &'static str {
        match self {
            JobStatus::Queued => "queued",
            JobStatus::Running => "running",
            JobStatus::Done => "done",
            JobStatus::Failed => "failed",
            JobStatus::Timeout => "timeout",
            JobStatus::Cancelled => "cancelled",
        }
    }

    /// Read a status name without regard to case; `canceled` is accepted
    /// as an alias of `cancelled`.
    pub fn parse(text: &str) -> Option<JobStatus> {
        match text.trim().to_ascii_lowercase().as_str() {
            "queued" => Some(JobStatus::Queued),
            "running" => Some(JobStatus::Running),
            "done" => Some(JobStatus::Done),
            "failed" => Some(JobStatus::Failed),
            "timeout" => Some(JobStatus::Timeout),
            "cancelled" | "canceled" => Some(JobStatus::Cancelled),
            _ => None,
        }
    }

    /// Whether the job will not change again.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            JobStatus::Done | JobStatus::Failed | JobStatus::Timeout | JobStatus::Cancelled
        )
    }
}

/// A request to upscale one asset. It holds no key, no header and no
/// image data: only what identifies the job and how to enlarge it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpscaleRequest {
    /// Which document the asset belongs to.
    pub document_id: String,
    /// SHA-256 of the source asset, 64 hex characters.
    pub asset_sha256: String,
    /// Enlargement factor, from 1 to 16.
    pub factor: u32,
    /// The upscale model id.
    pub model: String,
}

impl UpscaleRequest {
    pub(super) fn validate(&self) -> Result<(), JobError> {
        if !valid_text(&self.document_id) {
            return Err(JobError::InvalidRequest("document_id"));
        }
        if !valid_sha256(&self.asset_sha256) {
            return Err(JobError::InvalidRequest("asset_sha256"));
        }
        if self.factor == 0 || self.factor > MAX_FACTOR {
            return Err(JobError::InvalidRequest("factor"));
        }
        if !valid_text(&self.model) {
            return Err(JobError::InvalidRequest("model"));
        }
        Ok(())
    }
}

/// One persisted upscale job. It never holds the key, request headers or
/// any image data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobRecord {
    /// Normalized base URL of the service that owns the task.
    pub service: String,
    /// SHA-256 hex of the canonical request; also the `Idempotency-Key`
    /// sent on submit.
    pub request_key: String,
    /// The remote task id; `None` when no id came back (submit timed out
    /// or its answer was unusable).
    pub task_id: Option<String>,
    pub document_id: String,
    pub asset_sha256: String,
    pub factor: u32,
    pub model: String,
    pub status: JobStatus,
}

impl JobRecord {
    /// Whether this record is still the job of `request` on `base`.
    pub fn matches_request(&self, base: &BaseUrl, request: &UpscaleRequest) -> bool {
        self.service == base.to_string() && self.request_key == request_key(base, request)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFile {
    version: u32,
    jobs: Vec<JobRecord>,
}

/// Why an upscale job operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    /// The base URL is not usable.
    Config(ConfigError),
    /// A request field or the key is empty or not usable:
    /// `document_id`, `asset_sha256`, `factor`, `model`, `task_id` or
    /// `secret`.
    InvalidRequest(&'static str),
    /// The same request is already known. No POST was sent; `record` is
    /// the job kept locally.
    Duplicate { record: JobRecord },
    /// No local job has this task id.
    UnknownTask(String),
    /// The job belongs to another service; nothing was sent.
    ServiceMismatch,
    /// A late, mismatched or backward answer was refused and the stored
    /// status was kept.
    StaleTask,
    /// The service answered with a non-success status.
    Http { status: u16 },
    /// No answer came in time.
    Timeout,
    /// The request could not be sent; the message is fixed and carries
    /// neither the key nor the URL.
    Transport(String),
    /// The answer did not have the expected JSON shape.
    Malformed(&'static str),
    /// The local job file could not be read or written.
    Store(String),
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JobError::Config(_) => f.write_str("invalid connection settings"),
            JobError::InvalidRequest(field) => write!(f, "invalid request field: {field}"),
            JobError::Duplicate { .. } => f.write_str("the request was already submitted"),
            JobError::UnknownTask(_) => f.write_str("unknown upscale task"),
            JobError::ServiceMismatch => f.write_str("the task belongs to another service"),
            JobError::StaleTask => f.write_str("the task answer is stale"),
            JobError::Http { status } => write!(f, "the service answered with status {status}"),
            JobError::Timeout => f.write_str("the service did not answer in time"),
            JobError::Transport(_) => f.write_str("the request could not be sent"),
            JobError::Malformed(field) => write!(f, "malformed service answer: {field}"),
            JobError::Store(_) => f.write_str("the local job store is not usable"),
        }
    }
}

/// What one [`JobStore::resume`] pass changed and what it could not check.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResumeReport {
    /// Jobs whose query succeeded, in store order.
    pub updated: Vec<JobRecord>,
    /// Active jobs whose query failed, with the task id and the error.
    /// Their stored status is unchanged.
    pub failed: Vec<(String, JobError)>,
}

/// The local job store: every known job, saved as one JSON file.
#[derive(Debug)]
pub struct JobStore {
    dir: PathBuf,
    records: Vec<JobRecord>,
}

impl JobStore {
    /// Open the store in `dir`, creating the directory when needed. A
    /// missing file is an empty store; a file of another version, with
    /// unknown fields, an invalid record or a duplicate key or task id
    /// is refused.
    pub fn open(dir: &Path) -> Result<JobStore, JobError> {
        fs::create_dir_all(dir).map_err(|e| JobError::Store(e.to_string()))?;
        let path = dir.join(STORE_FILE);
        let records = match fs::read_to_string(&path) {
            Ok(text) => load(&text)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(JobError::Store(err.to_string())),
        };
        Ok(JobStore {
            dir: dir.to_path_buf(),
            records,
        })
    }

    /// Every job kept, in the order they were first submitted.
    pub fn jobs(&self) -> &[JobRecord] {
        &self.records
    }

    /// Submit `request` once. A request already in the store is refused
    /// with [`JobError::Duplicate`] and sends no POST, before or after a
    /// restart. When the answer is uncertain (timeout, transport failure,
    /// unreadable 2xx answer or a 2xx answer without a usable task id) a
    /// record with no task id is saved, so the same request is not posted
    /// again.
    pub fn submit<T: Transport>(
        &mut self,
        transport: &T,
        base_url: &str,
        secret: &Secret,
        request: &UpscaleRequest,
    ) -> Result<JobRecord, JobError> {
        let base = parse_base(base_url)?;
        request.validate()?;
        let service = base.to_string();
        let key = request_key(&base, request);
        if let Some(existing) = self
            .records
            .iter()
            .find(|r| r.service == service && r.request_key == key)
        {
            return Err(JobError::Duplicate {
                record: existing.clone(),
            });
        }
        check_secret(secret)?;
        let http = submit_request(&base, secret, &key, request);
        let mut record = JobRecord {
            service,
            request_key: key,
            task_id: None,
            document_id: request.document_id.trim().to_string(),
            asset_sha256: request.asset_sha256.trim().to_ascii_lowercase(),
            factor: request.factor,
            model: request.model.trim().to_string(),
            status: JobStatus::Queued,
        };
        let response = match send(transport, &http) {
            Ok(response) => response,
            Err(err) => {
                // No usable answer: the task may exist remotely, so keep
                // a record without a task id to refuse a second POST.
                record.status = if err == JobError::Timeout {
                    JobStatus::Timeout
                } else {
                    JobStatus::Failed
                };
                self.push_and_save(record)?;
                return Err(err);
            }
        };
        match parse_submit(&response) {
            Ok((task_id, status)) => {
                if self.records.iter().any(|r| {
                    r.service == record.service && r.task_id.as_deref() == Some(task_id.as_str())
                }) {
                    record.status = JobStatus::Failed;
                    self.push_and_save(record)?;
                    return Err(JobError::Malformed("task_id"));
                }
                record.task_id = Some(task_id);
                record.status = status;
                self.push_and_save(record.clone())?;
                Ok(record)
            }
            Err(JobError::Http { status }) => Err(JobError::Http { status }),
            Err(err) => {
                // The service answered 2xx but the answer could not be
                // read: the task may exist remotely, so keep a record
                // without a task id to refuse a second POST.
                record.status = JobStatus::Failed;
                self.push_and_save(record)?;
                Err(err)
            }
        }
    }

    /// Query the service for `task_id` on `base_url` and keep the new
    /// status. A terminal job is returned as kept, without a request; a
    /// mismatched task id or request key, or a backward status, is
    /// refused as stale and the stored status stays.
    pub fn query<T: Transport>(
        &mut self,
        transport: &T,
        base_url: &str,
        secret: &Secret,
        task_id: &str,
    ) -> Result<JobRecord, JobError> {
        let base = parse_base(base_url)?;
        if !valid_task_id(task_id) {
            return Err(JobError::InvalidRequest("task_id"));
        }
        let index = self.locate(&base.to_string(), task_id)?;
        self.refresh(transport, &base, secret, index, task_id)
    }

    /// Like [`JobStore::query`], but only while `task_id` is still the
    /// job of `request` (same service, document, asset, factor and
    /// model). A task from an earlier document or asset is refused as
    /// stale and nothing is sent.
    pub fn query_for<T: Transport>(
        &mut self,
        transport: &T,
        base_url: &str,
        secret: &Secret,
        request: &UpscaleRequest,
        task_id: &str,
    ) -> Result<JobRecord, JobError> {
        let base = parse_base(base_url)?;
        request.validate()?;
        if !valid_task_id(task_id) {
            return Err(JobError::InvalidRequest("task_id"));
        }
        let index = self.locate(&base.to_string(), task_id)?;
        if !self.records[index].matches_request(&base, request) {
            return Err(JobError::StaleTask);
        }
        self.refresh(transport, &base, secret, index, task_id)
    }

    /// Cancel `task_id`. A terminal job is returned as kept, without a
    /// request. On success the status becomes [`JobStatus::Cancelled`]
    /// and is saved.
    pub fn cancel<T: Transport>(
        &mut self,
        transport: &T,
        base_url: &str,
        secret: &Secret,
        task_id: &str,
    ) -> Result<JobRecord, JobError> {
        let base = parse_base(base_url)?;
        if !valid_task_id(task_id) {
            return Err(JobError::InvalidRequest("task_id"));
        }
        let index = self.locate(&base.to_string(), task_id)?;
        if self.records[index].status.is_terminal() {
            return Ok(self.records[index].clone());
        }
        check_secret(secret)?;
        let http = HttpRequest {
            method: "POST",
            url: base.endpoint(&format!("{JOBS_PATH}/{task_id}/cancel")),
            headers: vec![
                auth_header(secret),
                ("Accept".to_string(), "application/json".to_string()),
            ],
            body: String::new(),
            bytes: Vec::new(),
        };
        let response = send(transport, &http)?;
        if !(200..300).contains(&response.status) {
            return Err(JobError::Http {
                status: response.status,
            });
        }
        if !response.body.trim().is_empty() {
            parse_cancel_response(&response, task_id)?;
        }
        self.update(index, JobStatus::Cancelled)
    }

    /// Query every active job (queued or running) of `base_url` that has
    /// a task id, in store order, and keep the answers. Jobs of other
    /// services and terminal jobs are skipped without a request. One
    /// failing query does not stop the others: its stored status stays
    /// unchanged and it is listed in [`ResumeReport::failed`].
    pub fn resume<T: Transport>(
        &mut self,
        transport: &T,
        base_url: &str,
        secret: &Secret,
    ) -> Result<ResumeReport, JobError> {
        let base = parse_base(base_url)?;
        let service = base.to_string();
        let active: Vec<(usize, String)> = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.service == service && !record.status.is_terminal())
            .filter_map(|(index, record)| record.task_id.clone().map(|id| (index, id)))
            .collect();
        if active.is_empty() {
            return Ok(ResumeReport::default());
        }
        check_secret(secret)?;
        let mut report = ResumeReport::default();
        for (index, task_id) in active {
            let http = status_request(&base, secret, &task_id);
            let status = match send(transport, &http) {
                Ok(response) => {
                    parse_status_response(&response, &task_id, &self.records[index])
                }
                Err(err) => Err(err),
            };
            match status.and_then(|status| self.update(index, status)) {
                Ok(record) => report.updated.push(record),
                Err(err) => report.failed.push((task_id, err)),
            }
        }
        Ok(report)
    }

    fn locate(&self, service: &str, task_id: &str) -> Result<usize, JobError> {
        if let Some(index) = self
            .records
            .iter()
            .position(|r| r.service == service && r.task_id.as_deref() == Some(task_id))
        {
            return Ok(index);
        }
        if self
            .records
            .iter()
            .any(|r| r.task_id.as_deref() == Some(task_id))
        {
            return Err(JobError::ServiceMismatch);
        }
        Err(JobError::UnknownTask(task_id.to_string()))
    }

    fn refresh<T: Transport>(
        &mut self,
        transport: &T,
        base: &BaseUrl,
        secret: &Secret,
        index: usize,
        task_id: &str,
    ) -> Result<JobRecord, JobError> {
        if self.records[index].status.is_terminal() {
            return Ok(self.records[index].clone());
        }
        check_secret(secret)?;
        let http = status_request(base, secret, task_id);
        let response = send(transport, &http)?;
        let status = parse_status_response(&response, task_id, &self.records[index])?;
        self.update(index, status)
    }

    fn update(&mut self, index: usize, status: JobStatus) -> Result<JobRecord, JobError> {
        let previous = self.records[index].status;
        if previous == status {
            return Ok(self.records[index].clone());
        }
        self.records[index].status = status;
        if let Err(err) = self.save() {
            self.records[index].status = previous;
            return Err(err);
        }
        Ok(self.records[index].clone())
    }

    fn push_and_save(&mut self, record: JobRecord) -> Result<(), JobError> {
        self.records.push(record);
        if let Err(err) = self.save() {
            self.records.pop();
            return Err(err);
        }
        Ok(())
    }

    fn save(&self) -> Result<(), JobError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let nonce = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp = self
            .dir
            .join(format!(".{STORE_FILE}.{nonce}.{seq}.tmp"));
        let file = StoredFile {
            version: STORE_VERSION,
            jobs: self.records.clone(),
        };
        let bytes =
            serde_json::to_vec_pretty(&file).map_err(|e| JobError::Store(e.to_string()))?;
        let result: std::io::Result<()> = (|| {
            let mut out = File::create_new(&tmp)?;
            out.write_all(&bytes)?;
            out.sync_all()?;
            drop(out);
            fs::rename(&tmp, self.dir.join(STORE_FILE))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result.map_err(|e| JobError::Store(e.to_string()))
    }
}

fn parse_base(base_url: &str) -> Result<BaseUrl, JobError> {
    BaseUrl::parse(base_url).map_err(JobError::Config)
}

fn check_secret(secret: &Secret) -> Result<(), JobError> {
    if secret.is_empty() {
        Err(JobError::InvalidRequest("secret"))
    } else {
        Ok(())
    }
}

fn valid_text(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= MAX_CHARS
        && !value.chars().any(char::is_control)
}

fn valid_sha256(value: &str) -> bool {
    let value = value.trim();
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_task_id(task_id: &str) -> bool {
    let mut bytes = task_id.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    task_id.len() <= MAX_CHARS
        && first.is_ascii_alphanumeric()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn request_key(base: &BaseUrl, request: &UpscaleRequest) -> String {
    let canonical = format!(
        "{base}\n{}\n{}\n{}\n{}",
        request.document_id.trim(),
        request.asset_sha256.trim().to_ascii_lowercase(),
        request.factor,
        request.model.trim()
    );
    let digest = Sha256::digest(canonical.as_bytes());
    format!("{digest:x}")
}

fn auth_header(secret: &Secret) -> (String, String) {
    (
        "Authorization".to_string(),
        format!("Bearer {}", secret.expose()),
    )
}

fn submit_request(
    base: &BaseUrl,
    secret: &Secret,
    key: &str,
    request: &UpscaleRequest,
) -> HttpRequest {
    let body = serde_json::json!({
        "model": request.model.trim(),
        "document_id": request.document_id.trim(),
        "asset_sha256": request.asset_sha256.trim().to_ascii_lowercase(),
        "factor": request.factor,
    })
    .to_string();
    HttpRequest {
        method: "POST",
        url: base.endpoint(JOBS_PATH),
        headers: vec![
            auth_header(secret),
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), "application/json".to_string()),
            ("Idempotency-Key".to_string(), key.to_string()),
        ],
        body,
        bytes: Vec::new(),
    }
}

fn status_request(base: &BaseUrl, secret: &Secret, task_id: &str) -> HttpRequest {
    HttpRequest {
        method: "GET",
        url: base.endpoint(&format!("{JOBS_PATH}/{task_id}")),
        headers: vec![
            auth_header(secret),
            ("Accept".to_string(), "application/json".to_string()),
        ],
        body: String::new(),
        bytes: Vec::new(),
    }
}

fn send<T: Transport>(
    transport: &T,
    request: &HttpRequest,
) -> Result<HttpResponse, JobError> {
    match transport.send(request) {
        Ok(response) => Ok(response),
        Err(TransportError::TimedOut) => Err(JobError::Timeout),
        // The message from the transport is dropped: it may carry the URL.
        Err(TransportError::Failed(_)) => Err(JobError::Transport("transport failed".to_string())),
    }
}

fn check_success(response: &HttpResponse) -> Result<(), JobError> {
    if (200..300).contains(&response.status) {
        Ok(())
    } else {
        Err(JobError::Http {
            status: response.status,
        })
    }
}

fn parse_submit(response: &HttpResponse) -> Result<(String, JobStatus), JobError> {
    check_success(response)?;
    let value: Value =
        serde_json::from_str(&response.body).map_err(|_| JobError::Malformed("body"))?;
    let object = value.as_object().ok_or(JobError::Malformed("body"))?;
    let task_id = object
        .get("task_id")
        .and_then(Value::as_str)
        .ok_or(JobError::Malformed("task_id"))?;
    if !valid_task_id(task_id) {
        return Err(JobError::Malformed("task_id"));
    }
    // A missing or unknown submit status is kept as queued: the task id
    // is valid, so the next query can confirm the real state.
    let status = match object.get("status") {
        Some(Value::String(text)) => JobStatus::parse(text).unwrap_or(JobStatus::Queued),
        _ => JobStatus::Queued,
    };
    Ok((task_id.to_string(), status))
}

fn parse_status_response(
    response: &HttpResponse,
    task_id: &str,
    record: &JobRecord,
) -> Result<JobStatus, JobError> {
    check_success(response)?;
    let value: Value =
        serde_json::from_str(&response.body).map_err(|_| JobError::Malformed("body"))?;
    let object = value.as_object().ok_or(JobError::Malformed("body"))?;
    if let Some(id) = object.get("task_id").filter(|v| !v.is_null()) {
        let id = id.as_str().ok_or(JobError::Malformed("task_id"))?;
        if id != task_id {
            return Err(JobError::StaleTask);
        }
    }
    if let Some(key) = object.get("request_key").filter(|v| !v.is_null()) {
        let key = key.as_str().ok_or(JobError::Malformed("request_key"))?;
        if key != record.request_key {
            return Err(JobError::StaleTask);
        }
    }
    let text = object
        .get("status")
        .and_then(Value::as_str)
        .ok_or(JobError::Malformed("status"))?;
    let status = JobStatus::parse(text).ok_or(JobError::Malformed("status"))?;
    if !allowed_transition(record.status, status) {
        return Err(JobError::StaleTask);
    }
    Ok(status)
}

fn parse_cancel_response(response: &HttpResponse, task_id: &str) -> Result<(), JobError> {
    let value: Value =
        serde_json::from_str(&response.body).map_err(|_| JobError::Malformed("body"))?;
    let object = value.as_object().ok_or(JobError::Malformed("body"))?;
    if let Some(id) = object.get("task_id").filter(|v| !v.is_null()) {
        let id = id.as_str().ok_or(JobError::Malformed("task_id"))?;
        if id != task_id {
            return Err(JobError::StaleTask);
        }
    }
    if let Some(status) = object.get("status").filter(|v| !v.is_null()) {
        let status = status.as_str().ok_or(JobError::Malformed("status"))?;
        if JobStatus::parse(status) != Some(JobStatus::Cancelled) {
            return Err(JobError::Malformed("status"));
        }
    }
    Ok(())
}

fn allowed_transition(from: JobStatus, to: JobStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        JobStatus::Queued => true,
        JobStatus::Running => to != JobStatus::Queued,
        JobStatus::Done | JobStatus::Failed | JobStatus::Timeout | JobStatus::Cancelled => false,
    }
}

fn load(text: &str) -> Result<Vec<JobRecord>, JobError> {
    let file: StoredFile = serde_json::from_str(text)
        .map_err(|e| JobError::Store(format!("invalid job store: {e}")))?;
    if file.version != STORE_VERSION {
        return Err(JobError::Store(format!(
            "unsupported job store version {}",
            file.version
        )));
    }
    let mut keys = std::collections::HashSet::new();
    let mut tasks = std::collections::HashSet::new();
    for record in &file.jobs {
        let Ok(parsed) = BaseUrl::parse(&record.service) else {
            return Err(JobError::Store("invalid service in job store".to_string()));
        };
        if parsed.to_string() != record.service {
            return Err(JobError::Store("invalid service in job store".to_string()));
        }
        if record.request_key.len() != 64
            || !record.request_key.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(JobError::Store("invalid request key in job store".to_string()));
        }
        if !valid_text(&record.document_id)
            || record.document_id.trim() != record.document_id
            || !valid_sha256(&record.asset_sha256)
            || record.asset_sha256.trim() != record.asset_sha256
            || record.asset_sha256 != record.asset_sha256.to_ascii_lowercase()
            || record.factor == 0
            || record.factor > MAX_FACTOR
            || !valid_text(&record.model)
            || record.model.trim() != record.model
        {
            return Err(JobError::Store("invalid job in job store".to_string()));
        }
        let expected_key = request_key(
            &parsed,
            &UpscaleRequest {
                document_id: record.document_id.clone(),
                asset_sha256: record.asset_sha256.clone(),
                factor: record.factor,
                model: record.model.clone(),
            },
        );
        if record.request_key != expected_key {
            return Err(JobError::Store(
                "request key does not match job in job store".to_string(),
            ));
        }
        match &record.task_id {
            Some(task_id) if valid_task_id(task_id) => {
                if !tasks.insert((record.service.clone(), task_id.clone())) {
                    return Err(JobError::Store("duplicate task id in job store".to_string()));
                }
            }
            Some(_) => return Err(JobError::Store("invalid task id in job store".to_string())),
            None => {
                if !matches!(record.status, JobStatus::Timeout | JobStatus::Failed) {
                    return Err(JobError::Store("job without task id in job store".to_string()));
                }
            }
        }
        if !keys.insert((record.service.clone(), record.request_key.clone())) {
            return Err(JobError::Store("duplicate request key in job store".to_string()));
        }
    }
    Ok(file.jobs)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::provider::{RecordedResponse, ReplayTransport};
    use serde_json::Value;
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::{Path, PathBuf};

    const BASE: &str = "https://upscale.example.com/proxy/v1";
    const OTHER: &str = "https://other.example.com/proxy/v1";
    const SECRET: &str = "r03-secret-key";
    const ASSET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn secret() -> Secret {
        Secret::new(SECRET)
    }

    fn request() -> UpscaleRequest {
        UpscaleRequest {
            document_id: "doc-r03".into(),
            asset_sha256: ASSET.into(),
            factor: 2,
            model: "upscale-v1".into(),
        }
    }

    fn fixture(responses: Vec<(u16, &str)>) -> ReplayTransport {
        ReplayTransport::new(
            responses
                .into_iter()
                .map(|(status, body)| RecordedResponse {
                    status,
                    body: body.to_string(),
                    retry_after: None,
                })
                .collect(),
        )
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("r03-upscale-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn open(dir: &Path) -> JobStore {
        JobStore::open(dir).unwrap()
    }

    fn store_text(dir: &Path) -> String {
        fs::read_to_string(dir.join(STORE_FILE)).unwrap()
    }

    fn no_secret(text: &str) {
        assert!(!text.contains(SECRET), "{text}");
    }

    #[test]
    fn submit_persists_task_id_and_reopen_queries_status() {
        struct Raw(RefCell<Vec<HttpRequest>>);
        impl Transport for Raw {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                self.0.borrow_mut().push(request.clone());
                Ok(HttpResponse {
                    status: 202,
                    body: r#"{"task_id":"up-0001","status":"queued"}"#.to_string(),
                    retry_after: None,
                })
            }
        }
        let dir = temp_dir("submit");
        let transport = Raw(RefCell::new(Vec::new()));
        let mut store = open(&dir);
        let record = store.submit(&transport, BASE, &secret(), &request()).unwrap();
        assert_eq!(record.task_id.as_deref(), Some("up-0001"));
        assert_eq!(record.status, JobStatus::Queued);
        assert_eq!(record.service, BASE);
        assert_eq!(record.document_id, "doc-r03");
        assert_eq!(record.asset_sha256, ASSET);
        assert_eq!(record.factor, 2);
        assert_eq!(record.model, "upscale-v1");
        assert_eq!(record.request_key.len(), 64);
        let sent = transport.0.borrow().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, "POST");
        assert_eq!(sent[0].url, format!("{BASE}/upscale/jobs"));
        assert_eq!(
            sent[0]
                .headers
                .iter()
                .find(|(name, _)| name == "Authorization")
                .map(|(_, value)| value.as_str()),
            Some("Bearer r03-secret-key")
        );
        let idempotency = sent[0]
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("Idempotency-Key"))
            .map(|(_, value)| value.as_str());
        assert_eq!(idempotency, Some(record.request_key.as_str()));
        let body: Value = serde_json::from_str(&sent[0].body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "model": "upscale-v1",
                "document_id": "doc-r03",
                "asset_sha256": ASSET,
                "factor": 2,
            })
        );
        let file = store_text(&dir);
        no_secret(&file);
        assert!(!file.contains("Authorization") && file.contains("\"version\": 1"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        drop(store);

        let mut reopened = open(&dir);
        assert_eq!(reopened.jobs().len(), 1);
        assert_eq!(reopened.jobs()[0], record);
        let running = fixture(vec![(200, r#"{"task_id":"up-0001","status":"running"}"#)]);
        let record = reopened.query(&running, BASE, &secret(), "up-0001").unwrap();
        assert_eq!(record.status, JobStatus::Running);
        let sent = running.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, "GET");
        assert_eq!(sent[0].url, format!("{BASE}/upscale/jobs/up-0001"));
        assert_eq!(sent[0].body, "");
        assert_eq!(
            sent[0]
                .headers
                .iter()
                .find(|(name, _)| name == "Authorization")
                .map(|(_, value)| value.as_str()),
            Some("***")
        );
        drop(reopened);

        let mut reopened = open(&dir);
        assert_eq!(reopened.jobs()[0].status, JobStatus::Running);
        let done = fixture(vec![(200, r#"{"task_id":"up-0001","status":"done"}"#)]);
        let record = reopened.query(&done, BASE, &secret(), "up-0001").unwrap();
        assert_eq!(record.status, JobStatus::Done);
        let cached = fixture(vec![]);
        let record = reopened.query(&cached, BASE, &secret(), "up-0001").unwrap();
        assert_eq!(record.status, JobStatus::Done);
        assert!(cached.sent().is_empty());
        drop(reopened);
        assert_eq!(open(&dir).jobs()[0].status, JobStatus::Done);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn duplicate_submit_is_refused_without_post_across_restart() {
        let dir = temp_dir("duplicate");
        let first = fixture(vec![(202, r#"{"task_id":"up-0002"}"#)]);
        let mut store = open(&dir);
        let record = store.submit(&first, BASE, &secret(), &request()).unwrap();
        assert_eq!(record.status, JobStatus::Queued);
        drop(store);

        let mut reopened = open(&dir);
        let retry = fixture(vec![]);
        match reopened.submit(&retry, BASE, &secret(), &request()) {
            Err(JobError::Duplicate { record: existing }) => assert_eq!(existing, record),
            other => panic!("expected duplicate, got {other:?}"),
        }
        assert!(retry.sent().is_empty());
        assert_eq!(reopened.jobs().len(), 1);

        // Another factor is another request and may be submitted once.
        let other = UpscaleRequest {
            factor: 4,
            ..request()
        };
        let second = fixture(vec![(202, r#"{"task_id":"up-0003"}"#)]);
        let record = reopened.submit(&second, BASE, &secret(), &other).unwrap();
        assert_ne!(record.request_key, reopened.jobs()[0].request_key);
        assert_eq!(second.sent().len(), 1);

        // Surrounding spaces and letter case of a hex asset hash do not
        // make a second request.
        let spaced = UpscaleRequest {
            document_id: " doc-r03 ".into(),
            asset_sha256: ASSET.to_ascii_uppercase(),
            ..request()
        };
        let retry = fixture(vec![]);
        assert!(matches!(
            reopened.submit(&retry, BASE, &secret(), &spaced),
            Err(JobError::Duplicate { .. })
        ));
        assert!(retry.sent().is_empty());
        drop(reopened);
        assert_eq!(open(&dir).jobs().len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restart_resumes_only_active_jobs_of_this_service() {
        let dir = temp_dir("resume");
        let requests = [
            UpscaleRequest {
                document_id: "doc-a".into(),
                ..request()
            },
            UpscaleRequest {
                document_id: "doc-b".into(),
                ..request()
            },
            UpscaleRequest {
                document_id: "doc-c".into(),
                ..request()
            },
            UpscaleRequest {
                document_id: "doc-d".into(),
                ..request()
            },
        ];
        let submits = fixture(vec![
            (202, r#"{"task_id":"up-a","status":"queued"}"#),
            (202, r#"{"task_id":"up-b","status":"running"}"#),
            (202, r#"{"task_id":"up-c","status":"queued"}"#),
            (202, r#"{"task_id":"up-d","status":"running"}"#),
        ]);
        let mut store = open(&dir);
        for req in &requests {
            store.submit(&submits, BASE, &secret(), req).unwrap();
        }
        let done = fixture(vec![(200, r#"{"task_id":"up-c","status":"done"}"#)]);
        store.query(&done, BASE, &secret(), "up-c").unwrap();
        let cancel = fixture(vec![(200, r#"{"task_id":"up-d","status":"cancelled"}"#)]);
        store.cancel(&cancel, BASE, &secret(), "up-d").unwrap();
        // Same task id on another service is a separate job that this
        // service's resume must not touch.
        let other = UpscaleRequest {
            document_id: "doc-e".into(),
            ..request()
        };
        let other_submit = fixture(vec![(202, r#"{"task_id":"up-a","status":"queued"}"#)]);
        let other_record = store.submit(&other_submit, OTHER, &secret(), &other).unwrap();
        assert_eq!(other_record.service, OTHER);
        drop(store);

        let mut reopened = open(&dir);
        let resume = fixture(vec![
            (200, r#"{"task_id":"up-a","status":"done"}"#),
            (200, r#"{"status":"timeout"}"#),
        ]);
        let report = reopened.resume(&resume, BASE, &secret()).unwrap();
        assert_eq!(report.failed, vec![]);
        assert_eq!(
            report
                .updated
                .iter()
                .map(|r| (r.task_id.clone().unwrap(), r.status))
                .collect::<Vec<_>>(),
            vec![
                ("up-a".to_string(), JobStatus::Done),
                ("up-b".to_string(), JobStatus::Timeout),
            ]
        );
        let sent = resume.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].url, format!("{BASE}/upscale/jobs/up-a"));
        assert_eq!(sent[0].method, "GET");
        assert_eq!(sent[1].url, format!("{BASE}/upscale/jobs/up-b"));
        let status = |store: &JobStore, task: &str| {
            store
                .jobs()
                .iter()
                .find(|r| r.service == BASE && r.task_id.as_deref() == Some(task))
                .unwrap()
                .status
        };
        assert_eq!(status(&reopened, "up-a"), JobStatus::Done);
        assert_eq!(status(&reopened, "up-b"), JobStatus::Timeout);
        assert_eq!(status(&reopened, "up-c"), JobStatus::Done);
        assert_eq!(status(&reopened, "up-d"), JobStatus::Cancelled);
        let other_job = reopened
            .jobs()
            .iter()
            .find(|r| r.document_id == "doc-e")
            .unwrap();
        assert_eq!(other_job.service, OTHER);
        assert_eq!(other_job.status, JobStatus::Queued);
        drop(reopened);

        let mut reopened = open(&dir);
        assert_eq!(status(&reopened, "up-a"), JobStatus::Done);
        assert_eq!(status(&reopened, "up-b"), JobStatus::Timeout);
        let again = fixture(vec![]);
        let report = reopened.resume(&again, BASE, &secret()).unwrap();
        assert!(report.updated.is_empty() && report.failed.is_empty());
        assert!(again.sent().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resume_keeps_going_when_one_query_fails_and_keeps_its_status() {
        let dir = temp_dir("resume-fail");
        let submits = fixture(vec![
            (202, r#"{"task_id":"up-1","status":"queued"}"#),
            (202, r#"{"task_id":"up-2","status":"queued"}"#),
            (202, r#"{"task_id":"up-3","status":"running"}"#),
        ]);
        let mut store = open(&dir);
        for id in ["one", "two", "three"] {
            let req = UpscaleRequest {
                document_id: format!("doc-{id}"),
                ..request()
            };
            store.submit(&submits, BASE, &secret(), &req).unwrap();
        }
        drop(store);

        let mut reopened = open(&dir);
        let resume = fixture(vec![
            (500, r#"{"message":"boom"}"#),
            (200, r#"{"task_id":"up-2","status":"done"}"#),
            (200, r#"{"task_id":"up-3","status":"running"}"#),
        ]);
        let report = reopened.resume(&resume, BASE, &secret()).unwrap();
        assert_eq!(
            report.failed,
            vec![(
                "up-1".to_string(),
                JobError::Http { status: 500 }
            )]
        );
        assert_eq!(
            report
                .updated
                .iter()
                .map(|r| (r.task_id.clone().unwrap(), r.status))
                .collect::<Vec<_>>(),
            vec![
                ("up-2".to_string(), JobStatus::Done),
                ("up-3".to_string(), JobStatus::Running),
            ]
        );
        assert_eq!(resume.sent().len(), 3);
        drop(reopened);
        let reopened = open(&dir);
        let status = |task: &str| {
            reopened
                .jobs()
                .iter()
                .find(|r| r.task_id.as_deref() == Some(task))
                .unwrap()
                .status
        };
        assert_eq!(status("up-1"), JobStatus::Queued);
        assert_eq!(status("up-2"), JobStatus::Done);
        assert_eq!(status("up-3"), JobStatus::Running);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_status_round_trips_through_the_store() {
        assert_eq!(JobStatus::ALL.len(), 6);
        for status in JobStatus::ALL {
            assert_eq!(JobStatus::parse(status.as_str()), Some(status));
            assert_eq!(
                JobStatus::parse(&status.as_str().to_ascii_uppercase()),
                Some(status)
            );
        }
        assert_eq!(JobStatus::parse("canceled"), Some(JobStatus::Cancelled));
        assert_eq!(JobStatus::parse("unknown"), None);
        for status in [
            JobStatus::Done,
            JobStatus::Failed,
            JobStatus::Timeout,
            JobStatus::Cancelled,
        ] {
            assert!(status.is_terminal());
        }
        for status in [JobStatus::Queued, JobStatus::Running] {
            assert!(!status.is_terminal());
        }

        let dir = temp_dir("statuses");
        let mut store = open(&dir);
        for (i, status) in JobStatus::ALL.iter().enumerate() {
            let req = UpscaleRequest {
                document_id: format!("doc-{i}"),
                ..request()
            };
            let body = format!(r#"{{"task_id":"up-{i}","status":"{}"}}"#, status.as_str());
            let transport = fixture(vec![(202, body.as_str())]);
            let record = store.submit(&transport, BASE, &secret(), &req).unwrap();
            assert_eq!(record.status, *status);
        }
        drop(store);
        let reopened = open(&dir);
        for (i, status) in JobStatus::ALL.iter().enumerate() {
            assert_eq!(reopened.jobs()[i].status, *status);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cancel_persists_and_terminal_jobs_refuse_changes() {
        let dir = temp_dir("cancel");
        let submits = fixture(vec![(
            202,
            r#"{"task_id":"up-cancel","status":"queued"}"#,
        )]);
        let mut store = open(&dir);
        store
            .submit(&submits, BASE, &secret(), &request())
            .unwrap();
        let running = fixture(vec![(
            200,
            r#"{"task_id":"up-cancel","status":"running"}"#,
        )]);
        store
            .query(&running, BASE, &secret(), "up-cancel")
            .unwrap();
        // A failed cancel keeps the job running.
        let failed = fixture(vec![(500, r#"{"message":"busy"}"#)]);
        assert_eq!(
            store.cancel(&failed, BASE, &secret(), "up-cancel"),
            Err(JobError::Http { status: 500 })
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);
        assert_eq!(failed.sent().len(), 1);

        // A 2xx cancel answer that does not confirm the cancel, or names
        // another task, keeps the job running and sends nothing else.
        let pending = fixture(vec![(
            200,
            r#"{"task_id":"up-cancel","status":"cancelling"}"#,
        )]);
        assert_eq!(
            store.cancel(&pending, BASE, &secret(), "up-cancel"),
            Err(JobError::Malformed("status"))
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);
        let wrong = fixture(vec![(
            200,
            r#"{"task_id":"up-other","status":"cancelled"}"#,
        )]);
        assert_eq!(
            store.cancel(&wrong, BASE, &secret(), "up-cancel"),
            Err(JobError::StaleTask)
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);

        let cancel = fixture(vec![(
            200,
            r#"{"task_id":"up-cancel","status":"cancelled"}"#,
        )]);
        let record = store
            .cancel(&cancel, BASE, &secret(), "up-cancel")
            .unwrap();
        assert_eq!(record.status, JobStatus::Cancelled);
        let sent = cancel.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, "POST");
        assert_eq!(sent[0].url, format!("{BASE}/upscale/jobs/up-cancel/cancel"));
        assert_eq!(
            sent[0]
                .headers
                .iter()
                .find(|(name, _)| name == "Authorization")
                .map(|(_, value)| value.as_str()),
            Some("***")
        );
        drop(store);

        let mut reopened = open(&dir);
        assert_eq!(reopened.jobs()[0].status, JobStatus::Cancelled);
        // A terminal job is returned as kept: late answers and repeated
        // cancel or resume send nothing.
        let late = fixture(vec![]);
        assert_eq!(
            reopened
                .query(&late, BASE, &secret(), "up-cancel")
                .unwrap()
                .status,
            JobStatus::Cancelled
        );
        assert_eq!(
            reopened
                .cancel(&late, BASE, &secret(), "up-cancel")
                .unwrap()
                .status,
            JobStatus::Cancelled
        );
        let report = reopened.resume(&late, BASE, &secret()).unwrap();
        assert!(report.updated.is_empty() && report.failed.is_empty());
        assert!(late.sent().is_empty());
        // Duplicate submit is still refused after cancel.
        let dup = fixture(vec![]);
        assert!(matches!(
            reopened.submit(&dup, BASE, &secret(), &request()),
            Err(JobError::Duplicate { .. })
        ));
        assert!(dup.sent().is_empty());

        // A cancel accepted with an empty 202 body is recorded too.
        let req = UpscaleRequest {
            document_id: "doc-two".into(),
            ..request()
        };
        let submits = fixture(vec![(
            202,
            r#"{"task_id":"up-cancel-2","status":"queued"}"#,
        )]);
        reopened.submit(&submits, BASE, &secret(), &req).unwrap();
        let cancel = fixture(vec![(202, "")]);
        assert_eq!(
            reopened
                .cancel(&cancel, BASE, &secret(), "up-cancel-2")
                .unwrap()
                .status,
            JobStatus::Cancelled
        );
        drop(reopened);
        let reopened = open(&dir);
        assert_eq!(
            reopened
                .jobs()
                .iter()
                .find(|r| r.task_id.as_deref() == Some("up-cancel-2"))
                .unwrap()
                .status,
            JobStatus::Cancelled
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stale_mismatched_and_foreign_tasks_are_refused() {
        let submits = fixture(vec![(
            202,
            r#"{"task_id":"up-run","status":"running"}"#,
        )]);
        let dir = temp_dir("stale");
        let mut store = open(&dir);
        let record = store.submit(&submits, BASE, &secret(), &request()).unwrap();

        // An answer for another remote task is refused and not saved.
        let wrong_task = fixture(vec![(200, r#"{"task_id":"up-old","status":"done"}"#)]);
        assert_eq!(
            store.query(&wrong_task, BASE, &secret(), "up-run"),
            Err(JobError::StaleTask)
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);
        assert_eq!(wrong_task.sent().len(), 1);
        // An answer carrying another request key is refused.
        let wrong_key = fixture(vec![(
            200,
            r#"{"task_id":"up-run","request_key":"another","status":"done"}"#,
        )]);
        assert_eq!(
            store.query(&wrong_key, BASE, &secret(), "up-run"),
            Err(JobError::StaleTask)
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);
        // A backward status (queued after running) is refused.
        let back = fixture(vec![(200, r#"{"task_id":"up-run","status":"queued"}"#)]);
        assert_eq!(
            store.query(&back, BASE, &secret(), "up-run"),
            Err(JobError::StaleTask)
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);
        assert_eq!(open(&dir).jobs()[0].status, JobStatus::Running);
        // A task from an earlier asset of the document is stale even
        // though the task id is known.
        let changed = UpscaleRequest {
            asset_sha256: "f".repeat(64),
            ..request()
        };
        let stale = fixture(vec![]);
        assert_eq!(
            store.query_for(&stale, BASE, &secret(), &changed, "up-run"),
            Err(JobError::StaleTask)
        );
        assert!(stale.sent().is_empty());
        // Answers without a usable status are malformed and keep running.
        let numeric = fixture(vec![(200, r#"{"task_id":"up-run","status":7}"#)]);
        assert_eq!(
            store.query(&numeric, BASE, &secret(), "up-run"),
            Err(JobError::Malformed("status"))
        );
        let missing = fixture(vec![(200, r#"{"task_id":"up-run"}"#)]);
        assert_eq!(
            store.query(&missing, BASE, &secret(), "up-run"),
            Err(JobError::Malformed("status"))
        );
        assert_eq!(store.jobs()[0].status, JobStatus::Running);
        // The matching request may still query and finish it.
        let ok = fixture(vec![(200, r#"{"task_id":"up-run","status":"done"}"#)]);
        let done = store
            .query_for(&ok, BASE, &secret(), &request(), "up-run")
            .unwrap();
        assert_eq!(done.status, JobStatus::Done);
        assert_eq!(ok.sent().len(), 1);

        // Unknown, malformed and foreign task ids send nothing.
        let unused = fixture(vec![]);
        assert_eq!(
            store.query(&unused, BASE, &secret(), "up-missing"),
            Err(JobError::UnknownTask("up-missing".to_string()))
        );
        for bad in ["", "../up-run", "up/run", "up run"] {
            assert_eq!(
                store.query(&unused, BASE, &secret(), bad),
                Err(JobError::InvalidRequest("task_id"))
            );
        }
        let long = "a".repeat(129);
        assert_eq!(
            store.query(&unused, BASE, &secret(), &long),
            Err(JobError::InvalidRequest("task_id"))
        );
        let foreign = fixture(vec![]);
        assert_eq!(
            store.query(&foreign, OTHER, &secret(), "up-run"),
            Err(JobError::ServiceMismatch)
        );
        assert_eq!(
            store.cancel(&foreign, OTHER, &secret(), "up-run"),
            Err(JobError::ServiceMismatch)
        );
        assert_eq!(
            store.query_for(&foreign, OTHER, &secret(), &request(), "up-run"),
            Err(JobError::ServiceMismatch)
        );
        assert!(unused.sent().is_empty() && foreign.sent().is_empty());
        drop(store);
        let reopened = open(&dir);
        assert_eq!(
            reopened.jobs()[0],
            JobRecord {
                status: JobStatus::Done,
                ..record
            }
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn submit_timeout_is_saved_and_blocks_a_second_post() {
        struct TimedOut(Cell<usize>);
        impl Transport for TimedOut {
            fn send(&self, _: &HttpRequest) -> Result<HttpResponse, TransportError> {
                self.0.set(self.0.get() + 1);
                Err(TransportError::TimedOut)
            }
        }
        let dir = temp_dir("timeout");
        let transport = TimedOut(Cell::new(0));
        let mut store = open(&dir);
        assert_eq!(
            store.submit(&transport, BASE, &secret(), &request()),
            Err(JobError::Timeout)
        );
        assert_eq!(transport.0.get(), 1);
        assert_eq!(store.jobs().len(), 1);
        assert_eq!(store.jobs()[0].status, JobStatus::Timeout);
        assert!(store.jobs()[0].task_id.is_none());
        no_secret(&store_text(&dir));
        drop(store);

        let mut reopened = open(&dir);
        let retry = fixture(vec![]);
        assert!(matches!(
            reopened.submit(&retry, BASE, &secret(), &request()),
            Err(JobError::Duplicate { record }) if record.status == JobStatus::Timeout
        ));
        assert!(retry.sent().is_empty());
        let resume = fixture(vec![]);
        let report = reopened.resume(&resume, BASE, &secret()).unwrap();
        assert!(report.updated.is_empty() && report.failed.is_empty());
        assert!(resume.sent().is_empty());
        // A different request is not blocked.
        let other = UpscaleRequest {
            document_id: "doc-next".into(),
            ..request()
        };
        let next = fixture(vec![(202, r#"{"task_id":"up-next"}"#)]);
        assert_eq!(
            reopened
                .submit(&next, BASE, &secret(), &other)
                .unwrap()
                .status,
            JobStatus::Queued
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_requests_settings_and_secrets_send_nothing() {
        let dir = temp_dir("invalid");
        let mut store = open(&dir);
        let transport = fixture(vec![]);
        let long = "a".repeat(129);
        for (bad, field) in [
            (
                UpscaleRequest {
                    document_id: "  ".into(),
                    ..request()
                },
                "document_id",
            ),
            (
                UpscaleRequest {
                    document_id: "a\nb".into(),
                    ..request()
                },
                "document_id",
            ),
            (
                UpscaleRequest {
                    document_id: long,
                    ..request()
                },
                "document_id",
            ),
            (
                UpscaleRequest {
                    asset_sha256: "abc".into(),
                    ..request()
                },
                "asset_sha256",
            ),
            (
                UpscaleRequest {
                    asset_sha256: "z".repeat(64),
                    ..request()
                },
                "asset_sha256",
            ),
            (
                UpscaleRequest {
                    factor: 0,
                    ..request()
                },
                "factor",
            ),
            (
                UpscaleRequest {
                    factor: 17,
                    ..request()
                },
                "factor",
            ),
            (
                UpscaleRequest {
                    model: String::new(),
                    ..request()
                },
                "model",
            ),
            (
                UpscaleRequest {
                    model: "a\tb".into(),
                    ..request()
                },
                "model",
            ),
        ] {
            assert_eq!(
                store.submit(&transport, BASE, &secret(), &bad),
                Err(JobError::InvalidRequest(field))
            );
        }
        assert_eq!(
            store.submit(&transport, BASE, &Secret::new("   "), &request()),
            Err(JobError::InvalidRequest("secret"))
        );
        for (url, expected) in [
            (
                "http://upscale.example.com".to_string(),
                ConfigError::NotHttps,
            ),
            (
                "https://user:pw@upscale.example.com".to_string(),
                ConfigError::UserInfoNotAllowed,
            ),
            (format!("{BASE}?key=1"), ConfigError::BadBaseUrl),
            ("not a url".to_string(), ConfigError::BadBaseUrl),
        ] {
            assert_eq!(
                store.submit(&transport, &url, &secret(), &request()),
                Err(JobError::Config(expected))
            );
        }
        assert!(transport.sent().is_empty());
        assert!(store.jobs().is_empty());

        // Plain loopback HTTP is accepted; the replay transport sends nothing.
        let loopback = fixture(vec![(202, r#"{"task_id":"up-local"}"#)]);
        let record = store
            .submit(&loopback, "http://127.0.0.1:8080", &secret(), &request())
            .unwrap();
        assert_eq!(record.service, "http://127.0.0.1:8080");
        let sent = loopback.sent();
        assert_eq!(sent[0].url, "http://127.0.0.1:8080/upscale/jobs");
        assert_eq!(
            sent[0]
                .headers
                .iter()
                .find(|(name, _)| name == "Authorization")
                .map(|(_, value)| value.as_str()),
            Some("***")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn service_errors_and_transport_failures_do_not_leak_the_key_or_retry() {
        struct Failing(Cell<usize>, TransportError);
        impl Transport for Failing {
            fn send(&self, _: &HttpRequest) -> Result<HttpResponse, TransportError> {
                self.0.set(self.0.get() + 1);
                Err(self.1.clone())
            }
        }
        let dir = temp_dir("errors");
        let mut store = open(&dir);
        for status in [401u16, 500] {
            let transport = fixture(vec![(status, r#"{"message":"denied"}"#)]);
            let err = store.submit(&transport, BASE, &secret(), &request()).unwrap_err();
            assert_eq!(err, JobError::Http { status });
            assert_eq!(transport.sent().len(), 1);
            assert!(store.jobs().is_empty());
            no_secret(&format!("{err:?} {err}"));
        }

        // A 2xx answer without a task id is saved as failed without an
        // id, so the same request is not posted again.
        let malformed = fixture(vec![(200, r#"{"status":"queued"}"#)]);
        let err = store.submit(&malformed, BASE, &secret(), &request()).unwrap_err();
        assert_eq!(err, JobError::Malformed("task_id"));
        assert_eq!(malformed.sent().len(), 1);
        assert_eq!(store.jobs().len(), 1);
        assert_eq!(store.jobs()[0].status, JobStatus::Failed);
        assert!(store.jobs()[0].task_id.is_none());
        let dup = fixture(vec![]);
        assert!(matches!(
            store.submit(&dup, BASE, &secret(), &request()),
            Err(JobError::Duplicate { .. })
        ));
        assert!(dup.sent().is_empty());

        // A 2xx answer reusing a known task id for another request is
        // refused, and the request is recorded without a task id so it
        // is not posted again.
        let known = fixture(vec![(202, r#"{"task_id":"up-known","status":"queued"}"#)]);
        let req_a = UpscaleRequest {
            document_id: "doc-dup-a".into(),
            ..request()
        };
        store.submit(&known, BASE, &secret(), &req_a).unwrap();
        let before = store.jobs().len();
        let clash = fixture(vec![(202, r#"{"task_id":"up-known","status":"queued"}"#)]);
        let req_b = UpscaleRequest {
            document_id: "doc-dup-b".into(),
            ..request()
        };
        assert_eq!(
            store.submit(&clash, BASE, &secret(), &req_b),
            Err(JobError::Malformed("task_id"))
        );
        assert_eq!(clash.sent().len(), 1);
        assert_eq!(store.jobs().len(), before + 1);
        let last = store.jobs().last().unwrap();
        assert_eq!(last.document_id, "doc-dup-b");
        assert_eq!(last.status, JobStatus::Failed);
        assert!(last.task_id.is_none());
        let retry_b = fixture(vec![]);
        assert!(matches!(
            store.submit(&retry_b, BASE, &secret(), &req_b),
            Err(JobError::Duplicate { .. })
        ));
        assert!(retry_b.sent().is_empty());

        // Transport failures send once, scrub the key and the URL, and
        // keep a record without a task id (timeout or failed) so the
        // same request is not posted a second time.
        let leak = format!("{BASE}?auth={SECRET}");
        for failure in [TransportError::TimedOut, TransportError::Failed(leak.clone())] {
            let is_timeout = failure == TransportError::TimedOut;
            let before = store.jobs().len();
            let failing = Failing(Cell::new(0), failure);
            let req = UpscaleRequest {
                document_id: format!("doc-{}", if is_timeout { "t" } else { "e" }),
                ..request()
            };
            let err = store.submit(&failing, BASE, &secret(), &req).unwrap_err();
            let rendered = format!("{err:?} {err}");
            no_secret(&rendered);
            assert!(!rendered.contains(BASE));
            assert_eq!(failing.0.get(), 1);
            assert_eq!(
                err,
                if is_timeout {
                    JobError::Timeout
                } else {
                    JobError::Transport("transport failed".to_string())
                }
            );
            assert_eq!(store.jobs().len(), before + 1);
            let last = store.jobs().last().unwrap();
            assert_eq!(
                last.status,
                if is_timeout {
                    JobStatus::Timeout
                } else {
                    JobStatus::Failed
                }
            );
            assert!(last.task_id.is_none());
            let retry = fixture(vec![]);
            assert!(matches!(
                store.submit(&retry, BASE, &secret(), &req),
                Err(JobError::Duplicate { .. })
            ));
            assert!(retry.sent().is_empty());
        }
        let text = store_text(&dir);
        no_secret(&text);
        assert!(!text.contains("Authorization") && !text.contains("Bearer"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn incompatible_corrupt_or_old_store_files_are_refused() {
        let dir = temp_dir("corrupt");
        let base = BaseUrl::parse(BASE).unwrap();
        let good_key = request_key(
            &base,
            &UpscaleRequest {
                document_id: "doc".into(),
                asset_sha256: ASSET.into(),
                factor: 2,
                model: "m".into(),
            },
        );
        let doc2_key = request_key(
            &base,
            &UpscaleRequest {
                document_id: "doc2".into(),
                asset_sha256: ASSET.into(),
                factor: 2,
                model: "m".into(),
            },
        );
        let other_base = BaseUrl::parse("https://upscale.example.com/").unwrap();
        let other_service_key = request_key(
            &other_base,
            &UpscaleRequest {
                document_id: "doc".into(),
                asset_sha256: ASSET.into(),
                factor: 2,
                model: "m".into(),
            },
        );
        let key = good_key.clone();
        let cases = [
            r#"{"version":0,"jobs":[]}"#.to_string(),
            r#"{"version":2,"jobs":[]}"#.to_string(),
            r#"{"version":1,"jobs":[],"secret":"x"}"#.to_string(),
            format!(
                r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"{key}","task_id":"up-1","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued","secret":"leak"}}]}}"#
            ),
            format!(
                r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"{key}","task_id":"../bad","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
            ),
            format!(
                r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"{key}","task_id":null,"document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
            ),
            format!(
                r#"{{"version":1,"jobs":[{{"service":"https://upscale.example.com/","request_key":"{other_service_key}","task_id":"up-1","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
            ),
            format!(
                r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"short","task_id":"up-1","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
            ),
            "not json".to_string(),
        ];
        for case in cases {
            fs::write(dir.join(STORE_FILE), &case).unwrap();
            assert!(
                matches!(JobStore::open(&dir), Err(JobError::Store(_))),
                "{case}"
            );
        }
        let duplicate_task = format!(
            r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"{good_key}","task_id":"up-1","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}},{{"service":"{BASE}","request_key":"{doc2_key}","task_id":"up-1","document_id":"doc2","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
        );
        fs::write(dir.join(STORE_FILE), duplicate_task).unwrap();
        assert!(matches!(JobStore::open(&dir), Err(JobError::Store(_))));
        let duplicate_key = format!(
            r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"{good_key}","task_id":"up-1","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}},{{"service":"{BASE}","request_key":"{good_key}","task_id":"up-2","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
        );
        fs::write(dir.join(STORE_FILE), duplicate_key).unwrap();
        assert!(matches!(JobStore::open(&dir), Err(JobError::Store(_))));

        // A record whose key matches its fields opens, but the same key
        // with a changed field or unstripped text is refused.
        let good = format!(
            r#"{{"version":1,"jobs":[{{"service":"{BASE}","request_key":"{good_key}","task_id":"up-1","document_id":"doc","asset_sha256":"{ASSET}","factor":2,"model":"m","status":"queued"}}]}}"#
        );
        fs::write(dir.join(STORE_FILE), &good).unwrap();
        assert_eq!(JobStore::open(&dir).unwrap().jobs().len(), 1);
        let tampered = good.replace(r#""model":"m""#, r#""model":"other""#);
        assert_ne!(tampered, good);
        fs::write(dir.join(STORE_FILE), tampered).unwrap();
        assert!(matches!(JobStore::open(&dir), Err(JobError::Store(_))));
        let spaced_doc = good.replace(r#""document_id":"doc""#, r#""document_id":" doc ""#);
        assert_ne!(spaced_doc, good);
        fs::write(dir.join(STORE_FILE), spaced_doc).unwrap();
        assert!(matches!(JobStore::open(&dir), Err(JobError::Store(_))));

        // Without the file the store is empty and opens cleanly.
        fs::remove_file(dir.join(STORE_FILE)).unwrap();
        assert!(JobStore::open(&dir).unwrap().jobs().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_submit_status_keeps_the_task_id_and_defaults_to_queued() {
        let dir = temp_dir("submit-status");
        let mut store = open(&dir);
        let transport = fixture(vec![
            (202, r#"{"task_id":"up-pending","status":"pending"}"#),
            (202, r#"{"task_id":"up-numeric","status":7}"#),
        ]);
        let first = store.submit(&transport, BASE, &secret(), &request()).unwrap();
        assert_eq!(first.task_id.as_deref(), Some("up-pending"));
        assert_eq!(first.status, JobStatus::Queued);
        let req = UpscaleRequest {
            document_id: "doc-two".into(),
            ..request()
        };
        let second = store.submit(&transport, BASE, &secret(), &req).unwrap();
        assert_eq!(second.task_id.as_deref(), Some("up-numeric"));
        assert_eq!(second.status, JobStatus::Queued);
        drop(store);
        let mut reopened = open(&dir);
        let running = fixture(vec![(200, r#"{"task_id":"up-pending","status":"running"}"#)]);
        let record = reopened
            .query(&running, BASE, &secret(), "up-pending")
            .unwrap();
        assert_eq!(record.status, JobStatus::Running);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_failures_roll_back_memory_and_keep_the_stored_status() {
        let dir = temp_dir("rollback");
        let mut store = open(&dir);
        let submit = fixture(vec![(202, r#"{"task_id":"up-save","status":"queued"}"#)]);
        store.submit(&submit, BASE, &secret(), &request()).unwrap();
        let backup = dir.with_file_name(format!(
            "{}-bak",
            dir.file_name().unwrap().to_string_lossy()
        ));
        let _ = fs::remove_dir_all(&backup);
        fs::rename(&dir, &backup).unwrap();
        // A file at the store path makes saving fail on every platform.
        fs::write(&dir, "blocker").unwrap();
        let done = fixture(vec![(200, r#"{"task_id":"up-save","status":"done"}"#)]);
        assert!(matches!(
            store.query(&done, BASE, &secret(), "up-save"),
            Err(JobError::Store(_))
        ));
        assert_eq!(store.jobs()[0].status, JobStatus::Queued);
        let req = UpscaleRequest {
            document_id: "doc-next".into(),
            ..request()
        };
        let next = fixture(vec![(202, r#"{"task_id":"up-next"}"#)]);
        assert!(matches!(
            store.submit(&next, BASE, &secret(), &req),
            Err(JobError::Store(_))
        ));
        assert_eq!(store.jobs().len(), 1);
        fs::remove_file(&dir).unwrap();
        fs::rename(&backup, &dir).unwrap();
        drop(store);
        let reopened = open(&dir);
        assert_eq!(reopened.jobs().len(), 1);
        assert_eq!(reopened.jobs()[0].status, JobStatus::Queued);
        assert_eq!(reopened.jobs()[0].task_id.as_deref(), Some("up-save"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
