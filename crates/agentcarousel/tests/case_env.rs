//! Case `env_overrides` must never touch the agc process environment. Cases run concurrently,
//! so a process-wide `set_var` lets one case see another's values and can leave values behind.
//! `harness = true`, but this file holds a single test so nothing else races on the environment.
use agentcarousel::embed::{load_fixture, run_eval, EvalConfig, GenerationMode, RunnerConfig};
use std::fmt::Write as _;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const PROBE: &str = "AGC_CASE_ENV_PROBE";
const SECRET: &str = "AGC_CASE_ENV_TEST_TOKEN";
const CASES: usize = 48;

#[test]
fn overrides_stay_out_of_the_process_environment() {
    // A secret-looking variable the old sandbox removed from the process while a case ran.
    std::env::set_var(SECRET, "keep-me");

    let dir = std::env::temp_dir().join(format!("agc-case-env-{}", std::process::id()));
    fs::create_dir_all(dir.join("mocks")).unwrap();
    let mut yaml = String::from("schema_version: 1\nskill_or_agent: case-env\ncases:\n");
    let mut mocks = Vec::new();
    for i in 0..CASES {
        let id = format!("case-env/c{i}");
        write!(
            yaml,
            "  - id: {id}\n    input:\n      messages:\n        - role: user\n          content: hi\n      env_overrides:\n        {PROBE}: case-{i}\n    expected:\n      output:\n        - kind: equals\n          value: ok\n"
        )
        .unwrap();
        mocks.push(serde_json::json!({
            "tool": "agent_response",
            "args_match": {"case_id": id},
            "response": "ok",
        }));
    }
    fs::write(dir.join("cases.yaml"), yaml).unwrap();
    fs::write(
        dir.join("mocks/case-env.json"),
        serde_json::to_string(&mocks).unwrap(),
    )
    .unwrap();
    let fixture = load_fixture(&dir.join("cases.yaml")).unwrap();

    let watching = Arc::new(AtomicBool::new(true));
    let leaked = Arc::new(AtomicBool::new(false));
    let scrubbed = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (watching, leaked, scrubbed) = (watching.clone(), leaked.clone(), scrubbed.clone());
        std::thread::spawn(move || {
            while watching.load(Ordering::Relaxed) {
                if std::env::var_os(PROBE).is_some() {
                    leaked.store(true, Ordering::Relaxed);
                }
                if std::env::var_os(SECRET).is_none() {
                    scrubbed.store(true, Ordering::Relaxed);
                }
            }
        })
    };

    let config = EvalConfig {
        runner: RunnerConfig {
            concurrency: 8,
            timeout_secs: 30,
            offline: true,
            mock_dir: dir.join("mocks"),
            generation_mode: GenerationMode::MockOnly,
            generator_model: None,
            generator_max_tokens: None,
            generator_endpoint: None,
            fail_fast: false,
            mock_strict: false,
            command: "case-env-test".into(),
            agentcarousel_version: env!("CARGO_PKG_VERSION").into(),
            config_hash: String::new(),
            run_id: None,
            batch_collect_id: None,
            agent: None,
        },
        runs: 1,
        seed: 1,
        evaluator: "rules".into(),
        judge: false,
        judge_model: None,
        judge_max_tokens: None,
        judge_endpoint: None,
        effectiveness_threshold: 0.7,
        progress: false,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let run = runtime.block_on(run_eval(vec![fixture], config));

    watching.store(false, Ordering::Relaxed);
    watcher.join().unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(run.cases.len(), CASES);
    assert!(
        !leaked.load(Ordering::Relaxed),
        "a case override reached the process environment"
    );
    assert!(
        !scrubbed.load(Ordering::Relaxed),
        "a running case removed a variable from the process environment"
    );
    assert_eq!(std::env::var_os(PROBE), None);
    assert_eq!(std::env::var(SECRET).as_deref(), Ok("keep-me"));
}
