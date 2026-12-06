//! A program that builds its own agc with `run_with` gets its extension commands parsed,
//! dispatched and given the config file named by their `--config`.
use agentcarousel::embed::{
    run_with_args, AgentArgs, CliExtension, CliOptions, ConfigArg, ExtensionContext, GenerationMode,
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
        let cmd = ConfigArg::augment_args(clap::Command::new("probe"));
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
    // Keep history writes (if any) out of the user's database.
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", dir.join("history.db"));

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
