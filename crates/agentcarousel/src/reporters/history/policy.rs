//! Operator decisions live outside history and project snapshots. Read them
//! again at each access. Never import permission from a restored database.
use super::{HistoryError, HistoryError::Withheld};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize, PartialEq, Eq, Hash, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Run,
    Call,
    Job,
    Evidence,
    Export,
    Cache,
    Baseline,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Hash, Clone)]
#[serde(deny_unknown_fields)]
struct Key {
    kind: Kind,
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    Deleted,
    Expired,
    Revoked,
    Relabeled,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exclusion {
    target: Key,
    reason: Reason,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    source: Key,
    derived: Key,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Workload {
    Unknown,
    Synthetic,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recovery {
    run_id: String,
    archive_sha256: String,
    database: PathBuf,
    expires_unix: i64,
    workload: Workload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decisions {
    version: u32,
    excluded: Vec<Exclusion>,
    links: Vec<Link>,
    recovery: Vec<Recovery>,
}

#[derive(Default)]
pub(super) struct Policy {
    withheld: HashSet<Key>,
    recovery: HashMap<String, Recovery>,
}

impl Policy {
    pub(super) fn load() -> Result<Self, HistoryError> {
        let home = dirs::home_dir().ok_or(Withheld)?;
        let dir = home.join(".agc-history-policy");
        match fs::symlink_metadata(&dir) {
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && std::env::var_os("AGENTCAROUSEL_REQUIRE_HISTORY_POLICY").is_none() =>
            {
                return Ok(Self::default())
            }
            Ok(m) if m.is_dir() => (),
            _ => return Err(Withheld),
        }
        let path = dir.join("current.json");
        if !crate::reporters::grant::private(&path) || !path.is_file() {
            return Err(Withheld);
        }
        let bytes = fs::read(path).map_err(|_| Withheld)?;
        let decisions: Decisions = serde_json::from_slice(&bytes).map_err(|_| Withheld)?;
        Self::resolve(decisions, chrono::Utc::now().timestamp())
    }

    fn resolve(decisions: Decisions, now: i64) -> Result<Self, HistoryError> {
        if decisions.version != 1 {
            return Err(Withheld);
        }
        let mut policy = Self::default();
        let mut pending = Vec::new();
        for exclusion in decisions.excluded {
            match exclusion.reason {
                Reason::Deleted | Reason::Expired | Reason::Revoked | Reason::Relabeled => {
                    pending.push(exclusion.target)
                }
            }
        }
        for recovery in decisions.recovery {
            let id = recovery.run_id.clone();
            if id.trim().is_empty()
                || !recovery.database.is_absolute()
                || !crate::reporters::grant::canonical_hash(&recovery.archive_sha256)
            {
                return Err(Withheld);
            }
            if now >= recovery.expires_unix {
                pending.push(Key {
                    kind: Kind::Run,
                    id: id.clone(),
                });
            }
            if policy.recovery.insert(id, recovery).is_some() {
                return Err(Withheld);
            }
        }
        let mut children: HashMap<Key, Vec<Key>> = HashMap::new();
        for link in decisions.links {
            if link.source.id.trim().is_empty() || link.derived.id.trim().is_empty() {
                return Err(Withheld);
            }
            children.entry(link.source).or_default().push(link.derived);
        }
        while let Some(key) = pending.pop() {
            if key.id.trim().is_empty() {
                return Err(Withheld);
            }
            if policy.withheld.insert(key.clone()) {
                pending.extend(children.remove(&key).unwrap_or_default());
            }
        }
        Ok(policy)
    }

    fn check(&self, kind: Kind, id: &str) -> Result<(), HistoryError> {
        if self.withheld.contains(&Key {
            kind,
            id: id.to_owned(),
        }) {
            Err(Withheld)
        } else {
            Ok(())
        }
    }

    pub(super) fn recovery_destination(&self, path: &Path) -> bool {
        self.recovery.values().any(|r| r.database == path)
    }

    pub(super) fn run(&self, id: &str) -> Result<(), HistoryError> {
        self.check(Kind::Run, id)
    }

    pub(super) fn restore(
        &self,
        id: &str,
        hash: &str,
        path: &Path,
    ) -> Result<&'static str, HistoryError> {
        self.run(id)?;
        self.check(Kind::Evidence, hash)?;
        self.check(Kind::Export, hash)?;
        let permit = self.recovery.get(id).ok_or(Withheld)?;
        if permit.archive_sha256 != hash
            || permit.database != path
            || !crate::reporters::grant::private(path)
        {
            return Err(Withheld);
        }
        Ok(match permit.workload {
            Workload::Unknown => "unknown",
            Workload::Synthetic => "synthetic",
        })
    }
}

pub(crate) fn check_run(id: &str) -> Result<(), HistoryError> {
    Policy::load()?.run(id)
}

pub(crate) fn check_artifact(hash: &str) -> Result<(), HistoryError> {
    let policy = Policy::load()?;
    policy.check(Kind::Evidence, hash)?;
    policy.check(Kind::Export, hash)
}

pub(crate) fn check_baseline(id: Option<&str>, digest: &str) -> Result<(), String> {
    let policy = Policy::load().map_err(|e| e.to_string())?;
    policy
        .check(Kind::Baseline, digest)
        .map_err(|e| e.to_string())?;
    match id {
        Some(id) => policy.run(id).map_err(|e| e.to_string()),
        None if !policy.withheld.is_empty() => Err(Withheld.to_string()),
        None => Ok(()),
    }
}

impl Policy {
    pub(super) fn stored(&self, conn: &rusqlite::Connection, id: &str) -> Result<(), HistoryError> {
        use rusqlite::OptionalExtension;
        self.run(id)?;
        if self
            .withheld
            .iter()
            .any(|key| matches!(key.kind, Kind::Job | Kind::Call))
            && conn.table_exists(None, "inference_calls_v1")?
        {
            let mut stmt =
                conn.prepare("SELECT call_id,job_id FROM inference_calls_v1 WHERE run_id=?1")?;
            let mut rows = stmt.query([id])?;
            while let Some(row) = rows.next()? {
                self.check(Kind::Call, &row.get::<_, String>(0)?)?;
                if let Some(job) = row.get::<_, Option<String>>(1)? {
                    self.check(Kind::Job, &job)?;
                }
            }
        }
        if conn.table_exists(None, "history_recoveries_v1")? {
            let recovered: Option<(String, String)> = conn
                .query_row(
                    "SELECT archive_sha256,workload FROM history_recoveries_v1 WHERE run_id=?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((hash, label)) = recovered {
                let path = conn.path().ok_or(Withheld)?;
                let permit = self.recovery.get(id).ok_or(Withheld)?;
                let matches = "SELECT 1 FROM runs r
                    JOIN run_labels_v1 l ON r.id=l.run_id AND r.started_at=l.started_at
                    JOIN spin_reservations_v1 s ON r.id=s.run_id
                    WHERE r.id=?1 AND l.workload=?2 AND s.archive_sha256=?3";
                if permit.database.canonicalize().map_err(|_| Withheld)?
                    != Path::new(path).canonicalize().map_err(|_| Withheld)?
                    || self.restore(id, &hash, &permit.database)? != label
                    || !conn
                        .prepare(matches)?
                        .exists(rusqlite::params![id, label, hash])?
                {
                    return Err(Withheld);
                }
            }
        }
        Ok(())
    }
}

/// Archive-only comparisons are also recovery. Check before decoding evidence
/// and recheck under the writer transaction if a row is reconstructed.
pub(crate) fn archive(id: &str, hash: &str) -> Result<bool, HistoryError> {
    let policy = Policy::load()?;
    policy.run(id)?;
    policy.check(Kind::Evidence, hash)?;
    let path = super::history_path();
    let present = if path.try_exists().map_err(|_| Withheld)? {
        let db = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let exists = db.table_exists(None, "runs")?
            && db.prepare("SELECT 1 FROM runs WHERE id=?1")?.exists([id])?;
        if exists {
            policy.stored(&db, id)?;
            let conflict =
                "SELECT 1 FROM spin_reservations_v1 WHERE run_id=?1 AND archive_sha256 IS NOT ?2";
            if db.table_exists(None, "spin_reservations_v1")?
                && db.prepare(conflict)?.exists(rusqlite::params![id, hash])?
            {
                return Err(HistoryError::ArchiveConflict);
            }
        }
        exists
    } else {
        false
    };
    if !present {
        policy.restore(id, hash, &path)?;
    }
    Ok(!present)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deadline_and_descendants() {
        let decisions = json!({"version":1,"excluded":[],"recovery":[{
            "run_id":"original","database":std::env::temp_dir().join("synthetic.db"),
            "archive_sha256":"a".repeat(64),"expires_unix":42,"workload":"unknown"
        }],"links":[
            {"source":{"kind":"run","id":"original"},"derived":{"kind":"export","id":"pack"}},
            {"source":{"kind":"export","id":"pack"},"derived":{"kind":"cache","id":"summary"}}
        ]});
        let resolve =
            |t| Policy::resolve(serde_json::from_value(decisions.clone()).unwrap(), t).unwrap();
        assert!(resolve(41).check(Kind::Cache, "summary").is_ok());
        let expired = resolve(42);
        assert!(expired.check(Kind::Cache, "summary").is_err());
        assert!(expired.check(Kind::Export, "pack").is_err());
        assert!(expired.run("original").is_err());
        assert!(expired.run("summary").is_ok());
    }

    #[test]
    fn exclude_linked_job() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE inference_calls_v1(run_id TEXT,call_id TEXT,job_id TEXT);
            INSERT INTO inference_calls_v1 VALUES ('old','first','withdrawn'),('new','second',NULL)").unwrap();
        let policy = Policy::resolve(
            serde_json::from_value(json!({"version":1,"excluded":[{
            "reason":"deleted","target":{"kind":"job","id":"withdrawn"}
        }],"links":[],"recovery":[]}))
            .unwrap(),
            1,
        )
        .unwrap();
        assert!(policy.stored(&conn, "old").is_err());
        assert!(policy.stored(&conn, "new").is_ok());
    }
}
