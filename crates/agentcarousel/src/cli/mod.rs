mod assurance;
pub mod authoring;
mod batch_cmd;
pub(crate) mod browse;
mod bundle;
mod carousel;
pub(crate) mod compare;
mod completions;
pub mod compliance;
pub mod compliance_mappings;
pub(crate) mod config;
mod crosswalk;
#[cfg(feature = "dashboard")]
mod dashboard;
pub mod developer;
mod doctor;
mod eval;
mod exit_codes;
mod export;
pub(crate) use export::redact_prompt_material as archive_projection;
mod findings;
mod fixture_utils;
mod framework;
mod help;
pub(crate) mod inventory;
mod local_config;
mod metrics;
mod minisign;
mod output;
pub(crate) mod planning;
mod profile;
mod project;
mod promote;
mod report;
pub(crate) mod results;
mod reviewer_mappings;
mod robots;
mod safe_extract;
mod scope;
mod severity;
mod subject;
mod update;
mod validate;
mod verify;
pub(crate) mod view;
pub(crate) mod workflow;

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};
use clap_complete::CompleteEnv;
use std::io::IsTerminal;

use config::load_config;

/// Help colors. Named ANSI colors only: the terminal's theme picks a shade that reads on its
/// own background. Fixed RGB values can't do that; the aquamarine used before measured
/// 1.22:1 against a white background, far below the 3:1 that text needs.
fn styles() -> Styles {
    let accent = AnsiColor::Cyan.on_default() | Effects::BOLD;
    Styles::styled()
        .header(accent)
        .usage(accent)
        .literal(Effects::BOLD.into())
        .placeholder(Effects::ITALIC.into())
        .error(AnsiColor::Red.on_default() | Effects::BOLD)
        .valid(AnsiColor::Cyan.on_default())
        .invalid(AnsiColor::Yellow.on_default())
}

#[derive(Debug, Parser)]
#[command(
    name = "agc",
    disable_help_subcommand = true,
    version = env!("CARGO_PKG_VERSION"),
    about = "Test AI agents, compare runs, and export verifiable evidence.",
    styles = styles(),
)]
pub struct Cli {
    #[arg(long, global = true, help = "Disable color output")]
    no_color: bool,
    #[arg(
        short = 'q',
        long,
        global = true,
        help = "Suppress non-essential output"
    )]
    quiet: bool,
    #[arg(short = 'v', long, action = ArgAction::Count, global = true, help = "Show details, including Ollama prompts and replies during carousel runs")]
    verbose: u8,
    /// Emit structured JSON to stdout (auto-enabled when stdout is not a TTY).
    #[arg(long, global = true, help = "Emit structured JSON output")]
    json: bool,
    /// Allow API requests without post-quantum key exchange (also AGC_ALLOW_CLASSICAL_TLS=1).
    #[arg(
        long,
        global = true,
        help = "Allow TLS without post-quantum key exchange"
    )]
    allow_classical_tls: bool,
    #[command(subcommand)]
    command: Command,
}

/// Options propagated from [`Cli`] into subcommands.
pub struct GlobalOptions {
    pub quiet: bool,
    pub verbose: u8,
    pub json: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show help for a command or list advanced commands
    Help {
        #[arg(add=clap_complete::ArgValueCandidates::new(help::topics))]
        path: Vec<String>,
    },
    /// Inspect commands and saved results for coding agents
    Robots(robots::Args),
    /// Choose your model and server
    Config(profile::Args),
    /// Set up tests for a skill or agent without changing application files
    Init(framework::InitArgs),
    /// Propose behavioral tests using a selected model
    Discover(framework::discover::DiscoverArgs),
    /// Review proposed tests and accept them into the suite
    Review(framework::review::ReviewArgs),
    /// Run your tests and see where behavior changes.
    #[command(visible_alias = "run")]
    Carousel(Box<workflow::Args>),
    /// List skills and agents without changing files
    Scan(framework::ScanArgs),
    /// Inspect, authorize or revoke local application execution
    Trust(framework::trust::TrustArgs),
    /// Check suite files without running any tests
    Validate(validate::ValidateArgs),
    /// Check a batch job or collect its results
    Batch(batch_cmd::BatchArgs),
    /// Browse saved runs, newest first
    History {
        /// Use this configuration for SQLite history
        #[arg(long, conflicts_with = "project")]
        config: Option<std::path::PathBuf>,
        /// Read a directory project's local history instead of SQLite
        #[arg(long)]
        project: Option<std::path::PathBuf>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Inspect a run or an exact test ID in the latest run
    Show {
        reference: String,
        /// Scope the test to this exact run ID
        #[arg(long)]
        run: Option<String>,
        /// Use this configuration for SQLite history
        #[arg(long, conflicts_with = "project")]
        config: Option<std::path::PathBuf>,
        /// Read a directory project's local history instead of SQLite
        #[arg(long)]
        project: Option<std::path::PathBuf>,
    },
    /// List past runs or show one in detail
    Report(report::ReportArgs),
    /// Browse run history and trends in a local web UI
    #[cfg(feature = "dashboard")]
    Dashboard(dashboard::DashboardArgs),
    /// Pack a versioned suite or check its hashes
    Bundle(bundle::BundleArgs),
    /// Save passing outputs as golden files for future comparisons
    Promote(promote::PromoteArgs),
    /// Package runs as an evidence archive someone else can verify
    Export(export::ExportArgs),
    /// Verify an archive or a directory workflow record offline
    Verify(verify::VerifyArgs),
    /// Print a shell completion script
    Completions(completions::CompletionsArgs),
    /// Check for a newer release and install it
    Update(update::UpdateArgs),
    /// Diagnose environment, config and suite problems
    Doctor(doctor::DoctorArgs),
    /// Measure drift, coverage, injection resistance, and calibration
    Metrics(metrics::MetricsArgs),
    /// Map run results to framework controls and list the gaps
    Compliance(compliance::ComplianceArgs),
    /// Define the agent and check suite coverage
    Scope(scope::ScopeArgs),
    /// Fail CI when a run is worse than a saved baseline
    Compare(compare::CompareArgs),
}

/// Parse [`std::env::args`], run the selected subcommand, and return a **process exit code**
/// (`0` = success; non-zero for validation, config, or runtime failures).
pub fn run() -> i32 {
    CompleteEnv::with_factory(help::navigation).complete();
    if let Some(code) = crate::runtime::project::run_project() {
        return code;
    }

    let stdout_is_tty = std::io::stdout().is_terminal();
    // Let clap validate global flags even when the command is omitted.
    let matches = Cli::command()
        .subcommand_required(false)
        .arg_required_else_help(false)
        .try_get_matches()
        .or_else(|err| match err.kind() {
            clap::error::ErrorKind::DisplayHelp
            | clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
                help::command().try_get_matches()
            }
            _ => Err(err),
        });
    let mut cli = match matches.and_then(|matches| {
        if matches.subcommand().is_none() {
            print_compact_help(matches.get_flag("json") || !stdout_is_tty);
            return Ok(None);
        }
        Cli::from_arg_matches(&matches).map(Some)
    }) {
        Ok(Some(cli)) => cli,
        Ok(None) => return 0,
        Err(error) => return parse_error(error, stdout_is_tty),
    };

    if let Command::Help { path } = cli.command {
        return help::topic(path, cli.json, stdout_is_tty);
    }
    // Repository inspection needs neither a configured project nor a model.
    if let Command::Robots(args) = cli.command {
        return robots::run(args);
    }

    let json_mode = cli.json || !stdout_is_tty;
    if cli.no_color || json_mode || std::env::var_os("NO_COLOR").is_some() {
        console::set_colors_enabled(false);
        console::set_colors_enabled_stderr(false);
    }
    if let Command::Verify(args) = &cli.command {
        if args.runtime {
            return crate::runtime::project::inspect_record(
                &args.evidence,
                args.sha256.as_deref(),
                false,
                json_mode,
            );
        }
    }
    if let Command::Carousel(a) = &mut cli.command {
        match a.route(json_mode, cli.no_color) {
            Ok(Some(code)) => return code,
            Ok(None) => (),
            Err(message) => return workflow::invalid(json_mode, &message),
        }
    }
    crate::core::tls::set_allow_classical(cli.allow_classical_tls);

    if let Err(e) = project::prepare(&mut cli.command) {
        return framework::finish(Err(e), json_mode);
    }
    if let Command::Config(a) = cli.command {
        return framework::finish(profile::configure(a, json_mode), json_mode);
    }
    let config_path: Option<&std::path::Path> = match &cli.command {
        Command::Validate(a) => a.config.as_deref(),
        Command::Carousel(a) => a.engine.config.as_deref(),
        Command::Batch(a) => {
            if let batch_cmd::BatchCommand::Fetch { config, .. } = &a.command {
                config.as_deref()
            } else {
                None
            }
        }
        Command::History { config, .. } | Command::Show { config, .. } => config.as_deref(),
        Command::Report(a) => a.config.as_deref(),
        Command::Bundle(a) => a.config.as_deref(),
        Command::Promote(a) => a.config.as_deref(),
        Command::Doctor(a) => a.config.as_deref(),
        _ => None,
    };

    let mut config = match load_config(config_path) {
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

    if json_mode {
        console::set_colors_enabled(false);
    } else {
        apply_color_settings(&config, cli.no_color);
    }
    let globals = GlobalOptions {
        quiet: cli.quiet,
        verbose: cli.verbose,
        json: json_mode,
    };
    let history_db = config
        .report
        .history_db
        .as_deref()
        .map(config::expand_tilde);
    if let Some(root) = std::env::var_os("AGENTCAROUSEL_PRIVATE_ROOT") {
        let expected = std::path::Path::new(&root).join("history.db");
        if history_db.as_ref().is_some_and(|path| path != &expected)
            || std::env::var_os("AGENTCAROUSEL_HISTORY_DB").as_deref() != Some(expected.as_os_str())
        {
            return workflow::invalid(
                json_mode,
                "History destination conflicts with private storage. Check project settings.",
            );
        }
    }
    crate::reporters::HISTORY_DB.sync_scope(history_db, || match cli.command {
        Command::Help { .. } | Command::Config(_) | Command::Robots(_) => unreachable!(),
        Command::Scan(a) => framework::finish(
            framework::inventory(a, json_mode, globals.verbose > 0),
            json_mode,
        ),
        Command::Carousel(a) => workflow::run(*a, &globals, &config),
        Command::Init(a) => framework::finish(
            framework::init(a, json_mode, globals.verbose > 0),
            json_mode,
        ),
        Command::Discover(a) => framework::discover::run(a, &globals),
        Command::Review(a) => framework::review::run(a, json_mode),
        Command::Trust(a) => framework::finish(framework::trust::run(a, json_mode), json_mode),
        Command::Validate(args) => validate::run_validate(args, &config, &globals),
        Command::Batch(args) => batch_cmd::run_batch_command(args, &config, &globals),
        Command::History {
            project,
            limit,
            config,
        } => browse::open(project.as_deref(), config.as_deref(), limit, None, &globals),
        Command::Show {
            config,
            project,
            reference,
            run,
        } => browse::open(
            project.as_deref(),
            config.as_deref(),
            1,
            Some((&reference, run.as_deref())),
            &globals,
        ),
        Command::Report(args) => report::run_report(args, &config, &globals),
        #[cfg(feature = "dashboard")]
        Command::Dashboard(args) => {
            dashboard::run_dashboard(args, &globals, config.report.regression_threshold)
        }
        Command::Bundle(args) => bundle::run_bundle(args, &globals),
        Command::Promote(args) => promote::run_promote(args, &globals),
        Command::Export(args) => export::run_export(args, &globals),
        Command::Verify(args) => verify::run_verify(args, &globals),
        Command::Completions(args) => completions::run_completions(args, cli.json),
        Command::Update(args) => update::run_update(args, json_mode),
        Command::Doctor(mut args) => {
            args.json |= json_mode;
            doctor::run_doctor(args, &config)
        }
        Command::Metrics(args) => metrics::run_metrics(args, &globals),
        Command::Compliance(args) => compliance::run_compliance(args, &globals, &config),
        Command::Scope(args) => scope::run_scope(args, &globals),
        Command::Compare(args) => {
            compare::run_compare(args, &globals, config.report.regression_threshold)
        }
    })
}

fn parse_error(error: clap::Error, stdout_is_tty: bool) -> i32 {
    use clap::error::ErrorKind;
    // No matches are available on parse failure. Ignore literal values after --.
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .take_while(|a| a != "--")
        .collect();
    let json = args.iter().any(|a| a == "--json");
    if args.iter().any(|a| a == "--no-color") || std::env::var_os("NO_COLOR").is_some() {
        console::set_colors_enabled_stderr(false);
    }
    if !matches!(
        error.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    ) {
        if let Some(i) = args
            .iter()
            .position(|a| a == "--runs" || a.to_string_lossy().starts_with("--runs="))
        {
            let n = args[i]
                .to_str()
                .and_then(|v| v.split_once('=').map(|x| x.1))
                .or_else(|| args.get(i + 1)?.to_str())
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|n| *n > 0)
                .unwrap_or(1);
            let hint = format!("Use agc run --repeat {n}");
            if json || !stdout_is_tty {
                output::JsonOutput::err(
                    "carousel",
                    output::JsonError::new("invalid_args", "Unknown option “--runs”")
                        .with_suggestions([hint]),
                )
                .print()
            } else {
                let ui = view::Layout::stderr();
                eprintln!(
                    "{}\n  {}",
                    ui.status(
                        view::Mark::Fail,
                        if ui.ascii {
                            "Unknown option \"--runs\""
                        } else {
                            "Unknown option “--runs”"
                        }
                    ),
                    ui.command(&hint)
                )
            }
            return 2;
        }
        if args.iter().any(|a| a == "--offline") {
            return workflow::invalid(
                json || !stdout_is_tty,
                "Check offline options. Use agc run --offline --example.",
            );
        }
    }
    let mut words = args
        .iter()
        .filter_map(|a| a.to_str())
        .filter(|a| !a.starts_with('-'))
        .peekable();
    let robot = words.peek() == Some(&"robots");
    match error.kind() {
        ErrorKind::DisplayVersion if json => println!(
            "{}",
            serde_json::json!({"version":env!("CARGO_PKG_VERSION")})
        ),
        ErrorKind::DisplayHelp if json => {
            println!("{}", serde_json::json!({"help":error.to_string()}))
        }
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = error.print();
        }
        _ if json || !stdout_is_tty || robot => {
            let message = if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
                "Missing required argument or subcommand".to_owned()
            } else {
                let rendered = error.to_string();
                rendered
                    .lines()
                    .take_while(|line| !line.trim().is_empty())
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim_start_matches("error: ")
                    .to_owned()
            };
            let mut tree = Cli::command();
            tree.build();
            let mut cmd = &tree;
            let mut hint = String::from("agc robots commands");
            for word in words {
                let Some(sub) = cmd.find_subcommand(word) else {
                    break;
                };
                hint.push(' ');
                hint.push_str(sub.get_name());
                cmd = sub;
            }
            if robot {
                println!("{}", output::legacy_error("invalid_args", &message, &hint));
            } else {
                // Piped callers may still read the diagnostic from stderr.
                if !json {
                    eprintln!("error: {message}");
                }
                output::JsonOutput::err(
                    "agc",
                    output::JsonError::new("invalid_args", message).with_suggestions([hint]),
                )
                .print();
            }
            return exit_codes::ExitCode::ValidationFailed.as_i32();
        }
        _ => {
            let _ = error.print();
        }
    }
    error.exit_code()
}

fn print_compact_help(json: bool) {
    let about = "Test AI agents and verify evidence.";
    let steps = ["agc init", "agc validate", "agc review", "agc carousel"];
    let next = framework::next_step(std::path::Path::new("."));
    if json {
        println!(
            "{}",
            serde_json::json!({
                "about": about,
                "workflow": steps, "next":next,
                "inspect": "agc robots commands [PATH...] --brief",
                "help": "agc --help",
                "json": "--json or pipe stdout",
            })
        );
    } else {
        println!(
            "agc · {about}\n\nNext  {next}\nTry  agc run --offline --example\n\nRun agc --help for commands or agc robots for JSON options."
        );
    }
}

fn apply_color_settings(config: &config::ResolvedConfig, no_color: bool) {
    if no_color || std::env::var_os("NO_COLOR").is_some() {
        console::set_colors_enabled(false);
        return;
    }
    let enabled = match config.output.color.as_str() {
        "always" => true,
        "never" => false,
        _ => return,
    };
    console::set_colors_enabled(enabled && std::io::stdout().is_terminal());
    console::set_colors_enabled_stderr(enabled && std::io::stderr().is_terminal());
}
