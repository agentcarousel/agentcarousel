use clap::Parser;
use std::path::PathBuf;

use crate::reporters::dashboard::serve_with_threshold;

use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;

#[derive(Debug, Parser)]
#[command(
    after_help = "Exit Codes\n  0  server exited cleanly\n  4  runtime error (port in use, IO error)\n\nNote: release binaries (install.agentcarousel.com, GitHub releases, Homebrew) do not include the dashboard.\n  Build it from source: cargo install agentcarousel --features dashboard"
)]
pub struct DashboardArgs {
    /// Port to listen on.
    #[arg(long, default_value_t = 7421)]
    port: u16,

    /// Path to a custom history database (overrides AGENTCAROUSEL_HISTORY_DB).
    #[arg(long, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Serve HTML/CSS/JS from disk instead of embedded bytes (for development).
    #[arg(long, hide = true)]
    dev: bool,
}

pub fn run_dashboard(args: DashboardArgs, globals: &GlobalOptions, threshold: f64) -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            if globals.json {
                JsonOutput::err("dashboard", JsonError::new("runtime_error", e.to_string()))
                    .print();
            } else {
                eprintln!("error: failed to start runtime: {e}");
            }
            return ExitCode::RuntimeError.as_i32();
        }
    };

    let port = args.port;
    let dev = args.dev;

    if let Err(e) = runtime.block_on(serve_with_threshold(port, args.db, dev, threshold)) {
        return super::output::failure(
            globals.json,
            "dashboard",
            ExitCode::RuntimeError,
            e.to_string(),
        );
    }
    if globals.json {
        JsonOutput::ok("dashboard", serde_json::json!({"status":"stopped"})).print();
    }
    ExitCode::Ok.as_i32()
}
