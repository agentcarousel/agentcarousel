//! Directory-based runtime commands. Existing projects retain their original parser.
use super::{catalog::*, design::*, protocol::Loopback, review::*, terminal};
use crate::cli::planning::{Options, Plan, Source};
use crate::{
    providers::ollama::{chat::Chat, CheckedModel, Ollama, Settings},
    runtime::contracts::ModelRequest,
};
use clap::Parser;
use serde_json::{json, Value};
use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug, Parser)]
#[command(name = "agc", about = "Test a skill or agent with a local model.")]
pub(super) struct Args {
    #[arg(value_parser=["init","discover","review","carousel"])]
    pub action: String,
    #[arg(default_value = ".")]
    pub dir: PathBuf,
    /// Select a skill, agent or local HTTP service.
    #[arg(long)]
    pub runtime: Option<Kind>,
    /// Select an installed model by its full identifier.
    #[arg(long)]
    pub model: Option<String>,
    /// Use this local model endpoint.
    #[arg(long, default_value = "http://127.0.0.1:11434")]
    pub endpoint: String,
    /// Connect to an existing loopback HTTP service without isolation credit.
    #[arg(long)]
    pub agent_endpoint: Option<String>,
    /// Propose a digest-pinned Docker image during setup.
    #[arg(long)]
    pub image: Option<String>,
    #[command(flatten)]
    pub selection: Options,
    /// Continue discovery using this saved register.
    #[arg(long)]
    pub resume: Option<String>,
    /// Approve the exact discovery request digest.
    #[arg(long)]
    pub approve_sha256: Option<String>,
    /// Accept this reviewed suite digest.
    #[arg(long)]
    pub approve_expectations: Option<String>,
    /// Permit the reviewed execution plan.
    #[arg(long)]
    pub approve_execution: Option<String>,
    /// Allow this set of model requests.
    #[arg(long)]
    pub approve_requests: Option<String>,
    /// Use a compatible passing run ID for comparison.
    #[arg(long)]
    pub approve_baseline: Option<String>,
    /// Require a compatible approved baseline for each mode.
    #[arg(long)]
    pub require_baseline: bool,

    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub no_color: bool,
    /// Choose the test mode.
    #[arg(long,value_parser=["instructions","simulated","real","all"])]
    pub mode: Option<String>,
    /// Set rotations per case and mode.
    #[arg(long,conflicts_with="repeat",value_parser=clap::value_parser!(u32).range(1..=1000))]
    pub runs: Option<u32>,
    /// List recorded directory runs.
    #[arg(long)]
    pub history: bool,
    /// Save portable evidence, including failed evaluations.
    #[arg(long)]
    pub evidence: Option<PathBuf>,
    /// Write the HTML report.
    #[arg(long)]
    pub html: Option<PathBuf>,
}

pub(super) type ResultCode<T> = Result<T, (i32, String)>;
pub(super) type Answer = ResultCode<(i32, Value)>;
impl std::ops::Deref for Args {
    type Target = Options;
    fn deref(&self) -> &Options {
        &self.selection
    }
}

pub(super) fn error(code: i32) -> impl FnOnce(String) -> (i32, String) {
    move |s| (code, s)
}
pub(super) fn invalid(message: &str) -> (i32, String) {
    (2, message.into())
}

pub(super) fn interactive(a: &Args) -> bool {
    !a.json
        && !a.ci
        && !a.preview
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var_os("CI").is_none()
}
pub(super) fn server(a: &Args, timeout: u64) -> ResultCode<Ollama> {
    Ollama::new(&a.endpoint, Duration::from_secs(timeout)).map_err(|e| (3, e.to_string()))
}
fn detect(c: &Catalog, kind: &Option<Kind>) -> ResultCode<Kind> {
    if let Some(k) = kind {
        return Ok(k.clone());
    }
    let kinds = c
        .entries
        .values()
        .collect::<std::collections::BTreeSet<_>>();
    let mut entries = kinds.into_iter();
    match (entries.next().map(String::as_str), entries.next()) {
        (Some("google-adk"), None) => Ok(Kind::GoogleAdk),
        (Some("http"), None) => Ok(Kind::Http),
        (None, _) if !c.skills.is_empty() => Ok(Kind::Builtin),
        _ => Err((3, "ambiguous project, choose --runtime".into())),
    }
}

async fn init(a: &Args, store: &Store, c: &Catalog) -> Answer {
    let runtime = detect(c, &a.runtime)?;
    let api = server(a, 60)?;
    let installed = api.installed().await.map_err(|e| (5, e.to_string()))?;
    if installed.is_empty() {
        return Err((5, "no installed local models".into()));
    }
    if interactive(a) {
        crate::cli::view::heading("Init");
        eprintln!();
        for name in c.skills.keys() {
            crate::cli::view::detail(
                "Skill",
                crate::cli::view::prompt(crate::cli::view::safe(name))
                    .bold()
                    .magenta(),
            );
        }
    }
    let selected = if let Some(raw) = &a.model {
        let id = raw
            .strip_prefix("ollama/")
            .ok_or_else(|| invalid("use ollama/<installed-id>"))?;
        installed.iter().find(|m| m.id == id)
    } else if a.ci && installed.len() == 1 {
        installed.first()
    } else if interactive(a) {
        let mut choice = terminal::ask(
            "Choose a model",
            &format!("[1–{} or list]", installed.len()),
        );
        if choice == "list" {
            for (i, p) in installed.iter().enumerate() {
                eprintln!("  {}  {}", i + 1, crate::cli::view::safe(&p.id))
            }
            choice = terminal::ask("Choose a model by number", "");
        }
        choice
            .parse::<usize>()
            .ok()
            .and_then(|i| installed.get(i.wrapping_sub(1)))
    } else {
        return Ok((
            if a.preview { 0 } else { 3 },
            json!({"runtime":runtime,"installed":installed,"next":"choose --model ollama/<installed-id>"}),
        ));
    };
    let pin = selected.ok_or((5, "selected model unavailable".into()))?;
    let options = Settings {
        temperature: Some(0.0),
        seed: Some(42),
        num_ctx: None,
        num_predict: Some(2048),
    };
    let checked = api
        .inspect(pin, options.clone(), false)
        .await
        .map_err(|e| (3, e.to_string()))?;
    if interactive(a) {
        crate::cli::view::detail(
            "Model endpoint",
            crate::cli::view::prompt("Connected").green(),
        );
    }
    let mode = if let Some(mode) = &a.mode {
        mode.clone()
    } else if interactive(a) {
        let answer = terminal::choose_mode();
        if super::pipeline::modes(&answer).is_empty() {
            return Err(invalid("unknown mode"));
        } else {
            answer
        }
    } else {
        "all".into()
    };
    let config = Config {
        mode,
        runtime: runtime.clone(),
        model: pin.clone(),
        options,
        timeout_seconds: 120,
    };
    let image = a.image.as_deref().unwrap_or(if runtime == Kind::GoogleAdk {
        "supply a digest-pinned ADK image"
    } else {
        "python@sha256:593bd06efe90efa80dc4eee3948be7c0fde4134606dd40d8dd8dbcade98e669c"
    });
    if let Some(endpoint) = &a.agent_endpoint {
        if runtime != Kind::Http {
            return Err(invalid("agent endpoint requires HTTP runtime"));
        }
        Loopback::new(endpoint).map_err(error(3))?;
    }
    let mut policy =
        if a.agent_endpoint.is_some() && c.entries.keys().all(|p| !p.ends_with("server.py")) {
            Policy::default()
        } else {
            Policy::propose(c, &runtime, image).map_err(error(3))?
        };
    if let Some(agent) = &policy.agent {
        if policy.tools.is_empty() {
            let sources = c.sources(&store.root).map_err(error(3))?;
            let functions =
                regex::Regex::new(r"(?m)^(?:async )?def ([a-zA-Z][a-zA-Z0-9_]*)\(\s*\)").unwrap();
            let literals = regex::Regex::new(r#"["'](run_[a-zA-Z_0-9]+)["']"#).unwrap();
            for (path, src) in sources {
                if !c.entries.contains_key(&path) {
                    continue;
                }
                let mut names: Vec<String> = functions
                    .captures_iter(&src)
                    .map(|v| v[1].to_string())
                    .collect();
                if runtime == Kind::Http {
                    names.extend(literals.captures_iter(&src).map(|v| v[1].to_string()));
                }
                names.sort();
                names.dedup();
                for name in names {
                    let mut spec = agent.clone();
                    spec.scope.tool = name.clone();
                    policy.tools.push(Rule{spec,description:format!("Request {name}"),simulated:json!({"exit":0,"stdout":"simulated output","stderr":"","files":{}}),mocks:Default::default(),prerequisites:vec![],max_calls:1});
                }
            }
        }
    }
    let summary = json!({"runtime":runtime,"mode":config.mode,"model":pin,"tools_supported":checked.tools,"context_limit":checked.context_limit,"defaults":checked.defaults,"skills":c.choices(),"entries":c.entries,"proposed_permissions":policy,"next":"discover"});
    if !a.preview {
        let file = store.state.join("permissions.json");
        if !file.exists() {
            write(&file, &policy).map_err(error(3))?
        }
        write(&store.state.join("config.json"), &config).map_err(error(3))?;
    }
    Ok((0, summary))
}

pub(super) async fn inspect(api: &Ollama, cfg: &Config, tools: bool) -> ResultCode<CheckedModel> {
    api.inspect(&cfg.model, cfg.options.clone(), tools)
        .await
        .map_err(|e| {
            use crate::providers::ollama::Error::*;
            let exit = match e {
                Missing | Changed => 5,
                Tools | Completion | Settings | Pin | Endpoint | Cloud => 3,
                _ => 4,
            };
            (exit, e.to_string())
        })
}
async fn discover(a: &Args, store: &Store, c: &Catalog, cfg: &Config) -> Answer {
    let sources = c.sources(&store.root).map_err(error(3))?;
    let key = store.state.join("register.json");
    let mut resume = a.resume.clone();
    loop {
        let lines = if let Some(id) = &resume {
            let lines: Vec<SourceLine> = load(&key).map_err(error(3))?;
            let actual = source_lines(&sources);
            if fingerprint(&lines) != *id
                || lines.is_empty()
                || !lines.iter().all(|s| actual.contains(s))
            {
                return Err(invalid("stale source register"));
            }
            Some(lines)
        } else {
            None
        };
        let (messages, schema) = if let Some(lines) = &lines {
            designer(c, lines)
        } else {
            reader(&sources)
        };
        let req = ModelRequest {
            messages: &messages,
            tools: &[],
        };
        let api = server(a, cfg.timeout_seconds)?;
        // Build the exact preview locally. Verify capabilities before using it.
        let model = CheckedModel {
            pin: cfg.model.clone(),
            tools: false,
            thinking: false,
            context_limit: None,
            defaults: Settings::default(),
            options: cfg.options.clone(),
        };
        let mut body = Chat::new(&api, &model, false)
            .body(&req, Some(&schema))
            .map_err(|e| (2, e.to_string()))?;
        body["think"] = json!(false);
        let stage = if lines.is_some() {
            "designer"
        } else {
            "reader"
        };
        let digest = fingerprint(&(stage, &a.endpoint, &cfg.model, &body));
        let preview = json!({"stage":stage,"destination":a.endpoint,"body":body,"model":cfg.model,"sha256":digest,"register":resume});
        let approved = if interactive(a) {
            terminal::discover(&sources, lines.as_deref(), &preview)
        } else {
            a.approve_sha256.as_deref() == Some(&digest)
        };
        if a.preview || !approved {
            return Ok((if a.preview { 0 } else { 6 }, preview));
        }
        let model = inspect(&api, cfg, false).await?;
        let mut chat = Chat::new(&api, &model, false);
        let reply = chat
            .structured(&req, &schema)
            .await
            .map_err(|e| (4, e.to_string()))?;
        if let Some(requirements) = lines {
            let cases = serde_json::from_value(reply["cases"].clone())
                .map_err(|_| invalid("invalid proposed scenarios"))?;
            let mut suite = Suite {
                inventory: fingerprint(c),
                requirements,
                cases,
            };
            suite.validate(c, &sources).map_err(error(2))?;
            if interactive(a) {
                if let Some(chosen) = terminal::choose_cases(&suite) {
                    let draft = format!("suite-{}.json", &fingerprint(&suite)[7..]);
                    write(&store.state.join(draft), &suite).map_err(error(3))?;
                    suite = chosen;
                }
            }
            let dest = store.state.join("suite.json");
            if dest.exists() {
                let old: Value = load(&dest).map_err(error(2))?;
                write(
                    &store
                        .state
                        .join(format!("suite-{}.json", &fingerprint(&old)[7..])),
                    &old,
                )
                .map_err(error(3))?;
            }
            write(&dest, &suite).map_err(error(3))?;
            return Ok((
                6,
                json!({"status":"review_required","proposed":suite.cases.len(),"next":"review","usage":chat.usage}),
            ));
        }
        let lines = register(&sources, &reply).map_err(error(2))?;
        write(&key, &lines).map_err(error(3))?;
        resume = Some(fingerprint(&lines));
        if !interactive(a) {
            return Ok((
                6,
                json!({"status":"design_required","register":resume,"requirements":lines,"usage":chat.usage,"next":"discover --resume <register> --preview"}),
            ));
        }
    }
}

fn decide(
    a: &Args,
    summary: &Value,
    key: &str,
    given: &Option<String>,
    digest: &str,
) -> ResultCode<bool> {
    if let Some(s) = given {
        if s != digest {
            return Err(invalid("review digest does not match current inputs"));
        }
        return Ok(true);
    }
    Ok(interactive(a) && terminal::confirm(&format!("Approve {key}?"), summary))
}

pub(super) struct Project {
    pub store: Store,
    pub config: Config,
    pub catalog: Catalog,
    pub policy: Policy,
    pub suite: Suite,
    pub review: Review,
    pub decisions: Decisions,
    pub plan: Plan,
    pub snapshot: String,
}
// Bind the full inventory even when a filter removes a test.
fn snapshot(store: &Store) -> Result<String, String> {
    let config: Config = load(&store.state.join("config.json"))?;
    let policy: Policy = load(&store.state.join("permissions.json"))?;
    let suite: Suite = load(&store.state.join("suite.json"))?;
    Ok(fingerprint(&(
        config,
        policy,
        suite,
        inventory(&store.root)?,
    )))
}
impl Project {
    pub fn current(&self) -> bool {
        self.store.decisions().is_ok_and(|d| d == self.decisions)
            && snapshot(&self.store).is_ok_and(|v| v == self.snapshot)
    }
    pub fn request_key(&self) -> String {
        fingerprint(&(
            &self.review.requests,
            &self.plan.source,
            &self.plan.tests,
            self.plan.repeat,
            self.plan.fail_fast,
        ))
    }
}
fn review(a: &Args, p: &mut Project) -> Answer {
    let key = p.request_key();
    let r = &p.review;
    let d = &mut p.decisions;
    let summary = json!({"suite":p.suite,"permissions":p.policy,"execution_manifest":r.manifest,
        "model":p.config.model,"settings":p.config.options,"destination":a.endpoint,"agent":a.agent_endpoint,
        "expectations_sha256":r.expectations,"execution_sha256":r.execution,"requests_sha256":key,"plan":p.plan,
        "note":"Review each source and correct suite.json or permissions.json before approving. Requests include the selected instructions, prompts, permitted tool definitions and returned data."});
    if interactive(a) {
        terminal::review(
            &p.suite,
            &summary,
            a.mode.as_deref().unwrap_or(&p.config.mode) == "instructions",
        )
    }
    if !a.preview {
        if decide(
            a,
            &summary,
            "expected behavior",
            &a.approve_expectations,
            &r.expectations,
        )? {
            d.expectations = Some(r.expectations.clone())
        }
        if decide(
            a,
            &summary,
            if p.config.runtime == Kind::Builtin {
                "model requests"
            } else {
                "model and agent requests"
            },
            &a.approve_requests,
            &key,
        )? {
            d.requests = Some(key.clone())
        }
        if let Some(id) = r
            .execution
            .as_ref()
            .filter(|_| !r.bindings.is_empty() || a.approve_execution.is_some())
        {
            if decide(
                a,
                &summary,
                "execution of the listed files in isolation",
                &a.approve_execution,
                id,
            )? {
                d.bindings = r.bindings.clone();
                d.execution = Some(id.clone())
            }
        } else if a.approve_execution.is_some() {
            return Err((3, "no valid execution plan for this platform".into()));
        }
        p.store.save(d).map_err(error(3))?;
    }
    let done =
        d.expectations.as_ref() == Some(&r.expectations) && d.requests.as_ref() == Some(&key);
    Ok((
        if done || a.preview { 0 } else { 6 },
        json!({"review":summary,"reviewed":done,"execution_approved":r.approved(d)}),
    ))
}

pub(super) async fn execute(a: &Args) -> Answer {
    if !matches!(a.action.as_str(), "review" | "carousel")
        && (a.filter.is_some()
            || a.target.is_some()
            || a.suite.is_some()
            || a.tag.is_some()
            || a.repeat.is_some()
            || a.tools.is_some()
            || a.fail_fast)
    {
        return Err(invalid("selection options require review or carousel"));
    }
    if a.action != "carousel"
        && (a.history || a.evidence.is_some() || a.html.is_some() || a.require_baseline)
        || a.action != "review"
            && (a.approve_execution.is_some()
                || a.approve_expectations.is_some()
                || a.approve_requests.is_some()
                || a.approve_baseline.is_some())
        || a.history && (a.ci || a.mode.is_some() || a.require_baseline || a.evidence.is_some())
        || a.ci && a.preview && a.action != "carousel"
        || a.html.is_some() && a.html == a.evidence
    {
        return Err(invalid("incompatible runtime options"));
    }
    let store = Store::open(&a.dir).map_err(error(3))?;
    if a.action == "carousel" && a.history {
        let result = super::report::history(&store)?;
        if let Some(path) = &a.html {
            super::report::save_html(path, &result.1)?
        }
        return Ok(result);
    }
    let c = inventory(&store.root).map_err(error(3))?;
    if a.action != "init"
        && a.image.is_some()
        && !(a.action == "carousel" && a.ci && !store.state.join("config.json").exists())
    {
        return Err(invalid("review image changes in permissions.json"));
    }
    if a.action == "init" {
        return init(a, &store, &c).await;
    }
    let config_path = store.state.join("config.json");
    if !config_path.exists() && a.action == "carousel" {
        return Ok((
            6,
            json!({"status":"review_required","started":0,"next":"Run agc init explicitly."}),
        ));
    }
    let config: Config =
        load(&config_path).map_err(|_| (3, "run agc init to choose an installed model".into()))?;
    if super::pipeline::modes(&config.mode).is_empty() {
        return Err(invalid("invalid saved mode"));
    }
    if a.runtime
        .as_ref()
        .is_some_and(|kind| kind != &config.runtime)
    {
        return Err(invalid("runtime differs from project configuration"));
    }
    config.model.validate().map_err(|e| (3, e.to_string()))?;
    if let Some(model) = &a.model {
        if model.strip_prefix("ollama/") != Some(config.model.id.as_str()) {
            return Err((5, "model differs from saved pin".into()));
        }
    }
    if let Some(url) = &a.agent_endpoint {
        if config.runtime != Kind::Http {
            return Err(invalid("agent endpoint requires HTTP runtime"));
        }
        Loopback::new(url).map_err(error(3))?;
    }
    if a.action == "discover" {
        return discover(a, &store, &c, &config).await;
    }
    let path = store.state.join("suite.json");
    if !path.exists() && a.action == "carousel" {
        return Ok((
            6,
            json!({"status":"review_required","started":0,"next":"Run agc discover or supply a reviewed suite."}),
        ));
    }
    let suite: Suite = load(&path).map_err(error(2))?;
    let policy: Policy = load(&store.state.join("permissions.json")).map_err(error(3))?;
    if a.action == "carousel" && !a.preview && (a.resume.is_some() || a.approve_sha256.is_some()) {
        return Err(invalid("discovery is complete, use review"));
    }
    let verified = Review::inspect(
        &store,
        &config,
        &c,
        &suite,
        &policy,
        (&a.endpoint, a.agent_endpoint.as_deref()),
    )
    .map_err(error(2))?;
    let snapshot = fingerprint(&(&config, &policy, &suite, &c));
    let mut opts = a.selection.clone();
    opts.repeat = opts.repeat.or(a.runs);
    if a.mode.is_some() && opts.tools.is_some() {
        return Err(invalid("choose one tool policy"));
    }
    server(a, config.timeout_seconds)?;
    let mut destinations = vec![a.endpoint.clone()];
    destinations.extend(a.agent_endpoint.clone());
    let source = Source {
        project: store
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        target: super::attempt::identity(&config.runtime).into(),
        suite: "suite.json".into(),
        binding: fingerprint(&(&snapshot, &verified.requests, &verified.bindings)),
        destinations,
        permissions: policy
            .tools
            .iter()
            .map(|r| format!("{} (max {})", r.spec.scope.tool, r.max_calls))
            .chain([
                format!("Timeout {} seconds", config.timeout_seconds),
                format!("Model {}", config.model.id),
            ])
            .collect(),
        modes: super::pipeline::modes(a.mode.as_deref().unwrap_or(&config.mode)),
        allowed: super::pipeline::modes("all"),
        repeat: None,
    };
    let mut plan = opts
        .resolve(
            source,
            suite
                .cases
                .iter()
                .map(|c| (c.id.as_str(), c.id.as_str(), std::slice::from_ref(&c.kind))),
        )
        .map_err(error(2))?;
    if plan.source.modes == [crate::runtime::observations::Mode::Instructions] {
        plan.source.permissions.drain(..policy.tools.len());
    }
    if a.agent_endpoint.is_some()
        && plan
            .source
            .modes
            .contains(&crate::runtime::observations::Mode::Real)
    {
        return Err(invalid("a host service cannot run in real mode"));
    }
    if plan.repeat > 1000 {
        return Err(invalid("directory runs support up to 1000 repetitions"));
    }
    if a.action == "carousel" && a.preview {
        if !a.json && io::stdout().is_terminal() {
            println!("{}", plan.display())
        }
        return Ok((0, json!({"plan":plan,"started":0,"status":"preview"})));
    }
    let mut suite = suite;
    suite.cases = plan
        .indices
        .iter()
        .map(|&i| suite.cases[i].clone())
        .collect();
    let verified = if plan.tests.len() == plan.total {
        verified
    } else {
        Review::inspect(
            &store,
            &config,
            &c,
            &suite,
            &policy,
            (&a.endpoint, a.agent_endpoint.as_deref()),
        )
        .map_err(error(2))?
    };
    let decisions = store.decisions().map_err(error(3))?;
    let mut p = Project {
        store,
        config,
        catalog: c,
        policy,
        suite,
        review: verified,
        decisions,
        plan,
        snapshot,
    };
    if let Some(id) = a.approve_baseline.as_deref() {
        if a.action != "review" {
            return Err(invalid("use review to approve a baseline"));
        }
        return super::run::approve(a, &mut p, id);
    }
    if a.action == "carousel"
        && !a.preview
        && !a.history
        && interactive(a)
        && (p.decisions.requests.as_ref() != Some(&p.request_key())
            || p.decisions.expectations.as_ref() != Some(&p.review.expectations))
    {
        let (code, summary) = review(a, &mut p)?;
        if code != 0 {
            return Ok((code, summary));
        }
    }
    if a.action == "review" || a.preview {
        return review(a, &mut p);
    }
    super::pipeline::evaluate(a, &p).await
}

pub(super) fn parse(args: &[String]) -> Option<Result<Args, clap::Error>> {
    let action = args.iter().skip(1).find(|s| !s.starts_with('-'))?;
    if !matches!(action.as_str(), "init" | "discover" | "review" | "carousel")
        || args.iter().any(|s| s.split('=').next() == Some("--replay"))
    {
        return None;
    }
    let parsed = Args::try_parse_from(args);
    let explicit = args.iter().any(|s| {
        matches!(
            s.split('=').next().unwrap_or(""),
            "--runtime"
                | "--mode"
                | "--approve-execution"
                | "--approve-expectations"
                | "--approve-requests"
                | "--approve-baseline"
                | "--agent-endpoint"
                | "--image"
        )
    });
    if action == "carousel"
        && args
            .iter()
            .any(|arg| arg.split('=').next() == Some("--approve-plan"))
        && !explicit
    {
        return None;
    }
    if explicit {
        return Some(parsed);
    }
    if let Ok(a) = &parsed {
        let dir = &a.dir;
        if action == "carousel" && !a.history {
            let project = dir.join(".agc/project.toml").exists();
            let runtime = dir.join(".agc/runtime/config.json").is_file();
            if a.suite.as_deref().is_some_and(|s| s != "suite.json")
                || matches!(a.target.as_deref(), Some("local" | "skill" | "fixture"))
            {
                return None;
            }
            if project && runtime && a.suite.is_none() && a.target.is_none() {
                return Some(Err(clap::Error::raw(clap::error::ErrorKind::ArgumentConflict,"Multiple projects found. Please choose --suite fixtures or --suite suite.json.")));
            }
        }
        if dir.join(".agc/runtime/config.json").is_file()
            || (!dir.join(".agc/project.toml").exists()
                && (action == "init" || a.ci)
                && (a.model.is_some()
                    || a.preview
                    || dir != Path::new(".")
                    || interactive(a)
                    || a.ci)
                && inventory(dir).is_ok())
        {
            return Some(parsed);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_directory_and_replay_keep_their_parser() {
        let tmp = tempfile::tempdir().unwrap();
        let mut args = vec![
            "agc".to_owned(),
            "init".into(),
            tmp.path().display().to_string(),
        ];
        let path = tmp.path().join("SKILL.md");
        std::fs::write(&path, "---\nname: review\n---\nReview.").unwrap();
        assert!(parse(&args).is_none());
        std::fs::write(
            &path,
            "---\nname: review\ndescription: Review parcels.\n---\nReview.",
        )
        .unwrap();
        assert!(parse(&args).unwrap().is_ok());
        std::fs::create_dir(tmp.path().join(".agc")).unwrap();
        std::fs::write(tmp.path().join(".agc/project.toml"), "").unwrap();
        assert!(parse(&args).is_none());
        args[1] = "carousel".into();
        args.push("--replay=one".into());
        assert!(parse(&args).is_none());
    }
}
