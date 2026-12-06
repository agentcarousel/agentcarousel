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

use config::{apply_history_db_env, load_config};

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
pub struct Cli {
    #[command(flatten)]
    globals: GlobalArgs,
    #[command(subcommand)]
    command: Command,
}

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
enum Command {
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
    /// Check for a newer release and install it
    Update(update::UpdateArgs),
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

fn cli_command(options: &CliOptions) -> clap::Command {
    let mut cmd = Cli::command();
    if let Some(suffix) = &options.version_suffix {
        cmd = cmd.version(format!("{} ({suffix})", env!("CARGO_PKG_VERSION")));
    }
    for extension in &options.extensions {
        cmd = cmd.subcommand(extension.command());
    }
    let template = help_template(&cmd, &help_groups(options));
    cmd.help_template(template)
}

/// [`HELP_GROUPS`] plus each extension's command, in its own group or a built-in one.
fn help_groups(options: &CliOptions) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = HELP_GROUPS
        .iter()
        .map(|(group, names)| {
            (
                (*group).to_owned(),
                names.iter().map(|name| (*name).to_owned()).collect(),
            )
        })
        .collect();
    for extension in &options.extensions {
        let name = extension.command().get_name().to_owned();
        let group = extension.help_group();
        match groups.iter_mut().find(|(existing, _)| existing == group) {
            Some((_, names)) => names.push(name),
            None => groups.push((group.to_owned(), vec![name])),
        }
    }
    groups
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
    run_with(CliOptions::default())
}

/// [`run`] with extra commands and options, for programs that build their own `agc`.
pub fn run_with(options: CliOptions) -> i32 {
    CompleteEnv::with_factory(|| cli_command(&options)).complete();
    run_with_args(options, std::env::args_os())
}

/// [`run_with`] on the given arguments instead of the process's. The first item is the
/// program name. Shell completion requests are not handled here.
pub fn run_with_args<I, T>(options: CliOptions, args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
    let stdout_is_tty = std::io::stdout().is_terminal();
    if !stdout_is_tty && args.len() == 1 {
        let _ = cli_command(&options).print_help();
        return exit_codes::ExitCode::Ok.as_i32();
    }

    let matches = cli_command(&options).get_matches_from(args);
    let global_args = GlobalArgs::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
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

    apply_history_db_env(&config);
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
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    match cli.command {
        Command::Validate(args) => validate::run_validate(args, &config, &globals),
        Command::Test(args) => test::run_test(args, &config, &globals),
        Command::Eval(args) => eval::run_eval_command(args, &config, &globals),
        Command::Batch(args) => batch_cmd::run_batch_command(args, &config, &globals),
        Command::Report(args) => report::run_report(args, &config, &globals),
        #[cfg(feature = "dashboard")]
        Command::Dashboard(args) => dashboard::run_dashboard(args, &globals),
        Command::Bundle(args) => bundle::run_bundle(args, &globals),
        Command::Promote(args) => promote::run_promote(args, &globals),
        Command::Export(args) => export::run_export(args, &globals),
        Command::Verify(args) => verify::run_verify(args, &globals),
        Command::Completions(args) => completions::run_completions(args),
        Command::Update(args) => update::run_update(args),
        Command::Doctor(args) => doctor::run_doctor(args, &config),
        Command::Metrics(args) => metrics::run_metrics(args, &globals),
        Command::Compliance(args) => compliance::run_compliance(args, &globals, &config),
        Command::Scope(args) => scope::run_scope(args, &globals),
        Command::Compare(args) => compare::run_compare(args, &globals),
    }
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
        let template = help_template(&cmd, &help_groups(&CliOptions::default()));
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
        let help = cli_command(&options()).render_help().to_string();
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
    fn every_extension_command_is_in_exactly_one_help_group() {
        let options = options();
        let groups = help_groups(&options);
        for extension in &options.extensions {
            let name = extension.command().get_name().to_owned();
            let hits = groups
                .iter()
                .filter(|(_, names)| names.contains(&name))
                .count();
            assert_eq!(hits, 1, "{name}");
        }
    }

    #[test]
    fn version_suffix_is_shown() {
        let version = cli_command(&options()).render_version().to_string();
        assert_eq!(
            version.trim(),
            format!("agc {} (extra 1.0)", env!("CARGO_PKG_VERSION"))
        );
        let plain = cli_command(&CliOptions::default())
            .render_version()
            .to_string();
        assert_eq!(plain.trim(), format!("agc {}", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn config_path_is_found_by_id_in_any_command() {
        let find = |args: &[&str]| {
            let matches = cli_command(&options()).get_matches_from(args);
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
