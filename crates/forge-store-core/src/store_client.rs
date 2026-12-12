use crate::queue::Action;
use crate::service_api::{
    decode_reply, ApiError, JobReceipt, ServiceError, StoreRequest, StoreSnapshot, MAX_REPLY_BYTES,
};
use serde::de::DeserializeOwned;
use std::{io, path::PathBuf, time::Duration};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("store socket I/O: {0}")]
    Io(#[from] io::Error),
    #[error("store socket peer is not owned by the calling UID")]
    PeerUidMismatch,
    #[error("store socket did not return a reply before the deadline")]
    Timeout,
    #[error(transparent)]
    Protocol(#[from] ApiError),
    #[error(transparent)]
    Rejected(#[from] ServiceError),
}

pub struct StoreClient {
    socket: PathBuf,
}

impl StoreClient {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
        }
    }

    pub async fn snapshot(&self) -> Result<StoreSnapshot, ClientError> {
        self.call(StoreRequest::Snapshot {
            request_id: request_id(),
        })
        .await
    }

    pub async fn enqueue(&self, app_id: &str, action: Action) -> Result<JobReceipt, ClientError> {
        self.call(StoreRequest::Enqueue {
            request_id: request_id(),
            app_id: app_id.into(),
            action,
        })
        .await
    }

    pub async fn cancel(&self, job_id: &str) -> Result<JobReceipt, ClientError> {
        self.call(StoreRequest::Cancel {
            request_id: request_id(),
            job_id: job_id.into(),
        })
        .await
    }

    pub async fn retry(&self, job_id: &str) -> Result<JobReceipt, ClientError> {
        self.call(StoreRequest::Retry {
            request_id: request_id(),
            job_id: job_id.into(),
        })
        .await
    }

    async fn call<T: DeserializeOwned>(&self, request: StoreRequest) -> Result<T, ClientError> {
        let encoded = request.encode()?;
        tokio::time::timeout(Duration::from_secs(10), async {
            let mut stream = UnixStream::connect(&self.socket).await?;
            if stream.peer_cred()?.uid() != unsafe { libc::geteuid() } {
                return Err(ClientError::PeerUidMismatch);
            }
            stream.write_all(&encoded).await?;
            let mut response = Vec::new();
            BufReader::new(stream)
                .take((MAX_REPLY_BYTES + 1) as u64)
                .read_until(b'\n', &mut response)
                .await?;
            Ok(decode_reply(&response, request.request_id())??)
        })
        .await
        .map_err(|_| ClientError::Timeout)?
    }
}

fn request_id() -> String {
    format!("ctl-{}", Uuid::new_v4())
}
