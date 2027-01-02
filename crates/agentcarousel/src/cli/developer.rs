//! Local developer views. Resolve one scoped inventory before reviewing a run.
//! These Rust values are neither a project file nor an execution credential.
//! See docs/reference.md#execution-and-evidence for the checked example and trust boundary.
use super::{framework, project, view::Layout};
use crate::core::{CaseId, CaseStatus, Message, Role, RunId};
pub use crate::runtime::observations::{EvidenceClass, Mode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, num::NonZeroU32, path::PathBuf};
use thiserror::Error;

/// Local validation failures. Correct the input or resolve and review again.
/// Never include source bytes, destinations or credentials in diagnostics.
#[derive(Debug, Error, PartialEq)]
pub enum Error {
    #[error("Supply a nonblank definition and exact identifiers")]
    Invalid,
    #[error("Choose a unique name@version in this project")]
    Reference,
    #[error("Use a supported binding for the selected project and setup")]
    Unsupported,
    #[error("Review the current local configuration and adapter trust")]
    Trust,
    #[error(
        "Source moved from line {old} to line {new}. Review the updated binding before running."
    )]
    Moved { old: u32, new: u32 },
    #[error("Review the changed assignment, source or run settings before running")]
    Changed,
    #[error("Use one trial outcome and the recorded observations for each required action")]
    Evidence,
    #[error("Cannot evaluate “{test}”\n\n{reason}\n\n  Required capability   {channel}\n  Affected assertion    {field}\n\n{action}")]
    Capability {
        test: String,
        reason: &'static str,
        channel: &'static str,
        field: String,
        action: &'static str,
    },
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}
macro_rules! key {
    ($name:ident) => {
        /// Required opaque local key. Reject blank, padded or control-bearing values.
        #[derive(Clone, Debug, Eq, PartialEq, Serialize)]
        pub struct $name(String);
        impl $name {
            pub fn new(s: &str) -> Result<Self, Error> {
                valid(s).then(|| Self(s.into())).ok_or(Error::Invalid)
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
key!(ProjectId);
key!(TargetId);
key!(SuiteId);
key!(TestId);
key!(TargetRevision);
key!(SuiteRevision);
key!(TestRevision);

/// A stable object and one immutable revision. Version is a positive display
/// ordinal. Raw hashes original bytes, canonical hashes normalized content.
/// Neither digest nor the friendly label identifies the object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Revision<I, R> {
    pub id: I,
    pub revision: R,
    pub version: NonZeroU32,
    pub raw: [u8; 32],
    pub canonical: [u8; 32],
}
impl<I, R> Revision<I, R> {
    pub fn new(id: I, revision: R, version: NonZeroU32, raw: &[u8], canonical: &[u8]) -> Self {
        Self {
            id,
            revision,
            version,
            raw: Sha256::digest(raw).into(),
            canonical: Sha256::digest(canonical).into(),
        }
    }
}

/// Exactly one pinned host, adapter or composition. Agent adapter is the
/// trusted integration SHA-256 hex. Systems have no local executor yet.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Binding {
    Skill { host: String },
    Agent { adapter: String },
    System { composition: String },
}

/// Missing channels are unknown. Only Supported meets an assertion.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Availability {
    Supported,
    Unavailable,
    Unknown,
}
/// Observation channels. Tools means witnessed calls, never self-reports.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    Reply,
    Tools,
    Judge,
    Selection,
    Script,
    Files,
    State,
}

/// Project-scoped candidate. Binding and observations come from the host,
/// never the portable suite. Review the selected revision before use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub project: ProjectId,
    pub name: String,
    pub pin: Revision<TargetId, TargetRevision>,
    pub binding: Binding,
    pub observations: BTreeMap<Channel, Availability>,
}

/// Setup is independent of the evidence required to pass.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    Unbound,
    LoadSkill,
    AgentSession,
}
/// Literal reply or required/prohibited tool name. No tool permission implied.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Assertion {
    Reply(String),
    Tool(String),
    ForbidTool(String),
}
/// Portable test input. Messages end with a user turn. Fixtures are named,
/// inert bytes, possibly empty. At least one observable assertion is required.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    pub setup: Setup,
    pub messages: Vec<Message>,
    pub fixtures: BTreeMap<String, Vec<u8>>,
    pub assertions: Vec<Assertion>,
}

/// Immutable checked definition and test identity. No source lines or grants.
#[derive(Clone, Debug)]
pub struct Test {
    pin: Revision<TestId, TestRevision>,
    definition: Definition,
}
impl Test {
    /// Hash the local typed representation. Revalidate any imported definition.
    pub fn new(
        id: TestId,
        revision: TestRevision,
        version: NonZeroU32,
        raw: &[u8],
        definition: Definition,
    ) -> Result<Self, Error> {
        if !valid(&definition.name)
            || !matches!(
                definition.messages.last().map(|m| &m.role),
                Some(Role::User)
            )
            || definition
                .messages
                .iter()
                .any(|m| m.content.trim().is_empty())
            || definition.fixtures.keys().any(|n| !valid(n))
            || definition.assertions.is_empty()
            || definition.assertions.iter().any(|a| match a {
                Assertion::Reply(s) => s.trim().is_empty(),
                Assertion::Tool(s) | Assertion::ForbidTool(s) => !valid(s),
            })
        {
            return Err(Error::Invalid);
        }
        let bytes = serde_json::to_vec(&definition).map_err(|_| Error::Invalid)?;
        Ok(Self {
            pin: Revision::new(id, revision, version, raw, &bytes),
            definition,
        })
    }
    pub fn pin(&self) -> &Revision<TestId, TestRevision> {
        &self.pin
    }
    pub fn definition(&self) -> &Definition {
        &self.definition
    }

    fn check(&self, target: &Target) -> Result<(), Error> {
        let d = &self.definition;
        if !matches!(
            (&d.setup, &target.binding),
            (Setup::Unbound, _)
                | (Setup::LoadSkill, Binding::Skill { .. })
                | (Setup::AgentSession, Binding::Agent { .. })
        ) {
            return Err(Error::Unsupported);
        }
        for assertion in &d.assertions {
            let (channel, field) = match assertion {
                Assertion::Reply(_) => (Channel::Reply, "expect.response".into()),
                Assertion::Tool(name) => (Channel::Tools, format!("expect.tools.{name}")),
                Assertion::ForbidTool(name) => (Channel::Tools, format!("forbid.tools.{name}")),
            };
            if target.availability(channel) != Availability::Supported {
                let tools = channel == Channel::Tools;
                let replies_only = target.availability(Channel::Reply) == Availability::Supported
                    && [
                        Channel::Tools,
                        Channel::Judge,
                        Channel::Selection,
                        Channel::Script,
                        Channel::Files,
                        Channel::State,
                    ]
                    .iter()
                    .all(|&c| target.availability(c) == Availability::Unavailable);
                return Err(Error::Capability {
                    test: super::view::safe(&d.name),
                    field: super::view::safe(&field),
                    channel: if tools { "tools" } else { "response" },
                    reason: if !tools {
                        "This test requires an observable reply."
                    } else if replies_only {
                        "This test requires observable tool calls.\nThe selected adapter exposes replies only."
                    } else {
                        "This test requires observable tool calls.\nTool observation is unavailable or unknown."
                    },
                    action: if tools {
                        "Choose a target that records tool calls."
                    } else {
                        "Choose a target that records replies."
                    },
                });
            }
        }
        Ok(())
    }
}

/// Ordered, nonempty suite. Local membership is scoped to a project.
/// A test can occur once. Preserve the order when assigning a new target.
#[derive(Clone, Debug)]
pub struct Suite {
    pub project: ProjectId,
    pub name: String,
    pub pin: Revision<SuiteId, SuiteRevision>,
    pub tests: Vec<Test>,
}

/// Reviewed source location for one assigned test, outside its definition.
/// Bind the exact file, content SHA-256 and one-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub test: TestRevision,
    pub target: TargetRevision,
    pub path: String,
    pub digest: [u8; 32],
    pub line: NonZeroU32,
}

/// The current CLI workspace. Supply the stable ID from the scoped inventory.
/// Reuse the existing project loader. No added manifest or global defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    id: ProjectId,
    root: PathBuf,
    config: [u8; 32],
}
impl Project {
    pub fn current(id: ProjectId) -> Result<Self, Error> {
        project::load().map_err(|_| Error::Trust)?;
        let root = std::env::current_dir().map_err(|_| Error::Trust)?;
        let bytes = std::fs::read(root.join(".agc/project.toml")).map_err(|_| Error::Trust)?;
        Ok(Self {
            id,
            root,
            config: Sha256::digest(bytes).into(),
        })
    }

    /// Resolve both labels against the host's scoped inventory before approval.
    /// Require the current bare skill bytes or an independently trusted agent.
    /// Pass no sources for authored tests without source obligations.
    pub fn select(
        &self,
        targets: &[Target],
        target_ref: &str,
        suites: &[Suite],
        suite_ref: &str,
        sources: &[Source],
    ) -> Result<Assignment, Error> {
        if &Self::current(self.id.clone())? != self {
            return Err(Error::Changed);
        }
        let target = resolve(
            targets.iter().filter(|t| t.project == self.id),
            target_ref,
            |t| (&t.name, t.pin.version),
        )?;
        let suite = resolve(
            suites.iter().filter(|s| s.project == self.id),
            suite_ref,
            |s| (&s.name, s.pin.version),
        )?;
        let application = match (&target.binding, project::load().map_err(|_| Error::Trust)?) {
            (Binding::Skill { host }, project::Project::Skill(prompt)) if valid(host) => {
                let hash: [u8; 32] = Sha256::digest(prompt.text.as_bytes()).into();
                if hash != target.pin.canonical {
                    return Err(Error::Changed);
                }
                None
            }
            (Binding::Agent { adapter }, project::Project::Framework) => {
                let plan = framework::trust::authorize().map_err(|_| Error::Trust)?;
                if &plan.identity.integration_sha256 != adapter {
                    return Err(Error::Trust);
                }
                Some(plan.identity.application_sha256)
            }
            _ => return Err(Error::Unsupported),
        };
        if suite.tests.is_empty() {
            return Err(Error::Invalid);
        }
        for (i, test) in suite.tests.iter().enumerate() {
            if suite.tests[..i]
                .iter()
                .any(|other| other.pin.id == test.pin.id || other.pin.revision == test.pin.revision)
            {
                return Err(Error::Invalid);
            }
            test.check(target)?;
        }
        if sources.iter().any(|s| {
            !valid(&s.path)
                || s.target != target.pin.revision
                || !suite.tests.iter().any(|t| t.pin.revision == s.test)
        }) {
            return Err(Error::Changed);
        }
        for source in sources {
            let path = std::path::Path::new(&source.path);
            framework::checked_under(&self.root, path).map_err(|_| Error::Changed)?;
            let file = self.root.join(path);
            if !file.is_file() {
                return Err(Error::Changed);
            }
            let text = std::fs::read_to_string(file).map_err(|_| Error::Changed)?;
            let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            if digest != source.digest || text.lines().nth(source.line.get() as usize - 1).is_none()
            {
                return Err(Error::Changed);
            }
        }
        Ok(Assignment {
            application,
            project: self.clone(),
            target: target.clone(),
            suite: suite.clone(),
            sources: sources.to_vec(),
        })
    }
}
fn resolve<'a, T: 'a>(
    items: impl Iterator<Item = &'a T>,
    reference: &str,
    label: impl Fn(&T) -> (&str, NonZeroU32),
) -> Result<&'a T, Error> {
    let mut found = items.filter(|item| {
        let (name, v) = label(item);
        valid(name) && !name.contains('@') && format!("{name}@{v}") == reference
    });
    let item = found.next().ok_or(Error::Reference)?;
    if found.next().is_some() {
        return Err(Error::Reference);
    }
    Ok(item)
}
impl Target {
    pub fn availability(&self, channel: Channel) -> Availability {
        self.observations
            .get(&channel)
            .copied()
            .unwrap_or(Availability::Unknown)
    }
}

/// Immutable resolved selection. Exposes no execution permission.
#[derive(Clone, Debug)]
pub struct Assignment {
    application: Option<String>,
    project: Project,
    target: Target,
    suite: Suite,
    sources: Vec<Source>,
}
impl Assignment {
    pub fn target(&self) -> &Target {
        &self.target
    }
    pub fn suite(&self) -> &Suite {
        &self.suite
    }
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Human preview for stdout. Render each test separately. Never send
    /// expectations to a target or use this text as a machine interface.
    pub fn preview(&self) -> String {
        let layout = Layout::stdout();
        let mut rows = vec![];
        for (key, name, v) in [
            ("Target", &self.target.name, self.target.pin.version),
            ("Suite", &self.suite.name, self.suite.pin.version),
        ] {
            let label = format!("{name}@{v}");
            rows.push(layout.identifier_field(key, &label));
        }
        for test in &self.suite.tests {
            let d = &test.definition;
            rows.push(layout.heading(&format!("Test {} {}", layout.separator(), d.name)));
            for message in &d.messages {
                rows.push(layout.field("Input", &message.content, None))
            }
            for assertion in &d.assertions {
                let text = match assertion {
                    Assertion::Reply(s) if layout.ascii => format!("Reply exactly \"{s}\""),
                    Assertion::Reply(s) => format!("Reply exactly “{s}”"),
                    Assertion::Tool(s) => format!("Call {s}"),
                    Assertion::ForbidTool(s) => format!("Never call {s}"),
                };
                rows.push(layout.field("Expect", &text, None));
            }
            rows.push(layout.field(
                "Setup",
                match d.setup {
                    Setup::LoadSkill => "Load the skill",
                    Setup::AgentSession => "Start an agent session",
                    Setup::Unbound => "None",
                },
                None,
            ));
        }
        rows.join("\n")
    }

    /// Freeze this snapshot only after an independent user decision.
    /// A run review never grants script or adapter execution.
    pub fn review(
        self,
        mode: Mode,
        repetitions: NonZeroU32,
        decision: crate::runtime::permissions::UserDecision,
    ) -> Result<Approval, Error> {
        if !matches!(decision, crate::runtime::permissions::UserDecision::Approve) {
            return Err(Error::Trust);
        }
        Ok(Approval {
            assignment: self,
            mode,
            repetitions,
        })
    }
}

/// Single-use in-memory review of an exact assignment, mode and total count.
pub struct Approval {
    assignment: Assignment,
    mode: Mode,
    repetitions: NonZeroU32,
}
impl Approval {
    /// Re-resolve from the current inventory and observed source locations.
    /// Reject any drift. Obtain a new review even for a moved line or repack.
    pub fn bind(
        self,
        targets: &[Target],
        suites: &[Suite],
        sources: &[Source],
    ) -> Result<Run, Error> {
        let a = &self.assignment;
        let current = a.project.select(
            targets,
            &format!("{}@{}", a.target.name, a.target.pin.version),
            suites,
            &format!("{}@{}", a.suite.name, a.suite.pin.version),
            sources,
        )?;
        if current.application != a.application
            || current.target != a.target
            || current.suite.pin != a.suite.pin
            || !current
                .suite
                .tests
                .iter()
                .map(Test::pin)
                .eq(a.suite.tests.iter().map(Test::pin))
        {
            return Err(Error::Changed);
        }
        for (before, after) in a.sources.iter().zip(sources) {
            if before.test == after.test && before.path == after.path && before.line != after.line {
                return Err(Error::Moved {
                    old: before.line.get(),
                    new: after.line.get(),
                });
            }
        }
        if a.sources != sources {
            return Err(Error::Changed);
        }
        Ok(Run {
            id: crate::core::new_run_id(),
            approval: self,
        })
    }
}

/// One spin. Repetitions count rotations, never worker retries.
pub struct Run {
    id: RunId,
    approval: Approval,
}
impl Run {
    pub fn id(&self) -> &RunId {
        &self.id
    }
    /// Approved total rotations for this spin, never a retry count.
    pub fn repetitions(&self) -> NonZeroU32 {
        self.approval.repetitions
    }
    pub fn mode(&self) -> Mode {
        self.approval.mode
    }
    pub fn assignment(&self) -> &Assignment {
        &self.approval.assignment
    }
    /// One trial at a one-based track position and rotation in the approved mode.
    /// Reject aggregate verdicts and passes without supporting observations.
    /// This view does no scoring, verification or settlement.
    pub fn result(
        &self,
        position: NonZeroU32,
        repetition: NonZeroU32,
        status: CaseStatus,
        origin: EvidenceClass,
    ) -> Result<TestResult<'_>, Error> {
        let test = self
            .assignment()
            .suite
            .tests
            .get(position.get() as usize - 1)
            .ok_or(Error::Invalid)?;
        if repetition > self.approval.repetitions {
            return Err(Error::Invalid);
        }
        if status == CaseStatus::Flaky
            || status == CaseStatus::Passed
                && match origin {
                    EvidenceClass::Unobserved | EvidenceClass::NotTested => true,
                    EvidenceClass::AgentReported | EvidenceClass::Simulated => test
                        .definition()
                        .assertions
                        .iter()
                        .any(|a| matches!(a, Assertion::Tool(_) | Assertion::ForbidTool(_))),
                    EvidenceClass::Observed | EvidenceClass::IndependentlyVerified => false,
                }
        {
            return Err(Error::Evidence);
        }
        Ok(TestResult {
            run: &self.id,
            test: ResultTest::Revision(&test.pin.revision),
            trial: Some((position, repetition, self.approval.mode)),
            status,
            origin: Some(origin),
        })
    }
}

/// Identify a result by its pinned revision, or retain a legacy case ID
/// without claiming a revision mapping. The variants are never interchangeable.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum ResultTest<'a> {
    Revision(&'a TestRevision),
    Legacy(&'a CaseId),
}

/// Read-only result projection. Historical case IDs stay case IDs when the
/// trial and evidence class are unknown. Never infer provenance from a pass.
#[derive(Debug, Serialize)]
pub struct TestResult<'a> {
    pub run: &'a RunId,
    pub test: ResultTest<'a>,
    pub trial: Option<(NonZeroU32, NonZeroU32, Mode)>,
    pub status: CaseStatus,
    pub origin: Option<EvidenceClass>,
}
/// Preserve stored order and verdicts without inventing modern trial keys.
pub fn historical(run: &crate::core::Run) -> impl Iterator<Item = TestResult<'_>> {
    run.cases.iter().map(|case| TestResult {
        run: &run.id,
        test: ResultTest::Legacy(&case.case_id),
        trial: None,
        status: case.status.clone(),
        origin: None,
    })
}
