use super::*;
use std::{io::Write, path::PathBuf};
#[derive(Debug, clap::Args)]
pub struct InitArgs {
    /// Scan and initialize this project directory.
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// List agents and standalone skills without writing files. Add --verbose for project clues.
    #[arg(long, conflicts_with_all=["starter","entry"])]
    list: bool,
    /// Select a standalone skill by name.
    #[arg(long, conflicts_with_all=["framework","agent","entry","starter"])]
    skill: Option<String>,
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
        args.skill.is_none()
            && args.framework.as_ref().is_none_or(|v| &c.framework == v)
            && args.agent.as_ref().is_none_or(|v| v == &c.name)
            && args.entry.as_ref().is_none_or(|v| v == &c.entry)
    });
    scan.skills.retain(|s| {
        args.framework.is_none()
            && args.agent.is_none()
            && args.entry.is_none()
            && args.skill.as_ref().is_none_or(|v| v == &s.name)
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
    let count = scan.candidates.len() + scan.skills.len();
    if count > 0 {
        let index = if count == 1 && !scan.incomplete {
            if verbose && !json {
                eprintln!("{report}");
            }
            0
        } else if io::stdin().is_terminal() && !args.yes && !json {
            eprintln!("{report}");
            let Some(index) = choose("Select a target", count)? else {
                return Ok(None);
            };
            index
        } else {
            return Err(format!(
                "{report}\nNarrow --dir or select --agent or --skill by name."
            ));
        };
        if index < scan.candidates.len() {
            return Ok(Some(scan.candidates.remove(index).into()));
        }
        show_skill(args, &scan.skills[index - scan.candidates.len()], json)?;
        return Ok(None);
    }
    if let Some(name) = &args.skill {
        return Err(format!(
            "No standalone skill named {name}. Run agc init --list."
        ));
    }
    if args.framework.is_none() && args.agent.is_none() && args.entry.is_none() && scan.has_suite {
        let path = command_path(&args.dir.join(&scan.suites[0]))?;
        return Err(format!("{report}\nThis looks like an existing fixture suite. Run agc validate {path}. To connect a live agent, use --dir with its application directory."));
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
    let Some((id, name, entry)) = select(&args, json, verbose)? else {
        return Ok(());
    };
    let f = catalog(&id)?;
    validate_entry(&id, &entry)?;
    if !valid_id(&name) {
        return Err("Use letters, digits, underscores or hyphens for --agent".into());
    }
    let mut files = BTreeMap::<PathBuf, String>::new();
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
    files.insert(
        ".agc/.gitignore".into(),
        "drafts/\n*.tmp\n__pycache__/\n".into(),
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
    let dirs = [
        ".agc",
        ".agc/fixtures",
        ".agc/mocks",
        ".agc/adapters",
        ".agc/drafts",
    ];
    for d in dirs {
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
    let next=match (id.as_str(),args.starter){
 ("http",true)=>"Start python agent.py in another terminal, then run agc trust --target local --show.",
 ("http",false)=>"Run agc discover --source description.md --model ollama/qwen2.5:7b --preview.",
 (_,true)=>"Run python -m venv .venv and .venv/bin/python -m pip install -r requirements.txt. Then run agc trust --target local --show.",
 _=>"Check the tested dependencies and run agc discover --model ollama/qwen2.5:7b --preview."
 };
    let summary = serde_json::json!({"directory":root,"framework":f.display,"agent":name,"entry":entry,"create":new,"conflicts":conflicts,"directories":dirs,"dry_run":args.dry_run,"tested_dependencies":f.requirements.trim(),"next":next,"capabilities":["final response","observed protocol calls","simulated tool results"],"isolation":if id=="http"{"service must isolate invocation IDs"}else{"one process per attempt"}});
    if !json && !verbose {
        eprintln!("Agent {name}  ·  {}  ·  {entry}", f.display);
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

fn choose(label: &str, count: usize) -> Result<Option<usize>, String> {
    loop {
        eprint!("\n{label} [1–{count}, Enter to finish] ");
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        match answer.trim() {
            "" | "q" => return Ok(None),
            s => {
                if let Ok(n) = s.parse::<usize>() {
                    if (1..=count).contains(&n) {
                        return Ok(Some(n - 1));
                    }
                }
            }
        }
        eprintln!("Choose a number from 1 to {count}.");
    }
}

fn command_path(path: &Path) -> Result<String, String> {
    let s = path
        .to_str()
        .filter(|s| !s.contains(char::is_control))
        .ok_or("Cannot display this path safely")?;
    shlex::try_quote(s)
        .map(|s| s.into_owned())
        .map_err(|e| e.to_string())
}

fn show_skill(args: &InitArgs, skill: &scan::Skill, json: bool) -> Result<(), String> {
    let dir = args.dir.join(skill.directory());
    if json {
        println!(
            "{}",
            serde_json::json!({"directory":args.dir,"skill":skill,"create":[],"dry_run":args.dry_run})
        );
        return Ok(());
    }
    eprintln!("\nStandalone skill  ·  {}\n", skill.name);
    eprintln!("  Directory      {}", command_path(&dir)?);
    eprintln!("  Instructions   SKILL.md");
    if let Some(warning) = &skill.warning {
        eprintln!("  {warning}");
    }
    let local = |p: &Path| Path::new(".").join(p.strip_prefix(skill.directory()).unwrap());
    if let Some(p) = &skill.prompt {
        eprintln!("  Prompt         {}", command_path(&local(p))?);
    }
    if let Some(p) = &skill.mocks {
        eprintln!("  Recordings     {}", command_path(&local(p))?);
    }
    eprintln!("\nNo integration files needed.");
    if skill.suites.is_empty() {
        eprintln!(
            "Add cases.yaml beside SKILL.md or in fixtures/{}/ to test this skill.",
            skill.name
        );
        return Ok(());
    }
    let interactive = !args.dry_run && !args.yes && io::stdin().is_terminal();
    let mut actions = Vec::new();
    eprintln!("\nRun from the skill directory");
    if dir != Path::new(".") {
        eprintln!("  cd -- {}", command_path(&dir)?);
    }
    for suite in &skill.suites {
        let path = local(suite);
        let path = path.to_str().unwrap();
        let mut add = |label: &str, argv: Vec<&str>| -> Result<(), String> {
            eprintln!(
                "\n  {}  {label}\n     agc {}",
                actions.len() + 1,
                shlex::try_join(argv.iter().copied()).map_err(|e| e.to_string())?
            );
            actions.push(argv.into_iter().map(String::from).collect::<Vec<_>>());
            Ok(())
        };
        add("Validate cases", vec!["validate", path])?;
        if skill.mocks.is_some() {
            add(
                "Replay recorded answers offline (5 rotations)",
                vec![
                    "eval",
                    path,
                    "--execution-mode",
                    "mock",
                    "--mock-dir",
                    "mocks",
                    "--runs",
                    "5",
                ],
            )?;
        }
    }
    if interactive {
        if let Some(i) = choose("Run an action", actions.len())? {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let status = std::process::Command::new(exe)
                .args(&actions[i])
                .current_dir(dir)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("Skill action failed ({status})"));
            }
        }
    }
    Ok(())
}
