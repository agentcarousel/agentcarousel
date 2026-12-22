use super::output::{JsonError, JsonOutput};
use clap::{CommandFactory, ValueEnum};
use clap_complete::env::{Bash, EnvCompleter, Fish, Zsh};
use std::io::{self, Write};

#[derive(Debug, Clone, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Debug, clap::Parser)]
pub struct CompletionsArgs {
    /// Shell to generate completions for (bash, zsh, fish).
    shell: Shell,
}

pub fn run_completions(args: CompletionsArgs, json: bool) -> i32 {
    let mut out = Vec::new();
    let completer: &dyn EnvCompleter = match args.shell {
        Shell::Bash => &Bash,
        Shell::Zsh => &Zsh,
        Shell::Fish => &Fish,
    };
    let cmd = super::Cli::command();
    let name = cmd.get_name().to_owned();
    match completer.write_registration("COMPLETE", &name, &name, &name, &mut out) {
        Ok(()) if json => {
            JsonOutput::ok(
                "completions",
                serde_json::json!({"script":String::from_utf8_lossy(&out)}),
            )
            .print();
            0
        }
        Ok(()) => i32::from(io::stdout().write_all(&out).is_err()),
        Err(e) if json => {
            JsonOutput::err(
                "completions",
                JsonError::new("runtime_error", e.to_string()),
            )
            .print();
            1
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}
