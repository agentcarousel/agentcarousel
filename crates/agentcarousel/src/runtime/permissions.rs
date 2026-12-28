//! A user can approve one exact mapping from a tool call to a Docker workload.
//! Project files and model messages can describe a proposal, never grant authority.
//! Only an [`ApprovedExecution`] can cross the boundary to the execution backend.

use crate::core::{hex_util::hex_lower, FileDigest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
    sync::{Arc, LazyLock},
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PermissionError {
    #[error("invalid execution plan: {0}")]
    Invalid(&'static str),
    #[error("cannot safely capture the requested project files")]
    Unavailable,
    #[error("separate user approval is required for execution")]
    ApprovalRequired,
    #[error("the workspace or execution plan changed, review it again")]
    Changed,
    #[error("the requested target, tool or arguments are outside the approved scope")]
    OutOfScope,
}

/// An untrusted proposal. There are no switches for host execution, networking,
/// credentials, extra privileges, mounts, a shell or an arbitrary command.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionSpec {
    pub scope: ExecutionScope,
    pub entry: EntryPoint,
    /// Literal arguments after the entry file. Never interpolate model text.
    pub argv: Vec<String>,
    pub files: Vec<FileRule>,
    pub limits: ExecutionLimits,
    pub image: String,
}

/// One skill or application, one tool, and one exact set of named values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionScope {
    pub target: String,
    pub tool: String,
    pub arguments: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EntryPoint {
    SkillScript {
        path: String,
    },
    GoogleAdk {
        path: String,
        symbol: String,
    },
    /// A service launched inside the container. Its address is always loopback.
    LocalHttp {
        path: String,
        port: u16,
        route: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRule {
    pub path: String,
    pub access: FileAccess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileAccess {
    Read,
    /// Start with the reviewed bytes and allow changes to the sandbox copy.
    Modify,
    /// Allow a new sandbox file. Never read this path from the host.
    Create,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionLimits {
    pub cpu_millis_per_second: u32,
    pub memory_bytes: u64,
    pub processes: u32,
    pub storage_bytes: u64,
    pub output_bytes: u64,
    pub timeout_ms: u64,
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

fn relative_path(path: &str) -> bool {
    // Check the original spelling. Path::components normalizes aliases such
    // as repeated separators and embedded "." before we can reject them.
    path.len() <= 1024
        && path.split('/').all(|part| {
            !part.is_empty()
                && part.len() <= 255
                && !part.starts_with(['.', '-'])
                && !part.ends_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

fn validate_files(files: &[FileRule], entry: &str) -> Result<(), PermissionError> {
    let invalid = PermissionError::Invalid("file scope");
    if files.is_empty() || files.len() > 1024 {
        return Err(invalid);
    }
    let mut names = BTreeSet::new();
    for file in files {
        let name = file.path.to_ascii_lowercase();
        // Exclude common credential and socket names even if proposed explicitly.
        // File names cannot establish that the remaining contents are safe to share.
        let sensitive = name.split('/').any(|part| {
            matches!(
                part,
                "id_rsa"
                    | "id_dsa"
                    | "id_ecdsa"
                    | "id_ed25519"
                    | "credentials"
                    | "credentials.json"
                    | "docker.sock"
            ) || part.ends_with(".key")
                || part.ends_with(".pem")
        });
        if !relative_path(&file.path) || sensitive || !names.insert(name) {
            return Err(invalid);
        }
    }
    // No file may also be a directory, including a proposed output file.
    for name in &names {
        if name
            .match_indices('/')
            .any(|(i, _)| names.contains(&name[..i]))
        {
            return Err(invalid);
        }
    }
    if !files
        .iter()
        .any(|f| f.path == entry && f.access == FileAccess::Read)
    {
        return Err(PermissionError::Invalid("missing read-only entry file"));
    }
    Ok(())
}

fn valid_arguments(arguments: &Value, argv: &[String]) -> bool {
    // Keep the mapping finite. JSON values are matched as data. Only the
    // separate literal vector can ever become process arguments.
    arguments.as_object().is_some_and(|fields| {
        fields.len() <= 64
            && fields.iter().all(|(key, value)| {
                identifier(key)
                    && (value.is_boolean()
                        || value.is_i64()
                        || value
                            .as_str()
                            .is_some_and(|s| s.len() <= 4096 && !s.chars().any(char::is_control)))
            })
    }) && argv.len() <= 64
        && argv.iter().all(|arg| {
            !arg.is_empty()
                && arg.len() <= 1024
                && arg != ".."
                && arg != "."
                && arg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.+=".contains(&b))
        })
}

impl ExecutionSpec {
    pub(crate) fn validate(&self) -> Result<(), PermissionError> {
        use PermissionError::Invalid;
        // A conservative subset of tag-free repository names and digest pins.
        static PIN: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"^[a-z0-9]+(?:[._/-][a-z0-9]+)*@sha256:[a-f0-9]{64}$").unwrap()
        });
        if self.image.len() > 255 + "@sha256:".len() + 64 || !PIN.is_match(&self.image) {
            return Err(Invalid("image must be pinned by SHA-256 digest"));
        }
        let scope = &self.scope;
        if !relative_path(&scope.target) || scope.target.contains('/') || !identifier(&scope.tool) {
            return Err(Invalid("target or tool"));
        }
        if !valid_arguments(&scope.arguments, &self.argv) {
            return Err(Invalid("arguments"));
        }
        let entry = match &self.entry {
            EntryPoint::SkillScript { path } => path,
            EntryPoint::GoogleAdk { path, symbol }
                if path.ends_with(".py") && identifier(symbol) =>
            {
                path
            }
            EntryPoint::LocalHttp { path, port, route }
                if *port != 0
                    && (route == "/" || route.strip_prefix('/').is_some_and(relative_path)) =>
            {
                path
            }
            _ => return Err(Invalid("entry point")),
        };
        validate_files(&self.files, entry)?;
        let limits = &self.limits;
        const MIB: u64 = 1024 * 1024;
        if !(1..=8000).contains(&limits.cpu_millis_per_second)
            || !(1..=8192 * MIB).contains(&limits.memory_bytes)
            || !(1..=512).contains(&limits.processes)
            || !(1..=1024 * MIB).contains(&limits.storage_bytes)
            || !(1..=16 * MIB).contains(&limits.output_bytes)
            || !(1..=900_000).contains(&limits.timeout_ms)
        {
            return Err(Invalid("resource limits"));
        }
        Ok(())
    }
}

type InputFiles = BTreeMap<String, Vec<u8>>;

// Open one validated component at a time relative to a held descriptor. Checking
// ancestors first and then opening a joined path would permit a symlink swap.
#[cfg(unix)]
pub(super) fn open_input(directory: &File, relative: &str) -> Result<File, PermissionError> {
    use std::{
        ffi::CString,
        os::unix::io::{AsRawFd, FromRawFd},
    };
    use PermissionError::Unavailable;

    let mut file = directory.try_clone().map_err(|_| Unavailable)?;
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        let name = CString::new(part).map_err(|_| Unavailable)?;
        let mut flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
        if parts.peek().is_some() {
            flags |= libc::O_DIRECTORY;
        }
        // SAFETY: the directory descriptor and NUL-terminated component are
        // live for this call. No creation flag requires a mode argument.
        let fd = unsafe { libc::openat(file.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(Unavailable);
        }
        // SAFETY: openat returned a new owned descriptor. Transfer it once.
        file = unsafe { File::from_raw_fd(fd) };
    }
    Ok(file)
}

#[cfg(unix)]
fn capture_files(
    root: &Path,
    spec: &ExecutionSpec,
) -> Result<(String, File, InputFiles), PermissionError> {
    use std::{
        fs::OpenOptions,
        io::Read,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };
    use PermissionError::Unavailable;

    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)
        .map_err(|_| Unavailable)?;
    let metadata = directory.metadata().map_err(|_| Unavailable)?;
    let canonical = root.canonicalize().map_err(|_| Unavailable)?;
    let named = canonical.metadata().map_err(|_| Unavailable)?;
    if (named.dev(), named.ino()) != (metadata.dev(), metadata.ino()) {
        return Err(Unavailable);
    }
    let workspace = digest(
        &serde_json::to_vec(&(
            canonical.as_os_str().as_encoded_bytes(),
            metadata.dev(),
            metadata.ino(),
        ))
        .map_err(|_| Unavailable)?,
    );
    let mut files = BTreeMap::new();
    let mut remaining = spec.limits.storage_bytes.min(32 * 1024 * 1024);
    for rule in spec.files.iter().filter(|f| f.access != FileAccess::Create) {
        let file = open_input(&directory, &rule.path)?;
        let info = file.metadata().map_err(|_| Unavailable)?;
        if !info.is_file() || info.nlink() != 1 || info.dev() != metadata.dev() {
            return Err(Unavailable);
        }
        let mut bytes = Vec::new();
        file.take(remaining + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Unavailable)?;
        remaining = remaining
            .checked_sub(bytes.len() as u64)
            .ok_or(PermissionError::Invalid("input byte limit"))?;
        files.insert(rule.path.clone(), bytes);
    }
    Ok((workspace, directory, files))
}

#[cfg(not(unix))]
fn capture_files(
    _: &Path,
    _: &ExecutionSpec,
) -> Result<(String, File, InputFiles), PermissionError> {
    // Do not substitute a path-based read without equivalent confinement.
    Err(PermissionError::Unavailable)
}

#[derive(Clone)]
struct LocalBinding {
    fingerprint: String,
    // Pin the reviewed directory so its inode cannot be recycled while the
    // in-memory approval is still valid, even after a checkout is deleted.
    _directory: Arc<File>,
}

/// A reviewable snapshot. File contents and workspace identity stay local.
/// No deserializer can substitute claimed digests for the bytes we read.
pub struct ExecutionPlan {
    spec: ExecutionSpec,
    files: InputFiles,
    inputs: Vec<FileDigest>,
    digest: String,
    local_binding: LocalBinding,
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex_lower(&Sha256::digest(bytes)))
}

impl ExecutionPlan {
    /// The host selects the workspace. The candidate controls only relative names.
    pub fn capture(root: &Path, mut spec: ExecutionSpec) -> Result<Self, PermissionError> {
        spec.validate()?;
        spec.files.sort_by(|a, b| a.path.cmp(&b.path));
        let (workspace, directory, files) = capture_files(root, &spec)?;
        let inputs: Vec<_> = files
            .iter()
            .map(|(path, bytes)| FileDigest {
                path: path.clone(),
                sha256: digest(bytes),
            })
            .collect();
        // Version the fixed Docker policy as well as the variable inputs. Changes
        // to how a backend interprets an entry or enforces isolation need a bump.
        let manifest = serde_json::to_vec(&("agc-docker-plan-v1", &spec, &inputs))
            .map_err(|_| PermissionError::Invalid("cannot encode plan"))?;
        let fingerprint = digest(&manifest);
        let local_binding = digest(
            &serde_json::to_vec(&("agc-local-approval-v1", workspace, &fingerprint))
                .map_err(|_| PermissionError::Unavailable)?,
        );
        Ok(Self {
            spec,
            files,
            inputs,
            digest: fingerprint,
            local_binding: LocalBinding {
                fingerprint: local_binding,
                _directory: Arc::new(directory),
            },
        })
    }

    pub fn spec(&self) -> &ExecutionSpec {
        &self.spec
    }

    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    pub fn inputs(&self) -> &[FileDigest] {
        &self.inputs
    }

    /// Portable identity for comparing evidence. This cannot authorize execution.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// For a trusted user review channel outside the project. Keep out of exports.
    pub fn local_binding(&self) -> &str {
        &self.local_binding.fingerprint
    }
}

/// Implemented by the trusted host. Show the exact plan to the user or check
/// their separately stored local decision. Never consult a fixture, repository
/// approval flag, model reply, legacy adapter trust or proposed expectation.
pub trait ExecutionReviewer {
    fn review_execution(&mut self, plan: &ExecutionPlan) -> UserDecision;
}

pub enum UserDecision {
    Approve,
    Decline,
}

/// In-memory, initially empty. Neither the decision nor this grant can be
/// deserialized. A reviewer must make a separate decision for every new binding.
#[derive(Default)]
pub struct ExecutionTrust {
    binding: Option<LocalBinding>,
}

impl ExecutionTrust {
    pub fn review(
        &mut self,
        plan: &ExecutionPlan,
        reviewer: &mut impl ExecutionReviewer,
    ) -> Result<(), PermissionError> {
        self.revoke();
        match reviewer.review_execution(plan) {
            UserDecision::Approve => {
                self.binding = Some(plan.local_binding.clone());
                Ok(())
            }
            UserDecision::Decline => Err(PermissionError::ApprovalRequired),
        }
    }

    pub fn revoke(&mut self) {
        self.binding = None;
    }

    /// Rebuild from current inputs immediately before dispatch. Invalid or
    /// changed plans consume the grant, even if the old inputs later reappear.
    /// A bad tool request is denied without changing the reviewed policy.
    pub fn authorize(
        &mut self,
        root: &Path,
        current: ExecutionSpec,
        request: &ExecutionScope,
    ) -> Result<ApprovedExecution, PermissionError> {
        let binding = self
            .binding
            .take()
            .ok_or(PermissionError::ApprovalRequired)?;
        let plan = ExecutionPlan::capture(root, current)?;
        if plan.local_binding() != binding.fingerprint {
            return Err(PermissionError::Changed);
        }
        self.binding = Some(binding);
        if &plan.spec.scope != request {
            return Err(PermissionError::OutOfScope);
        }
        Ok(ApprovedExecution(plan))
    }
}

/// Consume this at dispatch. Copy only the contained bytes into the container.
/// Do not resolve the paths again or accept replacement command arguments.
pub struct ApprovedExecution(ExecutionPlan);

impl ApprovedExecution {
    pub fn plan(&self) -> &ExecutionPlan {
        &self.0
    }
}
