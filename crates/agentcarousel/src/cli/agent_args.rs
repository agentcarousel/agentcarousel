//! The flags that select the agent under test, shared by every command that runs one.
use crate::runner::{AgentAdapterConfig, GenerationMode, HttpAgentConfig};

// `--agent-cmd`, `--agent-url`, `--agent-token-env` and `--allow-loopback-agent-http`.
// Plain comments, not doc comments: clap turns an Args struct's doc comment into the about
// text of every command it is added to.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct AgentArgs {
    /// Run the agent under test as a subprocess speaking the `agc-agent/1` JSON-lines
    /// protocol, instead of sending the prompt to a model. Tool calls the agent makes are
    /// recorded as observed and answered from the mocks directory. Requires
    /// --execution-mode live. Quoted like a shell command: --agent-cmd "python agent.py".
    #[arg(help_heading = "Agent", long = "agent-cmd", value_name = "CMD")]
    pub agent_cmd: Option<String>,
    /// POST agc-agent/1 messages to this exact URL. Requires --execution-mode live.
    #[arg(
        help_heading = "Agent",
        long,
        value_name = "URL",
        conflicts_with = "agent_cmd"
    )]
    pub agent_url: Option<String>,
    /// Environment variable containing the HTTP agent bearer token.
    #[arg(
        help_heading = "Agent",
        long,
        value_name = "VAR",
        requires = "agent_url"
    )]
    pub agent_token_env: Option<String>,
    /// Permit cleartext HTTP to a literal loopback IP for a local agent.
    #[arg(help_heading = "Agent", long, requires = "agent_url")]
    pub allow_loopback_agent_http: bool,
}

impl AgentArgs {
    /// True when an agent was selected with `--agent-cmd` or `--agent-url`.
    pub fn is_set(&self) -> bool {
        self.agent_cmd.is_some() || self.agent_url.is_some()
    }

    /// The adapter to run, or `None` when no agent was selected. Agents need live mode.
    pub fn adapter_config(
        &self,
        mode: GenerationMode,
    ) -> Result<Option<AgentAdapterConfig>, String> {
        if self.is_set() && !matches!(mode, GenerationMode::Live) {
            return Err("agent adapters require --execution-mode live".into());
        }
        if let Some(endpoint) = &self.agent_url {
            let http = HttpAgentConfig::new(
                endpoint,
                self.agent_token_env.as_deref(),
                self.allow_loopback_agent_http,
            )?;
            return Ok(Some(AgentAdapterConfig::Http(http)));
        }
        let Some(raw) = self.agent_cmd.as_deref() else {
            return Ok(None);
        };
        let command =
            shlex::split(raw).ok_or_else(|| format!("--agent-cmd could not be parsed: {raw}"))?;
        if command.is_empty() || command[0].trim().is_empty() {
            return Err("agent command is empty".to_string());
        }
        Ok(Some(AgentAdapterConfig::Stdio { command }))
    }
}
