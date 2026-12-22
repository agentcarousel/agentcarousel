use clap::Parser;
use console::style;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use ulid::Ulid;

use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};

const REPO: &str = "agentcarousel/agentcarousel";
const API_BASE: &str = "https://api.github.com";
const DL_BASE: &str = "https://github.com";

#[derive(Debug, Parser)]
/// Check for a newer release and install it.
pub struct UpdateArgs {
    /// Print whether an update is available without installing it.
    #[arg(long)]
    pub check: bool,
    /// Skip the confirmation prompt (useful for CI/non-interactive shells).
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Ignored. Kept so 0.9.x scripts that pass `--feature dashboard` still parse.
    #[arg(long = "feature", value_name = "FEATURE", hide = true)]
    pub features: Vec<String>,
}

/// Printed after any failed update. Installs from 0.12.x and earlier cannot print this
/// themselves: they look for an `agentcarousel` file in the archive and fail on 0.13.0.
const REINSTALL_HELP: &str = "\
If `agc update` keeps failing (for example on a version older than 0.13), reinstall instead:
  Homebrew:  brew update && brew upgrade agentcarousel
  Installer: curl -fsSL https://install.agentcarousel.com | sh
  Cargo:     cargo install agentcarousel --locked --force
Your history, config and fixtures are not touched.";

pub fn run_update(args: UpdateArgs, json: bool) -> i32 {
    match update(args, json) {
        Ok((status, latest)) => {
            if json {
                JsonOutput::ok(
                    "update",
                    serde_json::json!({
                        "status": status,
                        "current": env!("CARGO_PKG_VERSION"),
                        "latest": latest,
                    }),
                )
                .print();
            }
            ExitCode::Ok.as_i32()
        }
        Err(e) if json => {
            JsonOutput::err(
                "update",
                JsonError::new("update_error", e).with_suggestions(["agc update --check".into()]),
            )
            .print();
            ExitCode::RuntimeError.as_i32()
        }
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!("{REINSTALL_HELP}");
            ExitCode::RuntimeError.as_i32()
        }
    }
}

fn update(args: UpdateArgs, json: bool) -> Result<(&'static str, String), String> {
    let current = env!("CARGO_PKG_VERSION");

    let tag = fetch_latest_tag()?;
    let latest = tag.trim_start_matches('v');

    if !args.features.is_empty() {
        eprintln!("note: --feature is ignored; release binaries no longer include the dashboard.");
    }
    if current == latest {
        if !json {
            println!("agc {current} is already up to date.");
        }
        return Ok(("current", latest.into()));
    }
    if args.check {
        if !json {
            println!("update available: {current} → {latest}  (run `agc update` to install)");
        }
        return Ok(("available", latest.into()));
    }
    if !json {
        println!("update available: {current} → {latest}");
    }

    if !args.yes && (json || !confirm_prompt()?) {
        if !json {
            println!("aborted.");
        }
        return Ok(("aborted", latest.into()));
    }

    let triple = target_triple()?;
    let asset = asset_name(&tag, triple);
    let tarball_url = format!("{DL_BASE}/{REPO}/releases/download/{tag}/{asset}");
    let sums_url = format!("{DL_BASE}/{REPO}/releases/download/{tag}/SHA256SUMS");

    if !json {
        println!("downloading {asset}...");
    }
    let tarball = http_get_bytes(&tarball_url)?;

    require_checksum(&tarball, &asset, http_get_string(&sums_url))?;

    let binary = extract_binary_from_tarball(&tarball)?;

    let current_exe =
        std::env::current_exe().map_err(|e| format!("could not locate current executable: {e}"))?;

    atomic_replace(&current_exe, &binary)?;

    if !json {
        println!("updated to agc {latest}.");
        print_whats_new(latest);
    }
    Ok(("updated", latest.into()))
}

/// One archive per target, holding the `agc` binary.
fn asset_name(tag: &str, triple: &str) -> String {
    format!("agentcarousel-{tag}-{triple}.tar.gz")
}

fn fetch_latest_tag() -> Result<String, String> {
    let url = format!("{API_BASE}/repos/{REPO}/releases/latest");
    let body = http_get_string(&url)?;
    let json: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| format!("failed to parse GitHub API response: {e}"))?;
    json.get("tag_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "GitHub API response missing tag_name".to_string())
}

/// Release asset triple for this binary. Linux keeps the C library it was
/// built for, so a static musl install (Alpine, older glibc) updates to musl.
fn target_triple() -> Result<&'static str, String> {
    let musl = cfg!(target_env = "musl");
    match (std::env::consts::OS, std::env::consts::ARCH, musl) {
        ("linux", "x86_64", false) => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "x86_64", true) => Ok("x86_64-unknown-linux-musl"),
        ("linux", "aarch64", false) => Ok("aarch64-unknown-linux-gnu"),
        ("linux", "aarch64", true) => Ok("aarch64-unknown-linux-musl"),
        ("macos", "x86_64", _) => Ok("x86_64-apple-darwin"),
        ("macos", "aarch64", _) => Ok("aarch64-apple-darwin"),
        (os, arch, _) => Err(format!("unsupported platform: {os}/{arch}")),
    }
}

fn http_client() -> reqwest::blocking::Client {
    crate::core::tls::blocking_client_builder(crate::core::tls::Policy::PreferPq)
        .user_agent("agentcarousel-cli")
        .build()
        .expect("failed to build HTTP client")
}

fn http_get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = http_client()
        .get(url)
        .send()
        .map_err(|e| format!("request failed ({url}): {e}"))?
        .error_for_status()
        .map_err(|e| format!("HTTP error ({url}): {e}"))?;
    let bytes = resp
        .bytes()
        .map_err(|e| format!("failed to read response body: {e}"))?;
    Ok(bytes.to_vec())
}

fn http_get_string(url: &str) -> Result<String, String> {
    http_client()
        .get(url)
        .send()
        .map_err(|e| format!("request failed ({url}): {e}"))?
        .error_for_status()
        .map_err(|e| format!("HTTP error ({url}): {e}"))?
        .text()
        .map_err(|e| format!("failed to read response body: {e}"))
}

/// Fail closed: an update is installed only when SHA256SUMS was fetched and
/// lists a matching digest for the downloaded asset.
fn require_checksum(
    data: &[u8],
    asset_name: &str,
    sums: Result<String, String>,
) -> Result<(), String> {
    let sums = sums.map_err(|err| {
        format!("refusing to install {asset_name}: could not fetch SHA256SUMS to verify it ({err})")
    })?;
    verify_checksum(data, asset_name, &sums)
}

fn verify_checksum(data: &[u8], asset_name: &str, sums: &str) -> Result<(), String> {
    let expected = sums
        .lines()
        .find_map(|line| {
            let mut parts = line.splitn(2, ' ');
            let hash = parts.next()?;
            let name = parts.next()?.trim_start_matches([' ', '*']);
            (name == asset_name).then(|| hash.to_string())
        })
        .ok_or_else(|| format!("no checksum entry found for {asset_name} in SHA256SUMS"))?;

    let mut hasher = Sha256::new();
    hasher.update(data);
    let got = crate::core::hex_util::hex_lower(hasher.finalize().as_ref());

    if got != expected {
        return Err(format!(
            "checksum mismatch for {asset_name}\n  expected: {expected}\n  got:      {got}"
        ));
    }
    Ok(())
}

fn extract_binary_from_tarball(tarball: &[u8]) -> Result<Vec<u8>, String> {
    let gz = flate2::read::GzDecoder::new(tarball);
    let mut archive = tar::Archive::new(gz);

    for entry in archive
        .entries()
        .map_err(|e| format!("failed to read tarball entries: {e}"))?
    {
        let mut entry = entry.map_err(|e| format!("failed to read tarball entry: {e}"))?;
        let is_binary = entry
            .path()
            .ok()
            .and_then(|p| p.file_name().map(|n| n == "agc"))
            .unwrap_or(false);
        if is_binary {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .map_err(|e| format!("failed to read binary from tarball: {e}"))?;
            return Ok(bytes);
        }
    }

    Err("archive did not contain an `agc` binary at its root".to_string())
}

fn atomic_replace(current_exe: &std::path::Path, new_binary: &[u8]) -> Result<(), String> {
    let parent = current_exe.parent().ok_or_else(|| {
        "could not determine parent directory of the current executable".to_string()
    })?;

    let tmp = parent.join(format!(".agentcarousel-update.{}", Ulid::new()));

    std::fs::write(&tmp, new_binary)
        .map_err(|e| format!("failed to write update to {}: {e}", tmp.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&tmp, perms)
            .map_err(|e| format!("failed to set permissions on update binary: {e}"))?;
    }

    std::fs::rename(&tmp, current_exe).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("failed to replace binary at {}: {e}", current_exe.display())
    })?;

    Ok(())
}

fn print_whats_new(version: &str) {
    let Some(items) = whats_new(version) else {
        return;
    };
    println!();
    println!(
        "  {} {}",
        style("⚡ what's new in").cyan().bold(),
        style(format!("v{version}")).cyan().bold()
    );
    println!();
    for (cmd, desc) in items {
        println!("  {}  {}", style(cmd).green().bold(), style(desc).dim());
    }
    println!();
}

fn whats_new(version: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match version {
        "0.6.0" => Some(&[
            ("agc generate  ", "scaffold fixture cases with an LLM"),
            (
                "agc compare   ",
                "CI regression gate — exits 1 on score drop",
            ),
            (
                "agc dashboard ",
                "embedded web UI @ :7421 — history, diffs, judge review",
            ),
            (
                "--json        ",
                "structured {ok, data} envelope on every command",
            ),
        ]),
        _ => None,
    }
}

fn confirm_prompt() -> Result<bool, String> {
    print!("install update? [y/N] ");
    io::stdout()
        .flush()
        .map_err(|e| format!("stdout flush error: {e}"))?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("failed to read input: {e}"))?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sums_for(data: &[u8], name: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        format!(
            "{}  {name}\n",
            crate::core::hex_util::hex_lower(hasher.finalize().as_ref())
        )
    }

    #[test]
    fn asset_is_the_single_unsuffixed_archive() {
        assert_eq!(
            asset_name("v1.2.3", "x86_64-unknown-linux-musl"),
            "agentcarousel-v1.2.3-x86_64-unknown-linux-musl.tar.gz"
        );
    }

    #[test]
    fn checksum_is_required() {
        let err = require_checksum(b"bin", "a.tar.gz", Err("HTTP 404".to_string())).unwrap_err();
        assert!(err.contains("refusing to install"), "{err}");
    }

    #[test]
    fn checksum_entry_must_exist_and_match() {
        let sums = sums_for(b"bin", "other.tar.gz");
        assert!(require_checksum(b"bin", "a.tar.gz", Ok(sums)).is_err());
        let sums = sums_for(b"bin", "a.tar.gz");
        assert!(require_checksum(b"tampered", "a.tar.gz", Ok(sums.clone())).is_err());
        require_checksum(b"bin", "a.tar.gz", Ok(sums)).unwrap();
    }

    #[cfg(all(target_os = "linux", target_env = "musl"))]
    #[test]
    fn musl_builds_update_to_musl() {
        assert!(target_triple().unwrap().ends_with("-linux-musl"));
    }
}
