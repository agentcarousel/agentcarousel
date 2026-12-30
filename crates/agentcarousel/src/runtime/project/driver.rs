use super::super::{
    contracts::*,
    observations::{Event, Mode, Responsibility},
    permissions::ApprovedExecution,
};
use super::{catalog::Catalog, docker::Container, protocol::*};
use serde_json::{json, Value};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    time::timeout,
};

pub(super) enum Backend {
    Builtin,
    Service(Loopback),
    Isolated(Box<ApprovedExecution>),
}

pub(super) struct Driver<'a> {
    pub catalog: &'a Catalog,
    pub current: &'a (dyn Fn() -> bool + Sync),
    pub backend: Backend,
    pub mode: Mode,
    pub invocation: String,
    pub target: super::environment::Selected,
    pub tools: Vec<ToolDefinition>,
    pub direct: Option<String>,
}

struct Bridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    container: Container,
}

impl Bridge {
    async fn start(approval: ApprovedExecution) -> Result<Self, String> {
        let container = timeout(Duration::from_secs(30), Container::open(&approval))
            .await
            .map_err(|_| "sandbox setup timeout")??;
        let mut cmd = container.command(include_str!("bridge.py"));
        cmd.arg(serde_json::to_string(&approval.plan().spec().entry).map_err(|_| "invalid entry")?);
        let mut child = cmd
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "could not start agent")?;
        let stdin = child.stdin.take().ok_or("missing bridge input")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("missing bridge output")?);
        Ok(Self {
            child,
            stdin,
            stdout,
            container,
        })
    }
    async fn exchange(&mut self, frame: &Frame) -> Result<Frame, String> {
        let mut bytes = serde_json::to_vec(frame).map_err(|_| "invalid message")?;
        if bytes.len() > 1048575 {
            return Err("message limit".into());
        }
        bytes.push(b'\n');
        self.stdin
            .write_all(&bytes)
            .await
            .map_err(|_| "bridge closed")?;
        let mut reply = Vec::new();
        (&mut self.stdout)
            .take(1048577)
            .read_until(b'\n', &mut reply)
            .await
            .map_err(|_| "bridge interrupted")?;
        if reply.len() > 1048576 || reply.last() != Some(&b'\n') {
            return Err("incomplete bridge frame".into());
        }
        serde_json::from_slice(&reply).map_err(|_| "malformed bridge message".into())
    }
    async fn finish(mut self) -> Result<(), String> {
        drop(self.stdin);
        let status = timeout(Duration::from_secs(4), self.child.wait()).await;
        self.container.close().await?;
        if !matches!(status,Ok(Ok(s)) if s.success()) {
            return Err("agent failed to exit".into());
        }
        Ok(())
    }
}

const MAX_TURNS: usize = 12;
fn invalid(s: &str) -> AttemptError {
    AttemptError::Runtime(s.to_string())
}

impl AgentRuntime for Driver<'_> {
    type Input = String;
    type Report = Event;
    async fn run<P, E, R>(
        self,
        prompt: String,
        session: &mut Session<P, E, R>,
    ) -> AttemptResult<String>
    where
        P: ModelProvider,
        E: ExecutionEnvironment,
        R: ObservationRecorder<Report = Event, Metadata = P::Metadata, Capture = E::Capture>,
    {
        let check = || {
            if (self.current)() {
                Ok(())
            } else {
                Err(invalid("review required"))
            }
        };
        check()?;
        let mut instruction = String::new();
        let mut selected = self.direct;
        if selected.is_none() && !self.catalog.skills.is_empty() {
            session.report(Event::CatalogSupplied {
                skills: self
                    .catalog
                    .skills
                    .values()
                    .map(|s| s.source.clone())
                    .collect(),
            })?;
            let items = serde_json::to_string(&self.catalog.choices())
                .map_err(|_| invalid("bad catalog"))?;
            let messages=[ChatMessage::System(format!("Choose one skill by name. Return JSON with skill set to the name, or null for no match or when clarification is required. Catalog: {items}")),ChatMessage::User(prompt.clone())];
            let selection = session
                .consult(ModelRequest {
                    messages: &messages,
                    tools: &[],
                })
                .await?;
            let choice: Value =
                serde_json::from_str(&selection.text).map_err(|_| invalid("invalid selection"))?;
            selected = choice["skill"].as_str().map(str::to_owned);
        }
        let target = if self.catalog.skills.is_empty() {
            Some("agent".to_owned())
        } else {
            selected.clone()
        };
        self.target
            .set(target)
            .map_err(|_| invalid("reused attempt"))?;
        let mut tools = self.tools;
        if let Some(name) = &selected {
            let Some(skill) = self.catalog.skills.get(name) else {
                return Ok("Unknown skill selected".into());
            };
            let s = self
                .catalog
                .selected(name, &skill.source.sha256)
                .map_err(AttemptError::Runtime)?;
            session.report(Event::SkillLoaded {
                instruction: s.source.clone(),
            })?;
            instruction = s.text.clone();
            tools.retain(|t| {
                s.scripts.contains_key(&t.name) || !matches!(&self.backend, Backend::Builtin)
            });
        } else if !self.catalog.skills.is_empty() {
            tools.clear();
        }
        if self.mode == Mode::Instructions {
            tools.clear()
        }
        let mut history = vec![];
        let mut peer = None;
        let mut bridge = None;
        match self.backend {
            Backend::Builtin => {
                if let Some(name) = &selected {
                    session.report(Event::InstructionsSupplied {
                        instruction: self.catalog.skills[name].source.clone(),
                    })?;
                }
                history.push(ChatMessage::System(instruction));
                history.push(ChatMessage::User(prompt));
                for _ in 0..MAX_TURNS {
                    check()?;
                    let reply = session
                        .consult(ModelRequest {
                            messages: &history,
                            tools: &tools,
                        })
                        .await?;
                    if reply.requests.is_empty() {
                        return Ok(reply.text);
                    }
                    let mut results = Vec::new();
                    for call in &reply.requests {
                        check()?;
                        results.push(session.submit(call).await?)
                    }
                    history.push(ChatMessage::Assistant(reply));
                    history.extend(results);
                }
                return Err(invalid("turn limit"));
            }
            Backend::Service(http) => peer = Some(http),
            Backend::Isolated(approval) => {
                check()?;
                bridge = Some(
                    Bridge::start(*approval)
                        .await
                        .map_err(AttemptError::Runtime)?,
                )
            }
        }
        let mut channel = Channel::new(&self.invocation);
        let mut next = Body::Open {
            prompt: prompt.clone(),
            instructions: instruction.clone(),
            tools: json!(tools),
        };
        let mut turns = 0;
        let mut pending = Vec::new();
        let mut system = None;
        loop {
            check()?;
            let query = channel.send(next).map_err(AttemptError::Runtime)?;
            let frame = if let Some(bridge) = &mut bridge {
                timeout(Duration::from_secs(25), bridge.exchange(&query))
                    .await
                    .map_err(|_| invalid("agent timeout"))?
            } else {
                peer.as_ref()
                    .ok_or_else(|| invalid("agent unavailable"))?
                    .exchange(&query)
                    .await
            }
            .map_err(AttemptError::Runtime)?;
            next = match channel.receive(frame).map_err(AttemptError::Runtime)? {
                Body::Ready { .. } => Body::Continue,
                Body::Model {
                    system: request,
                    user,
                } => {
                    if turns >= MAX_TURNS || user != prompt || !pending.is_empty() {
                        return Err(invalid("invalid model exchange"));
                    }
                    if turns == 0 {
                        if let Some(name) = &selected {
                            if !request.contains(&instruction) {
                                session.report(Event::Unavailable {
                                    responsibility: Responsibility::Instructions,
                                    reason: "approved instructions missing from model context"
                                        .into(),
                                })?;
                            } else {
                                session.report(Event::InstructionsSupplied {
                                    instruction: self.catalog.skills[name].source.clone(),
                                })?;
                            }
                        }
                        system = Some(request.clone());
                        history.push(ChatMessage::System(request));
                        history.push(ChatMessage::User(user));
                    } else if system.as_ref() != Some(&request) {
                        return Err(invalid("system instruction changed"));
                    }
                    turns += 1;
                    check()?;
                    let reply = session
                        .consult(ModelRequest {
                            messages: &history,
                            tools: &tools,
                        })
                        .await?;
                    let message = Body::Reply {
                        text: reply.text.clone(),
                        calls: json!(reply.requests),
                    };
                    pending.extend(
                        reply
                            .requests
                            .iter()
                            .map(|r| (r.id.clone(), r.name.clone(), r.arguments.clone())),
                    );
                    history.push(ChatMessage::Assistant(reply));
                    message
                }
                Body::Tool {
                    id,
                    name,
                    arguments,
                } => {
                    if pending.first() != Some(&(id.clone(), name.clone(), arguments.clone())) {
                        return Err(invalid("tool did not match proposed call"));
                    }
                    pending.remove(0);
                    check()?;
                    let result = session
                        .submit(&ToolRequest {
                            id: id.clone(),
                            name,
                            arguments,
                        })
                        .await?;
                    let ChatMessage::Tool { output, .. } = &result else {
                        return Err(invalid("missing tool result"));
                    };
                    let data = match output {
                        Ok(value) => value.clone(),
                        Err(e) => json!({"error":e}),
                    };
                    history.push(result);
                    Body::Result { id, output: data }
                }
                Body::Final { text } => {
                    if let Some(bridge) = bridge {
                        bridge.finish().await.map_err(AttemptError::Runtime)?
                    }
                    return Ok(text);
                }
                _ => return Err(invalid("unexpected agent operation")),
            }
        }
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
