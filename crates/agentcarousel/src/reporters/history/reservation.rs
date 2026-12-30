//! Each participating database serializes admission before any worker starts.
//! A crash between files can consume an ID, but cannot authorize a second spin.
use super::*;
use rusqlite::TransactionBehavior::Immediate;

tokio::task_local! {
    pub(crate) static OWNER: String;
}

/// Single-use authority to finish a spin. The opaque owner follows the grid
/// across worker threads. Never derive it from the caller's reusable plan.
pub(crate) struct Reservation {
    id: String,
    owner: String,
    path: PathBuf,
}

fn schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS spin_reservations_v1(
        run_id TEXT PRIMARY KEY NOT NULL,
        owner TEXT NOT NULL,
        archive_sha256 TEXT
    )",
    )
}

fn occupied(db: &Connection, id: &str) -> rusqlite::Result<bool> {
    for (table, column) in [
        ("runs", "id"),
        ("run_tags", "run_id"),
        ("run_labels_v1", "run_id"),
        ("inference_plans_v1", "run_id"),
        ("inference_tests_v1", "run_id"),
        ("inference_trials_v1", "run_id"),
        ("inference_calls_v1", "run_id"),
    ] {
        if db.table_exists(None, table)?
            && db
                .prepare(&format!("SELECT 1 FROM {table} WHERE {column}=?1"))?
                .exists([id])?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn claim(path: &std::path::Path, id: &str, owner: &str, history: bool) -> Result<(), HistoryError> {
    let mut db = open_path(path)?;
    let tx = db.transaction_with_behavior(Immediate)?;
    if history {
        ensure_runs_table(&tx)?;
        ensure_tags_table(&tx)?;
    }
    schema(&tx)?;
    if occupied(&tx, id)? {
        return Err(HistoryError::UsedId);
    }
    tx.execute(
        "INSERT INTO spin_reservations_v1(run_id,owner) VALUES(?1,?2)
        ON CONFLICT(run_id) DO NOTHING",
        params![id, owner],
    )?;
    // Two different paths may designate the same database.
    check_owner(&tx, id, owner)?;
    tx.commit()?;
    Ok(())
}

fn check_owner(db: &Connection, id: &str, owner: &str) -> Result<(), HistoryError> {
    if !db
        .prepare("SELECT 1 FROM spin_reservations_v1 WHERE run_id=?1 AND owner=?2")?
        .exists(params![id, owner])?
    {
        return Err(HistoryError::UsedId);
    }
    Ok(())
}

impl Reservation {
    /// Reserve after approval. Offline execution checks existing metrics stores
    /// but never creates a new one. A lost metrics store cannot grant ownership.
    pub(crate) fn start(id: &str, offline: bool) -> Result<Self, HistoryError> {
        let path = history_path();
        let owner = ulid::Ulid::new().to_string();
        if id.trim().is_empty() || id.chars().any(char::is_control) {
            return Err(HistoryError::UsedId);
        }
        claim(&path, id, &owner, true)?;
        if let Some(metrics) = env::var_os("AGENTCAROUSEL_METRICS_DB").map(PathBuf::from) {
            if path != metrics && (!offline || metrics.is_file()) {
                // An existing store with unreadable keys cannot safely be
                // assumed empty. A missing optional sink has no prior grid.
                if let Err(error) = claim(&metrics, id, &owner, false) {
                    if matches!(
                        error,
                        HistoryError::UsedId | HistoryError::QueryError { .. }
                    ) || metrics.is_file()
                    {
                        return Err(error);
                    }
                    eprintln!("warning: inference measurements unavailable. Cannot reserve measurement storage.");
                }
            }
        }
        Ok(Self {
            id: id.into(),
            owner,
            path,
        })
    }

    pub(crate) fn dispatch<T>(&self, f: impl FnOnce() -> T) -> T {
        OWNER.sync_scope(self.owner.clone(), f)
    }

    pub(crate) fn finish(self, run: &Run) -> Result<(), HistoryError> {
        if self.id != run.id.0 {
            return Err(HistoryError::MismatchedId(self.id));
        }
        let mut db = open_path(&self.path)?;
        let tx = db.transaction_with_behavior(Immediate)?;
        check_owner(&tx, &self.id, &self.owner)?;
        insert_run(&tx, run)?;
        tx.commit()?;
        Ok(())
    }
}

/// Unscoped directory executions have no SQLite history admission. Give the
/// first linked write its own identity and never adopt a pre-existing grid.
pub(in crate::reporters) fn grid_owner(
    db: &Connection,
    id: &str,
    owner: &str,
    admitted: bool,
) -> rusqlite::Result<()> {
    schema(db)?;
    if !admitted
        && !db
            .prepare("SELECT 1 FROM spin_reservations_v1 WHERE run_id=?1")?
            .exists([id])?
        && !occupied(db, id)?
    {
        db.execute(
            "INSERT INTO spin_reservations_v1(run_id,owner) VALUES(?1,?2)",
            params![id, owner],
        )?;
    }
    db.query_row(
        "SELECT 1 FROM spin_reservations_v1 WHERE run_id=?1 AND owner=?2",
        params![id, owner],
        |_| Ok(()),
    )
}

/// Bind the exact project archive before publication. Recovery accepts the
/// same archive again, including when local history has been restored.
pub(crate) fn bind_archive(id: &str, digest: &str) -> Result<(), HistoryError> {
    let db = open_connection()?;
    if db.execute(
        "UPDATE spin_reservations_v1 SET archive_sha256=?2 WHERE run_id=?1
        AND (archive_sha256 IS NULL OR archive_sha256=?2)",
        params![id, digest],
    )? != 1
    {
        return Err(HistoryError::ArchiveConflict);
    }
    Ok(())
}

pub(super) fn restore(tx: &Connection, run: &Run, digest: &str) -> Result<(), HistoryError> {
    schema(tx)?;
    let id = &run.id.0;
    let previous: Option<Option<String>> = tx
        .query_row(
            "SELECT archive_sha256 FROM spin_reservations_v1 WHERE run_id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    let json = serde_json::to_value(run).map_err(|source| HistoryError::ParseError { source })?;
    let existing: Option<String> = tx
        .query_row("SELECT run_json FROM runs WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    if let Some(hash) = previous {
        if hash.as_deref() != Some(digest) {
            return Err(HistoryError::ArchiveConflict);
        }
    } else {
        if existing.is_none() && occupied(tx, id)? {
            return Err(HistoryError::ArchiveConflict);
        }
        tx.execute(
            "INSERT INTO spin_reservations_v1(run_id,owner,archive_sha256) VALUES(?1,?2,?3)",
            params![id, ulid::Ulid::new().to_string(), digest],
        )?;
    }
    if let Some(original) = existing {
        let stored: serde_json::Value = serde_json::from_str(&original)
            .map_err(|source| HistoryError::ParseError { source })?;
        // A local original may retain fields withheld from automatic exports.
        if stored != json
            && serde_json::to_value(crate::cli::archive_projection(read_exact(tx, id, false)?))
                .map_err(|source| HistoryError::ParseError { source })?
                != json
        {
            return Err(HistoryError::ArchiveConflict);
        }
    } else {
        tx.execute(
            "INSERT INTO runs(id,started_at,run_json) VALUES(?1,?2,?3)",
            params![id, run.started_at.to_rfc3339(), json.to_string()],
        )?;
    }
    Ok(())
}
