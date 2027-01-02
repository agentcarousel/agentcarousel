//! Inspection is offline. Only probe-ack executes an explicitly supplied agent.
use super::framework::checked_under;
use clap::Subcommand;
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::LazyLock,
};

mod results;

const MAP: &str = "docs/assurance-code-map.md";

#[derive(Debug, clap::Args)]
pub(super) struct Args {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Print the versioned domain contract or its offline conformance inputs
    Domain {
        /// Choose the rules, JSON Schema or synthetic trial examples
        #[arg(value_enum, default_value = "contract")]
        part: DomainPart,
    },
    /// Find mapped Rust symbols by name or path in the current checkout
    Lookup {
        /// Symbol, path substring or path.rs:symbol
        query: String,
        /// Include source for one unambiguous match
        #[arg(long)]
        show: bool,
        /// AgentCarousel repository root
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Check the assurance map against the source tree
    Map {
        /// Refresh line ranges in the map after validating every entry
        #[arg(long)]
        write: bool,
        /// AgentCarousel repository root
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// List subcommands and arguments without running them
    Commands {
        /// Command path, for example report show
        path: Vec<String>,
        /// Return only subcommands and a compact argument list
        #[arg(long)]
        brief: bool,
    },
    /// Check a directory workflow record and return its evaluation exit code
    Runtime {
        /// Portable JSON record from carousel --evidence
        file: PathBuf,
        /// Require this separately stored digest
        #[arg(long)]
        sha256: Option<String>,
    },
    /// Inspect a saved run, including passes that need review
    Results(results::Results),
    /// Run one acknowledgement experiment with a trusted stdio program
    ProbeAck {
        /// JSON experiment file (never supplies executable commands)
        plan: PathBuf,
        /// Executable and arguments after -- (inherits the environment)
        #[arg(last = true, required = true, num_args = 1..)]
        command: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum DomainPart {
    Contract,
    Schema,
    Examples,
}

struct Failure {
    status: i32,
    code: &'static str,
    message: String,
    hint: &'static str,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            status: 4,
            code: "map_error",
            message,
            hint: "Check --root and docs/assurance-code-map.md",
        }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

pub(super) fn run(args: Args) -> i32 {
    let probing = matches!(args.action, Some(Action::ProbeAck { .. }));
    let result = match args.action {
        None => Ok(json!({
            "usage": "agc robots COMMAND",
            "commands": "[PATH...] [--brief]",
            "lookup": "SYMBOL|PATH [--show]",
            "map": "[--write]",
            "results":"RUN [--review | --case ID]",
            "probe-ack":"PLAN -- CMD (1=violation)",
            "output": "JSON",
            "exit": {"0":"ok", "1":"not found", "2":"invalid args", "3":"inconclusive", "4":"read error"}
        })),
        Some(Action::Domain { part }) => {
            let document = match part {
                DomainPart::Contract => include_str!("../../schemas/domain/v1/contract.json"),
                DomainPart::Schema => include_str!("../../schemas/domain/v1/trial.schema.json"),
                DomainPart::Examples => include_str!("../../schemas/domain/v1/examples.json"),
            };
            Ok(serde_json::from_str(document).expect("embedded domain document"))
        }
        Some(Action::ProbeAck { plan, command }) => {
            let failure = |message: &str| Failure {
                status: 4,
                code: "probe_error",
                message: message.into(),
                hint: "Check the JSON plan and explicit program after --",
            };
            fs::read(plan)
                .map_err(|_| failure("Cannot read probe plan"))
                .and_then(|raw| crate::runner::probe_ack(&raw, &command).map_err(failure))
        }
        Some(Action::Runtime { file, sha256 }) => {
            return crate::runtime::project::inspect_record(&file, sha256.as_deref(), true, true);
        }
        Some(Action::Results(args)) => results::results(args),
        Some(Action::Commands { path, brief }) => commands(&path, brief),
        Some(Action::Lookup { root, query, show }) => inspect(&root, Some(&query), show, false),
        Some(Action::Map { root, write }) => inspect(&root, None, false, write),
    };
    match result {
        Ok(value) => {
            println!("{value}");
            if let Some(gate) = value.get("outcome_gate") {
                return match gate["status"].as_str() {
                    Some("met") => 0,
                    Some("violation") => 1,
                    _ => 3,
                };
            }
            if !probing {
                return 0;
            }
            match value["status"].as_str() {
                Some("violation") => 1,
                Some("inconclusive") => 3,
                _ => 0,
            }
        }
        Err(e) => {
            println!(
                "{}",
                super::output::legacy_error(e.code, &e.message, e.hint)
            );
            e.status
        }
    }
}

fn commands(path: &[String], brief: bool) -> Result<Value, Failure> {
    let mut tree = super::help::navigation();
    tree.build();
    let mut cmd = &tree;
    for part in path {
        cmd = cmd.find_subcommand(part).ok_or_else(|| Failure {
            status: 1,
            code: "not_found",
            message: format!("Unknown command path: {}", path.join(" ")),
            hint: "agc robots commands",
        })?;
    }
    let commands: Vec<_> = cmd.get_subcommands().map(|c| c.get_name()).collect();
    let args: Vec<_> = cmd
        .get_arguments()
        .filter(|a| !a.is_hide_set())
        .map(|a| {
            if brief {
                let mut arg = if let Some(long) = a.get_long() {
                    format!("--{long}")
                } else {
                    a.get_id().to_string()
                };
                if !a.is_positional() && a.get_action().takes_values() {
                    arg.push_str("=VALUE");
                }
                if a.is_required_set() {
                    arg.push('*');
                }
                return json!(arg);
            }
            let mut info = json!({
                "name": a.get_id().as_str(),
                "long": a.get_long(),
                "short": a.get_short(),
                "required": a.is_required_set(),
                "takes_value": a.get_action().takes_values(),
            });
            if cmd.get_name() == "carousel" {
                match a.get_long() {
                    Some("agent-cmd") => {
                        info["description"] = json!("Run a trusted local agc-agent/1 program over stdio. AGC needs no generator model. The program can use its own services.");
                        info["requires"] = json!({"offline":false,"approve-plan":"digest"});
                        info["related"] = json!(["mock-dir"]);
                    }
                    Some("mock-dir") => {
                        info["description"] = json!("Supply tool results for agent-cmd or agent-url, or recorded replies in mock mode.");
                    }
                    _ => {}
                }
            }
            let values = a.get_possible_values();
            let choices: Vec<_> = values
                .iter()
                .filter(|v| !v.is_hide_set())
                .map(|v| v.get_name())
                .collect();
            if !a.is_hide_possible_values_set() && !choices.is_empty() {
                info["choices"] = json!(choices);
            }
            info
        })
        .collect();
    Ok(
        json!({"path":path,"commands":commands,"aliases":cmd.get_visible_aliases().collect::<Vec<_>>(),"arguments":args}),
    )
}

fn unique(mut candidates: impl Iterator<Item = usize>, key: &str) -> Result<usize, String> {
    match (candidates.next(), candidates.next()) {
        (Some(i), None) => Ok(i),
        (None, _) => Err(format!("Missing source marker {key}")),
        _ => Err(format!("Ambiguous source marker {key}")),
    }
}

// The map targets unique, multiline rustfmt functions. A section uses two
// markers within its function, including the first and excluding the last.
fn bounds(lines: &[&str], name: &str) -> Result<(usize, usize), String> {
    let function = name.split('.').next().unwrap();
    static SIGNATURE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^ *(?:pub(?:\([^)]*\))? )?(?:async )?fn ([a-zA-Z0-9_]+)\b").unwrap()
    });
    let start = unique(
        lines.iter().enumerate().filter_map(|(i, line)| {
            let captures = SIGNATURE.captures(line)?;
            (&captures[1] == function).then_some(i)
        }),
        name,
    )?;
    if lines[start].trim_end().ends_with('}') {
        return Err(format!("Expected a multi-line definition for {name}"));
    }
    let indent = lines[start].len() - lines[start].trim_start().len();
    let closing = format!("{}}}", &lines[start][..indent]);
    let end = (start + 1..lines.len())
        .find(|&i| lines[i] == closing)
        .ok_or_else(|| format!("Missing closing brace for {name}"))?;
    let (first, after) = match name {
        "discover.binding" => (
            "let binding = reader::hash(",
            "if let Some(reg) = &mut register",
        ),
        "discover.approval" => ("let stage = if reading", "let key = if provider =="),
        "execute.baseline" => (
            "let marker = Path::new(ROOT)",
            "let internal = super::GlobalOptions",
        ),
        _ if name.contains('.') => return Err(format!("Unknown section {name}")),
        _ => return Ok((start, end)),
    };
    let marker = |prefix: &str| {
        unique(
            (start..end).filter(|&i| lines[i].trim_start().starts_with(prefix)),
            prefix,
        )
    };
    let (lo, stop) = (marker(first)?, marker(after)?);
    if lo >= stop {
        return Err(format!("Reversed markers for {name}"));
    }
    Ok((lo, stop - 1))
}

fn inspect(root: &Path, query: Option<&str>, show: bool, write: bool) -> Result<Value, Failure> {
    if query.is_some_and(|q| q.trim().is_empty()) {
        return Err(Failure {
            status: 2,
            code: "invalid_args",
            message: "Empty query".into(),
            hint: "agc robots lookup gate_on_rules",
        });
    }
    checked_under(root, MAP.as_ref())?;
    let map = root.join(MAP);
    let read = |path: &str| fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"));
    let original = read(MAP)?;
    let links = Regex::new(r"\[`([a-zA-Z0-9_.]+)`(?: [0-9]+–[0-9]+)?\]\(\.\./(crates/agentcarousel/[a-zA-Z0-9_./-]+\.rs)(?:#L[0-9]+-L[0-9]+)?\)").unwrap();
    if original.matches(".rs#L").count()
        != links
            .captures_iter(&original)
            .filter(|c| c[0].contains(".rs#L"))
            .count()
    {
        return Err("Invalid Rust line link in assurance map".into());
    }
    let mut sources = HashMap::new();
    let mut matches = HashSet::new();
    let mut results = Vec::new();
    let mut updated = String::new();
    let mut stale = Vec::new();
    let mut offset = 0;
    for cap in links.captures_iter(&original) {
        let (name, path) = (&cap[1], &cap[2]);
        let key = format!("{path}:{name}");
        if query.is_some_and(|q| {
            if q.contains(':') {
                !(key == q || key.ends_with(&format!("/{q}")))
            } else {
                !key.contains(q)
            }
        }) {
            continue;
        }
        // Several claims can cite the same definition. Look it up once,
        // but always check and refresh every link in the map.
        if query.is_some() && !matches.insert(key.clone()) {
            continue;
        }
        checked_under(root, path.as_ref())?;
        if !sources.contains_key(path) {
            sources.insert(path.to_owned(), read(path)?);
        }
        let lines: Vec<_> = sources[path].lines().collect();
        let (start, end) = bounds(&lines, name).map_err(|e| format!("{path}: {e}"))?;
        let (lo, hi) = (start + 1, end + 1);
        let mut result = json!({"path":path,"symbol":name,"start":lo,"end":hi});
        if show && !results.is_empty() {
            return Err(Failure {
                status: 2,
                code: "ambiguous",
                message: "Multiple matches".into(),
                hint: "Use path.rs:symbol or omit --show",
            });
        }
        if show {
            result["source"] = json!(lines[start..=end].join("\n"));
        }
        results.push(result);
        if query.is_some() {
            continue;
        }
        let link = format!("[`{name}` {lo}–{hi}](../{path}#L{lo}-L{hi})");
        if link != cap[0] {
            stale.push(key);
        }
        let span = cap.get(0).unwrap();
        updated.push_str(&original[offset..span.start()]);
        updated.push_str(&link);
        offset = span.end();
    }
    if results.is_empty() {
        if query.is_some() {
            return Err(Failure {
                status: 1,
                code: "not_found",
                message: "No matching assurance map entries".into(),
                hint: "Try a shorter symbol or file name",
            });
        }
        return Err("Empty assurance map".into());
    }
    if query.is_some() {
        return Ok(json!({"matches":results}));
    }
    if !stale.is_empty() {
        if !write {
            return Err(Failure {
                status: 4,
                code: "stale_map",
                message: format!("{} stale ranges, first {}", stale.len(), stale[0]),
                hint: "agc robots map --write",
            });
        }
        updated.push_str(&original[offset..]);
        let mut temp =
            tempfile::NamedTempFile::new_in(map.parent().unwrap()).map_err(|e| e.to_string())?;
        temp.write_all(updated.as_bytes())
            .map_err(|e| e.to_string())?;
        temp.as_file()
            .set_permissions(fs::metadata(&map).map_err(|e| e.to_string())?.permissions())
            .map_err(|e| e.to_string())?;
        if read(MAP)? != original {
            return Err("Map changed during refresh".into());
        }
        temp.persist(map).map_err(|e| e.to_string())?;
    }
    Ok(json!({"checked":results.len(),"updated":stale.len()}))
}
