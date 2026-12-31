pub(crate) mod policy;
pub(super) mod reservation;
use crate::core::Run;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::env;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Clone, serde::Serialize)]
pub struct RunListing {
    pub id: String,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error("History incomplete · at least 1 unreadable run. {0}")]
    Incomplete(&'static str),
    #[error("History unavailable. Check current exclusions and recovery permission.")]
    Withheld,
    #[error("History destination conflicts with private storage. Check settings and permissions.")]
    PrivateDestination,
    #[error("Run ID already used or unavailable. Choose a new run ID.")]
    UsedId,
    #[error("Archive conflicts with local history. Keep the original and verify the selected project and run ID.")]
    ArchiveConflict,
    #[error("Run '{0}' not found in history database.")]
    NotFound(String),
    #[error("Run prefix '{0}' matches multiple runs. Use the full run ID.")]
    Ambiguous(String),
    #[error("'{0}' names a run and a tag for a different run. Use --baseline-tag or choose a different tag name.")]
    ConflictingTag(String),
    #[error("Baseline prefix '{0}' selects the current run. Use its full ID for a self-comparison or --baseline-tag to require a tag.")]
    SelfPrefix(String),
    #[error("Run '{0}' is a tag target. Choose a different run ID to preserve the baseline.")]
    TaggedRun(String),
    #[error("Stored run ID does not match history key '{0}'.")]
    MismatchedId(String),
    #[error("Could not pin baseline: {0}")]
    Pin(String),
    #[error("failed to open history db at {path}: {source}")]
    OpenError {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to connect history db at {path}: {source}")]
    ConnectError {
        path: PathBuf,
        source: rusqlite::Error,
    },
    #[error("failed to run history query: {source}")]
    QueryError {
        #[from]
        source: rusqlite::Error,
    },
    #[error("failed to parse run json: {source}")]
    ParseError { source: serde_json::Error },
}

/// Save a new result once. A reused ID, including an interrupted run, is rejected.
pub fn persist_run(run: &Run) -> Result<(), HistoryError> {
    reservation::Reservation::start(&run.id.0, run.runner_offline)?.finish(run)
}

fn insert_run(conn: &Connection, run: &Run) -> Result<(), HistoryError> {
    super::schema::install(conn, super::schema::ORIGINS)?;
    let json = serde_json::to_string(run).map_err(|source| HistoryError::ParseError { source })?;
    // Check and write in one statement. A deleted tag target must not silently
    // acquire new contents either.
    if conn.execute(
        "INSERT INTO runs (id, started_at, run_json)
         SELECT ?1, ?2, ?3 WHERE NOT EXISTS (SELECT 1 FROM run_tags WHERE run_id = ?1)",
        params![run.id.0, run.started_at.to_rfc3339(), json],
    )? == 0
    {
        return Err(HistoryError::TaggedRun(run.id.0.clone()));
    }
    conn.execute(
        "INSERT INTO run_labels_v1(run_id,started_at,workload) VALUES (?1, ?2, ?3)",
        params![
            run.id.0,
            run.started_at.to_rfc3339(),
            super::inference::workload()
        ],
    )?;
    Ok(())
}

pub fn list_runs(limit: usize) -> Result<Vec<RunListing>, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    listings(&conn, limit)
}

/// Read existing keys newest first without creating a database or tables.
/// A missing database is empty. Propagate access and decoding failures.
pub(crate) fn inspect_keys(limit: usize) -> Result<Vec<RunListing>, HistoryError> {
    let path = history_path();
    if !path
        .try_exists()
        .map_err(|source| HistoryError::OpenError {
            path: path.clone(),
            source,
        })?
    {
        return Ok(vec![]);
    }
    let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|source| HistoryError::ConnectError { path, source })?;
    listings(&conn, limit)
}

fn listings(conn: &Connection, limit: usize) -> Result<Vec<RunListing>, HistoryError> {
    let mut stmt = conn
        .prepare("SELECT id, started_at FROM runs ORDER BY started_at DESC, rowid DESC LIMIT ?1")
        .map_err(|source| HistoryError::QueryError { source })?;
    let rows = stmt
        .query_map([limit as i64], |row| {
            let id: String = row.get(0)?;
            let started_at: String = row.get(1)?;
            let parsed = DateTime::parse_from_rfc3339(&started_at)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            Ok(RunListing {
                id,
                started_at: parsed.with_timezone(&Utc),
            })
        })
        .map_err(|source| HistoryError::QueryError { source })?;

    let policy = policy::Policy::load()?;
    rows.map(|row| {
        let row = row?;
        policy.stored(conn, &row.id)?;
        Ok(row)
    })
    .collect()
}

pub fn list_full_runs(limit: usize) -> Result<Vec<Run>, HistoryError> {
    history_window(None, limit)
}

/// The limit counts matching runs. Validate each candidate before filtering.
pub fn list_full_runs_by_skill(skill: &str, limit: usize) -> Result<Vec<Run>, HistoryError> {
    history_window(Some(skill), limit)
}

fn history_window(skill: Option<&str>, limit: usize) -> Result<Vec<Run>, HistoryError> {
    use HistoryError::Incomplete;
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let policy = policy::Policy::load()?;
    // Sort only keys, then read payloads in the same SQLite snapshot.
    let mut stmt = conn.prepare(
        "SELECT rowid, id, started_at FROM runs ORDER BY started_at DESC, rowid DESC LIMIT ?1",
    )?;
    let mut payload = conn.prepare("SELECT run_json FROM runs WHERE rowid = ?1")?;
    let bound = if skill.is_some() {
        -1
    } else {
        i64::try_from(limit).unwrap_or(-1)
    };
    let mut rows = stmt.query([bound])?;
    let mut runs = Vec::new();
    while runs.len() < limit {
        let Some(row) = rows.next()? else { break };
        let id: String = row.get(1).map_err(|_| Incomplete("Invalid history key."))?;
        policy.stored(&conn, &id)?;
        let time: String = row.get(2).map_err(|_| Incomplete("Invalid start time."))?;
        DateTime::parse_from_rfc3339(&time).map_err(|_| Incomplete("Invalid start time."))?;
        let json: String = payload
            .query_row([row.get::<_, i64>(0)?], |r| r.get(0))
            .map_err(|e| match e {
                rusqlite::Error::InvalidColumnType(..)
                | rusqlite::Error::FromSqlConversionFailure(..) => {
                    Incomplete("Invalid run storage type or encoding.")
                }
                other => other.into(),
            })?;
        let run = parse_stored_run(&json).map_err(|_| Incomplete("Invalid run JSON."))?;
        if run.id.0 != id || id.trim().is_empty() || id.chars().any(char::is_control) {
            return Err(Incomplete("Invalid or conflicting run ID."));
        }
        if skill.is_none() || run.skill_or_agent.as_deref() == skill {
            runs.push(run);
        }
    }
    Ok(runs)
}

/// Returns the most recent run for `skill_or_agent` that is older than `before_run_id`.
pub fn find_previous_run(
    skill_or_agent: &str,
    before_run_id: &str,
) -> Result<Option<Run>, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    // Walk earlier IDs in order and stop at the first matching skill. Sort
    // only the keys so large, unrelated run payloads stay out of the sorter.
    let mut stmt = conn.prepare(
        "SELECT id FROM runs
         WHERE (started_at, rowid) < (SELECT started_at, rowid FROM runs WHERE id = ?1)
         ORDER BY started_at DESC, rowid DESC",
    )?;
    let mut rows = stmt.query([before_run_id])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let run = read_exact(&conn, &id, false)?;
        if run.skill_or_agent.as_deref() == Some(skill_or_agent) {
            return Ok(Some(run));
        }
    }
    Ok(None)
}

/// Store a canonical run ID, even when the user supplied a short prefix.
pub fn tag_run(name: &str, run_id: &str) -> Result<(), HistoryError> {
    tag_with_pin(name, run_id, None, |_| Ok(None)).map(|_| ())
}

pub(crate) fn tag_with_pin(
    name: &str,
    run_id: &str,
    restored: Option<&(Run, String)>,
    pin: impl FnOnce(&str) -> Result<Option<PathBuf>, String>,
) -> Result<String, HistoryError> {
    if let Some((run, digest)) = restored {
        if policy::archive(&run.id.0, digest)? && !super::grant::prepare(&history_path()) {
            return Err(HistoryError::Withheld);
        }
    }
    let mut conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some((run, digest)) = restored {
        if run.id.0 != run_id {
            return Err(HistoryError::MismatchedId(run_id.into()));
        }
        reservation::restore(&tx, run, digest)?;
    }
    let id = resolve_id(&tx, run_id)?;
    // Check that the selected row is readable before replacing an existing tag.
    read_exact(&tx, &id, false)?;
    ensure_tags_table(&tx)?;
    tx.execute(
        "INSERT OR REPLACE INTO run_tags (name, run_id) VALUES (?1, ?2)",
        params![name, id],
    )?;
    let marker = pin(&id).map_err(HistoryError::Pin)?;
    policy::Policy::load()?.stored(&tx, &id)?;
    if let Some(path) = marker {
        commit_pin(tx, path, &id)?;
    } else {
        tx.commit()?;
    }
    Ok(id)
}

// Never expose a proposed stable ID before COMMIT succeeds. The pending file
// also lets readers detect an interrupted update between the two stores.
fn commit_pin(tx: rusqlite::Transaction<'_>, path: PathBuf, id: &str) -> Result<(), HistoryError> {
    use std::fs;
    let error = |e: std::io::Error| HistoryError::Pin(e.to_string());
    let pending = path.with_extension("pending");
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().expect("project marker")).map_err(error)?;
    std::io::Write::write_all(&mut file, id.as_bytes()).map_err(error)?;
    // An explicit retry may finish a previously interrupted update. Keep the
    // file locked across COMMIT and rename, even for jobs using different DBs.
    let lock = |file: &fs::File| {
        file.try_lock()
            .map_err(|e| HistoryError::Pin(e.to_string()))
    };
    lock(file.as_file())?;
    let (_guard, retry) = match file.persist_noclobber(&pending) {
        Ok(guard) => (guard, false),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
            let guard = fs::File::open(&pending).map_err(error)?;
            lock(&guard)?;
            if std::io::read_to_string(&guard).map_err(error)? != id {
                return Err(HistoryError::Pin(format!(
                    "Finish the pending tag for the ID in {} first.",
                    pending.display()
                )));
            }
            (guard, true)
        }
        Err(e) => return Err(error(e.error)),
    };
    if let Err(e) = tx.commit() {
        if !retry {
            fs::remove_file(&pending).map_err(error)?;
        }
        return Err(e.into());
    }
    // If publication fails, leave the pending file in place. Neither reader
    // may silently choose a different baseline until the pin is reconciled.
    fs::rename(&pending, path).map_err(|e| HistoryError::Pin(format!(
        "{e}. History was updated. Retry 'agc compare tag {id} --name stable' to finish the project update."
    )))
}

#[test]
fn failed_marker_publication_keeps_the_pending_id_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("replay-stable");
    let pending = path.with_extension("pending");
    let mut db = Connection::open_in_memory().unwrap();
    ensure_tags_table(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute("INSERT INTO run_tags VALUES ('stable', 'next')", [])
        .unwrap();
    // Simulate the marker becoming a directory after the project preflight.
    std::fs::create_dir(&path).unwrap();
    assert!(commit_pin(tx, path.clone(), "next").is_err());
    assert_eq!(tagged_id(&db, "stable").unwrap().as_deref(), Some("next"));
    assert_eq!(std::fs::read_to_string(&pending).unwrap(), "next");
    std::fs::remove_dir(&path).unwrap();
    commit_pin(db.transaction().unwrap(), path.clone(), "next").unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "next");
    assert!(!pending.exists());
}

fn ensure_tags_table(conn: &Connection) -> Result<(), HistoryError> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS run_tags (name TEXT PRIMARY KEY, run_id TEXT NOT NULL)",
        [],
    )?;
    Ok(())
}

/// Returns the run ID stored under `name`, or `None` if the tag does not exist.
pub fn find_tagged_run(name: &str) -> Result<Option<String>, HistoryError> {
    tagged_id(&open_connection()?, name)
}

fn tagged_id(conn: &Connection, name: &str) -> Result<Option<String>, HistoryError> {
    ensure_tags_table(conn)?;
    let found: Option<String> = conn
        .query_row(
            "SELECT run_id FROM run_tags WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = &found {
        policy::check_run(id)?;
    }
    Ok(found)
}

/// Inspect one exact ID without creating a database, migrating tables or
/// silently substituting the newest run with a similar prefix.
pub(crate) fn inspect_run(
    path: PathBuf,
    id: &str,
    include: bool,
) -> Result<Option<Run>, HistoryError> {
    use rusqlite::OpenFlags;
    if !path
        .try_exists()
        .map_err(|source| HistoryError::OpenError {
            path: path.clone(),
            source,
        })?
    {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|source| HistoryError::ConnectError { path, source })?;
    policy::Policy::load()?.stored(&conn, id)?;
    let raw: Option<String> = conn
        .query_row("SELECT run_json FROM runs WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|source| HistoryError::QueryError { source })?;
    raw.as_deref()
        .map(|json| {
            let run = parse_with_capture(json, include)?;
            if run.id.0 != id {
                return Err(HistoryError::MismatchedId(id.into()));
            }
            Ok(run)
        })
        .transpose()
}

pub fn fetch_run(run_id: &str) -> Result<Run, HistoryError> {
    fetch_with_capture(run_id, false)
}
pub(crate) fn fetch_with_capture(run_id: &str, include: bool) -> Result<Run, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let id = resolve_id(&conn, run_id)?;
    read_exact(&conn, &id, include)
}

pub(crate) fn fetch_baseline(
    spec: &str,
    tag_only: bool,
    current: &str,
) -> Result<Run, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let id = baseline_id(&conn, spec, tag_only, Some(current))?;
    read_exact(&conn, &id, false)
}

/// Carousel verifies the exact archive itself, even if the history row is gone.
pub(crate) fn project_baseline_id(spec: &str) -> Result<String, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    baseline_id(&conn, spec, false, None)
}

fn baseline_id(
    conn: &Connection,
    spec: &str,
    tag_only: bool,
    current: Option<&str>,
) -> Result<String, HistoryError> {
    if let Some(id) = tagged_id(conn, spec)? {
        if !tag_only && id != spec && has_run(conn, spec)? {
            return Err(HistoryError::ConflictingTag(spec.into()));
        }
        // Never reinterpret a deleted target as a prefix of a newer run.
        return Ok(id);
    }
    if tag_only {
        return Err(HistoryError::NotFound(spec.into()));
    }
    let id = resolve_id(conn, spec)?;
    if current == Some(&id) && id != spec {
        return Err(HistoryError::SelfPrefix(spec.into()));
    }
    Ok(id)
}

fn has_run(conn: &Connection, spec: &str) -> Result<bool, HistoryError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id = ?1)",
        [spec],
        |row| row.get::<_, bool>(0),
    )?)
}

fn resolve_id(conn: &Connection, spec: &str) -> Result<String, HistoryError> {
    if has_run(conn, spec)? {
        return Ok(spec.into());
    }
    // Preserve ASCII case-insensitive short IDs. Treat % and _ as literal text.
    let mut stmt = conn.prepare(
        "SELECT id FROM runs WHERE length(?1) > 0 AND substr(id,1,length(?1)) = ?1 COLLATE NOCASE LIMIT 2"
    )?;
    let mut rows = stmt.query([spec])?;
    let row = rows
        .next()?
        .ok_or_else(|| HistoryError::NotFound(spec.into()))?;
    let id = row.get(0)?;
    if rows.next()?.is_some() {
        return Err(HistoryError::Ambiguous(spec.into()));
    }
    Ok(id)
}

fn read_exact(conn: &Connection, id: &str, include: bool) -> Result<Run, HistoryError> {
    policy::Policy::load()?.stored(conn, id)?;
    let json: String = conn
        .query_row("SELECT run_json FROM runs WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| HistoryError::NotFound(id.into()))?;
    let run = parse_with_capture(&json, include)?;
    if run.id.0 != id {
        return Err(HistoryError::MismatchedId(id.into()));
    }
    Ok(run)
}

/// Deserialize a stored run and re-apply secret scrubbing, so runs recorded
/// before a redaction pattern existed are never shown, exported, or uploaded
/// with the secret intact.
fn parse_stored_run(json: &str) -> Result<Run, HistoryError> {
    parse_with_capture(json, false)
}
pub(crate) fn omit_responses(run: &mut Run) {
    for d in run
        .cases
        .iter_mut()
        .filter_map(|c| c.metrics.rotations_v1.as_mut())
        .flat_map(|r| &mut r.attempts)
        .filter_map(|a| a.diagnostics.as_mut())
    {
        d.response = None;
    }
}
fn parse_with_capture(json: &str, include: bool) -> Result<Run, HistoryError> {
    let run: Run =
        serde_json::from_str(json).map_err(|source| HistoryError::ParseError { source })?;
    Ok(prepare_run(run, include))
}

pub(crate) fn prepare_run(mut run: Run, include: bool) -> Run {
    crate::runner::scrub_case_results(&mut run.cases);
    if !include {
        omit_responses(&mut run)
    }
    hold_undecided_cases(&mut run);
    run
}

/// Runs recorded before 0.14.0 could store a case as passed while one of its rubric items was
/// decided by no check or judge. Hold such a case at `NeedsHumanReview` and correct the summary,
/// so reports, metrics, OSCAL and evidence built from the run agree.
fn hold_undecided_cases(run: &mut Run) {
    use crate::core::{CaseStatus, OverallStatus};
    let mut held = 0;
    for case in &mut run.cases {
        let undecided = case
            .eval_scores
            .as_ref()
            .is_some_and(|s| s.rubric_scores.iter().any(|rs| rs.needs_human_review()));
        if case.status == CaseStatus::Passed && undecided {
            case.status = CaseStatus::NeedsHumanReview;
            held += 1;
        }
    }
    if held == 0 {
        return;
    }
    let s = &mut run.summary;
    s.passed = s.passed.saturating_sub(held);
    s.needs_human_review += held;
    let effective_total = s.total.saturating_sub(s.flaky).saturating_sub(s.skipped);
    s.pass_rate = if effective_total == 0 {
        0.0
    } else {
        s.passed as f32 / effective_total as f32
    };
    s.overall_status = OverallStatus::Fail;
}

fn open_connection() -> Result<Connection, HistoryError> {
    open_path(&history_path())
}

pub(super) fn measurement_connection(path: &std::path::Path) -> Result<Connection, HistoryError> {
    open_path(path)
}

fn open_path(path: &std::path::Path) -> Result<Connection, HistoryError> {
    if policy::Policy::load()?.recovery_destination(path) && !super::grant::prepare(path) {
        return Err(HistoryError::Withheld);
    }
    if let Some(root) = env::var_os("AGENTCAROUSEL_PRIVATE_ROOT") {
        if path.parent() != Some(std::path::Path::new(&root)) || !super::grant::prepare(path) {
            return Err(HistoryError::PrivateDestination);
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| HistoryError::OpenError {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let db = Connection::open(path).map_err(|source| HistoryError::ConnectError {
        path: path.to_owned(),
        source,
    })?;
    super::schema::foreign_keys(&db)?;
    Ok(db)
}

tokio::task_local! {
    pub(crate) static HISTORY_DB: Option<PathBuf>;
}

pub(crate) fn history_path() -> PathBuf {
    if let Ok(Some(path)) = HISTORY_DB.try_with(Clone::clone) {
        return path;
    }
    if let Some(path) = env::var_os("AGENTCAROUSEL_HISTORY_DB") {
        return PathBuf::from(path);
    }
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support/agentcarousel/history.db")
    } else {
        PathBuf::from(home).join(".local/share/agentcarousel/history.db")
    }
}

pub(super) fn ensure_runs_table(conn: &Connection) -> Result<(), HistoryError> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS runs (
            id TEXT PRIMARY KEY,
            started_at TEXT NOT NULL,
            run_json TEXT NOT NULL
        )",
        [],
    )
    .map_err(|source| HistoryError::QueryError { source })?;
    Ok(())
}

#[cfg(test)]
mod hold_tests {
    use super::*;

    #[test]
    fn an_old_passed_case_with_an_undecided_item_loads_as_held() {
        let json = serde_json::json!({
            "id": "OLDRUN", "schema_version": 1,
            "started_at": "2026-11-01T00:00:00Z", "finished_at": "2026-11-01T00:00:01Z",
            "command": "eval", "agentcarousel_version": "0.13.0", "config_hash": "x",
            "cases": [{
                "case_id": "s/old", "status": "passed",
                "trace": { "steps": [], "final_output": "ok", "redacted": false },
                "metrics": serde_json::to_value(crate::core::Metrics::default()).unwrap(),
                "eval_scores": {
                    "evaluator": "rules",
                    "rubric_scores": [{ "rubric_id": "partial", "score": 0.0, "weight": 1.0,
                                        "source": "not_evaluated", "fuzzy": true }],
                    "effectiveness_score": 1.0, "passed": true
                }
            }],
            "summary": { "total": 1, "passed": 1, "failed": 0, "pass_rate": 1.0,
                         "mean_latency_ms": 0.0, "overall_status": "pass" }
        });
        let run = parse_stored_run(&json.to_string()).expect("old run loads");
        assert_eq!(
            run.cases[0].status,
            crate::core::CaseStatus::NeedsHumanReview
        );
        assert_eq!(run.summary.passed, 0);
        assert_eq!(run.summary.needs_human_review, 1);
        assert_eq!(run.summary.pass_rate, 0.0);
    }
}
