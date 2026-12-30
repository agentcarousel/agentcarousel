//! Queryable measurements of local model requests. A call is neither a trial nor
//! evidence of success. Unclassified inputs remain outside operational reports.
use crate::cli::{
    planning::{Plan, Trial},
    results::mode_name,
};
use crate::runtime::observations::Mode;
use rusqlite::{params, Connection, Transaction};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{env, path::PathBuf, sync::Arc, time::Instant};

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
            "INSERT INTO inference_plans_v1 VALUES (?1,?2,?3,?4,?5) ON CONFLICT(run_id) DO NOTHING",
            params![
                self.id,
                self.plan,
                self.planned as i64,
                self.repeat,
                self.filtered as i64
            ],
        )? == 0
        {
            return tx.query_row(
                "SELECT 1 FROM inference_plans_v1 WHERE run_id=?1 AND plan_sha256=?2",
                params![self.id, self.plan],
                |_| Ok(()),
            );
        }
        let mut test = tx.prepare("INSERT INTO inference_tests_v1 VALUES (?1,?2,?3)")?;
        let mut trial = tx.prepare("INSERT INTO inference_trials_v1 VALUES (?1,?2,?3,?4)")?;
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
    fn read(v: &Value, ollama: bool) -> Self {
        if !ollama {
            return Self {
                input: v["usage"]["prompt_tokens"].as_u64(),
                output: v["usage"]["completion_tokens"].as_u64(),
                ..Self::default()
            };
        }
        Self {
            input: v["prompt_eval_count"].as_u64(),
            output: v["eval_count"].as_u64(),
            total: v["total_duration"].as_u64(),
            load: v["load_duration"].as_u64(),
            prompt: v["prompt_eval_duration"].as_u64(),
            decode: v["eval_duration"].as_u64(),
        }
    }
}

/// Start immediately before sending. Finish at most once on return, error or
/// cancellation. A missing run link denotes a call outside a reviewed trial.
pub(crate) struct Call {
    db: Option<PathBuf>,
    slot: Option<(Arc<Grid>, Trial)>,
    stage: &'static str,
    model: Option<String>,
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
        let db = env::var_os("AGENTCAROUSEL_METRICS_DB")
            .map(PathBuf::from)
            .or_else(|| super::HISTORY_DB.try_with(|_| super::history_path()).ok());
        let model = body["model"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 256
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-/:".contains(&c))
                && !s.contains("://")
                && !s.starts_with(['/', '.'])
                && !s.contains("..")
        });
        let reserved = env::var("AGC_TEST_ENDPOINT").ok().is_some_and(|base| {
            matches!(
                url.strip_prefix(base.trim_end_matches('/')),
                Some("" | "/" | "/api/chat" | "/api/generate")
            )
        }) && model.is_some()
            && env::var("AGC_TEST_MODEL").ok().as_deref() == model;
        let reservation = env::var("AGC_TEST_DIGEST")
            .ok()
            .filter(|d| reserved && d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|d| format!("sha256:{d}"));
        let mock = env::var("AGENTCAROUSEL_INFERENCE_SOURCE").as_deref() == Ok("mock");
        let source = if mock {
            "mock"
        } else if reservation.is_some() && pin.is_none_or(|p| Some(p) == reservation.as_deref()) {
            "reserved"
        } else {
            "unverified"
        };
        let options = &body["options"];
        Self {
            db,
            slot: SLOT.try_with(Clone::clone).ok(),
            stage,
            model: model.map(str::to_owned),
            pin: pin.map(str::to_owned).or(reservation),
            source,
            temperature: options["temperature"]
                .as_f64()
                .filter(|x| x.is_finite() && *x >= 0.0),
            seed: options["seed"].as_i64(),
            context: options["num_ctx"].as_u64().filter(|x| *x > 0),
            limit: options["num_predict"]
                .as_u64()
                .or_else(|| body["max_tokens"].as_u64())
                .filter(|x| *x > 0),
            started: chrono::Utc::now().to_rfc3339(),
            clock: Instant::now(),
            elapsed: None,
            outcome: "cancelled",
            usage: Usage::default(),
            ollama: pin.is_some()
                || reqwest::Url::parse(url).is_ok_and(|u| {
                    matches!(
                        u.path().trim_end_matches('/'),
                        "/api/generate" | "/api/chat"
                    )
                }),
        }
    }

    pub(crate) fn finish(&mut self, status: &'static str) {
        if self.elapsed.is_none() {
            self.elapsed = i64::try_from(self.clock.elapsed().as_nanos()).ok();
        }
        self.outcome = status;
    }

    pub(crate) fn response(&mut self, v: &Value, valid: bool) {
        self.usage = Usage::read(v, self.ollama);
        let mismatch = v["model"]
            .as_str()
            .zip(self.model.as_deref())
            .is_some_and(|(a, b)| a != b);
        if mismatch {
            self.source = if self.source == "mock" {
                "mock"
            } else {
                "unverified"
            };
            self.pin = None;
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
        db.pragma_update(None, "foreign_keys", true)?;
        // Reserve the writer before reading the schema. Concurrent workers
        // can then wait instead of deadlocking on deferred lock upgrades.
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("inference.sql"))?;
        let run = self.slot.as_ref().map(|(g, _)| g.id.as_str());
        let trial = self.slot.as_ref().map(|(_, t)| *t);
        if let Some((g, _)) = &self.slot {
            g.save(&tx)?;
        }
        let job = env::var("AGC_TEST_JOB_ID")
            .ok()
            .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        let measured = |v: Option<u64>| v.and_then(|x| i64::try_from(x).ok());
        let u = &self.usage;
        let insert="INSERT INTO inference_calls_v1
          (call_id,job_id,run_id,position,repetition,mode,attempt,stage,workload,source,cli_version,started_utc,
          requested_model,model_digest,temperature,seed,context_tokens,max_tokens,outcome,elapsed_ns,
          input_tokens,output_tokens,total_ns,load_ns,prompt_ns,decode_ns)
          VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)";
        tx.execute(
            insert,
            params![
                ulid::Ulid::new().to_string(),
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
                self.model,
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
        tx.commit()
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let Some(path) = self.db.take() else { return };
        if self.elapsed.is_none() {
            self.finish(self.outcome);
        }
        if super::history::measurement_connection(&path)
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
        let custom = Usage::read(&body, false);
        assert_eq!(
            (custom.input, custom.output, custom.total),
            (Some(0), Some(23), None)
        );
        let native = Usage::read(&body, true);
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

    #[tokio::test]
    async fn calls_are_not_trials() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("metrics.db");
        let grid = Arc::new(Grid {
            owner: "test".into(),
            admitted: false,
            id: "spin".into(),
            plan: "a".repeat(64),
            tests: vec![digest(b"case")],
            modes: vec![Mode::Instructions],
            repeat: 2,
            planned: 2,
            filtered: 0,
        });
        let request = json!({"model":"example:7","prompt":"private","options":{"temperature":0,"num_ctx":64,"num_predict":12,"seed":0}});
        let record = |stage, body: Value| {
            let mut call = Call::start(stage, "http://example.invalid/api/chat", &request, None);
            call.db = Some(path.clone());
            call.source = "mock";
            call.response(&body, true);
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
        let mut call = Call::start("generator", "http://example.invalid", &request, None);
        call.db = None;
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
        assert_eq!(
            db.query_row("SELECT count(*) FROM inference_calls_v1", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            4
        );
    }
}
