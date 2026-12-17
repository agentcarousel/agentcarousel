use super::*;
use std::{io::Write, path::PathBuf};
#[derive(Debug, clap::Args)]
pub struct InitArgs {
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

fn detect() -> Vec<(String, String, String)> {
    let mut candidates = Vec::new();
    let assignment=regex::Regex::new(r"(?m)^([a-zA-Z_]\w*)\s*(?::[^=\n]+)?=\s*(?:[\w.]*\b(?:LlmAgent|Agent)\s*\(|[^\n]*\.compile\s*\()").unwrap();
    let name = regex::Regex::new(r#"\bname\s*=\s*["']([\w-]+)["']"#).unwrap();
    for item in walkdir::WalkDir::new(".")
        .max_depth(10)
        .into_iter()
        .filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            e.depth() == 0
                || (!n.starts_with('.')
                    && !matches!(
                        &*n,
                        "venv" | "build" | "target" | "node_modules" | "dist" | "__pycache__"
                    ))
        })
        .take(5000)
        .flatten()
    {
        let p = item.path();
        if !item.file_type().is_file()
            || p.extension().is_none_or(|e| e != "py")
            || !item.metadata().is_ok_and(|m| m.len() < 512000)
        {
            continue;
        }
        let Ok(src) = fs::read_to_string(p) else {
            continue;
        };
        let module = p
            .strip_prefix(".")
            .unwrap_or(p)
            .with_extension("")
            .to_string_lossy()
            .replace(['/', '\\'], ".");
        for cap in assignment.captures_iter(&src) {
            let id = if cap[0].contains(".compile") {
                "langgraph"
            } else if src.contains("google.adk") {
                "google-adk"
            } else if src.contains("from agents") || src.contains("import agents") {
                "openai-agents"
            } else {
                continue;
            };
            let body = src[cap.get(0).unwrap().end()..]
                .split(')')
                .next()
                .unwrap_or("");
            let label = name
                .captures(body)
                .map(|c| c[1].to_owned())
                .unwrap_or_else(|| cap[1].to_owned());
            candidates.push((id.into(), label, format!("{module}:{}", &cap[1])));
        }
    }
    candidates.sort();
    candidates
}
fn select(args: &InitArgs) -> Result<(String, String, String), String> {
    if let Some(id) = &args.framework {
        if id == "http" && !args.starter && args.entry.is_none() {
            return Err("Supply --entry with a literal loopback URL for your service".into());
        }
        if args.starter || args.entry.is_some() {
            let entry = args
                .entry
                .clone()
                .unwrap_or_else(|| catalog(id).unwrap().entry.into());
            return Ok((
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
            ));
        }
    }
    let mut found = detect();
    found.retain(|(id, name, _)| {
        args.framework.as_ref().is_none_or(|v| id == v)
            && args.agent.as_ref().is_none_or(|v| v == name)
    });
    if found.len() == 1 {
        return Ok(found.remove(0));
    }
    if !found.is_empty() && io::stdin().is_terminal() {
        for (i, (id, name, entry)) in found.iter().enumerate() {
            eprintln!("{}  {name}  {id}  {entry}", i + 1)
        }
        eprintln!("Select an agent by number");
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if let Ok(n) = answer.trim().parse::<usize>() {
            if n > 0 && n <= found.len() {
                return Ok(found.remove(n - 1));
            }
        }
    }
    Err(format!(
        "Select --framework and --entry module:variable. Candidates {found:?}"
    ))
}

pub fn init(args: InitArgs, json: bool) -> Result<(), String> {
    let (id, name, entry) = select(&args)?;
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
        checked(p)?;
        if !p.try_exists().map_err(|e| e.to_string())? {
            new.push(p)
        } else if !p.is_file() || fs::read(p).map_err(|e| e.to_string())? != data.as_bytes() {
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
        checked(p)?;
        if p.exists() && !p.is_dir() {
            return Err(format!("{d} must be a directory"));
        }
    }
    if args.starter
        && !new.is_empty()
        && fs::read_dir(".")
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err("--starter requires an empty directory".into());
    }
    let next=match (id.as_str(),args.starter){
 ("http",true)=>"Start python3 agent.py in another terminal, then run agc trust --target local --show.",
 ("http",false)=>"Run agc discover --source description.md --model ollama/qwen2.5:7b --preview.",
 (_,true)=>"Run python3.12 -m venv .venv and .venv/bin/python -m pip install -r requirements.txt. Then run agc trust --target local --show.",
 _=>"Check the tested dependencies and run agc discover --model ollama/qwen2.5:7b --preview."
 };
    let summary = serde_json::json!({"framework":f.display,"agent":name,"entry":entry,"create":new,"conflicts":conflicts,"directories":dirs,"dry_run":args.dry_run,"tested_dependencies":f.requirements.trim(),"next":next,"capabilities":["final response","observed protocol calls","simulated tool results"],"isolation":if id=="http"{"service must isolate invocation IDs"}else{"one process per attempt"}});
    if !json || !args.yes && !args.dry_run {
        eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap())
    }
    if !conflicts.is_empty() && !args.dry_run {
        return Err(format!(
            "Existing files differ {conflicts:?}. Preview with --dry-run"
        ));
    }
    if !args.dry_run && (!new.is_empty() || dirs.iter().any(|d| !Path::new(d).exists())) {
        if !args.yes {
            confirm("Create missing integration files?")?
        }
        let mut created = Vec::new();
        let mut made = Vec::new();
        let result = (|| -> io::Result<()> {
            for d in dirs {
                if !Path::new(d).exists() {
                    fs::create_dir(d)?;
                    made.push(d)
                }
            }
            for p in new {
                checked(p).map_err(io::Error::other)?;
                let mut file = fs::File::create_new(p)?;
                created.push(p);
                file.write_all(files[p].as_bytes())?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            for p in created {
                let _ = fs::remove_file(p);
            }
            for d in made.into_iter().rev() {
                let _ = fs::remove_dir(d);
            }
            return Err(e.to_string());
        }
    }
    if json {
        println!("{summary}")
    }
    Ok(())
}
