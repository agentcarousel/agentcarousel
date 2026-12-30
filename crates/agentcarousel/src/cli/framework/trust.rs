//! Approval is kept outside the checkout. Never start Python to inspect a project.
use super::*;
use crate::{
    core::{hex_util::hex_lower, IntegrationIdentity},
    runner::{AgentAdapterConfig, HttpAgentConfig},
};
use sha2::{Digest, Sha256};
use std::{env, io::Write, path::PathBuf};

#[derive(Debug, clap::Args)]
pub struct TrustArgs {
    /// Review the local integration and authorize application code.
    #[arg(long,value_parser=["local"])]
    target: String,
    /// Inspect without executing or approving.
    #[arg(long, conflicts_with = "revoke")]
    show: bool,
    /// Remove the workspace approval.
    #[arg(long)]
    revoke: bool,
}
fn digest(data: impl AsRef<[u8]>) -> String {
    hex_lower(&Sha256::digest(data))
}
fn workspace() -> Result<PathBuf, String> {
    env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|e| e.to_string())
}
fn record() -> Result<PathBuf, String> {
    let root = workspace()?;
    let home = dirs::home_dir()
        .ok_or("Missing home directory")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let dir = home.join(".agc-trust");
    if dir.starts_with(&root) || dir.is_symlink() {
        return Err("Approval storage must be outside the workspace".into());
    }
    Ok(dir.join(digest(root.as_os_str().as_encoded_bytes())))
}
fn save_record(path: PathBuf, value: &str) -> Result<(), String> {
    let dir = path.parent().unwrap();
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if !dir.exists() {
        builder
            .recursive(true)
            .create(dir)
            .map_err(|e| e.to_string())?
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    temp.write_all(value.as_bytes())
        .map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

// A register in the project can be replaced along with its checksum.
// Keep proof of the approved reading under the local user's control.
// This digest does not authorize a designer, a tool or target execution.
pub(super) fn reading(id: &str, receipt: &str, save: bool) -> Result<(), String> {
    let path = record()?.with_extension(format!("reader-{}", digest(id)));
    if save {
        return save_record(path, receipt);
    }
    if path.is_symlink()
        || !path.is_file()
        || fs::read_to_string(path).as_deref().ok() != Some(receipt)
    {
        return Err(
            "Missing or changed local reader approval. Run agc discover --preview again.".into(),
        );
    }
    Ok(())
}

fn file_hash(p: &Path) -> Result<String, String> {
    if !p.is_file() {
        return Err(format!("Missing regular file {}", p.display()));
    }
    let mut hash = Sha256::new();
    use io::Read;
    let mut reader = fs::File::open(p).map_err(|e| e.to_string())?;
    let mut buf = [0; 65536];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex_lower(&hash.finalize()))
}
fn tree(root: &str, app: bool) -> Result<String, String> {
    let mut files = BTreeMap::new();
    for e in walkdir::WalkDir::new(root).into_iter().filter_entry(|e| {
        let n = e.file_name().to_string_lossy();
        e.depth() == 0
            || n != "__pycache__"
                && (!app
                    || !n.starts_with('.')
                        && !matches!(
                            n.as_ref(),
                            "target" | "node_modules" | "venv" | "build" | "dist"
                        ))
    }) {
        let e = e.map_err(|e| e.to_string())?;
        let p = e.path();
        if e.file_type().is_symlink() && !app {
            return Err(format!("Refusing symlink {}", p.display()));
        }
        if !e.file_type().is_file() {
            continue;
        }
        if app
            && !matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("py" | "txt" | "md" | "jinja" | "yaml" | "toml")
            )
        {
            continue;
        }
        files.insert(p.to_owned(), file_hash(p)?);
    }
    Ok(digest(
        serde_json::to_vec(&files).map_err(|e| e.to_string())?,
    ))
}
pub struct Plan {
    pub adapter: AgentAdapterConfig,
    pub identity: IntegrationIdentity,
    local: String,
    info: serde_json::Value,
}
pub(in crate::cli) fn resolve() -> Result<Plan, String> {
    let p = load()?;
    let t = &p.targets.local;
    let a = &p.agents[&t.agent];
    let mut hashes = BTreeMap::new();
    hashes.insert(
        "manifest",
        digest(toml::to_string(&p).map_err(|e| e.to_string())?),
    );
    hashes.insert("mocks", tree(".agc/mocks", false)?);
    let mut runtime = PathBuf::new();
    let adapter = if a.framework == "http" {
        AgentAdapterConfig::Http(HttpAgentConfig::new(&a.entry, None, true)?)
    } else {
        let path = Path::new(".agc").join(&a.adapter);
        checked(&path)?;
        hashes.insert("adapter", file_hash(&path)?);
        checked(Path::new(".venv/bin"))?;
        let python = Path::new(".venv/bin/python");
        runtime = python.canonicalize().map_err(|_| {
            "Create .venv with Python 3.12 and install the SDK before trusting this target"
        })?;
        hashes.insert("python", file_hash(&runtime)?);
        let cfg = Path::new(".venv/pyvenv.cfg");
        checked(cfg)?;
        let cfg = fs::read_to_string(cfg).map_err(|e| e.to_string())?;
        if !cfg
            .lines()
            .any(|l| l.replace(' ', "").to_lowercase() == "include-system-site-packages=false")
        {
            return Err("Use a virtual environment without system packages".into());
        }
        // The interpreter home influences Python's import path. Bind it even when
        // the launcher bytes match across environments.
        hashes.insert(
            "environment",
            digest(
                cfg.lines()
                    .filter(|l| !l.starts_with("command "))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        );
        checked(Path::new(".venv/lib"))?;
        hashes.insert("dependencies", tree(".venv/lib", false)?);
        for lock in [
            "requirements.txt",
            "uv.lock",
            "poetry.lock",
            "pyproject.toml",
        ] {
            let file = Path::new(lock);
            checked(file)?;
            if file.exists() {
                hashes.insert(lock, file_hash(file)?);
            }
        }
        AgentAdapterConfig::Framework {
            command: vec![
                workspace()?
                    .join(python)
                    .to_str()
                    .ok_or("Invalid runtime path")?
                    .into(),
                "-I".into(),
                "-B".into(),
                // Ignore bytecode caches outside the reviewed file set.
                "-X".into(),
                "pycache_prefix=/dev/null".into(),
                path.to_str().unwrap().into(),
                a.framework.clone(),
                a.entry.clone(),
            ],
            credentials: t.credentials.clone(),
        }
    };
    let portable = digest(
        serde_json::to_vec(&("agc-agent/1", "-I -B -X pycache_prefix=/dev/null", hashes)).unwrap(),
    );
    #[cfg(unix)]
    let workspace_id = {
        use std::os::unix::fs::MetadataExt;
        let m = workspace()?.metadata().map_err(|e| e.to_string())?;
        (m.dev(), m.ino())
    };
    #[cfg(not(unix))]
    let workspace_id = ();
    let local = digest(
        serde_json::to_vec(&(workspace()?, workspace_id, &runtime, &portable))
            .map_err(|e| e.to_string())?,
    );
    let info = serde_json::json!({"target":"local","agent":t.agent,"framework":a.framework,"entry":a.entry,"adapter":a.adapter,"interpreter":runtime,"launcher":if a.framework=="http"{"POST agc-agent/1"}else{".venv/bin/python -I -B -X pycache_prefix=/dev/null"},"tool_handling":"Only observed protocol calls receive simulated results","credentials":t.credentials,"integration_sha256":portable,"workspace":workspace()?,"warning":"Application code can access files and services. Only intercepted tool calls receive simulated results. This is not a sandbox."});
    Ok(Plan {
        adapter,
        identity: IntegrationIdentity {
            framework: a.framework.clone(),
            target: "local".into(),
            application_sha256: tree(".", true)?,
            integration_sha256: portable,
        },
        local,
        info,
    })
}
fn approved(plan: &Plan) -> bool {
    if env::var_os("CI").is_some()
        || !io::stdin().is_terminal()
        || env::var_os("AGC_TRUSTED_TARGET_SHA256").is_some()
    {
        return env::var("AGC_TRUSTED_TARGET_SHA256")
            .is_ok_and(|s| s == plan.identity.integration_sha256);
    }
    record().is_ok_and(|r| !r.is_symlink() && fs::read_to_string(r).is_ok_and(|v| v == plan.local))
}
pub fn authorize() -> Result<Plan, String> {
    let plan = resolve()?;
    if !approved(&plan) {
        return Err("Untrusted integration. Run agc trust --target local interactively. In CI set AGC_TRUSTED_TARGET_SHA256 from an independently reviewed digest.".into());
    }
    Ok(plan)
}
pub fn diagnostic() -> Result<String, String> {
    let p = resolve()?;
    Ok(format!(
        "{} local target, authorized = {}",
        p.identity.framework,
        approved(&p)
    ))
}
pub fn run(args: TrustArgs, json: bool) -> Result<(), String> {
    if args.revoke {
        let path = record()?;
        if path.try_exists().map_err(|e| e.to_string())? {
            fs::remove_file(path).map_err(|e| e.to_string())?
        }
        println!("{}", serde_json::json!({"revoked":"local"}));
        return Ok(());
    }
    let mut plan = resolve()?;
    plan.info["authorized"] = approved(&plan).into();
    if json && !args.show {
        return Err("An interactive terminal is required for approval. Inspect with agc trust --target local --show".into());
    }
    if json {
        println!("{}", plan.info);
    } else {
        println!("{:#}", plan.info);
    }
    if args.show {
        return Ok(());
    }
    confirm("Authorize this integration for this workspace?")?;
    if resolve()?.local != plan.local {
        return Err("Integration changed during review".into());
    }
    save_record(record()?, &plan.local)?;
    eprintln!("Authorized. Run agc carousel");
    Ok(())
}

pub(crate) fn ensure_approved(interactive: bool) -> Result<(), String> {
    if !approved(&resolve()?) && interactive {
        run(
            TrustArgs {
                target: "local".into(),
                show: false,
                revoke: false,
            },
            false,
        )?;
    }
    authorize().map(|_| ())
}
