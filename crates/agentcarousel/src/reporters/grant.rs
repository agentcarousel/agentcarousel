//! Local operator declarations. Project files and run approvals cannot opt in.
use serde::Deserialize;
use std::{
    env,
    path::{Path, PathBuf},
};

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Field {
    Timing,
    Tokens,
    Settings,
    Grid,
    Digest,
    Identity,
    Job,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    purpose: String,
    pub destination: PathBuf,
    expires_unix: i64,
    fields: Vec<Field>,
    #[serde(default)]
    alias: Option<Alias>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alias {
    model_sha256: String,
    name: String,
}

impl Grant {
    pub fn allows(&self, field: Field) -> bool {
        self.fields.contains(&field)
    }

    pub fn current(&self) -> bool {
        self.expires_unix > chrono::Utc::now().timestamp() && private(&self.destination)
    }

    pub fn needs_model(&self) -> bool {
        self.alias.is_some() || self.allows(Field::Digest)
    }

    pub fn alias(&self, model_hash: &str) -> Option<String> {
        let alias = self.alias.as_ref()?;
        (alias.model_sha256 == model_hash).then(|| alias.name.clone())
    }

    pub fn load() -> Option<Self> {
        let raw = env::var_os("AGENTCAROUSEL_CALL_GRANT")?;
        let path = env::var_os("AGENTCAROUSEL_METRICS_DB")
            .map(PathBuf::from)
            .unwrap_or_else(super::history_path);
        let grant = raw
            .to_str()
            .and_then(|s| serde_json::from_str::<Self>(s).ok())
            .filter(|g| g.valid(&path));
        if grant.is_none() {
            eprintln!("warning: inference measurements unavailable. Check permission, expiry and private storage.");
        }
        grant
    }

    fn valid(&self, path: &Path) -> bool {
        self.purpose == "local-diagnostics"
            && self.allows(Field::Timing)
            && (!self.allows(Field::Identity) || self.allows(Field::Digest))
            && self.destination == path
            && self.current()
            && env::var_os("AGENTCAROUSEL_PRIVATE_ROOT")
                .is_none_or(|root| path.parent() == Some(Path::new(&root)))
            && self.alias.as_ref().is_none_or(|a| {
                canonical_hash(&a.model_sha256)
                    && a.name.strip_prefix("model-").is_some_and(|suffix| {
                        suffix.len() == 16
                            && suffix
                                .bytes()
                                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    })
            })
    }
}

pub(super) fn canonical_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// Require a pre-existing, operator-owned private directory. Reject links in
// ancestors, SQLite sidecars and the main file. No chmod of existing data.
#[cfg(unix)]
pub(super) fn private(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(parent) = path.parent() else {
        return false;
    };
    // SAFETY: geteuid has no arguments or memory preconditions.
    let uid = unsafe { libc::geteuid() };
    let Ok(canonical) = parent.canonicalize() else {
        return false;
    };
    // macOS exposes the system temporary directory through /var.
    let system_var = cfg!(target_os = "macos")
        && parent.starts_with("/var")
        && canonical.strip_prefix("/private").ok() == parent.strip_prefix("/").ok();
    if !path.is_absolute()
        || path.file_name().is_none()
        || (canonical != parent && !system_var)
        || !parent
            .metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0)
    {
        return false;
    }
    ["", "-wal", "-shm", "-journal"].iter().all(|suffix| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        match std::fs::symlink_metadata(name) {
            Ok(m) => m.is_file() && m.nlink() == 1 && m.uid() == uid && m.mode() & 0o077 == 0,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    })
}

#[cfg(not(unix))]
pub(super) fn private(_: &Path) -> bool {
    false
}

pub(super) fn prepare(path: &Path) -> bool {
    #[cfg(unix)]
    if private(path) {
        use std::os::unix::fs::OpenOptionsExt;
        if let Err(e) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return false;
            }
        }
        return private(path);
    }
    #[cfg(not(unix))]
    let _ = path;
    false
}
