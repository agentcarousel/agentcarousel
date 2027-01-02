//! Validate against a separately supplied plan, never against counts inferred
//! from the candidate rows. The caller owns the consistent SQLite snapshot.
use super::{canonical_hash, mode_name, Grid};
use rusqlite::{Connection, Error::InvalidQuery, Result};
use std::collections::HashSet;

fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(InvalidQuery)
    }
}

pub(super) fn grid(db: &Connection, g: &Grid) -> Result<()> {
    require(
        !g.id.trim().is_empty()
            && !g.id.chars().any(char::is_control)
            && canonical_hash(&g.plan)
            && (1..=4096).contains(&g.planned)
            && g.repeat > 0
            && !g.modes.is_empty()
            && !g.tests.is_empty()
            && g.tests
                .len()
                .checked_mul(g.modes.len())
                .and_then(|n| n.checked_mul(g.repeat as usize))
                == Some(g.planned),
    )?;
    let (hash, planned, repetitions, filtered): (String, u32, u32, i64) = db.query_row(
        "SELECT plan_sha256,planned,repetitions,filtered FROM inference_plans_v1 WHERE run_id=?1",
        [&g.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    require(
        hash == g.plan
            && planned as usize == g.planned
            && repetitions == g.repeat
            && usize::try_from(filtered).ok() == Some(g.filtered),
    )?;
    let mut stmt = db.prepare(
        "SELECT position,test_id_sha256 FROM inference_tests_v1 WHERE run_id=?1 ORDER BY position",
    )?;
    let mut rows = stmt.query([&g.id])?;
    let mut expected = HashSet::with_capacity(g.planned);
    for (index, key) in g.tests.iter().enumerate() {
        let row = rows.next()?.ok_or(InvalidQuery)?;
        require(
            row.get::<_, u32>(0)? as usize == index + 1
                && canonical_hash(key)
                && row.get::<_, String>(1)? == *key,
        )?;
        for mode in &g.modes {
            for repetition in 1..=g.repeat {
                require(expected.insert(((index + 1) as u32, repetition, mode_name(*mode))))?;
            }
        }
    }
    require(rows.next()?.is_none())?;
    let mut stmt =
        db.prepare("SELECT position,repetition,mode FROM inference_trials_v1 WHERE run_id=?1")?;
    let mut rows = stmt.query([&g.id])?;
    while let Some(row) = rows.next()? {
        let mode: String = row.get(2)?;
        let name = g
            .modes
            .iter()
            .map(|m| mode_name(*m))
            .find(|m| *m == mode)
            .ok_or(InvalidQuery)?;
        require(expected.remove(&(row.get(0)?, row.get(1)?, name)))?;
    }
    require(expected.is_empty())
}

pub(super) fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn ulid(s: &str) -> bool {
    s.len() == 26 && s.is_ascii() && ulid::Ulid::from_string(s).is_ok_and(|id| id.to_string() == s)
}

// An upgrade must explicitly review compatibility before admitting a new writer.
const SUPPORTED_WRITER: &str = "0.20.0";

/// Null means unobserved. Rust integer decoding rejects SQLite REAL and TEXT,
/// including overflow represented as REAL. Never use CAST or aggregate first.
pub(crate) fn validate_measurements(
    db: &Connection,
    plan: Option<&Grid>,
    call_id: Option<&str>,
) -> Result<()> {
    crate::reporters::schema::inspect(db)?;
    if let Some(g) = plan {
        grid(db, g)?;
    }
    let run = plan.map(|g| g.id.as_str());
    calls(db, run, call_id)
}

fn calls(db: &Connection, run: Option<&str>, call_id: Option<&str>) -> Result<()> {
    // Restrict validation to the authorized spin, including any orphan calls.
    let orphan = "SELECT 1 FROM inference_calls_v1 c WHERE c.run_id=?1 AND NOT EXISTS (
        SELECT 1 FROM inference_trials_v1 t WHERE t.run_id=c.run_id AND t.position=c.position
        AND t.repetition=c.repetition AND t.mode=c.mode)";
    if let Some(id) = call_id {
        let scoped = format!("{orphan} AND c.call_id=?2");
        require(!db.prepare(&scoped)?.exists(rusqlite::params![run, id])?)?;
    } else {
        require(!db.prepare(orphan)?.exists([run])?)?;
    }
    let columns = "SELECT call_id,job_id,cli_version,started_utc,requested_model,model_digest,
        temperature,seed,context_tokens,max_tokens,attempt,elapsed_ns,input_tokens,output_tokens,
        total_ns,load_ns,prompt_ns,decode_ns,position,repetition,mode,stage,workload,source,outcome
        FROM inference_calls_v1 WHERE run_id IS ?1";
    let sql = if call_id.is_some() {
        format!("{columns} AND call_id=?2")
    } else {
        columns.to_owned()
    };
    let mut stmt = db.prepare(&sql)?;
    let mut rows = match call_id {
        Some(id) => stmt.query(rusqlite::params![run, id])?,
        None => stmt.query([run])?,
    };
    let inspect_jobs = call_id.is_none() && db.table_exists(None, "inference_jobs_v2")?;
    let identity = db.table_exists(None, "inference_identity_v1")?;
    let mut found = false;
    while let Some(r) = rows.next()? {
        found = true;
        require(
            ulid(&r.get::<_, String>(0)?)
                && r.get::<_, Option<String>>(1)?.is_none_or(|id| hex(&id, 32))
                && r.get::<_, String>(2)? == SUPPORTED_WRITER,
        )?;
        if inspect_jobs {
            if let Some(id) = r.get::<_, Option<String>>(1)? {
                job(db, &id)?;
            }
        }
        if identity {
            validate_identity(db, r)?;
        }
        let utc: String = r.get(3)?;
        require(
            chrono::DateTime::parse_from_rfc3339(&utc)
                .is_ok_and(|t| t.offset().local_minus_utc() == 0 && t.to_rfc3339() == utc),
        )?;
        require(
            r.get::<_, Option<String>>(4)?
                .is_none_or(|a| a.strip_prefix("model-").is_some_and(|s| hex(s, 16)))
                && r.get::<_, Option<String>>(5)?
                    .is_none_or(|d| d.strip_prefix("sha256:").is_some_and(canonical_hash)),
        )?;
        require(
            r.get::<_, Option<f64>>(6)?
                .is_none_or(|t| t.is_finite() && t >= 0.0),
        )?;
        r.get::<_, Option<i64>>(7)?;
        for i in 8..=9 {
            require(r.get::<_, Option<i64>>(i)?.is_none_or(|v| v > 0))?;
        }
        for i in [10, 18, 19] {
            let v = r.get::<_, Option<u32>>(i)?;
            require(v.is_some() == run.is_some() && v != Some(0))?;
        }
        for i in 11..=17 {
            require(r.get::<_, Option<i64>>(i)?.is_none_or(|n| n >= 0))?;
        }
        let mode = r.get::<_, Option<String>>(20)?;
        require(
            mode.is_some() == run.is_some()
                && mode
                    .as_deref()
                    .is_none_or(|s| matches!(s, "instructions" | "real" | "simulated")),
        )?;
        require(
            matches!(
                r.get::<_, String>(21)?.as_str(),
                "inventory" | "reader" | "designer" | "generator" | "judge" | "runtime"
            ) && matches!(r.get::<_, String>(22)?.as_str(), "synthetic" | "unknown")
                && matches!(
                    r.get::<_, String>(23)?.as_str(),
                    "reserved" | "unverified" | "mock"
                )
                && matches!(
                    r.get::<_, String>(24)?.as_str(),
                    "response"
                        | "truncated"
                        | "incomplete"
                        | "invalid"
                        | "failed"
                        | "cancelled"
                        | "model_mismatch"
                ),
        )?;
    }
    require(call_id.is_none() || found)
}

fn validate_identity(db: &Connection, call: &rusqlite::Row<'_>) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT requested_sha256,returned_sha256,postflight,checked_digest
        FROM inference_identity_v1 WHERE call_id=?1",
    )?;
    let mut rows = stmt.query([call.get::<_, String>(0)?])?;
    let Some(row) = rows.next()? else {
        return Ok(());
    };
    let requested = row.get::<_, Option<String>>(0)?;
    let returned = row.get::<_, Option<String>>(1)?;
    let postflight = row.get::<_, String>(2)?;
    let checked = row.get::<_, Option<String>>(3)?;
    let pin = call.get::<_, Option<String>>(5)?;
    let outcome = call.get::<_, String>(24)?;
    require(
        requested.as_deref().is_none_or(canonical_hash)
            && returned.as_deref().is_none_or(canonical_hash)
            && matches!(postflight.as_str(), "unchecked" | "failed" | "matched")
            && (postflight != "failed" || outcome == "failed")
            && checked.as_deref()
                == super::checked_catalog_pin(
                    &call.get::<_, String>(23)?,
                    &outcome,
                    &postflight,
                    requested.as_deref(),
                    returned.as_deref(),
                    pin.as_deref(),
                    call.get::<_, Option<String>>(1)?.as_deref(),
                ),
    )
}

// The job can finish after its calls. An absent receipt remains unknown.
fn job(db: &Connection, id: &str) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT workload,started_unix_ns,command_elapsed_ns,exit_code
        FROM inference_jobs_v2 WHERE job_id=?1",
    )?;
    let mut rows = stmt.query([id])?;
    if let Some(r) = rows.next()? {
        require(
            matches!(r.get::<_, String>(0)?.as_str(), "synthetic" | "unknown")
                && r.get::<_, i64>(1)? >= 0
                && r.get::<_, i64>(2)? >= 0,
        )?;
        r.get::<_, Option<i32>>(3)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{reporters::schema, runtime::observations::Mode};
    use rusqlite::params;

    fn fixture() -> (Connection, Grid) {
        let mut db = Connection::open_in_memory().unwrap();
        schema::foreign_keys(&db).unwrap();
        let g = Grid {
            owner: "owner".into(),
            admitted: false,
            live_view: false,
            verbose: false,
            id: "spin".into(),
            plan: "a".repeat(64),
            tests: vec!["b".repeat(64), "c".repeat(64)],
            modes: vec![Mode::Instructions, Mode::Real],
            repeat: 2,
            planned: 8,
            filtered: 1,
        };
        let tx = db.transaction().unwrap();
        schema::install(&tx, schema::CALLS).unwrap();
        g.save(&tx).unwrap();
        tx.execute("INSERT INTO inference_calls_v1(call_id,run_id,position,repetition,mode,attempt,stage,workload,source,cli_version,started_utc,outcome,input_tokens)
            VALUES(?1,'spin',1,1,'real',1,'generator','synthetic','mock',?2,'2026-01-01T00:00:00+00:00','response',0)",
            params![ulid::Ulid::new().to_string(),env!("CARGO_PKG_VERSION")]).unwrap();
        tx.commit().unwrap();
        (db, g)
    }

    #[test]
    fn exact_grid() {
        let (mut db, g) = fixture();
        assert!(db
            .execute(
                "INSERT INTO inference_trials_v1 SELECT * FROM inference_trials_v1",
                []
            )
            .is_err());
        for sql in [
            "DELETE FROM inference_trials_v1 WHERE repetition=2",
            "UPDATE inference_trials_v1 SET repetition=3 WHERE repetition=2",
            "UPDATE inference_trials_v1 SET mode='simulated' WHERE mode='instructions'",
            "UPDATE inference_tests_v1 SET test_id_sha256=lower(hex(zeroblob(32))) WHERE position=2",
            "UPDATE inference_plans_v1 SET planned=7",
            "UPDATE inference_plans_v1 SET filtered=1.5",
            "INSERT INTO inference_trials_v1 VALUES('spin',2,4,'real')"
        ] {
            let tx=db.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            assert!(grid(&tx,&g).is_err(),"{sql}");
            assert!(validate_measurements(&tx,Some(&g),None).is_err(),"{sql}");
        }
        grid(&db, &g).unwrap();
    }

    #[test]
    fn job_receipt() {
        let (db, g) = fixture();
        db.execute_batch(schema::JOBS).unwrap();
        db.execute_batch("UPDATE inference_calls_v1 SET job_id=lower(hex(zeroblob(16)))")
            .unwrap();
        validate_measurements(&db, Some(&g), None).unwrap();
        db.execute_batch("INSERT INTO inference_jobs_v2 SELECT job_id,'synthetic',1,0,NULL FROM inference_calls_v1").unwrap();
        validate_measurements(&db, Some(&g), None).unwrap();
        db.execute_batch("UPDATE inference_jobs_v2 SET command_elapsed_ns='missing'")
            .unwrap();
        assert!(validate_measurements(&db, Some(&g), None).is_err());
    }

    #[test]
    fn typed_calls() {
        let (mut db, g) = fixture();
        validate_measurements(&db, Some(&g), None).unwrap();
        assert!(db
            .prepare(
                "SELECT 1 FROM inference_calls_v1 WHERE input_tokens=0 AND output_tokens IS NULL"
            )
            .unwrap()
            .exists([])
            .unwrap());
        db.pragma_update(None, "foreign_keys", false).unwrap();
        for assignment in [
            "input_tokens='unavailable'",
            "output_tokens=9223372036854775808",
            "decode_ns=0.125",
            "attempt=1.5",
            "attempt=4294967296",
            "temperature=1e999",
            "started_utc='yesterday'",
            "started_utc='2026-01-01T00:00:00-03:00'",
            "cli_version='future'",
            "call_id='bad'",
            "position=3",
            "model_digest='sha256:bad'",
            "job_id='bad'",
            "requested_model='raw'",
        ] {
            let tx = db.transaction().unwrap();
            tx.execute_batch(&format!("UPDATE inference_calls_v1 SET {assignment}"))
                .unwrap();
            assert!(
                validate_measurements(&tx, Some(&g), None).is_err(),
                "{assignment}"
            );
        }
        schema::foreign_keys(&db).unwrap();
        validate_measurements(&db, Some(&g), None).unwrap();
    }
}
