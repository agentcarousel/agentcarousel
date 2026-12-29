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
    #[error("Run '{0}' not found in history database.")]
    NotFound(String),
    #[error("Run prefix '{0}' matches multiple runs. Use the full run ID.")]
    Ambiguous(String),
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

pub fn persist_run(run: &Run) -> Result<(), HistoryError> {
    let conn = open_connection()?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS runs (
            id TEXT PRIMARY KEY,
            started_at TEXT NOT NULL,
            run_json TEXT NOT NULL
        )",
        [],
    )
    .map_err(|source| HistoryError::QueryError { source })?;

    let json = serde_json::to_string(run).map_err(|source| HistoryError::ParseError { source })?;
    conn.execute(
        "INSERT OR REPLACE INTO runs (id, started_at, run_json) VALUES (?1, ?2, ?3)",
        params![run.id.0, run.started_at.to_rfc3339(), json],
    )
    .map_err(|source| HistoryError::QueryError { source })?;
    Ok(())
}

pub fn list_runs(limit: usize) -> Result<Vec<RunListing>, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let mut stmt = conn
        .prepare("SELECT id, started_at FROM runs ORDER BY started_at DESC LIMIT ?1")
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

    rows.collect::<Result<_, _>>()
        .map_err(|source| HistoryError::QueryError { source })
}

pub fn list_full_runs(limit: usize) -> Result<Vec<Run>, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let mut stmt = conn
        .prepare("SELECT run_json FROM runs ORDER BY started_at DESC LIMIT ?1")
        .map_err(|source| HistoryError::QueryError { source })?;
    let rows = stmt
        .query_map([limit as i64], |row| row.get::<_, String>(0))
        .map_err(|source| HistoryError::QueryError { source })?;
    rows.flatten().map(|json| parse_stored_run(&json)).collect()
}

/// Like `list_full_runs` but filters to a specific skill before applying the limit,
/// so `limit` means "most recent N runs for this skill" rather than "N global runs that happen to match".
pub fn list_full_runs_by_skill(skill: &str, limit: usize) -> Result<Vec<Run>, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT run_json FROM runs \
             WHERE json_extract(run_json, '$.skill_or_agent') = ?1 \
             ORDER BY started_at DESC LIMIT ?2",
        )
        .map_err(|source| HistoryError::QueryError { source })?;
    let rows = stmt
        .query_map(params![skill, limit as i64], |row| row.get::<_, String>(0))
        .map_err(|source| HistoryError::QueryError { source })?;
    rows.flatten().map(|json| parse_stored_run(&json)).collect()
}

/// Returns the most recent run for `skill_or_agent` that is older than `before_run_id`.
pub fn find_previous_run(
    skill_or_agent: &str,
    before_run_id: &str,
) -> Result<Option<Run>, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let anchor_started_at: Option<String> = conn
        .query_row(
            "SELECT started_at FROM runs WHERE id = ?1",
            [before_run_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|source| HistoryError::QueryError { source })?;
    let Some(anchor) = anchor_started_at else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare(
            "SELECT run_json FROM runs WHERE started_at < ?1 ORDER BY started_at DESC LIMIT 20",
        )
        .map_err(|source| HistoryError::QueryError { source })?;
    let rows = stmt
        .query_map([&anchor], |row| row.get::<_, String>(0))
        .map_err(|source| HistoryError::QueryError { source })?;
    for json in rows {
        let json = json.map_err(|source| HistoryError::QueryError { source })?;
        let run: Run = parse_stored_run(&json)?;
        if run.skill_or_agent.as_deref() == Some(skill_or_agent) {
            return Ok(Some(run));
        }
    }
    Ok(None)
}

/// Store a canonical run ID, even when the user supplied a short prefix.
pub fn tag_run(name: &str, run_id: &str) -> Result<(), HistoryError> {
    tag_with_pin(name, run_id, |_| Ok(())).map(|_| ())
}

pub(crate) fn tag_with_pin(
    name: &str,
    run_id: &str,
    pin: impl FnOnce(&str) -> Result<(), String>,
) -> Result<String, HistoryError> {
    let mut conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let tx = conn.transaction()?;
    let id = resolve_id(&tx, run_id, false)?;
    // Check that the selected row is readable before replacing an existing tag.
    read_exact(&tx, &id, false)?;
    ensure_tags_table(&tx)?;
    tx.execute(
        "INSERT OR REPLACE INTO run_tags (name, run_id) VALUES (?1, ?2)",
        params![name, id],
    )?;
    // Roll back the history change if the project refuses the pin.
    pin(&id).map_err(HistoryError::Pin)?;
    tx.commit()?;
    Ok(id)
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
    Ok(conn
        .query_row(
            "SELECT run_id FROM run_tags WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?)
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
    let raw: Option<String> = conn
        .query_row("SELECT run_json FROM runs WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|source| HistoryError::QueryError { source })?;
    raw.as_deref()
        .map(|json| parse_with_capture(json, include))
        .transpose()
}

pub fn fetch_run(run_id: &str) -> Result<Run, HistoryError> {
    fetch_with_capture(run_id, false)
}
pub(crate) fn fetch_with_capture(run_id: &str, include: bool) -> Result<Run, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let id = resolve_id(&conn, run_id, false)?;
    read_exact(&conn, &id, include)
}

pub(crate) fn fetch_baseline(spec: &str) -> Result<Run, HistoryError> {
    let conn = open_connection()?;
    ensure_runs_table(&conn)?;
    let id = resolve_id(&conn, spec, true)?;
    read_exact(&conn, &id, false)
}

fn resolve_id(conn: &Connection, spec: &str, allow_tag: bool) -> Result<String, HistoryError> {
    if conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id = ?1)",
        [spec],
        |row| row.get::<_, bool>(0),
    )? {
        return Ok(spec.into());
    }
    if allow_tag {
        if let Some(id) = tagged_id(conn, spec)? {
            // Never reinterpret a deleted target as a prefix of a newer run.
            return Ok(id);
        }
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
    let path = history_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| HistoryError::OpenError {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    Connection::open(path.clone()).map_err(|source| HistoryError::ConnectError { path, source })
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

fn ensure_runs_table(conn: &Connection) -> Result<(), HistoryError> {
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
