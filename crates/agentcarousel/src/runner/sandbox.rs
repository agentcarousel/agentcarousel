//! Per-case environment.
//!
//! A case's `env_overrides` apply to that case only. Earlier versions set them on the agc
//! process with `set_var` for the duration of the case and restored them afterwards. Cases run
//! concurrently on a multi-threaded runtime, so one case could see another's values, and an
//! interrupted case could leave them behind. [`CaseEnv`] keeps the overrides as data instead:
//! in-process lookups go through [`CaseEnv::var`], and the agent adapter passes them to its
//! child process with `Command::envs`. The agc process environment is never modified.
use std::collections::HashMap;

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("failed to apply sandbox")]
    ApplyError,
}

/// The environment one case sees: the agc process environment plus the case's overrides.
#[derive(Debug, Clone, Default)]
pub struct CaseEnv {
    overrides: HashMap<String, String>,
}

impl CaseEnv {
    /// The process environment with no overrides.
    pub fn process() -> Self {
        Self::default()
    }

    /// The environment for a case with these `env_overrides`.
    pub fn with_overrides(overrides: Option<&HashMap<String, String>>) -> Self {
        Self {
            overrides: overrides.cloned().unwrap_or_default(),
        }
    }

    /// Look up `key`: the case's override if it has one, else the process environment.
    pub fn var(&self, key: &str) -> Option<String> {
        match self.overrides.get(key) {
            Some(value) => Some(value.clone()),
            None => std::env::var(key).ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AGC_CASE_ENV_TEST_VALUE";

    fn env_for(value: &str) -> CaseEnv {
        CaseEnv::with_overrides(Some(&HashMap::from([(KEY.to_string(), value.to_string())])))
    }

    #[test]
    fn overrides_win_and_fall_back_to_the_process_environment() {
        let env = env_for("case");
        assert_eq!(env.var(KEY).as_deref(), Some("case"));
        assert_eq!(CaseEnv::process().var(KEY), None);
        assert_eq!(
            CaseEnv::process().var("PATH"),
            std::env::var("PATH").ok(),
            "lookups without an override read the process environment"
        );
    }
}
