//! Local fresh execution. A plan fixes the ordered selection and permissions.
//! Only the owning adapter can validate grants or perform a privileged action.
use super::view::Layout;
use crate::core::domain::{Event, Lifecycle, State, TrialKey, MAX_TRIALS};
use crate::runtime::observations::Mode;
use serde::Serialize;
use std::collections::HashSet;
use std::num::NonZero;

pub(crate) const DEFAULT_REPEAT: u32 = 5;

/// Selection flags narrow a resolved source. Omitted labels require a unique
/// binding. A tag matches exactly and a filter matches a name or ID substring.
/// A tool choice never changes the generator or grants permission.
#[derive(Debug, Default, Clone, clap::Args)]
pub(crate) struct Options {
    /// Select the exact target for this source.
    #[arg(long)]
    pub target: Option<String>,
    /// Select a fixture file, fixtures or suite.json.
    #[arg(long)]
    pub suite: Option<String>,
    /// Keep tests with this tag.
    #[arg(long)]
    pub tag: Option<String>,
    /// Keep tests whose ID or description contains this text.
    #[arg(long)]
    pub filter: Option<String>,
    /// Total repetitions per selected test and mode (fresh default 5).
    #[arg(long)]
    pub repeat: Option<u32>,
    /// Set tool access independently of generation.
    #[arg(long, value_parser=["none","disabled","simulated","real"])]
    pub tools: Option<String>,
    /// Show the ordered plan without requests.
    #[arg(long)]
    pub preview: bool,
    /// Stop on missing review without prompting.
    #[arg(long)]
    pub ci: bool,
    /// Stop after the first unsuccessful execution.
    #[arg(long)]
    pub fail_fast: bool,
}

/// Resolved by a trusted loader. The binding covers project, inputs, settings
/// and grants. Destinations and permissions are credential-free display values.
/// Modes are the ordered default. Allowed modes bound explicit overrides.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Source {
    pub project: String,
    pub target: String,
    pub suite: String,
    pub binding: String,
    pub destinations: Vec<String>,
    pub permissions: Vec<String>,
    pub modes: Vec<Mode>,
    pub allowed: Vec<Mode>,
    pub repeat: Option<u32>,
}

/// One immutable selection. Indices map back to the validated source, never to
/// a new inventory. Planned includes every mode and repetition, even on stop.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Plan {
    pub source: Source,
    pub tests: Vec<String>,
    #[serde(skip)]
    pub indices: Vec<usize>,
    pub total: usize,
    pub repeat: u32,
    pub planned: usize,
    pub fail_fast: bool,
    pub preview: bool,
    pub ci: bool,
    #[serde(skip)]
    pub verbose: bool,
}

/// A trial has one position and repetition (both one-based) in one mode.
/// An attempt increments only on an explicit retry of this same trial.
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct Trial {
    pub position: usize,
    pub repetition: u32,
    pub mode: Mode,
    pub attempt: u32,
}

/// Retain the original denominator. Only settled observations enter history.
/// A stopped run has a reason even when the very first dispatch was refused.
#[derive(Debug, Serialize)]
pub(crate) struct History<T> {
    pub run_id: String,
    pub planned: usize,
    pub started: usize,
    pub attempts: usize,
    pub settled: Vec<(Trial, T)>,
    pub stopped: Option<&'static str>,
}

/// Requeue only a retryable infrastructure failure. Never retry a verdict.
pub(crate) enum Step<T> {
    Settle(T, bool),
    Retry,
    Cancel,
}

impl Options {
    pub fn resolve<'a>(
        &self,
        mut source: Source,
        tests: impl IntoIterator<Item = (&'a str, &'a str, &'a [String])>,
    ) -> Result<Plan, String> {
        for value in [&self.target, &self.suite, &self.tag, &self.filter]
            .into_iter()
            .flatten()
        {
            if value.is_empty() || value.trim() != value || value.chars().any(char::is_control) {
                return Err("Supply a nonblank selection without control characters.".into());
            }
        }
        if self.target.as_ref().is_some_and(|t| t != &source.target)
            || self.suite.as_ref().is_some_and(|s| s != &source.suite)
        {
            return Err("Choose the exact target and suite shown in the project.".into());
        }
        if let Some(choice) = &self.tools {
            source.modes = vec![match choice.as_str() {
                "none" | "disabled" => Mode::Instructions,
                "simulated" => Mode::Simulated,
                "real" => Mode::Real,
                _ => return Err("Choose none, simulated or real tools.".into()),
            }];
        }
        if source.modes.is_empty()
            || source
                .modes
                .iter()
                .enumerate()
                .any(|(i, m)| !source.allowed.contains(m) || source.modes[..i].contains(m))
        {
            return Err("Choose a supported tool policy for this target.".into());
        }
        let mut ids = HashSet::new();
        let mut selected = vec![];
        let mut indices = vec![];
        for (i, (id, name, tags)) in tests.into_iter().enumerate() {
            if id.is_empty() || !ids.insert(id) {
                return Err("Supply distinct test IDs.".into());
            }
            if self.tag.as_ref().is_none_or(|tag| tags.contains(tag))
                && self
                    .filter
                    .as_ref()
                    .is_none_or(|f| id.contains(f) || name.contains(f))
            {
                selected.push(id.to_owned());
                indices.push(i);
            }
        }
        if selected.is_empty() {
            return Err(match self.filter.as_deref() {
                Some(f) => {
                    format!("No tests match “{f}”.\nCheck the test name or remove --filter.")
                }
                None => "No tests match. Check the suite and --tag.".into(),
            });
        }
        let repeat = self.repeat.or(source.repeat).unwrap_or(DEFAULT_REPEAT);
        let planned = indices
            .len()
            .checked_mul(source.modes.len())
            .and_then(|n| n.checked_mul(repeat as usize))
            .filter(|n| (1..=MAX_TRIALS).contains(n))
            .ok_or("Plan 1 to 4096 test executions. Reduce the selection or change --repeat.")?;
        Ok(Plan {
            source,
            tests: selected,
            indices,
            total: ids.len(),
            repeat,
            planned,
            fail_fast: self.fail_fast,
            preview: self.preview,
            ci: self.ci,
            verbose: false,
        })
    }
}

impl Plan {
    pub fn display(&self) -> String {
        let l = Layout::stdout();
        let s = &self.source;
        let mut lines = vec![
            l.heading(&format!("{} {} Run preview", s.project, l.separator())),
            String::new(),
            l.identifier_field("Target", &s.target),
            l.identifier_field("Suite", &s.suite),
            l.field(
                "Selected tests",
                &l.rate(self.tests.len() as u64, self.total as u64),
                None,
            ),
            l.field("Repetitions", &self.repeat.to_string(), None),
            l.field(
                "Response source",
                if s.target == "Local recordings"
                    || s.destinations.iter().any(|d| d == "Local recordings")
                {
                    "Local recordings"
                } else {
                    "Fresh agent execution"
                },
                None,
            ),
        ];
        if self.fail_fast {
            lines.push(l.field("Stop after", "First unsuccessful execution", None))
        }
        for mode in &s.modes {
            lines.push(l.field(
                "Tools",
                match mode {
                    Mode::Instructions => "Disabled",
                    Mode::Simulated => "Simulated",
                    Mode::Real => "Real",
                },
                None,
            ));
            if *mode == Mode::Real {
                lines.push(l.field("Tool access", "Requires explicit approval", None))
            }
        }
        for dest in &s.destinations {
            lines.push(l.identifier_field("Destination", dest))
        }
        for permission in &s.permissions {
            lines.push(l.field("Permission", permission, None))
        }
        for (i, test) in self.tests.iter().enumerate() {
            lines.push(l.field(&format!("Test {}", i + 1), test, None))
        }
        lines.push(l.field(
            "Planned",
            &format!(
                "{} test execution{}",
                self.planned,
                if self.planned == 1 { "" } else { "s" }
            ),
            None,
        ));
        lines.push(String::new());
        lines.push(l.metadata("  No requests sent. Review permissions before running."));
        lines.join("\n")
    }

    /// Execute one reviewed grid. The owner checks the current binding and grant before
    /// every attempt and again inside privileged operations. The per-trial
    /// attempt ceiling includes the first call. Never dispatch a preview.
    pub async fn execute<T>(
        &self,
        run_id: String,
        limit: u32,
        mut current: impl FnMut() -> bool,
        mut drive: impl AsyncFnMut(Trial) -> Step<T>,
    ) -> History<T> {
        let mut h = History {
            run_id,
            planned: self.planned,
            started: 0,
            attempts: 0,
            settled: vec![],
            stopped: None,
        };
        if self.preview
            || limit == 0
            || self
                .planned
                .checked_mul(limit as usize)
                .is_none_or(|n| n > MAX_TRIALS)
        {
            h.stopped = Some(if self.preview {
                "preview"
            } else {
                "invalid_limits"
            });
            return h;
        }
        let limit = NonZero::new(limit).expect("checked positive attempt budget");
        let measurements = crate::reporters::inference::Grid::new(&h.run_id, self);
        let signal = crate::runtime::project::cancelled();
        tokio::pin!(signal);
        for repetition in 1..=self.repeat {
            for &mode in &self.source.modes {
                for position in 1..=self.tests.len() {
                    let key = TrialKey {
                        run: &h.run_id,
                        position: NonZero::new(position).expect("one-based track"),
                        repetition: NonZero::new(repetition).expect("one-based rotation"),
                        mode,
                    };
                    let Ok(mut lifecycle) = Lifecycle::new(key, limit) else {
                        h.stopped = Some("invalid_limits");
                        return h;
                    };
                    for attempt in 1..=limit.get() {
                        let decision = if current() {
                            Event::Dispatch
                        } else {
                            Event::Refuse
                        };
                        match lifecycle.advance(decision, attempt) {
                            Ok(State::Running) => {}
                            Ok(State::ReviewRequired) => {
                                h.stopped = Some("review_required");
                                return h;
                            }
                            _ => {
                                h.stopped = Some("interrupted");
                                return h;
                            }
                        }
                        let trial = Trial {
                            position,
                            repetition,
                            mode,
                            attempt,
                        };
                        h.started += usize::from(attempt == 1);
                        h.attempts += 1;
                        let step = tokio::select! {
                            biased;
                            _ = &mut signal => Step::Cancel,
                            settled = crate::reporters::inference::SLOT.scope((measurements.clone(),trial),drive(trial)) => settled,
                        };
                        let event = match step {
                            Step::Retry => Event::Retry,
                            Step::Cancel => Event::Cancel,
                            Step::Settle(..) => Event::Settle,
                        };
                        match (lifecycle.advance(event, attempt), step) {
                            (Ok(State::Retryable), _) => continue,
                            (Ok(State::Cancelled), _) => h.stopped = Some("cancelled"),
                            (Ok(State::Settled), Step::Settle(value, failed)) => {
                                h.settled.push((trial, value));
                                if failed && self.fail_fast {
                                    h.stopped = Some("fail_fast")
                                } else {
                                    break;
                                }
                            }
                            _ => h.stopped = Some("interrupted"),
                        }
                        return h;
                    }
                }
            }
        }
        h
    }
}

/// Invocation-local callbacks for the existing fixture evaluator. The owner
/// reopens its review inputs, records progress and receives the stop reason.
pub(crate) struct Dispatch<'a> {
    pub plan: &'a Plan,
    pub current: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&str, usize, crate::core::CaseStatus),
    pub stopped: Option<&'static str>,
    pub started: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(opts: Options) -> Result<Plan, String> {
        let modes = vec![Mode::Instructions, Mode::Simulated, Mode::Real];
        opts.resolve(
            Source {
                project: "Parcel Desk".into(),
                target: "support-agent@12".into(),
                suite: "regression@4".into(),
                binding: "checked".into(),
                destinations: vec!["local".into()],
                permissions: vec!["lookup".into()],
                modes: modes.clone(),
                allowed: modes,
                repeat: None,
            },
            [
                ("first", "Greeting", &["smoke".to_owned()][..]),
                ("second", "Greeting again", &[]),
            ],
        )
    }
    #[tokio::test]
    async fn ordered_trials() {
        let p = track(Options::default()).unwrap();
        let contract: serde_json::Value =
            serde_json::from_str(include_str!("../../schemas/domain/v1/contract.json")).unwrap();
        assert_eq!(p.repeat, contract["execution"]["freshRepeatDefault"]);
        let h = p
            .execute(
                "one".into(),
                2,
                || true,
                async |t| {
                    if t.attempt == 1
                        && t.position == 1
                        && t.repetition == 1
                        && t.mode == Mode::Instructions
                    {
                        return Step::Retry;
                    }
                    Step::Settle(
                        match t.mode {
                            Mode::Instructions => None,
                            Mode::Simulated => Some("simulated"),
                            Mode::Real => Some("observed"),
                        },
                        false,
                    )
                },
            )
            .await;
        assert_eq!(
            (h.planned, h.started, h.attempts, h.settled.len()),
            (30, 30, 31, 30)
        );
        for (i, (t, result)) in h.settled.iter().enumerate() {
            assert_eq!((t.repetition, t.position), ((i / 6 + 1) as u32, i % 2 + 1));
            assert_eq!(
                *result,
                [None, Some("simulated"), Some("observed")][i / 2 % 3]
            );
        }
        assert_eq!(h.run_id, "one");
        assert_eq!(h.settled[0].0.attempt, 2);
    }
    #[tokio::test]
    async fn stop_without_expanding_authority() {
        for n in [0, 683, u32::MAX] {
            assert!(track(Options {
                repeat: Some(n),
                ..Default::default()
            })
            .is_err())
        }
        for tools in ["", "Real", "real,simulated", "real\n"] {
            assert!(track(Options {
                tools: Some(tools.into()),
                ..Default::default()
            })
            .is_err())
        }
        let mut opts = Options {
            filter: Some("Greeting".into()),
            tag: Some("smoke".into()),
            repeat: Some(3),
            tools: Some("simulated".into()),
            ..Default::default()
        };
        for (why, started, settled) in [
            ("preview", 0, 0),
            ("review_required", 0, 0),
            ("cancelled", 1, 0),
            ("fail_fast", 1, 1),
            ("interrupted", 1, 0),
        ] {
            opts.preview = why == "preview";
            opts.fail_fast = why == "fail_fast";
            let p = track(opts.clone()).unwrap();
            assert_eq!(p.tests, ["first"]);
            let mut calls = 0;
            let h = p
                .execute(
                    "one".into(),
                    1,
                    || why != "review_required",
                    async |_| {
                        calls += 1;
                        match why {
                            "cancelled" => Step::Cancel,
                            "interrupted" => Step::Retry,
                            _ => Step::Settle((), true),
                        }
                    },
                )
                .await;
            assert_eq!(
                (h.stopped, h.planned, h.started, h.settled.len(), calls),
                (Some(why), 3, started, settled, started)
            );
        }
        let mut grants = vec![false, true];
        let h = track(opts)
            .unwrap()
            .execute(
                "one".into(),
                2,
                || grants.pop().unwrap(),
                async |_| Step::<()>::Retry,
            )
            .await;
        assert_eq!(
            (h.attempts, h.settled.len(), h.stopped),
            (1, 0, Some("review_required"))
        );
    }
}
