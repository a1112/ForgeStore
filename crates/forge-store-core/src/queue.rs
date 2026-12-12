use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum QueueError {
    #[error("queue storage: {0}")]
    Storage(#[from] rusqlite::Error),
    #[error("queue lock poisoned")]
    Poisoned,
    #[error("unknown job or invalid state transition")]
    InvalidTransition,
    #[error("job not found")]
    JobNotFound,
    #[error("package transaction cannot be cancelled after starting")]
    PackageTransactionRunning,
    #[error("invalid application ID")]
    InvalidAppId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    Compatforge,
    Flatpak,
    ForgePackage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Install,
    Update,
    Uninstall,
    Rollback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobState {
    Queued,
    Running,
    Cancelling,
    Interrupted,
    Succeeded,
    Failed,
    Cancelled,
}

pub enum WorkerOutcome<'a> {
    Completed,
    Failed(&'a str),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Job {
    pub id: String,
    pub app_id: String,
    pub backend: Backend,
    pub action: Action,
    pub state: JobState,
    pub detail: Option<String>,
}

pub struct JobQueue {
    conn: Mutex<Connection>,
}

impl Backend {
    fn as_str(self) -> &'static str {
        match self {
            Self::Compatforge => "compatforge",
            Self::Flatpak => "flatpak",
            Self::ForgePackage => "forge-package",
        }
    }
    fn parse(value: &str) -> rusqlite::Result<Self> {
        match value {
            "compatforge" => Ok(Self::Compatforge),
            "flatpak" => Ok(Self::Flatpak),
            "forge-package" => Ok(Self::ForgePackage),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
}

impl Action {
    fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Update => "update",
            Self::Uninstall => "uninstall",
            Self::Rollback => "rollback",
        }
    }
    fn parse(value: &str) -> rusqlite::Result<Self> {
        match value {
            "install" => Ok(Self::Install),
            "update" => Ok(Self::Update),
            "uninstall" => Ok(Self::Uninstall),
            "rollback" => Ok(Self::Rollback),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
}

impl JobState {
    fn parse(value: &str) -> rusqlite::Result<Self> {
        match value {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "cancelling" => Ok(Self::Cancelling),
            "interrupted" => Ok(Self::Interrupted),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
}

fn row_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<Job> {
    let backend: String = row.get(2)?;
    let action: String = row.get(3)?;
    let state: String = row.get(4)?;
    Ok(Job {
        id: row.get(0)?,
        app_id: row.get(1)?,
        backend: Backend::parse(&backend)?,
        action: Action::parse(&action)?,
        state: JobState::parse(&state)?,
        detail: row.get(5)?,
    })
}

const COLUMNS: &str = "id,app_id,backend,action,state,detail";

fn find_job(conn: &Connection, id: &str) -> rusqlite::Result<Option<Job>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM jobs WHERE id=?1"),
        [id],
        row_job,
    )
    .optional()
}

impl JobQueue {
    pub fn open(path: &Path) -> Result<Self, QueueError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;\
             CREATE TABLE IF NOT EXISTS jobs (sequence INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,\
             app_id TEXT NOT NULL, backend TEXT NOT NULL, action TEXT NOT NULL, state TEXT NOT NULL, detail TEXT);\
             CREATE UNIQUE INDEX IF NOT EXISTS one_active_job_per_app ON jobs(app_id)\
             WHERE state IN ('queued','running','cancelling');\
             UPDATE jobs SET state='interrupted', detail='worker stopped before confirmation'\
             WHERE state IN ('running','cancelling');")?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, QueueError> {
        self.conn.lock().map_err(|_| QueueError::Poisoned)
    }

    pub fn enqueue(
        &self,
        app_id: &str,
        backend: Backend,
        action: Action,
    ) -> Result<Job, QueueError> {
        if !valid_app_id(app_id) {
            return Err(QueueError::InvalidAppId);
        }
        let job = Job {
            id: Uuid::new_v4().to_string(),
            app_id: app_id.into(),
            backend,
            action,
            state: JobState::Queued,
            detail: None,
        };
        self.lock()?.execute(
            "INSERT INTO jobs(id,app_id,backend,action,state) VALUES (?1,?2,?3,?4,'queued')",
            params![job.id, job.app_id, backend.as_str(), action.as_str()],
        )?;
        Ok(job)
    }

    pub fn get(&self, id: &str) -> Result<Option<Job>, QueueError> {
        let conn = self.lock()?;
        Ok(find_job(&conn, id)?)
    }

    pub fn list(&self) -> Result<Vec<Job>, QueueError> {
        let conn = self.lock()?;
        let mut statement =
            conn.prepare(&format!("SELECT {COLUMNS} FROM jobs ORDER BY sequence"))?;
        let rows = statement.query_map([], row_job)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Keep every active job, then fill the remaining slots with the newest history.
    /// Return the selected jobs in enqueue order and whether any history was omitted.
    pub fn list_recent(&self, limit: usize) -> Result<(Vec<Job>, bool), QueueError> {
        if !(1..=256).contains(&limit) {
            return Err(QueueError::InvalidTransition);
        }
        let mut conn = self.lock()?;
        let transaction = conn.transaction()?;
        let total: i64 =
            transaction.query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0))?;
        let visible = {
            let mut statement = transaction.prepare(&format!(
                "WITH active_jobs AS (
                     SELECT sequence FROM jobs WHERE state IN ('queued','running','cancelling')
                 ), recent_history AS (
                     SELECT sequence FROM jobs WHERE sequence NOT IN (SELECT sequence FROM active_jobs)
                     ORDER BY sequence DESC LIMIT MAX(?1 - (SELECT COUNT(*) FROM active_jobs), 0)
                 )
                 SELECT {COLUMNS} FROM jobs WHERE sequence IN (
                     SELECT sequence FROM active_jobs UNION ALL SELECT sequence FROM recent_history
                 ) ORDER BY sequence"
            ))?;
            let rows = statement.query_map([limit as i64], row_job)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        transaction.commit()?;
        let has_more = total > visible.len() as i64;
        Ok((visible, has_more))
    }

    pub fn start_next(&self) -> Result<Option<Job>, QueueError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(&format!("UPDATE jobs SET state='running' WHERE sequence=(\
            SELECT sequence FROM jobs WHERE state='queued' ORDER BY sequence LIMIT 1) RETURNING {COLUMNS}"))?;
        Ok(statement.query_row([], row_job).optional()?)
    }

    pub fn cancel(&self, id: &str) -> Result<(), QueueError> {
        let conn = self.lock()?;
        let count = conn.execute(
            "UPDATE jobs SET state=CASE state WHEN 'queued' THEN 'cancelled' ELSE 'cancelling' END
             WHERE id=?1 AND (state='queued' OR (state='running' AND backend<>'forge-package'))",
            [id],
        )?;
        if count == 1 {
            return Ok(());
        }
        let error = match find_job(&conn, id)? {
            None => QueueError::JobNotFound,
            Some(Job {
                backend: Backend::ForgePackage,
                state: JobState::Running,
                ..
            }) => QueueError::PackageTransactionRunning,
            Some(_) => QueueError::InvalidTransition,
        };
        Err(error)
    }

    /// Record the worker's observed outcome against the state at the time of the write.
    pub fn record_worker_outcome(
        &self,
        id: &str,
        outcome: WorkerOutcome<'_>,
    ) -> Result<(), QueueError> {
        let (state, running_detail, cancelling_detail) = match outcome {
            WorkerOutcome::Completed => (
                "succeeded",
                None,
                Some("provider completed before cancellation"),
            ),
            WorkerOutcome::Failed(detail) if detail.len() <= 4096 => {
                ("failed", Some(detail), Some(detail))
            }
            WorkerOutcome::Failed(_) => return Err(QueueError::InvalidTransition),
            WorkerOutcome::Cancelled => (
                "cancelled",
                Some("backend cancelled without a store cancellation request"),
                None,
            ),
        };
        // SQLite evaluates both assignments against the old state in this single update.
        let count = self.lock()?.execute(
            "UPDATE jobs SET
                state=CASE WHEN state='running' AND ?2='cancelled' THEN 'failed' ELSE ?2 END,
                detail=CASE WHEN state='cancelling' THEN ?4 ELSE ?3 END
             WHERE id=?1 AND state IN ('running','cancelling')",
            params![id, state, running_detail, cancelling_detail],
        )?;
        if count != 1 {
            return Err(QueueError::InvalidTransition);
        }
        Ok(())
    }

    pub fn acknowledge_cancel(&self, id: &str) -> Result<(), QueueError> {
        let count = self.lock()?.execute(
            "UPDATE jobs SET state='cancelled' WHERE id=?1 AND state='cancelling'",
            [id],
        )?;
        if count == 1 {
            Ok(())
        } else {
            Err(QueueError::InvalidTransition)
        }
    }

    pub fn finish(&self, id: &str, success: bool, detail: Option<&str>) -> Result<(), QueueError> {
        if detail.is_some_and(|text| text.len() > 4096) {
            return Err(QueueError::InvalidTransition);
        }
        let state = if success { "succeeded" } else { "failed" };
        let count = self.lock()?.execute(
            "UPDATE jobs SET state=?2,detail=?3 WHERE id=?1 AND state='running'",
            params![id, state, detail],
        )?;
        if count == 1 {
            Ok(())
        } else {
            Err(QueueError::InvalidTransition)
        }
    }

    pub fn finish_after_cancel(
        &self,
        id: &str,
        success: bool,
        detail: Option<&str>,
    ) -> Result<(), QueueError> {
        if detail.is_some_and(|text| text.len() > 4096) {
            return Err(QueueError::InvalidTransition);
        }
        let state = if success { "succeeded" } else { "failed" };
        let count = self.lock()?.execute(
            "UPDATE jobs SET state=?2,detail=?3 WHERE id=?1 AND state='cancelling'",
            params![id, state, detail],
        )?;
        if count == 1 {
            Ok(())
        } else {
            Err(QueueError::InvalidTransition)
        }
    }

    pub fn retry(&self, id: &str) -> Result<Job, QueueError> {
        let old = self.get(id)?.ok_or(QueueError::InvalidTransition)?;
        if !matches!(
            old.state,
            JobState::Interrupted | JobState::Failed | JobState::Cancelled
        ) {
            return Err(QueueError::InvalidTransition);
        }
        self.enqueue(&old.app_id, old.backend, old.action)
    }
}

fn valid_app_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}
