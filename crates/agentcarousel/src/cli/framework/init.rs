use super::super::view::prompt as style;
use super::*;
use init_view::{field, heading, section};
use std::{io::Write, path::PathBuf};
#[derive(Debug, clap::Args)]
pub struct InitArgs {
    /// Project directory or prompt file. Defaults to the current directory.
    #[arg(conflicts_with = "dir")]
    path: Option<PathBuf>,
    /// Initialize this project directory.
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// List agents and standalone skills without writing files. Add --verbose for project clues.
    #[arg(long, conflicts_with_all=["starter","entry"])]
    list: bool,
    /// Initialize from an instruction file (e.g. SKILL.md) or select a standalone skill by name.
    #[arg(long, value_name="FILE_OR_NAME", conflicts_with_all=["framework","agent","entry","list","starter"])]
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
    if !args.list
        && args.skill.is_none()
        && args.agent.is_none()
        && args.framework.is_none()
        && scan.candidates.iter().any(|c| c.directory.is_some())
    {
        return Err(
            "This workspace contains separate projects. Run agc scan, then agc init <directory>."
                .into(),
        );
    }
    scan.candidates.retain(|c| {
        (args.list || c.directory.is_none())
            && args.skill.is_none()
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
    if !args.list && args.skill.is_none() {
        if scan.candidates.is_empty() && !scan.skills.is_empty() {
            return Err("This directory contains other skills. Run agc scan, then agc init <skill-directory>.".into());
        }
        if !scan.skills.is_empty() {
            return Err("Multiple subjects. Run agc scan and choose agc init <directory>, --agent or --skill.".into());
        }
    }
    let report = scan.describe(None)?;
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
        return Err(format!("No standalone skill named {name}. Run agc scan."));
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

// Inspect only project-local inputs. Never execute the application to
// recommend a next step, even for a scripted skill.
pub(in crate::cli) fn next_step(root: &Path) -> &'static str {
    if root.join("offline.json").is_file() && root.join("offline.sha256").is_file() {
        return "agc run --offline";
    }
    if root.join(".agc/runtime/config.json").is_file() {
        return if root.join(".agc/runtime/suite.json").is_file() {
            "agc review --preview"
        } else {
            "agc discover --preview"
        };
    }
    if !root.join(".agc/project.toml").is_file() {
        return tests_next(root).unwrap_or("agc init");
    }
    if walkdir::WalkDir::new(root.join(".agc/drafts"))
        .follow_root_links(false)
        .max_depth(2)
        .into_iter()
        .flatten()
        .any(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "draft"))
    {
        return "agc review";
    }
    tests_next(root).unwrap_or("agc discover")
}
fn tests_next(root: &Path) -> Option<&'static str> {
    if !super::super::authoring::files(&root.join("tests")).is_ok_and(|v| v.is_empty()) {
        return Some("agc validate tests");
    }
    if walkdir::WalkDir::new(root.join(".agc/fixtures"))
        .follow_root_links(false)
        .into_iter()
        .flatten()
        .any(|e| e.file_type().is_file())
    {
        return Some("agc run --preview");
    }
    None
}

pub fn init(mut args: InitArgs, json: bool, verbose: bool) -> Result<(), String> {
    if let Some(path) = args.path.take() {
        if path.is_file() {
            if args.framework.is_some() || args.skill.is_some() || args.agent.is_some() || args.list
            {
                return Err("Provide a directory for agent or skill selection".into());
            }
            args.skill = Some(
                path.file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("Invalid instruction filename")?
                    .to_string(),
            );
            args.dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .into();
        } else {
            args.dir = path;
        }
    }
    if !args.list
        && args.skill.is_none()
        && args.framework.is_none()
        && args.agent.is_none()
        && args.entry.is_none()
        && args.dir.is_dir()
        && !args.dir.is_symlink()
    {
        let root = &args.dir;
        if fs::read_dir(root)
            .map_err(|e| e.to_string())?
            .next()
            .is_none()
        {
            return Err("Empty project. Try agc run --offline --example without setup. Add SKILL.md, use agc init prompt.md or try agc init --starter --framework langgraph".into());
        }
        checked_under(root, Path::new(".agc/project.toml"))?;
        if root.join(".agc/project.toml").exists() && !args.dry_run {
            std::env::set_current_dir(root).map_err(|e| e.to_string())?;
            super::super::project::load().map_err(|e|format!("Existing .agc/project.toml is invalid. Preserve it and correct the configuration before retrying: {e}"))?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({"directory":root,"create":[],"conflicts":[],"next":next_step(Path::new(".")),"initialized":true})
                )
            } else {
                let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
                let name = cwd
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.contains(char::is_control))
                    .unwrap_or("Project");
                eprintln!("{} {name} is already initialized.", style("✓").green());
                if root != Path::new(".") {
                    eprintln!("  cd -- {}", command_path(root)?);
                }
                eprintln!("Next  {}", next_step(Path::new(".")))
            }
            return Ok(());
        }
        if root.join("SKILL.md").is_file() {
            checked_under(root, Path::new("SKILL.md"))?;
            let inventory = scan::inspect(root, false)?;
            if !inventory.candidates.is_empty() || inventory.skills.len() > 1 {
                return Err("Multiple subjects. Run agc scan and choose a directory, --skill SKILL.md or --agent NAME.".into());
            }
            let delegated = root.join("prompt.md").is_file()
                && fs::read_to_string(root.join("SKILL.md"))
                    .is_ok_and(|s| s.contains("](prompt.md)"));
            if delegated && !args.yes && !args.dry_run && io::stdin().is_terminal() {
                confirm("SKILL.md links to prompt.md. Use prompt.md as the instructions?")?;
            } else if delegated && !args.dry_run {
                return Err("SKILL.md links to prompt.md. Select the instructions with agc init prompt.md or agc init SKILL.md".into());
            }
            args.skill = Some(if delegated { "prompt.md" } else { "SKILL.md" }.into());
        } else if root.join("prompt.md").is_file()
            && scan::inspect(root, false)?.candidates.is_empty()
        {
            args.skill = Some("prompt.md".into());
        }
    }
    let root = &args.dir;
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err("Expected an existing directory without a final symlink".into());
    }
    let mut files = BTreeMap::<PathBuf, String>::new();
    files.insert(
        ".agc/.gitignore".into(),
        "drafts/\nevidence/\n*.tmp\n__pycache__/\nruns/\nreports/\ncache/\ntrust/\nbatch_state/\n"
            .into(),
    );
    let mut dirs = vec![".agc", ".agc/fixtures", ".agc/mocks"];
    let instructions = args.skill.as_deref().map(Path::new);
    if let Some(path) = instructions {
        checked_under(root, path)?;
    }
    let tests = super::super::authoring::files(&root.join("tests"))
        .map_err(|_| "Check agc validate tests")?;
    let existing = tests
        .iter()
        .map(|p| {
            super::super::authoring::read(p)
                .map(|s| s.definition()["tests"].as_array().unwrap().len())
        })
        .sum::<Result<usize, _>>()
        .map_err(|_| "Check agc validate tests")?;
    let (label, next, mut summary, framework) = if let Some(path) =
        instructions.filter(|p| root.join(p).is_file())
    {
        let source =
            fs::read_to_string(root.join(path)).map_err(|e| format!("{}: {e}", path.display()))?;
        if source.trim().is_empty() {
            return Err("Empty skill instructions".into());
        }
        dirs.push(".agc/drafts");
        let scripts = walkdir::WalkDir::new(root.join("scripts"))
            .follow_root_links(false)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .count();
        let project = super::super::project::Skill {
            version: 1,
            instructions: path.to_owned(),
        };
        files.insert(
            ".agc/project.toml".into(),
            toml::to_string_pretty(&project).map_err(|e| e.to_string())?,
        );
        (
            {
                let base = root.canonicalize().map_err(|e| e.to_string())?;
                let name = scan::Skill::read(path, &source, &base).name;
                let ui = crate::cli::view::Layout::stderr();
                format!(
                    "{}\n{}\n{}\n{}\n{}",
                    ui.heading("Found a skill"),
                    ui.identifier_field("Name", &name),
                    ui.field("Instructions", &command_path(path)?, None),
                    ui.field("Scripts", &scripts.to_string(), None),
                    ui.field("Existing tests", &existing.to_string(), None)
                )
            },
            "agc discover",
            serde_json::json!({"instructions":path,"scripts":scripts}),
            None,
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
            ("http", false) => "agc discover --source description.md",
            (_, true) => "Run python -m venv .venv and .venv/bin/python -m pip install -r requirements.txt. Then run agc trust --target local --show.",
            _ => "agc discover",
        };
        (
            format!(
                "Agent  ·  {}\n  Framework       {}\n  Entry           {}",
                style(&name).bold().magenta(),
                f.display,
                style(&entry).dim()
            ),
            next,
            serde_json::json!({
                "framework": f.display, "agent": name, "entry": entry,
                "tested_dependencies": f.requirements.trim(),
                "capabilities": ["final response", "observed protocol calls", "simulated tool results"],
                "isolation": if id == "http" {"service must isolate invocation IDs"} else {"one process per attempt"}
            }),
            Some(id),
        )
    };
    let mut new = Vec::new();
    let mut conflicts = Vec::new();
    for (p, data) in &files {
        checked_under(root, p)?;
        let dest = root.join(p);
        if !dest.try_exists().map_err(|e| e.to_string())? {
            new.push(p)
        } else if p == Path::new(".agc/.gitignore") && dest.is_file() {
            continue;
        } else if !dest.is_file() || fs::read(dest).map_err(|e| e.to_string())? != data.as_bytes() {
            conflicts.push(p)
        }
    }
    let mut missing_dirs = 0;
    for &d in &dirs {
        let p = Path::new(d);
        checked_under(root, p)?;
        if !root.join(p).exists() {
            missing_dirs += 1;
        } else if !root.join(p).is_dir() {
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
    let next = tests_next(root).unwrap_or(next);
    summary["existing_tests"] = existing.into();
    summary["directory"] = serde_json::json!(root);
    summary["create"] = serde_json::json!(new);
    summary["conflicts"] = serde_json::json!(conflicts);
    summary["directories"] = serde_json::json!(dirs);
    summary["dry_run"] = args.dry_run.into();
    summary["next"] = next.into();
    if !json && !verbose {
        let width = console::Term::stderr().size().1 as usize;
        let prose = |s: &str| super::super::view::wrap(s, width);
        eprintln!("{}", heading("Initialize"));
        eprintln!("{label}");
        if root != Path::new(".") {
            field("Directory", command_path(root)?);
        }
        section("Create test project");
        for path in files.keys() {
            eprintln!(
                "{}",
                init_view::planned_file(path, new.contains(&path), conflicts.contains(&path))
            );
        }
        if missing_dirs > 0 {
            section("Directories to create");
            for dir in &dirs {
                if root.join(dir).exists() {
                    continue;
                }
                let purpose = match *dir {
                    ".agc/fixtures" => "Reviewed tests",
                    ".agc/drafts" => "Proposed tests",
                    ".agc/mocks" => "Simulated responses",
                    ".agc/adapters" => "Agent integration",
                    _ => continue,
                };
                eprintln!("{}", prose(&format!("  {dir}/  {purpose}")));
            }
        }
        if !conflicts.is_empty() {
            eprintln!(
                "\n{}",
                style(prose("Setup blocked. Existing files will be preserved."))
                    .red()
                    .bold()
            );
        } else if args.dry_run {
            eprintln!("\n{}", style("Dry run. No files written.").yellow());
            if !new.is_empty() || missing_dirs > 0 {
                eprintln!(
                    "{}",
                    prose("Run again without --dry-run to apply this plan.")
                );
            }
        } else if !new.is_empty() || missing_dirs > 0 {
            eprintln!(
                "\n{}",
                prose(
                    "Only missing files and directories will be created. The agent will not run."
                )
            );
        }
    } else if !args.yes && !args.dry_run {
        eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap())
    }
    if !conflicts.is_empty() && !args.dry_run {
        return Err(format!(
            "Existing files differ {conflicts:?}. Preview with --dry-run"
        ));
    }
    let changed = !new.is_empty() || missing_dirs > 0;
    if !args.dry_run && changed {
        if !args.yes {
            confirm(&style("Create these files?").bold().cyan().to_string())?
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
    if !json && !args.dry_run {
        let status = if changed {
            "✓ Project ready."
        } else {
            "Already initialized"
        };
        eprintln!(
            "\n{}  ·  {}",
            style(status).green().bold(),
            style(".agc/project.toml").dim()
        );
        section("Next steps");
        if root != Path::new(".") {
            eprintln!("  cd -- {}", command_path(root)?);
        }
        let Some(id) = framework.filter(|_| existing == 0) else {
            eprintln!("  {}", style(next).cyan());
            return Ok(());
        };
        if args.starter {
            if id == "http" {
                eprintln!("  Start the service in a separate terminal");
                eprintln!("  {}", style("python agent.py").cyan());
            } else {
                eprintln!("  Prepare the Python environment");
                eprintln!("  {}", style("python -m venv .venv").cyan());
                eprintln!(
                    "  {}",
                    style(".venv/bin/python -m pip install -r requirements.txt").cyan()
                );
            }
        }
        if args.starter {
            eprintln!("  Inspect the local target before authorizing it");
            eprintln!("  {}", style("agc trust --target local --show").cyan());
            eprintln!("  {}", style("agc carousel").cyan());
        } else {
            let source = if id == "http" {
                " --source description.md"
            } else {
                ""
            };
            eprintln!("  Propose tests using your configured model");
            eprintln!("  {}", style(format!("agc discover{source}")).cyan());
        }
    }
    if json {
        println!("{summary}")
    }
    Ok(())
}

fn choose(label: &str, count: usize) -> Result<Option<usize>, String> {
    loop {
        eprint!(
            "\n{} {} ",
            style(label).bold().cyan(),
            style(format!("[1–{count}, Enter to finish]")).bold()
        );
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
        eprintln!(
            "{}",
            style(format!("Choose a number from 1 to {count}.")).yellow()
        );
    }
}

pub(super) fn command_path(path: &Path) -> Result<String, String> {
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
    eprintln!(
        "\n{}  ·  {}",
        heading("Standalone skill"),
        style(&skill.name).bold().magenta()
    );
    field("Directory", command_path(&dir)?);
    section("Skill files");
    field("Instructions", "SKILL.md");
    if let Some(warning) = &skill.warning {
        eprintln!("  {}", style(warning).yellow());
    }
    let local = |p: &Path| Path::new(".").join(p.strip_prefix(skill.directory()).unwrap());
    if let Some(p) = &skill.prompt {
        field("Prompt", command_path(&local(p))?);
    }
    for suite in &skill.suites {
        field("Test cases", command_path(&local(suite))?);
    }
    if let Some(p) = &skill.mocks {
        field("Recordings", command_path(&local(p))?);
    } else {
        field(
            "Recordings",
            style("No mocks/responses.json found. Replay unavailable.").yellow(),
        );
    }
    eprintln!("\n{}", style("No integration files needed.").green().bold());
    if args.dry_run {
        eprintln!("{}", style("Dry run. No action will run.").yellow());
    }
    if skill.suites.is_empty() {
        eprintln!(
            "Add cases.yaml beside SKILL.md or in fixtures/{}/ to test this skill.",
            skill.name
        );
        return Ok(());
    }
    let interactive = !args.dry_run && !args.yes && io::stdin().is_terminal();
    let mut actions = Vec::new();
    section(if interactive {
        "Choose a check"
    } else {
        "Available checks"
    });
    eprintln!("  Validation checks the fixture format without running the skill.");
    if skill.mocks.is_some() {
        eprintln!("  Replay scores fixed answers. It makes no model calls.");
    }
    if dir != Path::new(".") {
        eprintln!("\n  To run these commands manually, first change directories");
        eprintln!(
            "  {}",
            style(format!("cd -- {}", command_path(&dir)?)).cyan()
        );
    }
    for suite in &skill.suites {
        let path = local(suite);
        let path = path.to_str().unwrap();
        let mut add = |label: &str, argv: Vec<&str>| -> Result<(), String> {
            eprintln!(
                "\n{}\n       {}",
                init_view::option(actions.len() + 1, label),
                style(format!(
                    "agc {}",
                    shlex::try_join(argv.iter().copied()).map_err(|e| e.to_string())?
                ))
                .cyan()
            );
            actions.push(argv.into_iter().map(String::from).collect::<Vec<_>>());
            Ok(())
        };
        add("Validate cases", vec!["validate", path])?;
        if skill.mocks.is_some() {
            add(
                "Replay recorded answers offline",
                vec!["run", path, "--offline", "--mock-dir", "mocks"],
            )?;
        }
    }
    if interactive {
        if let Some(i) = choose("Run an action", actions.len())? {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut command = std::process::Command::new(exe);
            if !console::colors_enabled() {
                // The replay progress bar checks stderr color support independently.
                command
                    .arg("--no-color")
                    .env("NO_COLOR", "1")
                    .env("CLICOLOR_FORCE", "0");
            }
            eprintln!();
            let status = command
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
