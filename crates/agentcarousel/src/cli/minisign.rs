//! Thin wrapper around the external `minisign` binary.
//!
//! Used to sign evidence manifests (`agc export --sign-key`) and to verify
//! signatures (`agc verify`). Shelling out keeps
//! key handling (including password-protected secret keys) inside minisign.

use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// Extension minisign uses for detached signatures.
pub const SIG_SUFFIX: &str = ".minisig";

/// Where users read about the move from Ed25519 (minisign) to post-quantum signatures.
pub const ED25519_ADVISORY: &str = "https://agentcarousel.com/security/ed25519-retirement";

/// Printed whenever agc produces or checks a minisign signature (spec 0.2.1, SIG-001).
pub fn ed25519_warning() -> String {
    format!(
        "agc is moving to post-quantum (ML-DSA) signatures; until then a minisign \
         (Ed25519) signature counts as an integrity check only. See {ED25519_ADVISORY}"
    )
}

#[derive(Debug)]
pub enum MinisignError {
    /// minisign ran and reported the signature as invalid.
    Invalid(String),
    /// minisign could not run, or inputs were missing.
    Runtime(String),
}

impl std::fmt::Display for MinisignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MinisignError::Invalid(msg) | MinisignError::Runtime(msg) => f.write_str(msg),
        }
    }
}

/// Path of the detached signature minisign writes for `file` by default.
pub fn default_sig_path(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_os_string();
    s.push(SIG_SUFFIX);
    PathBuf::from(s)
}

fn check_bin(bin: &str) -> Result<(), MinisignError> {
    if Path::new(bin)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(MinisignError::Runtime(
            "--minisign-bin path must not contain '..'".to_string(),
        ));
    }
    Ok(())
}

fn spawn_err(bin: &str, err: std::io::Error) -> MinisignError {
    MinisignError::Runtime(format!(
        "failed to run `{bin}`: {err}. Install minisign or pass --minisign-bin"
    ))
}

fn output_detail(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        return stderr;
    }
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Sign `file` with the minisign secret key at `secret_key`, writing
/// `<file>.minisig`. Password-protected keys prompt for the password (minisign
/// writes the prompt to stderr and reads stdin, both inherited here); for CI use
/// a key generated with `minisign -G -W`. minisign's stdout is sent to our
/// stderr so `--json` output on stdout stays parseable.
pub fn sign_file(
    bin: &str,
    secret_key: &Path,
    file: &Path,
    trusted_comment: &str,
) -> Result<PathBuf, MinisignError> {
    check_bin(bin)?;
    eprintln!("warning: {}", ed25519_warning());
    if !secret_key.exists() {
        return Err(MinisignError::Runtime(format!(
            "minisign secret key file not found: {}",
            secret_key.display()
        )));
    }
    let sig = default_sig_path(file);
    let status = Command::new(bin)
        .arg("-S")
        .arg("-s")
        .arg(secret_key)
        .arg("-m")
        .arg(file)
        .arg("-x")
        .arg(&sig)
        .arg("-t")
        .arg(trusted_comment)
        .stdin(Stdio::inherit())
        .stdout(Stdio::from(std::io::stderr()))
        .stderr(Stdio::inherit())
        .status()
        .map_err(|err| spawn_err(bin, err))?;
    if status.success() && sig.exists() {
        return Ok(sig);
    }
    Err(MinisignError::Runtime(format!(
        "minisign signing failed ({status}); see minisign output above"
    )))
}

/// Verify `file` against a detached signature (`sig`, or `<file>.minisig` when
/// `None`) using the public key at `pubkey`.
pub fn verify_file(
    bin: &str,
    file: &Path,
    sig: Option<&Path>,
    pubkey: &Path,
) -> Result<(), MinisignError> {
    check_bin(bin)?;
    if !file.exists() {
        return Err(MinisignError::Runtime(format!(
            "file not found: {}",
            file.display()
        )));
    }
    if !pubkey.exists() {
        return Err(MinisignError::Runtime(format!(
            "minisign public key file not found: {}",
            pubkey.display()
        )));
    }
    let mut cmd = Command::new(bin);
    cmd.arg("-V").arg("-m").arg(file);
    if let Some(sig) = sig {
        cmd.arg("-x").arg(sig);
    }
    cmd.arg("-p").arg(pubkey);
    let output = cmd.output().map_err(|err| spawn_err(bin, err))?;
    if output.status.success() {
        return Ok(());
    }
    Err(MinisignError::Invalid(output_detail(&output)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sig_path_appends_suffix() {
        assert_eq!(
            default_sig_path(Path::new("/x/MANIFEST.json")),
            PathBuf::from("/x/MANIFEST.json.minisig")
        );
    }

    #[test]
    fn rejects_parent_dir_bin() {
        let err = verify_file("../minisign", Path::new("a"), None, Path::new("b")).unwrap_err();
        assert!(matches!(err, MinisignError::Runtime(_)));
    }
}
