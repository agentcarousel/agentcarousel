use serde::Deserialize;

use super::config::ResolvedConfig;

const LOCAL_CONFIG_FILE: &str = "agentcarousel.local.toml";

#[derive(Debug, Default, Deserialize)]
pub struct LocalProfile {
    pub generator: Option<LocalGeneratorSettings>,
    pub judge: Option<LocalJudgeSettings>,
}

#[derive(Debug, Deserialize)]
pub struct LocalGeneratorSettings {
    pub model: Option<String>,
    pub endpoint: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LocalJudgeSettings {
    pub model: Option<String>,
    pub endpoint: Option<String>,
}

impl LocalProfile {
    /// Load `agentcarousel.local.toml` from the current working directory. An absent file
    /// gives the default (no-op) profile; a file that doesn't parse is an error, so a typo
    /// never silently drops a model or endpoint override.
    pub fn try_load() -> Result<Self, String> {
        let Ok(contents) = std::fs::read_to_string(LOCAL_CONFIG_FILE) else {
            return Ok(Self::default());
        };
        Self::parse(&contents)
    }

    fn parse(contents: &str) -> Result<Self, String> {
        toml::from_str(contents).map_err(|err| format!("invalid {LOCAL_CONFIG_FILE}: {err}"))
    }

    /// Merge non-`None` fields from this local profile into `config`.
    ///
    /// The merge order is: CLI flag > local profile > agentcarousel.toml defaults.
    /// CLI flags take precedence at the command level; this function handles the
    /// layer between agentcarousel.toml and the command-line.
    pub fn apply_to(&self, config: &mut ResolvedConfig) {
        if let Some(gen) = &self.generator {
            if let Some(model) = &gen.model {
                config.generator.model = model.clone();
            }
            if let Some(endpoint) = &gen.endpoint {
                config.generator.endpoint = Some(endpoint.clone());
            }
        }
        if let Some(judge) = &self.judge {
            if let Some(model) = &judge.model {
                config.judge.model = model.clone();
            }
            if let Some(endpoint) = &judge.endpoint {
                config.judge.endpoint = Some(endpoint.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile_from_toml(s: &str) -> LocalProfile {
        toml::from_str(s).unwrap()
    }

    #[test]
    fn empty_toml_gives_default() {
        let p: LocalProfile = toml::from_str("").unwrap();
        assert!(p.generator.is_none());
        assert!(p.judge.is_none());
    }

    #[test]
    fn apply_to_sets_generator_model_and_endpoint() {
        let p = profile_from_toml(
            r#"
[generator]
model    = "ollama/gemma4"
endpoint = "http://localhost:11434/api/generate"
"#,
        );
        let mut config = ResolvedConfig::default();
        p.apply_to(&mut config);
        assert_eq!(config.generator.model, "ollama/gemma4");
        assert_eq!(
            config.generator.endpoint.as_deref(),
            Some("http://localhost:11434/api/generate")
        );
    }

    #[test]
    fn apply_to_sets_judge_model() {
        let p = profile_from_toml(
            r#"
[judge]
model = "ollama/gemma4"
"#,
        );
        let mut config = ResolvedConfig::default();
        p.apply_to(&mut config);
        assert_eq!(config.judge.model, "ollama/gemma4");
    }

    #[test]
    fn apply_to_sets_judge_endpoint() {
        let p = profile_from_toml(
            r#"
[judge]
endpoint = "http://localhost:11434/api/chat"
"#,
        );
        let mut config = ResolvedConfig::default();
        p.apply_to(&mut config);
        assert_eq!(
            config.judge.endpoint.as_deref(),
            Some("http://localhost:11434/api/chat")
        );
    }

    #[test]
    fn unparseable_profile_is_an_error_naming_the_file() {
        let err = LocalProfile::parse("[judge\nmodel = 1").unwrap_err();
        assert!(err.starts_with("invalid agentcarousel.local.toml"), "{err}");
    }
}
