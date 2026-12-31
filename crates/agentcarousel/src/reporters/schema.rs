//! Freeze component layouts independently. A partial component is never
//! completed in place. Compare the SQL SQLite actually stores, including views.
use rusqlite::{Connection, Error::InvalidQuery, Result};
use std::{collections::BTreeMap, sync::OnceLock};

pub(super) const CALLS: &str = include_str!("inference.sql");
pub(super) const IDENTITY: &str = include_str!("identity.sql");
pub(super) const ORIGINS: &str = include_str!("origins.sql");
pub(super) const JOBS: &str = "CREATE TABLE IF NOT EXISTS inference_jobs_v2 (
                        job_id TEXT PRIMARY KEY NOT NULL,
                        workload TEXT NOT NULL CHECK(workload IN ('synthetic','unknown')),
                        started_unix_ns INTEGER NOT NULL, command_elapsed_ns INTEGER NOT NULL,
                        exit_code INTEGER)";

type Objects = BTreeMap<String, String>;

fn objects(db: &Connection) -> Result<Objects> {
    let mut stmt = db.prepare(
        "SELECT name,sql FROM main.sqlite_master WHERE sql IS NOT NULL AND
        (lower(name) GLOB 'inference_*' OR lower(name) GLOB 'carousel_trials*'
         OR lower(name) GLOB 'history_origins*' OR lower(name) GLOB 'run_labels*'
         OR lower(tbl_name) GLOB 'inference_*' OR lower(tbl_name) GLOB 'run_labels*'
         OR lower(tbl_name) GLOB 'carousel_trials*' OR lower(tbl_name) GLOB 'history_origins*')",
    )?;
    let mut result = Objects::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if result.insert(row.get(0)?, row.get(1)?).is_some() {
            return Err(InvalidQuery);
        }
    }
    Ok(result)
}

fn layouts() -> Result<&'static [Objects; 4]> {
    static EXPECTED: OnceLock<[Objects; 4]> = OnceLock::new();
    if let Some(layouts) = EXPECTED.get() {
        return Ok(layouts);
    }
    let reference = |sql: &str| {
        let db = Connection::open_in_memory()?;
        db.execute_batch(sql)?;
        objects(&db)
    };
    let layouts = [
        reference(CALLS)?,
        reference(ORIGINS)?,
        reference(JOBS)?,
        reference(IDENTITY)?,
    ];
    Ok(EXPECTED.get_or_init(|| layouts))
}

pub(super) fn foreign_keys(db: &Connection) -> Result<()> {
    db.pragma_update(None, "foreign_keys", true)?;
    if !db.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, bool>(0))? {
        return Err(InvalidQuery);
    }
    Ok(())
}

pub(super) fn inspect(db: &Connection) -> Result<()> {
    check(db, false)
}

// A stale optional measurement component must not block the original verdict.
pub(super) fn origins(db: &Connection) -> Result<()> {
    check(db, true)
}

fn check(db: &Connection, origins_only: bool) -> Result<()> {
    if db.query_row("PRAGMA main.user_version", [], |r| r.get::<_, i64>(0))? != 0 {
        return Err(InvalidQuery);
    }
    let mut actual = objects(db)?;
    if origins_only {
        actual.retain(|name, _| {
            let name = name.to_ascii_lowercase();
            name.starts_with("history_origins") || name.starts_with("run_labels")
        });
    }
    for component in layouts()? {
        if component.keys().any(|k| actual.contains_key(k)) {
            for (name, sql) in component {
                if actual.remove(name).as_ref() != Some(sql) {
                    return Err(InvalidQuery);
                }
            }
        }
    }
    if !actual.is_empty() {
        return Err(InvalidQuery);
    }
    Ok(())
}

/// Only initialize an absent component inside the caller's transaction.
pub(super) fn install(db: &Connection, sql: &str) -> Result<()> {
    check(db, sql == ORIGINS)?;
    db.execute_batch(sql)?;
    check(db, sql == ORIGINS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_components() {
        for sql in [
            "CREATE VIEW carousel_trials_v1 AS SELECT 1",
            "CREATE TABLE inference_jobs_v1(job_id TEXT)",
            "CREATE TABLE inference_calls_v3(id INTEGER)",
            "CREATE TABLE inference_plans_v1(run_id TEXT)",
            "CREATE VIEW history_origins_v1 AS SELECT 1",
            "PRAGMA user_version=2",
        ] {
            let db = Connection::open_in_memory().unwrap();
            db.execute_batch(sql).unwrap();
            let before = objects(&db).unwrap();
            assert!(install(&db, CALLS).is_err(), "{sql}");
            assert_eq!(objects(&db).unwrap(), before);
        }
        let db = Connection::open_in_memory().unwrap();
        foreign_keys(&db).unwrap();
        for component in [CALLS, ORIGINS, JOBS] {
            install(&db, component).unwrap();
        }
        db.execute_batch("ALTER TABLE inference_tests_v1 ADD COLUMN extra TEXT")
            .unwrap();
        assert!(inspect(&db).is_err());
        assert!(origins(&db).is_ok());
    }

    #[test]
    fn interrupted_install() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("synthetic.db");
        {
            let mut db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE original(value BLOB); INSERT INTO original VALUES(x'00ff')",
            )
            .unwrap();
            let tx = db.transaction().unwrap();
            install(&tx, CALLS).unwrap();
            // Drop before commit, as when an offline cutover is interrupted.
        }
        let before = std::fs::read(&path).unwrap();
        let db =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(objects(&db).unwrap().is_empty());
        assert!(db
            .prepare("SELECT 1 FROM original WHERE value=x'00ff'")
            .unwrap()
            .exists([])
            .unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
