//! A program that builds its own agc with `run_with` gets its extension commands parsed,
//! dispatched and given the config file named by their `--config`.
use agentcarousel::embed::{
    run_with_args, AgentArgs, CliExtension, CliOptions, ExtensionContext, GenerationMode,
};
use clap::{ArgMatches, Args, FromArgMatches};
use std::fs;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Seen {
    timeout_secs: Option<u64>,
    json: Option<bool>,
    agent_cmd: Option<String>,
    adapter_error: Option<String>,
}

struct Probe(Arc<Mutex<Seen>>);

impl CliExtension for Probe {
    fn command(&self) -> clap::Command {
        let cmd = clap::Command::new("probe").arg(clap::Arg::new("config").long("config"));
        AgentArgs::augment_args(cmd).about("Record what the extension receives")
    }
    fn help_group(&self) -> &'static str {
        "Extras"
    }
    fn run(&self, matches: &ArgMatches, context: &ExtensionContext<'_>) -> i32 {
        let agent = AgentArgs::from_arg_matches(matches).unwrap();
        let mut seen = self.0.lock().unwrap();
        seen.timeout_secs = Some(context.config.runner.timeout_secs);
        seen.json = Some(context.globals.json);
        seen.agent_cmd = agent.agent_cmd.clone();
        seen.adapter_error = agent.adapter_config(GenerationMode::MockOnly).err();
        7
    }
}

#[test]
fn extension_is_dispatched_with_its_config_and_shared_agent_flags() {
    let dir = std::env::temp_dir().join(format!("agc-cli-extension-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let config = dir.join("custom.toml");
    fs::write(&config, "[runner]\ntimeout_secs = 77\n").unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let options = CliOptions::new()
        .extension(Probe(seen.clone()))
        .version_suffix("test");
    let code = run_with_args(
        options,
        [
            "agc",
            "--json",
            "probe",
            "--config",
            config.to_str().unwrap(),
            "--agent-cmd",
            "python3 agent.py",
        ],
    );
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(code, 7, "the extension's exit code is returned");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.timeout_secs, Some(77), "config came from --config");
    assert_eq!(seen.json, Some(true));
    assert_eq!(seen.agent_cmd.as_deref(), Some("python3 agent.py"));
    assert_eq!(
        seen.adapter_error.as_deref(),
        Some("agent adapters require --execution-mode live")
    );
}

#[test]
fn parser_returns_to_host() {
    // A clap process exit on help would otherwise end the entire test binary successfully.
    const CHILD: &str = "AGC_TEST_EMBEDDED_PARSER";
    if std::env::var_os(CHILD).is_some() {
        for (arg, code) in [("--help", 0), ("--version", 0), ("--unknown", 2)] {
            assert_eq!(run_with_args(CliOptions::default(), ["host", arg]), code);
        }
        println!("host resumed after parsing");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "parser_returns_to_host", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("host resumed after parsing"));
}

#[test]
fn eval_persists_supplied_arguments_in_its_configured_database() {
    let previous = std::env::var_os("AGENTCAROUSEL_HISTORY_DB");
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("custom.db");
    let config = temp.path().join("config.toml");
    fs::write(
        &config,
        format!("[report]\nhistory_db = '{}'\n", db.display()),
    )
    .unwrap();
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/example-skill.yaml");
    let argv = [
        "host",
        "eval",
        fixture.to_str().unwrap(),
        "--execution-mode",
        "mock",
        "--filter",
        "example-skill/positive",
        "--config",
        config.to_str().unwrap(),
    ];
    assert_eq!(run_with_args(CliOptions::default(), argv), 0);
    let run: String = rusqlite::Connection::open(db)
        .unwrap()
        .query_row("SELECT run_json FROM runs", [], |row| row.get(0))
        .unwrap();
    let run: serde_json::Value = serde_json::from_str(&run).unwrap();
    assert_eq!(
        run["summary"]["command_line"],
        format!("agc {}", argv[1..].join(" "))
    );
    assert_eq!(std::env::var_os("AGENTCAROUSEL_HISTORY_DB"), previous);
}
