use super::*;
use std::{io::Write, path::PathBuf};
#[derive(Debug, clap::Args)]
pub struct InitArgs {
    /// Scan and initialize this project directory.
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// List agent entries without writing files. Add --verbose for project clues.
    #[arg(long, conflicts_with_all=["starter","entry"])]
    list: bool,
    /// Initialize a skill using this project-relative instruction file (for example SKILL.md).
    #[arg(long, value_name="FILE", conflicts_with_all=["framework","agent","entry","list","starter"])]
    skill: Option<PathBuf>,
    /// Select a built-in integration.
    #[arg(long,value_parser=["google-adk","openai-agents","langgraph","http"])]
    framework: Option<String>,
    /// Select or name the agent.
    #[arg(long)]
    agent: Option<String>,
    /// Python module:variable or literal loopback URL.
    #[arg(long)]
    entry: Option<String>,
    /// Create a calendar example in an empty directory.
    #[arg(long, requires = "framework", conflicts_with = "entry")]
    starter: bool,
    /// Inspect changes without writing anything.
    #[arg(long)]
    dry_run: bool,
    /// Create missing files without prompting.
    #[arg(long)]
    yes: bool,
}

type Selection = (String, String, String);
fn select(args: &InitArgs, json: bool, verbose: bool) -> Result<Option<Selection>, String> {
    if let Some(id) = &args.framework {
        if args.starter || args.entry.is_some() {
            let entry = args
                .entry
                .clone()
                .unwrap_or_else(|| catalog(id).unwrap().entry.into());
            return Ok(Some((
                id.clone(),
                args.agent.clone().unwrap_or_else(|| {
                    if args.starter {
                        "calendar".into()
                    } else {
                        entry
                            .split_once(':')
                            .filter(|_| id != "http")
                            .map_or("service", |(_, symbol)| symbol)
                            .into()
                    }
                }),
                entry,
            )));
        }
    }
    let mut scan = scan::inspect(&args.dir, verbose)?;
    scan.candidates.retain(|c| {
        args.framework.as_ref().is_none_or(|v| &c.framework == v)
            && args.agent.as_ref().is_none_or(|v| v == &c.name)
            && args.entry.as_ref().is_none_or(|v| v == &c.entry)
    });
    let report = scan.describe();
    if args.list && !json {
        eprintln!("{report}");
    }
    if args.list {
        if json {
            println!(
                "{}",
                serde_json::to_string(&scan).map_err(|e| e.to_string())?
            );
        }
        return Ok(None);
    }
    let mut found = scan.candidates;
    if found.len() == 1 && !scan.incomplete {
        if verbose {
            eprintln!("{report}");
        }
        return Ok(Some(found.remove(0).into()));
    }
    if !found.is_empty() && io::stdin().is_terminal() && !args.yes && !json {
        eprintln!("{report}");
        eprintln!("Select an agent by number");
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if let Ok(n) = answer.trim().parse::<usize>() {
            if n > 0 && n <= found.len() {
                return Ok(Some(found.remove(n - 1).into()));
            }
        }
    }
    if found.is_empty()
        && args.framework.is_none()
        && args.agent.is_none()
        && args.entry.is_none()
        && scan.has_suite
    {
        return Err(format!("{report}\nThis looks like an existing fixture suite. From the suite directory, run agc test cases.yaml for a mock run. To connect a live agent, use --dir with its application directory."));
    }
    let hint=match args.framework.as_deref(){
        Some("http")=>"Supply --entry with your service's literal loopback URL, e.g. http://127.0.0.1:8000/agent.",
        _=>"Specify --framework and --entry (e.g. agent:root_agent for root_agent in agent.py), or use --framework http --entry with a literal loopback URL."
    };
    Err(format!("{report}\n{hint}"))
}

pub fn init(args: InitArgs, json: bool, verbose: bool) -> Result<(), String> {
    let root = &args.dir;
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "Expected an existing directory without a final symlink: {}",
            root.display()
        ));
    }
    let mut files = BTreeMap::<PathBuf, String>::new();
    files.insert(
        ".agc/.gitignore".into(),
        "drafts/\n*.tmp\n__pycache__/\nruns/\nreports/\ncache/\ntrust/\nbatch_state/\n".into(),
    );
    let mut dirs = vec![".agc", ".agc/fixtures", ".agc/mocks"];
    let (label, next, mut summary) = if let Some(path) = &args.skill {
        checked_under(root, path)?;
        if fs::read_to_string(root.join(path))
            .map_err(|e| format!("{}: {e}", path.display()))?
            .trim()
            .is_empty()
        {
            return Err("Empty skill instructions".into());
        }
        let project = super::super::project::Skill {
            version: 1,
            instructions: path.clone(),
        };
        files.insert(
            ".agc/project.toml".into(),
            toml::to_string_pretty(&project).map_err(|e| e.to_string())?,
        );
        (
            format!("Skill  ·  {}", path.display()),
            "Add cases to .agc/fixtures and recorded responses to .agc/mocks, then run agc eval.",
            serde_json::json!({"instructions":path}),
        )
    } else {
        dirs.extend([".agc/adapters", ".agc/drafts"]);
        let Some((id, name, entry)) = select(&args, json, verbose)? else {
            return Ok(());
        };
        let f = catalog(&id)?;
        validate_entry(&id, &entry)?;
        if !valid_id(&name) {
            return Err("Use letters, digits, underscores or hyphens for --agent".into());
        }

        let adapter = adapter(&id);
        if !adapter.is_empty() {
            files.insert(
                Path::new(".agc").join(&adapter),
                include_str!("../../../frameworks/adapter.py").into(),
            );
        }
        let project = Project {
            version: 1,
            agents: BTreeMap::from([(
                name.clone(),
                Agent {
                    framework: id.clone(),
                    entry: entry.clone(),
                    adapter,
                },
            )]),
            targets: Targets {
                local: Target {
                    agent: name.clone(),
                    transport: if id == "http" { "http" } else { "stdio" }.into(),
                    credentials: vec![],
                },
            },
        };
        files.insert(
            ".agc/project.toml".into(),
            toml::to_string_pretty(&project).map_err(|e| e.to_string())?,
        );
        if args.starter {
            files.insert("agent.py".into(), f.source.into());
            files.insert("requirements.txt".into(), f.requirements.into());
            files.insert(".agc/fixtures/calendar.yaml".into(), f.fixtures.into());
            files.insert(
                ".agc/mocks/calendar.json".into(),
                include_str!("../../../frameworks/mocks.json").into(),
            );
        }
        let next = match (id.as_str(), args.starter) {
            ("http", true) => "Start python agent.py in another terminal, then run agc trust --target local --show.",
            ("http", false) => "Run agc discover --source description.md --model ollama/qwen2.5:7b --preview.",
            (_, true) => "Run python -m venv .venv and .venv/bin/python -m pip install -r requirements.txt. Then run agc trust --target local --show.",
            _ => "Check the tested dependencies and run agc discover --model ollama/qwen2.5:7b --preview.",
        };
        (
            format!("Agent {name}  ·  {}  ·  {entry}", f.display),
            next,
            serde_json::json!({
                "framework": f.display, "agent": name, "entry": entry,
                "tested_dependencies": f.requirements.trim(),
                "capabilities": ["final response", "observed protocol calls", "simulated tool results"],
                "isolation": if id == "http" {"service must isolate invocation IDs"} else {"one process per attempt"}
            }),
        )
    };
    let mut new = Vec::new();
    let mut conflicts = Vec::new();
    for (p, data) in &files {
        checked_under(root, p)?;
        let dest = root.join(p);
        if !dest.try_exists().map_err(|e| e.to_string())? {
            new.push(p)
        } else if !dest.is_file() || fs::read(dest).map_err(|e| e.to_string())? != data.as_bytes() {
            conflicts.push(p)
        }
    }
    for &d in &dirs {
        let p = Path::new(d);
        checked_under(root, p)?;
        if root.join(p).exists() && !root.join(p).is_dir() {
            return Err(format!("{d} must be a directory"));
        }
    }
    if args.starter
        && !new.is_empty()
        && fs::read_dir(root)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err("--starter requires an empty directory".into());
    }
    summary["directory"] = serde_json::json!(root);
    summary["create"] = serde_json::json!(new);
    summary["conflicts"] = serde_json::json!(conflicts);
    summary["directories"] = serde_json::json!(dirs);
    summary["dry_run"] = args.dry_run.into();
    summary["next"] = next.into();
    if !json && !verbose {
        eprintln!("{label}");
        eprintln!("Project directory: {}", root.display());
        for path in &new {
            eprintln!("  Create  {}", path.display());
        }
        for path in &conflicts {
            eprintln!("  Conflict  {}", path.display());
        }
        if args.dry_run {
            eprintln!("Dry run. No files written.");
        }
    } else if !json || !args.yes && !args.dry_run {
        eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap())
    }
    if !conflicts.is_empty() && !args.dry_run {
        return Err(format!(
            "Existing files differ {conflicts:?}. Preview with --dry-run"
        ));
    }
    if !args.dry_run && (!new.is_empty() || dirs.iter().any(|d| !root.join(d).exists())) {
        if !args.yes {
            confirm("Create missing integration files?")?
        }
        let mut created = Vec::new();
        let mut made = Vec::new();
        let result = (|| -> io::Result<()> {
            for d in dirs {
                if !root.join(d).exists() {
                    fs::create_dir(root.join(d))?;
                    made.push(d)
                }
            }
            for p in new {
                checked_under(root, p).map_err(io::Error::other)?;
                let mut file = fs::File::create_new(root.join(p))?;
                created.push(p);
                file.write_all(files[p].as_bytes())?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            for p in created {
                let _ = fs::remove_file(root.join(p));
            }
            for d in made.into_iter().rev() {
                let _ = fs::remove_dir(root.join(d));
            }
            return Err(e.to_string());
        }
    }
    if !json && !verbose && !args.dry_run {
        eprintln!("{next}");
    }
    if json {
        println!("{summary}")
    }
    Ok(())
}
