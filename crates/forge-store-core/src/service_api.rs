use crate::catalogue::Catalog;
use crate::queue::{Action, Backend, Job};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::value::RawValue;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const SCHEMA_VERSION: u64 = 1;
pub const MAX_LINE_BYTES: usize = 4096;
pub const MAX_REPLY_BYTES: usize = 1024 * 1024;

pub fn user_socket_path(runtime_directory: &Path) -> Option<PathBuf> {
    runtime_directory
        .is_absolute()
        .then(|| runtime_directory.join("forge-store/store.sock"))
}

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("invalid store request")]
    Invalid,
    #[error("invalid store JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("store protocol version {received} is unsupported")]
    UnsupportedVersion { request_id: String, received: u64 },
    #[error("store reply version or request ID differs")]
    ReplyMismatch,
    #[error("invalid store reply")]
    InvalidReply,
    #[error("store frame exceeds its byte limit")]
    FrameTooLarge,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StoreRequest {
    Snapshot {
        request_id: String,
    },
    Enqueue {
        request_id: String,
        app_id: String,
        action: Action,
    },
    Cancel {
        request_id: String,
        job_id: String,
    },
    Retry {
        request_id: String,
        job_id: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequestFrame<T> {
    schema_version: u64,
    request_id: String,
    operation: String,
    payload: T,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SnapshotPayload {}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EnqueuePayload {
    app_id: String,
    action: Action,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JobPayload {
    job_id: String,
}

impl StoreRequest {
    pub fn request_id(&self) -> &str {
        match self {
            Self::Snapshot { request_id }
            | Self::Enqueue { request_id, .. }
            | Self::Cancel { request_id, .. }
            | Self::Retry { request_id, .. } => request_id,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, ApiError> {
        let request_id = self.request_id();
        if !valid_token(request_id) {
            return Err(ApiError::Invalid);
        }
        match self {
            Self::Snapshot { .. } => request_line(request_id, "snapshot", SnapshotPayload {}),
            Self::Enqueue { app_id, action, .. } if valid_app_id(app_id) => request_line(
                request_id,
                "enqueue",
                EnqueuePayload {
                    app_id: app_id.clone(),
                    action: *action,
                },
            ),
            Self::Cancel { job_id, .. } if valid_token(job_id) => request_line(
                request_id,
                "cancel",
                JobPayload {
                    job_id: job_id.clone(),
                },
            ),
            Self::Retry { job_id, .. } if valid_token(job_id) => request_line(
                request_id,
                "retry",
                JobPayload {
                    job_id: job_id.clone(),
                },
            ),
            _ => Err(ApiError::Invalid),
        }
    }
}

pub fn parse_request(bytes: &[u8]) -> Result<StoreRequest, ApiError> {
    let request: RequestFrame<&RawValue> = serde_json::from_slice(unframe(bytes, MAX_LINE_BYTES)?)?;
    let request_id = request.request_id;
    if !valid_token(&request_id) {
        return Err(ApiError::Invalid);
    }
    if request.schema_version != SCHEMA_VERSION {
        return Err(ApiError::UnsupportedVersion {
            request_id,
            received: request.schema_version,
        });
    }
    if !request.payload.get().trim_start().starts_with('{') {
        return Err(ApiError::Invalid);
    }
    match request.operation.as_str() {
        "snapshot" => {
            serde_json::from_str::<SnapshotPayload>(request.payload.get())?;
            Ok(StoreRequest::Snapshot { request_id })
        }
        "enqueue" => {
            let EnqueuePayload { app_id, action } = serde_json::from_str(request.payload.get())?;
            if !valid_app_id(&app_id) {
                return Err(ApiError::Invalid);
            }
            Ok(StoreRequest::Enqueue {
                request_id,
                app_id,
                action,
            })
        }
        "cancel" | "retry" => {
            let JobPayload { job_id } = serde_json::from_str(request.payload.get())?;
            if !valid_token(&job_id) {
                return Err(ApiError::Invalid);
            }
            if request.operation == "cancel" {
                Ok(StoreRequest::Cancel { request_id, job_id })
            } else {
                Ok(StoreRequest::Retry { request_id, job_id })
            }
        }
        _ => Err(ApiError::Invalid),
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreSnapshot<C = Catalog> {
    pub catalogue: C,
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub jobs_has_more: bool,
    pub installed: Vec<InstalledApplication>,
    pub backends: StoreBackends,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstalledApplication {
    pub app_id: String,
    pub backend: Backend,
    pub version: String,
    pub can_rollback: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreBackends {
    pub compatforge: BackendStatus,
    pub flatpak: BackendStatus,
    pub forge_package: BackendStatus,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BackendStatus {
    pub available: bool,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JobReceipt {
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    InvalidRequest,
    UnsupportedVersion,
    NotFound,
    Unsupported,
    Conflict,
    Storage,
    Internal,
    SnapshotTooLarge,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, Error)]
#[serde(deny_unknown_fields)]
#[error("{code:?} {message}")]
pub struct ServiceError {
    pub code: ErrorCode,
    pub message: String,
}

impl ServiceError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReplyFrame<T, E = ServiceError> {
    schema_version: u64,
    request_id: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<E>,
}

pub fn encode_reply<T: Serialize>(
    request_id: &str,
    result: Result<T, ServiceError>,
) -> Result<Vec<u8>, ApiError> {
    let (ok, result, error) = match result {
        Ok(result) => (true, Some(result), None),
        Err(error) => (false, None, Some(error)),
    };
    frame(
        &ReplyFrame {
            schema_version: SCHEMA_VERSION,
            request_id: request_id.into(),
            ok,
            result,
            error,
        },
        MAX_REPLY_BYTES,
    )
}

pub fn decode_reply<T: DeserializeOwned>(
    bytes: &[u8],
    request_id: &str,
) -> Result<Result<T, ServiceError>, ApiError> {
    let reply: ReplyFrame<&RawValue, &RawValue> =
        serde_json::from_slice(unframe(bytes, MAX_REPLY_BYTES)?)?;
    if reply.schema_version != SCHEMA_VERSION || reply.request_id != request_id {
        return Err(ApiError::ReplyMismatch);
    }
    match (reply.ok, reply.result, reply.error) {
        (true, Some(result), None) if result.get().trim_start().starts_with('{') => {
            Ok(Ok(serde_json::from_str(result.get())?))
        }
        (false, None, Some(error)) if error.get().trim_start().starts_with('{') => {
            Ok(Err(serde_json::from_str(error.get())?))
        }
        _ => Err(ApiError::InvalidReply),
    }
}

fn valid_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn valid_app_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
}

fn request_line<T: Serialize>(
    request_id: &str,
    operation: &str,
    payload: T,
) -> Result<Vec<u8>, ApiError> {
    frame(
        &RequestFrame {
            schema_version: SCHEMA_VERSION,
            request_id: request_id.into(),
            operation: operation.into(),
            payload,
        },
        MAX_LINE_BYTES,
    )
}

fn frame(value: &impl Serialize, limit: usize) -> Result<Vec<u8>, ApiError> {
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.len() >= limit {
        return Err(ApiError::FrameTooLarge);
    }
    bytes.push(b'\n');
    Ok(bytes)
}

fn unframe(bytes: &[u8], limit: usize) -> Result<&[u8], ApiError> {
    if bytes.len() > limit {
        return Err(ApiError::FrameTooLarge);
    }
    bytes
        .strip_suffix(b"\n")
        .filter(|line| {
            !line.contains(&b'\n') && line.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
        })
        .ok_or(ApiError::Invalid)
}
