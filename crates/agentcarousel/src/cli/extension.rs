//! Adding commands to agc from another binary.
//!
//! A program that embeds agc builds its own `agc` with [`run_with`](super::run_with) and a
//! list of [`CliExtension`]s. Each extension contributes one top-level subcommand. It is
//! listed in `agc --help` under its own group, parsed with the built-in commands, and run with
//! the loaded configuration and global options. The stock self-updater is available only through the stock entry point.
use clap::ArgMatches;
use std::path::PathBuf;

use super::config::ResolvedConfig;
use super::GlobalOptions;

/// One extra top-level command.
pub trait CliExtension: Send + Sync {
    /// The subcommand, including its name, about text and arguments. Add a `--config`
    /// argument with id `config` (for example by flattening [`ConfigArg`]) to have agc load
    /// that file instead of the default config.
    fn command(&self) -> clap::Command;
    /// The `agc --help` group the command is listed under. A name that matches a built-in
    /// group ("Write a suite", "Run it", "Results", "Evidence", "Maintenance") joins it; any
    /// other name becomes a new group after the built-in ones.
    fn help_group(&self) -> &'static str;
    /// Run the command and return the process exit code.
    fn run(&self, matches: &ArgMatches, context: &ExtensionContext<'_>) -> i32;
}

/// What an extension receives besides its own arguments.
#[non_exhaustive]
pub struct ExtensionContext<'a> {
    /// `agentcarousel.toml` (or the file given with `--config`), with the local profile applied.
    pub config: &'a ResolvedConfig,
    /// `--quiet`, `--verbose` and `--json` (JSON is also on when stdout is not a terminal).
    pub globals: &'a GlobalOptions,
}

/// How [`run_with`](super::run_with) builds the CLI.
#[derive(Default)]
#[non_exhaustive]
pub struct CliOptions {
    /// Extra top-level commands.
    pub extensions: Vec<Box<dyn CliExtension>>,
    /// Appended to `agc --version` in parentheses, e.g. `agc 0.15.0 (suffix)`.
    pub version_suffix: Option<String>,
}

impl CliOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an extension command.
    pub fn extension(mut self, extension: impl CliExtension + 'static) -> Self {
        self.extensions.push(Box::new(extension));
        self
    }

    /// Set the text shown after the version in `agc --version`.
    pub fn version_suffix(mut self, suffix: impl Into<String>) -> Self {
        self.version_suffix = Some(suffix.into());
        self
    }
}

// The shared `--config` argument. agc finds it by its id, `config`, in whichever command ran.
// Plain comments, not doc comments: clap turns an Args struct's doc comment into the about
// text of every command it is added to.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct ConfigArg {
    /// Config file path (default: agentcarousel.toml in the current directory).
    #[arg(long)]
    pub config: Option<PathBuf>,
}

/// The `--config` path given to the command that ran, if any. Nested subcommands are searched
/// from the innermost out.
pub(super) fn config_path(matches: &ArgMatches) -> Option<PathBuf> {
    let nested = matches
        .subcommand()
        .and_then(|(_, sub_matches)| config_path(sub_matches));
    nested.or_else(|| {
        matches
            .try_get_raw("config")
            .ok()
            .flatten()
            .and_then(|mut values| values.next().map(PathBuf::from))
    })
}
