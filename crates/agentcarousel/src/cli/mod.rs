mod agent_args;
mod assurance;
mod batch_cmd;
mod bundle;
mod compare;
mod completions;
pub mod compliance;
pub mod compliance_mappings;
pub(crate) mod config;
mod crosswalk;
#[cfg(feature = "dashboard")]
mod dashboard;
mod doctor;
mod eval;
mod exit_codes;
mod export;
mod extension;
mod fixture_utils;
mod local_config;
mod metrics;
mod minisign;
mod output;
mod promote;
mod report;
mod reviewer_mappings;
mod safe_extract;
mod scope;
mod severity;
mod subject;
mod test;
mod update;
mod validate;
mod verify;

use clap::builder::styling::{AnsiColor, Color, Effects, RgbColor, Style, Styles};
use clap::{ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};
use clap_complete::CompleteEnv;
use std::io::IsTerminal;

use config::load_config;

pub use agent_args::AgentArgs;
pub use extension::{CliExtension, CliOptions, ConfigArg, ExtensionContext};

fn styles() -> Styles {
    let blue = Some(Color::Rgb(RgbColor(127, 255, 212)));
    let gray = Some(Color::Rgb(RgbColor(191, 189, 182)));
    let dim = Some(Color::Rgb(RgbColor(108, 118, 128)));
    Styles::styled()
        .header(Style::new().fg_color(blue))
        .usage(Style::new().fg_color(blue))
        .literal(Style::new().fg_color(gray))
        .placeholder(Style::new().fg_color(dim))
        .error(AnsiColor::Red.on_default() | Effects::BOLD)
        .valid(Style::new().fg_color(blue))
        .invalid(AnsiColor::Yellow.on_default())
}

#[derive(Debug, Parser)]
#[command(
    name = "agc",
    version = env!("CARGO_PKG_VERSION"),
    about = "Write a test suite for an AI agent, run it, and export evidence someone else can verify.",
    styles = styles(),
)]
pub struct CommandLine<C: Subcommand> {
    #[command(flatten)]
    globals: GlobalArgs,
    #[command(subcommand)]
    command: C,
}

pub type Cli = CommandLine<StockCommand>;

/// Flags that apply to every command.
#[derive(Debug, clap::Args)]
struct GlobalArgs {
    #[arg(long, global = true, help = "Disable color output")]
    no_color: bool,
    #[arg(
        short = 'q',
        long,
        global = true,
        help = "Suppress non-essential output"
    )]
    quiet: bool,
    #[arg(short = 'v', long, action = ArgAction::Count, global = true, help = "Increase output verbosity")]
    verbose: u8,
    /// Emit structured JSON to stdout (auto-enabled when stdout is not a TTY).
    #[arg(long, global = true, help = "Emit structured JSON output")]
    json: bool,
    /// Allow API requests without post-quantum key exchange (also AGC_ALLOW_CLASSICAL_TLS=1).
    #[arg(
        long,
        global = true,
        help = "Allow API requests over TLS without post-quantum key exchange"
    )]
    allow_classical_tls: bool,
}

/// Options propagated from [`Cli`] into subcommands.
pub struct GlobalOptions {
    pub quiet: bool,
    pub verbose: u8,
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum StockCommand {
    #[command(flatten)]
    Builtin(Box<Command>),
    /// Check for a newer release and install it
    Update(update::UpdateArgs),
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check that suite files are well formed, without running anything
    Validate(validate::ValidateArgs),
    /// Run a suite offline against recorded mock responses (no API keys)
    Test(test::TestArgs),
    /// Run a suite against a live model or your own agent, and score the results
    Eval(eval::EvalArgs),
    /// Collect results from an async batch eval at half the live price
    Batch(batch_cmd::BatchArgs),
    /// List past runs or show one in detail
    Report(report::ReportArgs),
    /// Browse run history and trends in a local web UI
    #[cfg(feature = "dashboard")]
    Dashboard(dashboard::DashboardArgs),
    /// Pack a suite into a versioned archive, or check an archive's hashes
    Bundle(bundle::BundleArgs),
    /// Save passing outputs from a run as golden files for future comparison
    Promote(promote::PromoteArgs),
    /// Package runs as an evidence archive someone else can verify
    Export(export::ExportArgs),
    /// Check an evidence archive's hashes and signature
    Verify(verify::VerifyArgs),
    /// Print a shell completion script
    Completions(completions::CompletionsArgs),
    /// Diagnose environment, config and suite problems
    Doctor(doctor::DoctorArgs),
    /// Measure injection resistance, drift, coverage and score calibration across runs
    Metrics(metrics::MetricsArgs),
    /// Map run results to framework controls and list the gaps
    Compliance(compliance::ComplianceArgs),
    /// Record or check what the agent under test is, and what the suite covers
    Scope(scope::ScopeArgs),
    /// Fail CI when a run is worse than a saved baseline
    Compare(compare::CompareArgs),
}

fn cli_command(options: &CliOptions, stock: bool) -> clap::error::Result<clap::Command> {
    let mut cmd = if stock {
        Cli::command()
    } else {
        CommandLine::<Command>::command()
    };
    if let Some(suffix) = &options.version_suffix {
        cmd = cmd.version(format!("{} ({suffix})", env!("CARGO_PKG_VERSION")));
    }
    let mut groups = help_groups(&cmd);
    let mut registered = std::collections::HashSet::from(["help".to_owned()]);
    for sub in cmd.get_subcommands() {
        registered.extend(
            std::iter::once(sub.get_name())
                .chain(sub.get_all_aliases())
                .map(str::to_owned),
        );
    }
    for extension in &options.extensions {
        let sub = extension.command();
        for name in std::iter::once(sub.get_name()).chain(sub.get_all_aliases()) {
            if !registered.insert(name.to_owned()) {
                return Err(cmd.error(
                    clap::error::ErrorKind::ArgumentConflict,
                    format!("extension command name or alias '{name}' is already registered"),
                ));
            }
        }
        let group = extension.help_group();
        let name = sub.get_name().to_owned();
        match groups.iter_mut().find(|(existing, _)| existing == group) {
            Some((_, names)) => names.push(name),
            None => groups.push((group.to_owned(), vec![name])),
        }
        cmd = cmd.subcommand(sub);
    }
    let template = help_template(&cmd, &groups);
    Ok(cmd.help_template(template))
}

fn help_groups(cmd: &clap::Command) -> Vec<(String, Vec<String>)> {
    HELP_GROUPS
        .iter()
        .map(|(group, names)| {
            (
                (*group).to_owned(),
                names
                    .iter()
                    .filter(|name| cmd.find_subcommand(**name).is_some())
                    .map(|name| (*name).to_owned())
                    .collect(),
            )
        })
        .collect()
}

/// Top-level command groups, in the order they appear in `agc --help`.
///
/// Each command's description comes from its own clap `about`, so help can't drift from the
/// real command set. `every_command_is_in_exactly_one_help_group` fails when a command is
/// added without a group.
const HELP_GROUPS: &[(&str, &[&str])] = &[
    ("Write a suite", &["validate", "scope"]),
    ("Run it", &["test", "eval", "batch"]),
    ("Results", &["report", "compare", "metrics", "dashboard"]),
    ("Evidence", &["export", "verify", "compliance"]),
    (
        "Maintenance",
        &["bundle", "promote", "doctor", "completions", "update"],
    ),
];

fn help_template(cmd: &clap::Command, groups: &[(String, Vec<String>)]) -> String {
    let colors = console::colors_enabled();
    let heading = |s: &str| -> String {
        if colors {
            format!("\x1b[38;2;127;255;212m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    };
    let name = |s: &str| -> String {
        if colors {
            format!("\x1b[38;2;191;189;182m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    };

    let width = cmd
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set())
        .map(|sub| sub.get_name().len())
        .max()
        .unwrap_or(0)
        .max("help".len());

    let mut out = String::from("{about}\n\nUsage: agc [OPTIONS] <COMMAND>\n");
    for (group, names) in groups {
        let mut lines = String::new();
        for sub_name in names {
            let Some(sub) = cmd.find_subcommand(sub_name) else {
                continue; // feature-gated out of this build
            };
            if sub.is_hide_set() {
                continue;
            }
            let about = sub.get_about().map(|a| a.to_string()).unwrap_or_default();
            let about = about.lines().next().unwrap_or("").to_owned();
            let pad = " ".repeat(width.saturating_sub(sub_name.len()));
            lines.push_str(&format!("  {}{pad}  {about}\n", name(sub_name)));
        }
        if !lines.is_empty() {
            out.push_str(&format!("\n{}:\n{lines}", heading(group)));
        }
    }
    let pad = " ".repeat(width - "help".len());
    out.push_str(&format!(
        "\n  {}{pad}  Print this message or the help of a subcommand\n",
        name("help")
    ));
    out.push_str(&format!("\n{}:\n{{options}}\n", heading("Options")));
    out.push_str("\nRun `agc <COMMAND> --help` for a command's flags and examples.\n");
    // Escape braces in generated text so clap doesn't read them as template tags.
    out
}

/// Parse [`std::env::args`], run the selected subcommand, and return a **process exit code**
/// (`0` = success; non-zero for validation, config, or runtime failures).
pub fn run() -> i32 {
    run_process(CliOptions::default(), true)
}

/// [`run`] with extra commands and options, for programs that build their own `agc`.
pub fn run_with(options: CliOptions) -> i32 {
    run_process(options, false)
}

fn diagnostic(error: clap::Error) -> i32 {
    let _ = error.print();
    error.exit_code()
}

fn run_process(options: CliOptions, stock: bool) -> i32 {
    let cmd = match cli_command(&options, stock) {
        Ok(cmd) => cmd,
        Err(err) => return diagnostic(err),
    };
    CompleteEnv::with_factory(|| cmd.clone()).complete();
    dispatch(options, cmd, std::env::args_os().collect())
}

/// [`run_with`] on the given arguments instead of the process's. The first item is the
/// program name. Shell completion requests are not handled here.
pub fn run_with_args<I, T>(options: CliOptions, args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
    match cli_command(&options, false) {
        Ok(cmd) => dispatch(options, cmd, args),
        Err(err) => diagnostic(err),
    }
}

fn dispatch(options: CliOptions, mut cmd: clap::Command, argv: Vec<std::ffi::OsString>) -> i32 {
    let stdout_is_tty = std::io::stdout().is_terminal();
    if !stdout_is_tty && argv.len() == 1 {
        let _ = cmd.print_help();
        return exit_codes::ExitCode::Ok.as_i32();
    }

    let matches = match cmd.try_get_matches_from(&argv) {
        Ok(m) => m,
        Err(e) => return diagnostic(e),
    };
    let global_args = match GlobalArgs::from_arg_matches(&matches) {
        Ok(args) => args,
        Err(e) => return diagnostic(e),
    };
    let extension = matches.subcommand_name().and_then(|name| {
        options
            .extensions
            .iter()
            .find(|extension| extension.command().get_name() == name)
    });

    let json_mode = global_args.json || !stdout_is_tty;
    crate::core::tls::set_allow_classical(global_args.allow_classical_tls);

    let config_path = extension::config_path(&matches);
    let mut config = match load_config(config_path.as_deref()) {
        Ok(config) => config,
        Err(err) => {
            if json_mode {
                output::JsonOutput::err(
                    "config",
                    output::JsonError::new("config_error", err.to_string()),
                )
                .print();
            } else {
                eprintln!("error: {err}");
            }
            return exit_codes::ExitCode::ConfigError.as_i32();
        }
    };

    let local_profile = match local_config::LocalProfile::try_load() {
        Ok(profile) => profile,
        Err(err) => {
            if json_mode {
                output::JsonOutput::err("config", output::JsonError::new("config_error", err))
                    .print();
            } else {
                eprintln!("error: {err}");
            }
            return exit_codes::ExitCode::ConfigError.as_i32();
        }
    };
    local_profile.apply_to(&mut config);

    let history_db = config
        .report
        .history_db
        .as_deref()
        .map(config::expand_tilde);
    crate::reporters::HISTORY_DB.sync_scope(history_db, || {
        if json_mode {
            console::set_colors_enabled(false);
        } else {
            apply_color_settings(&config, global_args.no_color);
        }
        let globals = GlobalOptions {
            quiet: global_args.quiet,
            verbose: global_args.verbose,
            json: json_mode,
        };
        if let Some(extension) = extension {
            let (_, sub_matches) = matches.subcommand().expect("extension subcommand matched");
            let context = ExtensionContext {
                config: &config,
                globals: &globals,
            };
            return extension.run(sub_matches, &context);
        }
        let command = match StockCommand::from_arg_matches(&matches) {
            Ok(StockCommand::Builtin(command)) => *command,
            Ok(StockCommand::Update(args)) => return update::run_update(args),
            Err(e) => return diagnostic(e),
        };
        match command {
            Command::Validate(args) => validate::run_validate(args, &config, &globals),
            Command::Test(args) => test::run_test(args, &config, &globals),
            Command::Eval(args) => eval::run_eval_command(args, &config, &globals, &argv),
            Command::Batch(args) => batch_cmd::run_batch_command(args, &config, &globals),
            Command::Report(args) => report::run_report(args, &config, &globals),
            #[cfg(feature = "dashboard")]
            Command::Dashboard(args) => dashboard::run_dashboard(args, &globals),
            Command::Bundle(args) => bundle::run_bundle(args, &globals),
            Command::Promote(args) => promote::run_promote(args, &globals),
            Command::Export(args) => export::run_export(args, &globals),
            Command::Verify(args) => verify::run_verify(args, &globals),
            Command::Completions(args) => completions::run_completions(args),
            Command::Doctor(args) => doctor::run_doctor(args, &config),
            Command::Metrics(args) => metrics::run_metrics(args, &globals),
            Command::Compliance(args) => compliance::run_compliance(args, &globals, &config),
            Command::Scope(args) => scope::run_scope(args, &globals),
            Command::Compare(args) => compare::run_compare(args, &globals),
        }
    })
}

fn apply_color_settings(config: &config::ResolvedConfig, no_color: bool) {
    if no_color {
        console::set_colors_enabled(false);
        return;
    }
    match config.output.color.as_str() {
        "always" => console::set_colors_enabled(true),
        "never" => console::set_colors_enabled(false),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Args as _;

    #[test]
    fn every_command_is_in_exactly_one_help_group() {
        let cmd = Cli::command();
        for sub in cmd.get_subcommands() {
            if sub.is_hide_set() || sub.get_name() == "help" {
                continue;
            }
            let hits = HELP_GROUPS
                .iter()
                .filter(|(_, names)| names.contains(&sub.get_name()))
                .count();
            assert_eq!(
                hits,
                1,
                "`{}` must be in exactly one HELP_GROUPS entry",
                sub.get_name()
            );
        }
    }

    #[test]
    fn help_lists_each_visible_command_with_its_about() {
        let cmd = Cli::command();
        let template = help_template(&cmd, &help_groups(&cmd));
        for sub in cmd.get_subcommands().filter(|s| !s.is_hide_set()) {
            if sub.get_name() == "help" {
                continue;
            }
            assert!(
                template.contains(sub.get_name()),
                "{} missing",
                sub.get_name()
            );
        }
        assert!(!template.contains("optimize"));
        assert!(!template.contains("carousel"));
    }

    struct Dummy {
        name: &'static str,
        group: &'static str,
    }

    impl CliExtension for Dummy {
        fn command(&self) -> clap::Command {
            ConfigArg::augment_args(clap::Command::new(self.name).about("Dummy extension command"))
        }
        fn help_group(&self) -> &'static str {
            self.group
        }
        fn run(&self, _: &clap::ArgMatches, _: &ExtensionContext<'_>) -> i32 {
            0
        }
    }

    fn options() -> CliOptions {
        CliOptions::new()
            .extension(Dummy {
                name: "probe",
                group: "Run it",
            })
            .extension(Dummy {
                name: "explore-demo",
                group: "Extras",
            })
            .version_suffix("extra 1.0")
    }

    #[test]
    fn extensions_are_listed_in_their_help_groups() {
        console::set_colors_enabled(false);
        let help = cli_command(&options(), false)
            .unwrap()
            .render_help()
            .to_string();
        let run_it = help.find("Run it:").expect("Run it group");
        let results = help.find("Results:").expect("Results group");
        let probe = help.find("  probe ").expect("probe listed");
        assert!(run_it < probe && probe < results, "{help}");
        let extras = help.find("Extras:").expect("new group");
        let maintenance = help.find("Maintenance:").expect("Maintenance group");
        assert!(
            maintenance < extras,
            "new groups follow the built-in ones: {help}"
        );
        assert!(
            help.contains("explore-demo  Dummy extension command"),
            "{help}"
        );
    }

    #[test]
    fn embedded_command_tree_excludes_stock_updater_and_rejects_collisions() {
        assert!(cli_command(&options(), false)
            .unwrap()
            .find_subcommand("update")
            .is_none());
        let colliding = options().extension(Dummy {
            name: "eval",
            group: "Extras",
        });
        assert!(cli_command(&colliding, false)
            .unwrap_err()
            .to_string()
            .contains("already registered"));
    }

    #[cfg(not(feature = "dashboard"))]
    #[test]
    fn dashboard_extension_only_appears_in_its_own_group() {
        let options = options().extension(Dummy {
            name: "dashboard",
            group: "Extras",
        });
        let help = cli_command(&options, false)
            .unwrap()
            .render_help()
            .to_string();
        assert_eq!(help.matches("dashboard").count(), 1);
        assert!(help.split_once("Extras:").unwrap().1.contains("dashboard"));
    }

    #[test]
    fn version_suffix_is_shown() {
        let version = cli_command(&options(), false)
            .unwrap()
            .render_version()
            .to_string();
        assert_eq!(
            version.trim(),
            format!("agc {} (extra 1.0)", env!("CARGO_PKG_VERSION"))
        );
        let plain = cli_command(&CliOptions::default(), true)
            .unwrap()
            .render_version()
            .to_string();
        assert_eq!(plain.trim(), format!("agc {}", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn config_path_is_found_by_id_in_any_command() {
        let find = |args: &[&str]| {
            let matches = cli_command(&options(), false)
                .unwrap()
                .get_matches_from(args);
            extension::config_path(&matches)
        };
        let path = |p: &str| Some(std::path::PathBuf::from(p));
        assert_eq!(
            find(&["agc", "validate", "x.yaml", "--config", "a.toml"]),
            path("a.toml")
        );
        assert_eq!(
            find(&["agc", "eval", "x.yaml", "--config", "b.toml"]),
            path("b.toml")
        );
        assert_eq!(
            find(&["agc", "promote", "r1", "--config", "c.toml"]),
            path("c.toml")
        );
        assert_eq!(
            find(&["agc", "batch", "fetch", "id", "--config", "d.toml"]),
            path("d.toml")
        );
        assert_eq!(
            find(&["agc", "probe", "--config", "e.toml"]),
            path("e.toml")
        );
        assert_eq!(find(&["agc", "verify", "x.tar.gz"]), None);
    }
}
