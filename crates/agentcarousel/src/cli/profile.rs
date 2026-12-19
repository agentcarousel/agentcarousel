//! Model choices for scenario discovery and live carousels.
use super::framework::discover::ask;
use serde_json::json;
use std::{
    env, fs,
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use toml::Table;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Provider and model, e.g. ollama/qwen2.5:7b.
    #[arg(long)]
    model: Option<String>,
    /// Ollama server or full chat/generate URL.
    #[arg(long)]
    endpoint: Option<String>,
    /// Write project settings instead of user defaults.
    #[arg(long)]
    local: bool,
    /// Print resolved settings and their sources.
    #[arg(long)]
    show: bool,
    /// Check whether the selected model is available.
    #[arg(long)]
    test: bool,
}
#[derive(Default, serde::Serialize)]
pub(super) struct Model {
    pub model: Option<String>,
    pub endpoint: Option<String>,
    model_source: String,
    endpoint_source: String,
    pub runs: u32,
    runs_source: String,
}
fn user_file() -> Result<PathBuf, String> {
    Ok(env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|p| p.join(".config")))
        .ok_or("No home directory")?
        .join("agentcarousel/config.toml"))
}
fn read(p: &Path) -> Result<Table, String> {
    match fs::read_to_string(p) {
        Ok(s) => s.parse().map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Table::new()),
        Err(e) => Err(e.to_string()),
    }
}
fn string(t: &Table, key: &str) -> Option<String> {
    t.get(key)?.as_str().map(String::from)
}
impl Model {
    fn overlay(&mut self, model: Option<String>, endpoint: Option<String>, source: &str) {
        if let Some(m) = model {
            if self
                .model
                .as_deref()
                .and_then(|s| s.split_once('/'))
                .is_some_and(|(p, _)| !m.starts_with(&format!("{p}/")))
            {
                self.endpoint = None;
                self.endpoint_source.clear();
            }
            self.model = Some(m);
            self.model_source = source.into();
        }
        if let Some(e) = endpoint {
            self.endpoint = Some(e);
            self.endpoint_source = source.into();
        }
    }
}
pub(super) fn resolve(
    role: &str,
    model: Option<String>,
    endpoint: Option<String>,
) -> Result<Model, String> {
    let mut result = Model {
        runs: 5,
        runs_source: "default".into(),
        ..Default::default()
    };
    for p in [
        user_file()?,
        PathBuf::from("agentcarousel.toml"),
        PathBuf::from("agentcarousel.local.toml"),
    ] {
        let config = read(&p)?;
        let source = p.display().to_string();
        if let Some(n) = config.get("carousel").and_then(|t| t.get("runs")) {
            result.runs_source = source.clone();
            result.runs = n
                .as_integer()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("carousel.runs must be positive")?;
        }
        if role != "judge" {
            if let Some(t) = config.get("model").and_then(|v| v.as_table()) {
                let m = string(t, "name").map(|n| {
                    format!(
                        "{}/{}",
                        string(t, "provider").unwrap_or_else(|| "ollama".into()),
                        n
                    )
                });
                result.overlay(m, string(t, "endpoint"), &source);
            }
        }
        if let Some(t) = config.get(role).and_then(|v| v.as_table()) {
            result.overlay(string(t, "model"), string(t, "endpoint"), &source);
        }
    }
    if role != "judge" {
        result.overlay(
            env::var("AGC_MODEL").ok(),
            env::var("AGC_ENDPOINT").ok(),
            "environment",
        );
    }
    result.overlay(model, endpoint, "command line");
    if result
        .model
        .as_deref()
        .is_some_and(|s| s.starts_with("ollama/"))
    {
        result.endpoint = Some(ollama(result.endpoint.as_deref())?);
        if result.endpoint_source.is_empty() {
            result.endpoint_source = "Ollama default".into()
        }
    }
    Ok(result)
}
pub(super) fn ollama(raw: Option<&str>) -> Result<String, String> {
    let mut url = reqwest::Url::parse(raw.unwrap_or("http://127.0.0.1:11434"))
        .map_err(|_| "Enter an Ollama URL including http:// or https://")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err("Use an HTTP(S) Ollama URL without credentials, query or fragment".into());
    }
    match url.path().trim_end_matches('/') {
        "" => url.set_path("/api/generate"),
        "/api/generate" => url.set_path("/api/generate"),
        "/api/chat" => url.set_path("/api/chat"),
        _ => return Err("Use the Ollama server URL, /api/generate or /api/chat".into()),
    }
    Ok(url.to_string())
}
pub(super) fn remote(url: &str) -> bool {
    !reqwest::Url::parse(url)
        .ok()
        .is_some_and(|u| matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
}
fn models(endpoint: &str) -> Result<Vec<String>, String> {
    let mut url = reqwest::Url::parse(endpoint).map_err(|e| e.to_string())?;
    url.set_path("/api/tags");
    let client = crate::core::tls::blocking_client_builder(crate::core::tls::Policy::RequirePq)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| {
            format!("Cannot reach Ollama at {endpoint}. Check the server and port. {e}")
        })?;
    let value: serde_json::Value =
        serde_json::from_reader(std::io::Read::take(response, 1024 * 1024))
            .map_err(|_| "Expected Ollama model list")?;
    Ok(value["models"]
        .as_array()
        .ok_or("Expected Ollama models")?
        .iter()
        .filter_map(|m| m["name"].as_str().map(String::from))
        .collect())
}
pub fn configure(mut a: Args, json_mode: bool) -> Result<(), String> {
    let interactive = !a.show
        && !a.test
        && a.model.is_none()
        && a.endpoint.is_none()
        && std::io::stdin().is_terminal()
        && !json_mode;
    if interactive {
        super::view::heading("Configure");
        let provider = ask("1  Ollama\n2  OpenAI\nProvider [1]")?;
        match provider.as_str() {
            "2" | "openai" => a.model = Some(format!("openai/{}", ask("OpenAI model name")?)),
            "" | "1" | "ollama" => {
                let raw = ask("Ollama server [http://127.0.0.1:11434]")?;
                let url = ollama((!raw.is_empty()).then_some(raw.as_str()))?;
                let list = models(&url)?;
                for (i, m) in list.iter().enumerate() {
                    eprintln!("  {}  {}", i + 1, super::view::safe(m))
                }
                let choice = ask("Model number or name")?;
                let name = choice
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|n| list.get(n))
                    .unwrap_or(&choice);
                if !list.contains(name) {
                    return Err("Choose an installed Ollama model".into());
                }
                a.model = Some(format!("ollama/{name}"));
                a.endpoint = Some(url);
            }
            _ => return Err("Choose ollama or openai".into()),
        }
    }
    if !a.show && !a.test && (a.model.is_some() || a.endpoint.is_some()) {
        let path = if a.local {
            PathBuf::from("agentcarousel.local.toml")
        } else {
            user_file()?
        };
        if path.is_symlink() {
            return Err("Refusing to write a symlink".into());
        }
        let mut t = read(&path)?;
        let shared = t
            .entry("model")
            .or_insert_with(|| toml::Value::Table(Table::new()))
            .as_table_mut()
            .ok_or("Expected [model] table")?;
        if let Some(m) = a.model.as_deref() {
            let (provider, name) = m
                .split_once('/')
                .filter(|(p, n)| matches!(*p, "ollama" | "openai") && !n.is_empty())
                .ok_or("Use ollama/<model> or openai/<model>")?;
            shared.insert("provider".into(), provider.into());
            shared.insert("name".into(), name.into());
            if provider == "openai" {
                shared.remove("endpoint");
            }
        }
        if let Some(url) = a.endpoint.as_deref() {
            if string(shared, "provider").as_deref() == Some("openai") {
                return Err("An endpoint override requires Ollama".into());
            }
            shared.insert("endpoint".into(), ollama(Some(url))?.into());
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        tmp.write_all(
            toml::to_string_pretty(&t)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        tmp.persist(&path).map_err(|e| e.to_string())?;
        if !json_mode {
            eprintln!("Saved {}. Next  agc init", path.display())
        }
        a.model = None;
        a.endpoint = None;
    }
    let discovery = resolve("discovery", a.model.clone(), a.endpoint.clone())?;
    let generator = resolve("generator", a.model, a.endpoint)?;
    if a.test {
        let m = discovery
            .model
            .as_deref()
            .ok_or("Run agc config to choose your model")?;
        if let Some(name) = m.strip_prefix("ollama/") {
            let available = models(discovery.endpoint.as_deref().ok_or("Missing Ollama URL")?)?;
            if !available
                .iter()
                .any(|n| n == name || n == &format!("{name}:latest"))
            {
                return Err(format!(
                    "Model {name} missing. Installed: {}",
                    available.join(", ")
                ));
            }
        } else {
            return Err("Connection testing currently supports Ollama".into());
        }
    }
    let settings = json!({"discovery":discovery,"generator":generator,"judge":resolve("judge",None,None)?,"tested":a.test});
    if json_mode {
        println!("{settings}")
    } else {
        super::view::heading("Configuration");
        eprintln!(
            "Carousel  {} rotations from {}",
            generator.runs,
            super::view::safe(&generator.runs_source)
        );
        for role in ["discovery", "generator", "judge"] {
            let r = &settings[role];
            if role == "judge" && r["model"].is_null() && r["endpoint"].is_null() {
                continue;
            }
            eprintln!(
                "{role}  {}",
                console::style(super::view::safe(r["model"].as_str().unwrap_or("unset"))).magenta()
            );
            if let Some(url) = r["endpoint"].as_str() {
                eprintln!("  {url}");
            }
            if a.show {
                for key in ["model_source", "endpoint_source"] {
                    if let Some(source) = r[key].as_str().filter(|s| !s.is_empty()) {
                        eprintln!("  {} from {source}", key.trim_end_matches("_source"));
                    }
                }
            }
        }
        if a.test {
            eprintln!("Connected. Model available.")
        }
    }
    Ok(())
}
