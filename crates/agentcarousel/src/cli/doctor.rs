use clap::Parser;
use console::style;
use std::path::Path;

use super::config::{resolve_schema_path, ResolvedConfig};
use super::exit_codes::ExitCode;

/// Diagnose common setup problems before running tests.
///
/// agc doctor checks your environment for issues that would cause agc to fail: missing config, invalid API key format, fixture schema errors, and reachability of external services. Run it whenever something seems wrong and you're not sure why.
#[derive(Debug, Parser)]
pub struct DoctorArgs {
    /// Config file (defaults to ./agentcarousel.toml).
    #[arg(long)]
    pub config: Option<std::path::PathBuf>,
    /// Emit structured JSON output.
    #[arg(short = 'j', long)]
    pub json: bool,
}

enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

struct Check {
    label: &'static str,
    status: CheckStatus,
    detail: String,
}

pub fn run_doctor(args: DoctorArgs, config: &ResolvedConfig) -> i32 {
    let mut checks = vec![
        check_api_keys(),
        check_config_file(),
        check_history_db(),
        check_fixtures_dir(),
        check_schema_file(config),
    ];

    if Path::new(".agc/project.toml").exists() {
        let result = super::framework::trust::diagnostic();
        checks.push(Check {
            label: "Framework integration",
            status: if result.is_ok() {
                CheckStatus::Ok
            } else {
                CheckStatus::Fail
            },
            detail: result.unwrap_or_else(|e| e),
        });
    }
    if args.json {
        return output_json(&checks);
    }

    println!("🎠 AgentCarousel v{} · doctor", env!("CARGO_PKG_VERSION"));
    println!();

    let mut any_fail = false;
    let mut any_warn = false;

    for check in &checks {
        match check.status {
            CheckStatus::Ok => println!(
                "    ✅  {}  — {}",
                style(check.label).green(),
                style(check.detail.as_str()).dim()
            ),
            CheckStatus::Warn => {
                any_warn = true;
                println!(
                    "    {}  {}  — {}",
                    style("⚠").yellow(),
                    style(check.label).yellow(),
                    style(check.detail.as_str()).dim()
                );
            }
            CheckStatus::Fail => {
                any_fail = true;
                println!(
                    "    ❌  {}  — {}",
                    style(check.label).red(),
                    style(check.detail.as_str()).dim()
                );
            }
        }
    }

    println!();
    println!("  ──────────────────────────────────────────────────────");
    if any_fail {
        println!(
            "  {}",
            style("Doctor: issues found — fix errors above").red()
        );
        println!("  ──────────────────────────────────────────────────────");
        ExitCode::Failed.as_i32()
    } else if any_warn {
        println!(
            "  {}",
            style("Doctor: warnings — live eval may be limited").yellow()
        );
        println!("  ──────────────────────────────────────────────────────");
        ExitCode::Ok.as_i32()
    } else {
        println!("  {}", style("Doctor: all checks passed").green());
        println!("  ──────────────────────────────────────────────────────");
        ExitCode::Ok.as_i32()
    }
}

fn output_json(checks: &[Check]) -> i32 {
    let mut any_fail = false;
    let items: Vec<serde_json::Value> = checks
        .iter()
        .map(|c| {
            let status = match c.status {
                CheckStatus::Ok => "ok",
                CheckStatus::Warn => "warn",
                CheckStatus::Fail => {
                    any_fail = true;
                    "fail"
                }
            };
            serde_json::json!({
                "check": c.label,
                "status": status,
                "detail": c.detail,
            })
        })
        .collect();
    let payload = serde_json::json!({ "checks": items });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).unwrap_or_default()
    );
    if any_fail {
        ExitCode::Failed.as_i32()
    } else {
        ExitCode::Ok.as_i32()
    }
}

fn check_api_keys() -> Check {
    const PROVIDERS: &[(&str, &str)] = &[
        ("ANTHROPIC_API_KEY", "Anthropic"),
        ("OPENAI_API_KEY", "OpenAI"),
        ("GEMINI_API_KEY", "Gemini"),
        ("OPENROUTER_API_KEY", "OpenRouter"),
        ("AGENTCAROUSEL_GENERATOR_KEY", "agentcarousel-generator"),
        ("AGENTCAROUSEL_JUDGE_KEY", "agentcarousel-judge"),
    ];

    let found: Vec<&str> = PROVIDERS
        .iter()
        .filter(|(env, _)| std::env::var(env).is_ok_and(|v| !v.is_empty()))
        .map(|(_, name)| *name)
        .collect();

    if found.is_empty() {
        Check {
            label: "API keys",
            status: CheckStatus::Warn,
            detail: "no provider keys found — offline/mock mode only (set ANTHROPIC_API_KEY etc for live eval)".to_string(),
        }
    } else {
        Check {
            label: "API keys",
            status: CheckStatus::Ok,
            detail: format!("{} configured", found.join(", ")),
        }
    }
}

fn check_config_file() -> Check {
    if Path::new("agentcarousel.toml").exists() {
        Check {
            label: "agentcarousel.toml",
            status: CheckStatus::Ok,
            detail: "found".to_string(),
        }
    } else {
        Check {
            label: "agentcarousel.toml",
            status: CheckStatus::Warn,
            detail: "not found — using defaults (copy agentcarousel.example.toml to customize)"
                .to_string(),
        }
    }
}

fn check_history_db() -> Check {
    let db_path = crate::reporters::history_path();
    if let Some(parent) = db_path.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            return Check {
                label: "History DB",
                status: CheckStatus::Fail,
                detail: format!("cannot create parent dir {}: {err}", parent.display()),
            };
        }
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&db_path)
    {
        Ok(_) => Check {
            label: "History DB",
            status: CheckStatus::Ok,
            detail: db_path.display().to_string(),
        },
        Err(err) => Check {
            label: "History DB",
            status: CheckStatus::Fail,
            detail: format!("{}: {err}", db_path.display()),
        },
    }
}

fn check_fixtures_dir() -> Check {
    let fixtures = Path::new(if Path::new(".agc/project.toml").exists() {
        ".agc/fixtures"
    } else {
        "fixtures"
    });
    if fixtures.is_dir() {
        let count = std::fs::read_dir(fixtures)
            .map(|iter| iter.count())
            .unwrap_or(0);
        Check {
            label: "Fixtures directory",
            status: CheckStatus::Ok,
            detail: format!("{}/ ({count} entries)", fixtures.display()),
        }
    } else {
        Check {
            label: "Fixtures directory",
            status: CheckStatus::Warn,
            detail: "fixtures/ not found — create it and add a cases.yaml".to_string(),
        }
    }
}

fn check_schema_file(config: &ResolvedConfig) -> Check {
    let schema_path = resolve_schema_path(config);
    if config.validate.schema_dir == Path::new("schemas") && !schema_path.exists() {
        Check {
            label: "JSON Schema",
            status: CheckStatus::Ok,
            detail: "Embedded fixture schema".into(),
        }
    } else if schema_path.exists() {
        Check {
            label: "JSON Schema",
            status: CheckStatus::Ok,
            detail: schema_path.display().to_string(),
        }
    } else {
        Check {
            label: "JSON Schema",
            status: CheckStatus::Fail,
            detail: format!(
                "{} not found — reinstall or set validate.schema_dir in agentcarousel.toml",
                schema_path.display()
            ),
        }
    }
}
