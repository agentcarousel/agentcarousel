//! Queryable measurements of local model requests. A call is neither a trial nor
//! evidence of success. Unclassified inputs remain outside operational reports.
mod admission;
use super::grant::{canonical_hash, Field, Grant};
use crate::cli::{
    planning::{Plan, Trial},
    results::mode_name,
};
use crate::runtime::observations::Mode;
pub(crate) use admission::validate_measurements;
use rusqlite::{params, Connection, Transaction};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{env, sync::Arc, time::Instant};

/// Only an explicit test declaration classifies inputs. No client flag can
/// promote a workload into an operational cohort.
pub(super) fn workload() -> &'static str {
    match env::var("AGENTCAROUSEL_WORKLOAD").as_deref() {
        Ok("synthetic") => "synthetic",
        _ => "unknown",
    }
}

fn digest(bytes: &[u8]) -> String {
    crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
}

/// Snapshot of the approved grid. Write lazily on actual inference, so a
/// refused preview or replay never creates a measurement or touches storage.
pub(crate) struct Grid {
    owner: String,
    admitted: bool,
    pub(crate) live_view: bool,
    pub(crate) verbose: bool,
    id: String,
    plan: String,
    tests: Vec<String>,
    modes: Vec<Mode>,
    repeat: u32,
    planned: usize,
    filtered: usize,
}

impl Grid {
    pub(crate) fn new(id: &str, plan: &Plan) -> Arc<Self> {
        let owner = super::history::reservation::OWNER
            .try_with(Clone::clone)
            .ok();
        Arc::new(Self {
            admitted: owner.is_some(),
            verbose: plan.verbose,
            live_view: plan
                .source
                .permissions
                .iter()
                .any(|p| p == crate::providers::live_view::POLICY)
                && workload() == "synthetic",
            owner: owner.unwrap_or_else(|| ulid::Ulid::new().to_string()),
            id: id.into(),
            plan: digest(&serde_json::to_vec(plan).expect("serializable plan")),
            tests: plan.tests.iter().map(|t| digest(t.as_bytes())).collect(),
            modes: plan.source.modes.clone(),
            repeat: plan.repeat,
            planned: plan.planned,
            filtered: plan.total - plan.tests.len(),
        })
    }

    /// A parallel fixture plan has one mode and one rotation. Only link a
    /// matching case at its approved position. Never guess from arrival order.
    pub(crate) fn single_pass(
        self: &Arc<Self>,
        index: usize,
        id: &str,
    ) -> Option<(Arc<Self>, Trial)> {
        let [mode] = self.modes.as_slice() else {
            return None;
        };
        if self.repeat != 1 || *self.tests.get(index)? != digest(id.as_bytes()) {
            return None;
        }
        Some((
            self.clone(),
            Trial {
                position: index + 1,
                repetition: 1,
                mode: *mode,
                attempt: 1,
            },
        ))
    }

    fn save(&self, tx: &Transaction<'_>) -> rusqlite::Result<()> {
        super::history::reservation::grid_owner(tx, &self.id, &self.owner, self.admitted)?;
        if tx.execute(
            "INSERT INTO inference_plans_v1(run_id,plan_sha256,planned,repetitions,filtered) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(run_id) DO NOTHING",
            params![
                self.id,
                self.plan,
                self.planned as i64,
                self.repeat,
                self.filtered as i64
            ],
        )? == 0
        {
            // The complete grid is checked with the new call before commit.
            return Ok(());
        }
        let mut test = tx.prepare(
            "INSERT INTO inference_tests_v1(run_id,position,test_id_sha256) VALUES (?1,?2,?3)",
        )?;
        let mut trial = tx.prepare(
            "INSERT INTO inference_trials_v1(run_id,position,repetition,mode) VALUES (?1,?2,?3,?4)",
        )?;
        for (i, key) in self.tests.iter().enumerate() {
            test.execute(params![self.id, i as i64 + 1, key])?;
            for mode in &self.modes {
                for n in 1..=self.repeat {
                    trial.execute(params![self.id, i as i64 + 1, n, mode_name(*mode)])?;
                }
            }
        }
        Ok(())
    }
}

tokio::task_local! {
    pub(crate) static SLOT: (Arc<Grid>, Trial);
}

/// Carry the trial and history override across a blocking judge boundary.
pub(crate) fn blocking<T>(f: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let slot = SLOT.try_with(Clone::clone).ok();
    let db = super::HISTORY_DB.try_with(Clone::clone).ok();
    move || {
        let work = || match slot {
            Some(s) => SLOT.sync_scope(s, f),
            None => f(),
        };
        match db {
            Some(path) => super::HISTORY_DB.sync_scope(path, work),
            None => work(),
        }
    }
}

/// Provider values are optional nonnegative integers, in tokens and nanoseconds.
/// No estimate or zero substitution. Ignore malformed and out-of-range values.
#[derive(Default)]
struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
    pub load: Option<u64>,
    pub prompt: Option<u64>,
    pub decode: Option<u64>,
}

impl Usage {
    fn read(v: &Value, ollama: bool, tokens: bool) -> Self {
        let counts = if tokens { v } else { &Value::Null };
        if !ollama {
            return Self {
                input: counts["usage"]["prompt_tokens"].as_u64(),
                output: counts["usage"]["completion_tokens"].as_u64(),
                ..Self::default()
            };
        }
        Self {
            input: counts["prompt_eval_count"].as_u64(),
            output: counts["eval_count"].as_u64(),
            total: v["total_duration"].as_u64(),
            load: v["load_duration"].as_u64(),
            prompt: v["prompt_eval_duration"].as_u64(),
            decode: v["eval_duration"].as_u64(),
        }
    }
}

/// Start immediately before sending. Finish at most once on return, error or
/// cancellation. A missing run link denotes a call outside a reviewed trial.
pub(crate) struct Call(Option<Recording>);

struct Recording {
    grant: Grant,
    slot: Option<(Arc<Grid>, Trial)>,
    stage: &'static str,
    model_hash: Option<String>,
    returned_hash: Option<String>,
    postflight: &'static str,
    pin: Option<String>,
    source: &'static str,
    started: String,
    clock: Instant,
    elapsed: Option<i64>,
    temperature: Option<f64>,
    seed: Option<i64>,
    context: Option<u64>,
    limit: Option<u64>,
    outcome: &'static str,
    usage: Usage,
    ollama: bool,
}

impl Call {
    pub(crate) fn start(stage: &'static str, url: &str, body: &Value, pin: Option<&str>) -> Self {
        Self(Grant::load().map(|grant| Recording::new(grant, stage, url, body, pin)))
    }
    pub(crate) fn finish(&mut self, status: &'static str) {
        if let Some(record) = &mut self.0 {
            record.finish(status)
        }
    }
    pub(crate) fn catalog_postflight(&mut self, matched: bool) {
        if let Some(record) = &mut self.0 {
            record.postflight = if matched { "matched" } else { "failed" };
            if !matched {
                record.finish("failed");
            }
        }
    }
    pub(crate) fn response(&mut self, v: &Value, valid: bool) {
        if let Some(record) = &mut self.0 {
            record.observe_response(v, valid)
        }
    }
}

// Only a native before/after catalog check can corroborate a pin. A job
// link scopes this observation but cannot establish job completion.
fn checked_catalog_pin<'a>(
    source: &str,
    outcome: &str,
    postflight: &str,
    requested: Option<&str>,
    returned: Option<&str>,
    pin: Option<&'a str>,
    job: Option<&str>,
) -> Option<&'a str> {
    if source != "reserved"
        || outcome != "response"
        || postflight != "matched"
        || requested? != returned?
        || job.is_none()
    {
        return None;
    }
    pin
}

impl Recording {
    fn new(grant: Grant, stage: &'static str, url: &str, body: &Value, pin: Option<&str>) -> Self {
        let settings = if grant.allows(Field::Settings) {
            body
        } else {
            &Value::Null
        };
        let ollama = pin.is_some();
        let model = grant
            .needs_model()
            .then(|| body["model"].as_str())
            .flatten()
            .filter(|s| !s.is_empty());
        let identity = grant.allows(Field::Digest);
        let pin = pin.filter(|s| identity && s.strip_prefix("sha256:").is_some_and(canonical_hash));
        let reserved = identity
            && env::var("AGC_TEST_ENDPOINT").ok().is_some_and(|base| {
                matches!(
                    url.strip_prefix(base.trim_end_matches('/')),
                    Some("" | "/" | "/api/chat" | "/api/generate")
                )
            })
            && model.is_some()
            && env::var("AGC_TEST_MODEL").ok().as_deref() == model;
        let reservation = reserved
            .then(|| env::var("AGC_TEST_DIGEST").ok())
            .flatten()
            .filter(|d| reserved && canonical_hash(d))
            .map(|d| format!("sha256:{d}"));
        let mock = env::var("AGENTCAROUSEL_INFERENCE_SOURCE").as_deref() == Ok("mock");
        let source = if mock {
            "mock"
        } else if reservation.is_some() && pin.is_none_or(|p| Some(p) == reservation.as_deref()) {
            "reserved"
        } else {
            "unverified"
        };
        let options = &settings["options"];
        Self {
            slot: grant
                .allows(Field::Grid)
                .then(|| SLOT.try_with(Clone::clone).ok())
                .flatten(),
            grant,
            stage,
            returned_hash: None,
            postflight: "unchecked",
            model_hash: model.map(|s| digest(s.as_bytes())),
            pin: pin.map(str::to_owned).or(reservation),
            source,
            temperature: options["temperature"]
                .as_f64()
                .filter(|x| x.is_finite() && *x >= 0.0),
            seed: options["seed"].as_i64(),
            context: options["num_ctx"].as_u64().filter(|x| *x > 0),
            limit: options["num_predict"]
                .as_u64()
                .or_else(|| settings["max_tokens"].as_u64())
                .filter(|x| *x > 0),
            started: chrono::Utc::now().to_rfc3339(),
            clock: Instant::now(),
            elapsed: None,
            outcome: "cancelled",
            usage: Usage::default(),
            ollama: ollama
                || reqwest::Url::parse(url).is_ok_and(|u| {
                    matches!(
                        u.path().trim_end_matches('/'),
                        "/api/generate" | "/api/chat"
                    )
                }),
        }
    }

    fn finish(&mut self, status: &'static str) {
        if self.elapsed.is_none() {
            self.elapsed = i64::try_from(self.clock.elapsed().as_nanos()).ok();
        }
        self.outcome = status;
    }

    fn observe_response(&mut self, v: &Value, valid: bool) {
        if !self.grant.current() {
            return;
        }
        self.usage = Usage::read(v, self.ollama, self.grant.allows(Field::Tokens));
        if self.grant.allows(Field::Identity) {
            self.returned_hash = v["model"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(|s| digest(s.as_bytes()));
        }
        let mismatch = v["model"]
            .as_str()
            .zip(self.model_hash.as_deref())
            .is_some_and(|(a, b)| digest(a.as_bytes()) != b);
        if mismatch {
            self.source = if self.source == "mock" {
                "mock"
            } else {
                "unverified"
            };
            // Keep the declared pin as intent even on a mismatch.
        }
        self.finish(if mismatch {
            "model_mismatch"
        } else if v["done_reason"] == "length" || v["choices"][0]["finish_reason"] == "length" {
            "truncated"
        } else if v["done"] == false {
            "incomplete"
        } else if !valid || v.get("error").is_some() {
            "invalid"
        } else {
            "response"
        });
    }

    fn write(&self, db: &mut Connection) -> rusqlite::Result<()> {
        db.busy_timeout(std::time::Duration::from_millis(500))?;
        super::schema::foreign_keys(db)?;
        // Reserve the writer before reading the schema. Concurrent workers
        // can then wait instead of deadlocking on deferred lock upgrades.
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        super::schema::install(&tx, super::schema::CALLS)?;
        super::history::ensure_runs_table(&tx).map_err(|_| rusqlite::Error::InvalidQuery)?;
        let run = self.slot.as_ref().map(|(g, _)| g.id.as_str());
        let trial = self.slot.as_ref().map(|(_, t)| *t);
        if let Some((g, _)) = &self.slot {
            g.save(&tx)?;
        }
        let job = self
            .grant
            .allows(Field::Job)
            .then(|| env::var("AGC_TEST_JOB_ID").ok())
            .flatten()
            .filter(|s| admission::hex(s, 32));
        let measured = |v: Option<u64>| v.and_then(|x| i64::try_from(x).ok());
        let u = &self.usage;
        let insert="INSERT INTO inference_calls_v1
          (call_id,job_id,run_id,position,repetition,mode,attempt,stage,workload,source,cli_version,started_utc,
          requested_model,model_digest,temperature,seed,context_tokens,max_tokens,outcome,elapsed_ns,
          input_tokens,output_tokens,total_ns,load_ns,prompt_ns,decode_ns)
          VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)";
        let call_id = ulid::Ulid::new().to_string();
        tx.execute(
            insert,
            params![
                call_id,
                job,
                run,
                trial.map(|t| t.position as i64),
                trial.map(|t| t.repetition),
                trial.map(|t| mode_name(t.mode)),
                trial.map(|t| t.attempt),
                self.stage,
                workload(),
                self.source,
                env!("CARGO_PKG_VERSION"),
                self.started,
                self.model_hash
                    .as_deref()
                    .and_then(|hash| self.grant.alias(hash)),
                self.pin,
                self.temperature,
                self.seed,
                measured(self.context),
                measured(self.limit),
                self.outcome,
                self.elapsed,
                measured(u.input),
                measured(u.output),
                measured(u.total),
                measured(u.load),
                measured(u.prompt),
                measured(u.decode),
            ],
        )?;
        if self.grant.allows(Field::Identity) {
            super::schema::install(&tx, super::schema::IDENTITY)?;
            let checked = checked_catalog_pin(
                self.source,
                self.outcome,
                self.postflight,
                self.model_hash.as_deref(),
                self.returned_hash.as_deref(),
                self.pin.as_deref(),
                job.as_deref(),
            );
            tx.execute(
                "INSERT INTO inference_identity_v1
                (call_id,requested_sha256,returned_sha256,postflight,checked_digest)
                VALUES (?1,?2,?3,?4,?5)",
                params![
                    call_id,
                    self.model_hash,
                    self.returned_hash,
                    self.postflight,
                    checked
                ],
            )?;
        }
        validate_measurements(
            &tx,
            self.slot.as_ref().map(|(g, _)| g.as_ref()),
            Some(&call_id),
        )?;
        if !self.grant.current() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.commit()
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if self.elapsed.is_none() {
            self.finish(self.outcome);
        }
        let path = &self.grant.destination;
        if !self.grant.current() || !super::grant::prepare(path) {
            eprintln!("warning: inference measurements unavailable. Check permission and private storage.");
            return;
        }

        if super::history::measurement_connection(path)
            .and_then(|mut db| self.write(&mut db).map_err(Into::into))
            .is_err()
        {
            eprintln!("warning: inference measurements unavailable. Check private database access and schema.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_units() {
        let body = json!({"usage":{"prompt_tokens":0,"completion_tokens":23},"total_duration":41});
        let custom = Usage::read(&body, false, true);
        assert_eq!(
            (custom.input, custom.output, custom.total),
            (Some(0), Some(23), None)
        );
        let native = Usage::read(&body, true, true);
        assert_eq!(
            (native.input, native.output, native.total),
            (None, None, Some(41))
        );
    }

    #[test]
    fn quarantine_history() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE runs(id TEXT PRIMARY KEY,started_at TEXT,run_json TEXT);
            INSERT INTO runs VALUES ('A','then','{}'),('B','then','bad'),
            ('C','then','{\"runner_mock_only\":true}'),('D','then','{\"runner_offline\":true}');",
        )
        .unwrap();
        db.execute_batch(include_str!("origins.sql")).unwrap();
        db.execute_batch(include_str!("origins.sql")).unwrap();
        let sql = "SELECT count(*) FROM history_origins_v1
                   WHERE workload='unknown' AND operational_eligible=0";
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 4);
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM history_origins_v1 WHERE execution IN ('fixture','offline')",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert!(db
            .execute(
                "INSERT INTO run_labels_v1 VALUES ('A','then','operational')",
                []
            )
            .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn catalog_evidence() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = tmp.path().join("calls.db");
        let name = "example:7";
        let request = json!({"model":name});
        let pin = format!("sha256:{}", "a".repeat(64));
        let changed = format!("sha256:{}", "b".repeat(64));
        for (model, matched) in [
            (Some(name), false),
            (Some(name), true),
            (None, true),
            (Some("other:7"), true),
        ] {
            let grant = serde_json::from_value(json!({
                "purpose":"local-diagnostics","destination":path,
                "fields":["timing","digest","identity","tokens"],"expires_unix":i64::MAX
            }))
            .unwrap();
            let mut record = Recording::new(
                grant,
                "runtime",
                "http://example.invalid/api/chat",
                &request,
                Some(&pin),
            );
            record.source = "mock";
            let mut call = Call(Some(record));
            call.response(&json!({"model":model,"eval_count":3}), false);
            if model.is_some() {
                call.catalog_postflight(matched);
            }
            if matched && model == Some(name) {
                call.finish("response");
            }
        }
        let db = Connection::open(&path).unwrap();
        let count = |condition: &str| {
            db.query_row(
                &format!(
                    "SELECT count(*) FROM inference_calls_v1
            JOIN inference_identity_v1 USING(call_id) WHERE {condition}"
                ),
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
        };
        assert_eq!(
            count("model_digest IS NOT NULL AND checked_digest IS NULL AND output_tokens=3"),
            4
        );
        assert_eq!(
            count("outcome='failed' AND postflight='failed' AND requested_sha256=returned_sha256"),
            1
        );
        assert_eq!(
            count("outcome='model_mismatch' AND requested_sha256<>returned_sha256"),
            1
        );
        assert_eq!(
            count("returned_sha256 IS NULL AND postflight='unchecked'"),
            1
        );
        assert_eq!(
            count("postflight='matched' AND outcome='response' AND source='mock'"),
            1
        );
        validate_measurements(&db, None, None).unwrap();
        db.execute("UPDATE inference_identity_v1 SET checked_digest=?1", [&pin])
            .unwrap();
        assert!(validate_measurements(&db, None, None).is_err());
        let hash = digest(name.as_bytes());
        let h = Some(hash.as_str());
        let job_id = "1".repeat(32);
        let job = Some(job_id.as_str());
        for revision in [&pin, &changed] {
            let d = Some(revision.as_str());
            assert_eq!(
                checked_catalog_pin("reserved", "response", "matched", h, h, d, job),
                d
            );
            assert_eq!(
                checked_catalog_pin("reserved", "response", "matched", h, h, d, None),
                None
            );
            assert_eq!(
                checked_catalog_pin("reserved", "response", "matched", h, None, d, job),
                None
            );
            assert_eq!(
                checked_catalog_pin("reserved", "failed", "failed", h, h, d, job),
                None
            );
            assert_eq!(
                checked_catalog_pin("mock", "response", "matched", h, h, d, job),
                None
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn restricted_identity() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = dir.path().join("calls.db");
        let request = json!({"model":"team/MOCK-PRIVATE","options":{"seed":7}});
        for (status, name) in [("failed", "other"), ("cancelled", "team/MOCK-PRIVATE")] {
            let grant = serde_json::from_value(json!({
                "purpose":"local-diagnostics","destination":path,
                "fields":["timing","digest"],"expires_unix":i64::MAX,
                "alias":{"model_sha256":digest(name.as_bytes()),"name":"model-abcdef0123456789"}
            }))
            .unwrap();
            let mut record = Recording::new(
                grant,
                "judge",
                "http://MOCK-PRIVATE.invalid",
                &request,
                Some("sha256:MOCK-PRIVATE"),
            );
            if status == "failed" {
                record.finish(status);
            }
        }
        let db = Connection::open(&path).unwrap();
        let sql="SELECT count(*) FROM inference_calls_v1 WHERE model_digest IS NULL AND seed IS NULL AND elapsed_ns>=0
            AND ((outcome='failed' AND requested_model IS NULL)
            OR (outcome='cancelled' AND requested_model='model-abcdef0123456789'))";
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert!(!String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains("MOCK-PRIVATE"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn calls_are_not_trials() {
        let tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            tmp.path(),
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
        )
        .unwrap();
        let path = tmp.path().join("metrics.db");
        let grid = Arc::new(Grid {
            owner: "test".into(),
            admitted: false,
            live_view: false,
            verbose: false,
            id: "spin".into(),
            plan: "a".repeat(64),
            tests: vec![digest(b"case")],
            modes: vec![Mode::Instructions],
            repeat: 2,
            planned: 2,
            filtered: 0,
        });
        let request = json!({"model":"example:7","prompt":"private","options":{"temperature":0,"num_ctx":64,"num_predict":12,"seed":0}});
        let grant = || {
            serde_json::from_value(json!({"purpose":"local-diagnostics","destination":path,"fields":["timing","tokens","grid","settings"],"expires_unix":i64::MAX})).unwrap()
        };
        let record = |stage, body: Value| {
            let mut call = Recording::new(
                grant(),
                stage,
                "http://example.invalid/api/chat",
                &request,
                None,
            );

            call.source = "mock";
            call.observe_response(&body, true);
        };
        for attempt in 1..=2 {
            let trial = Trial {
                position: 1,
                repetition: 1,
                mode: Mode::Instructions,
                attempt,
            };
            SLOT.scope((grid.clone(), trial), async {
                let invalid = json!({"prompt_eval_count":0, "eval_count":-1,
                    "total_duration":u64::MAX, "done_reason":"length"});
                record("generator", invalid);
                let work = blocking(|| {
                    record(
                        "judge",
                        json!({"eval_count":7,"prompt_eval_count":"8","done":false}),
                    )
                });
                std::thread::scope(|s| s.spawn(work).join().unwrap());
            })
            .await;
        }
        let mut db = Connection::open(&path).unwrap();
        let sql = "SELECT count(*),sum(indexed_calls),sum(attempts_with_calls)
                   FROM carousel_trials_v1 WHERE spin_id='spin'";
        let totals: (i64, i64, i64) = db
            .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(totals, (2, 4, 2));
        let sql = "SELECT count(*) FROM inference_calls_v1
                   WHERE temperature=0 AND seed=0 AND total_ns IS NULL AND
                   ((outcome='truncated' AND input_tokens=0 AND output_tokens IS NULL) OR
                    (outcome='incomplete' AND input_tokens IS NULL AND output_tokens=7))";
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 4);
        let mut call = Recording::new(
            grant(),
            "generator",
            "http://example.invalid",
            &request,
            None,
        );

        db.execute(
            "UPDATE inference_trials_v1 SET repetition=3 WHERE repetition=2",
            [],
        )
        .unwrap();
        call.slot = Some((
            grid.clone(),
            Trial {
                position: 1,
                repetition: 1,
                mode: Mode::Instructions,
                attempt: 1,
            },
        ));
        assert!(call.write(&mut db).is_err());
        call.slot = None;
        db.execute(
            "UPDATE inference_trials_v1 SET repetition=2 WHERE repetition=3",
            [],
        )
        .unwrap();
        let mut changed = grid;
        // The same plan and ID under a different execution must not append.
        Arc::get_mut(&mut changed).unwrap().owner = "other".into();
        call.slot = Some((
            changed.clone(),
            Trial {
                position: 1,
                repetition: 1,
                mode: Mode::Instructions,
                attempt: 1,
            },
        ));
        assert!(call.write(&mut db).is_err());
        call.slot = None;
        let original = Arc::get_mut(&mut changed).unwrap();
        original.owner = "test".into();
        original.plan = "b".repeat(64);
        call.slot = Some((
            changed,
            Trial {
                position: 1,
                repetition: 1,
                mode: Mode::Instructions,
                attempt: 1,
            },
        ));
        assert!(call.write(&mut db).is_err());
        call.grant = serde_json::from_value(json!({"purpose":"local-diagnostics","destination":path,"fields":["timing"],"expires_unix":0})).unwrap();
        call.slot = None;
        assert!(call.write(&mut db).is_err());
        drop(call);
        assert_eq!(
            db.query_row("SELECT count(*) FROM inference_calls_v1", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            4
        );
    }
}
