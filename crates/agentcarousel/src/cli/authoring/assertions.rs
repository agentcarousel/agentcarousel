//! Prepare a validated test before dispatch. Only messages cross the target
//! boundary. Findings contain private scoring data and stay with the evaluator.
use super::*;
use crate::core::{ExecutionTrace, StepKind, ToolCallExpectation, ToolOrder, TraceSource};
use crate::evaluators::{diagnostics::Decision, rules::check_tool_sequence};

/// Trusted adapter features, never inferred from a suite or response. CompleteTools
/// requires exhaustive coverage in addition to ToolCalls. Review means an explicit
/// human queue, never permission to send an answer to an unqualified judge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Response,
    ToolCalls,
    CompleteTools,
    Selection,
    Script,
    Files,
    State,
    Review,
}

/// One witnessed process termination. Preserve the exact UTF-8 output including
/// any final line feeds. A timeout is an infrastructure error, never exit zero.
pub struct Capture {
    pub exit: u8,
    pub stdout: String,
}

/// One trusted attempt, supplied by the recorder, never deserialized from target
/// output. Missing channels default to unknown. Changes map logical IDs to
/// verified new text, never simulated results. Selection is an independent choice.
/// Set complete_tools only for exhaustive observation of the approved boundary.
/// A reviewed condition must be established before dispatch.
#[derive(Default)]
pub struct Evidence {
    pub trace: Option<ExecutionTrace>,
    pub complete_tools: bool,
    pub selection: Option<String>,
    pub script: Option<Capture>,
    pub files: BTreeMap<String, String>,
    pub state: BTreeMap<String, String>,
    pub infrastructure_error: bool,
}

/// Each check stands alone. Only Passed earns credit. Review needs a separate
/// decision, Missing needs evidence, Error needs a repaired execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    Failed,
    Review,
    Missing,
    Error,
}

/// Private result for one obligation. The field and definition digest identify
/// its source. An absent condition is unconditional. Missing actuals are null.
/// Critical includes forbidden calls independently of authored severity.
#[derive(Debug, Serialize)]
pub struct Finding {
    pub field: String,
    pub source: String,
    pub condition: Option<String>,
    pub requirement: Option<String>,
    pub severity: String,
    pub critical: bool,
    pub method: String,
    pub expected: Value,
    pub actual: Value,
    pub observation: &'static str,
    pub outcome: Outcome,
    pub reason: &'static str,
}

/// A checked test borrowed from its exact preview. No execution or access grant.
/// Use messages only after separate approval. Reprepare if capabilities change.
pub struct Plan<'a> {
    test: &'a Value,
    source: String,
    checks: Vec<Check>,
}
struct Check {
    field: String,
    forbidden: bool,
    method: Method,
}
enum Method {
    Response(Response),
    Sequence(Vec<ToolCallExpectation>),
    ForbiddenTool(String),
    Selection(String),
    Exit(u8),
    Stdout(String),
    File(String, String),
    State(String, String),
}

// Deserialize only after normalization, including expansion of shorthand.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Response {
    Equals(String),
    Contains(String),
    Matches(String),
    Golden(String),
    EqualsObservation(String),
    Field {
        key: String,
        equals: Value,
    },
    Schema(BTreeMap<String, String>),
    Bounds {
        key: String,
        min: i64,
        max: i64,
    },
    Decision(Decision),
    Satisfies {
        id: String,
        description: String,
        weight: u64,
        critical: bool,
    },
}

impl Preview {
    pub(in crate::cli) fn check_response_only(&self) -> Result<(), Issue> {
        for i in 0..self.definition["tests"].as_array().unwrap().len() {
            self.prepare(i, &[Capability::Response], None)?;
        }
        Ok(())
    }

    /// Prepare zero-based test i with trusted available features. Supply the
    /// exact reviewed condition when applicable. Unknown applicability, missing
    /// capabilities or invalid positions return an Issue before any invocation.
    pub fn prepare(
        &self,
        i: usize,
        available: &[Capability],
        condition: Option<&str>,
    ) -> Result<Plan<'_>, Issue> {
        use Capability::*;
        let t = self.definition["tests"]
            .get(i)
            .ok_or_else(|| Issue::new("tests", "Select an existing test."))?;
        let issue = |field: &str, message| {
            let mut e = Issue::new(&format!("tests[{i}].{field}"), message);
            e.title = Some(format!("Cannot evaluate {}", t["name"].as_str().unwrap()));
            e
        };
        if t["condition"].as_str() != condition {
            return Err(issue(
                "condition",
                "Confirm this condition applies before execution.",
            ));
        }
        let need = |cap, path: &str| {
            if available.contains(&cap) {
                return Ok(());
            }
            Err(issue(
                path,
                match cap {
                    ToolCalls if available==[Response] => "This test requires observable tool calls.\nThe selected adapter exposes responses only.\nRequired capability   toolCalls\nChoose a target that records tool calls.",
                    ToolCalls => {
                        "Required capability   toolCalls\nChoose a target that records tool calls."
                    }
                    CompleteTools => {
                        "Require complete tool call coverage for absence or strict order."
                    }
                    Script => "Choose a target that captures script exit and stdout.",
                    Response => "Choose a target that records the final response.",
                    Files => "Require independently verified file changes.",
                    State => "Require independently verified state changes.",
                    Selection => "Require independently observed selection.",
                    Review => "Arrange explicit human review for semantic criteria.",
                },
            ))
        };
        let mut checks = vec![];
        for group in ["expect", "forbid"] {
            let forbidden = group == "forbid";
            let mut add = |field: String, method| {
                checks.push(Check {
                    field,
                    forbidden,
                    method,
                })
            };
            let g = &t[group];
            if let Some(steps) = g["tools"].as_array() {
                let mut sequence = vec![];
                for step in steps {
                    let name = if forbidden { step } else { &step["tool"] }
                        .as_str()
                        .unwrap();
                    let path = format!("{group}.tools.{name}");
                    need(ToolCalls, &path)?;
                    if forbidden || step["order"] == "strict" {
                        need(CompleteTools, &path)?;
                    }
                    if forbidden {
                        add(path, Method::ForbiddenTool(name.into()));
                    } else {
                        sequence.push(ToolCallExpectation {
                            tool: name.into(),
                            args_match: step.get("args").cloned(),
                            order: serde_json::from_value(step["order"].clone())
                                .map_err(|_| issue(&path, "Check tool order."))?,
                        });
                    }
                }
                if !forbidden {
                    add(format!("{group}.tools"), Method::Sequence(sequence));
                }
            }
            if let Some(id) = g["selection"].as_str() {
                let path = format!("{group}.selection");
                need(Selection, &path)?;
                add(path, Method::Selection(id.into()));
            }
            if let Some(script) = g.get("script") {
                need(Script, &format!("{group}.script"))?;
                if let Some(exit) = script["exit"].as_u64() {
                    add(format!("{group}.script.exit"), Method::Exit(exit as u8));
                }
                if let Some(text) = script["stdout"].as_str() {
                    add(
                        format!("{group}.script.stdout"),
                        Method::Stdout(text.into()),
                    );
                }
            }
            for (key, cap) in [("files", Files), ("state", State)] {
                if let Some(map) = g[key].as_object() {
                    for (id, v) in map {
                        let path = format!("{group}.{key}.{id}");
                        need(cap, &path)?;
                        let text = v.as_str().unwrap().to_owned();
                        add(
                            path,
                            if cap == Files {
                                Method::File(id.clone(), text)
                            } else {
                                Method::State(id.clone(), text)
                            },
                        );
                    }
                }
            }
            if let Some(r) = g.get("response") {
                let path = format!("{group}.response");
                need(Response, &path)?;
                if r.get("equals_observation").is_some() {
                    need(Script, &path)?;
                }
                if r.get("satisfies").is_some() {
                    need(Review, &path)?;
                }
                add(
                    path.clone(),
                    Method::Response(
                        serde_json::from_value(r.clone())
                            .map_err(|_| issue(&path, "Choose a supported response check."))?,
                    ),
                );
            }
        }
        for cap in t["capabilities"].as_array().unwrap() {
            need(
                match cap.as_str().unwrap() {
                    "response" => Response,
                    "judge" => Review,
                    "tools" => ToolCalls,
                    "selection" => Selection,
                    "script" => Script,
                    "files" => Files,
                    "state" => State,
                    _ => return Err(issue("capabilities", "Unsupported capability.")),
                },
                "capabilities",
            )?;
        }
        Ok(Plan {
            test: t,
            source: format!("{}#tests[{i}]", self.digest),
            checks,
        })
    }
}

impl Plan<'_> {
    /// Only the ordered user and assistant turns. No rubric, expected call,
    /// fixture, secret answer or other scoring metadata is included.
    pub fn messages(&self) -> &[Value] {
        self.test["messages"].as_array().unwrap()
    }

    /// Score one trusted attempt locally, in check order. Never dispatch or
    /// invoke a judge. Retain every finding, including failures beside errors.
    pub fn evaluate(&self, e: &Evidence) -> Vec<Finding> {
        let trace = e.trace.as_ref().filter(|t| !t.redacted);
        self.score(
            e,
            trace
                .filter(|t| {
                    t.steps.last().is_some_and(|s| {
                        s.kind == StepKind::LlmCall && s.source == Some(TraceSource::Observed)
                    })
                })
                .and_then(|t| t.final_output.as_deref()),
            "observed response",
        )
    }

    /// Score supplied text without inventing a witnessed model step. Offline
    /// callers bind the response to the source before supplying its label.
    pub(super) fn score(
        &self,
        e: &Evidence,
        response: Option<&str>,
        origin: &'static str,
    ) -> Vec<Finding> {
        self.checks
            .iter()
            .map(|check| {
                let mut f = Finding {
                    field: check.field.clone(),
                    source: self.source.clone(),
                    condition: self.test["condition"].as_str().map(String::from),
                    requirement: self.test["requirement"].as_str().map(String::from),
                    severity: self.test["severity"].as_str().unwrap().into(),
                    critical: self.test["severity"] == "critical",
                    method: "equals".into(),
                    expected: Value::Null,
                    actual: Value::Null,
                    observation: "unavailable",
                    outcome: Outcome::Missing,
                    reason: "Missing observation",
                };
                let trace = e.trace.as_ref().filter(|t| !t.redacted);
                match &check.method {
                    Method::Response(r) => f.response(
                        r,
                        response,
                        origin,
                        e,
                        &self.test["fixtures"],
                        check.forbidden,
                    ),
                    Method::Sequence(_) | Method::ForbiddenTool(_) => {
                        f.tools(&check.method, trace, e.complete_tools)
                    }
                    Method::Selection(id) => f.compare(
                        json!(id),
                        e.selection.as_ref().map(|s| json!(s)),
                        "observed selection",
                        check.forbidden,
                    ),
                    Method::Exit(code) => f.compare(
                        json!(code),
                        e.script.as_ref().map(|s| json!(s.exit)),
                        "captured exit",
                        check.forbidden,
                    ),
                    Method::Stdout(text) => f.compare(
                        json!(text),
                        e.script.as_ref().map(|s| json!(s.stdout)),
                        "captured stdout",
                        check.forbidden,
                    ),
                    Method::File(id, text) => f.compare(
                        json!(text),
                        e.files.get(id).map(|s| json!(s)),
                        "verified file change",
                        check.forbidden,
                    ),
                    Method::State(id, text) => f.compare(
                        json!(text),
                        e.state.get(id).map(|s| json!(s)),
                        "verified state change",
                        check.forbidden,
                    ),
                }
                if e.infrastructure_error && f.outcome != Outcome::Failed {
                    f.outcome = Outcome::Error;
                    f.reason = "Execution interrupted or unavailable";
                }
                f
            })
            .collect()
    }
}

impl Finding {
    /// Render one local check for stdout. Only use with display-approved
    /// observations. JSON consumers serialize the finding directly instead.
    pub fn display_line(&self) -> String {
        let layout = Layout::stdout();
        let mark = match self.outcome {
            Outcome::Passed => Mark::Pass,
            Outcome::Failed => Mark::Fail,
            Outcome::Missing | Outcome::Review => Mark::Review,
            Outcome::Error => Mark::Warn,
        };
        let detail = match (self.observation, self.outcome) {
            ("captured exit", Outcome::Passed | Outcome::Failed) => {
                format!("Script exited with code {}", self.actual)
            }
            ("captured stdout", Outcome::Passed | Outcome::Failed) => {
                format!("Captured stdout   {}", self.actual)
            }
            ("observed response", Outcome::Passed | Outcome::Failed) => {
                format!("Actual response   {}", self.actual)
            }
            _ => self.field.clone(),
        };
        layout.status(
            mark,
            &format!("{detail} {} {}", layout.separator(), self.reason),
        )
    }

    fn verdict(&mut self, matched: bool, forbidden: bool) {
        self.outcome = if matched != forbidden {
            Outcome::Passed
        } else {
            Outcome::Failed
        };
        self.reason = match (matched, forbidden) {
            (true, true) => "Prohibited match",
            (false, true) => "No prohibited match",
            (true, false) => "Matched expectation",
            (false, false) => "Expectation did not match",
        };
    }
    fn compare(
        &mut self,
        expected: Value,
        actual: Option<Value>,
        source: &'static str,
        forbidden: bool,
    ) {
        self.expected = expected;
        if let Some(actual) = actual {
            self.actual = actual;
            self.observation = source;
            self.verdict(self.expected == self.actual, forbidden);
        }
    }

    fn tools(&mut self, method: &Method, trace: Option<&ExecutionTrace>, complete: bool) {
        let strict = match method {
            Method::ForbiddenTool(name) => {
                self.method = "forbid".into();
                self.expected = json!(name);
                false
            }
            Method::Sequence(seq) => {
                self.method = "sequence".into();
                self.expected = json!(seq);
                seq.iter().any(|s| s.order == ToolOrder::Strict)
            }
            _ => unreachable!(),
        };
        let Some(trace) = trace else { return };
        let calls: Vec<_> = trace
            .steps
            .iter()
            .filter(|s| s.kind == StepKind::ToolCall)
            .collect();
        let observed: Vec<_> = calls
            .iter()
            .filter(|s| {
                s.source == Some(TraceSource::Observed)
                    && s.tool.as_ref().is_some_and(|n| !n.is_empty())
            })
            .collect();
        let complete = complete
            && observed.len() == calls.len()
            && trace.steps.last().is_some_and(|s| {
                s.kind == StepKind::LlmCall
                    && s.source == Some(TraceSource::Observed)
                    && s.result
                        .as_ref()
                        .is_some_and(|v| v["adapter"] == crate::runner::AGENT_PROTOCOL)
            })
            && trace.final_output.is_some();
        if !observed.is_empty() || complete {
            self.actual = json!(observed
                .iter()
                .map(|s| json!({"tool":s.tool,"args":s.args}))
                .collect::<Vec<_>>());
            self.observation = if complete {
                "observed calls"
            } else {
                "partial calls"
            };
        }
        self.reason = "Incomplete tool coverage";
        match method {
            Method::ForbiddenTool(name) => {
                let found = observed.iter().any(|s| s.tool.as_ref() == Some(name));
                if found || complete {
                    self.critical |= found;
                    self.verdict(found, true);
                }
            }
            Method::Sequence(seq) if observed.len() == calls.len() && (!strict || complete) => {
                let matched = check_tool_sequence(seq, trace).failures.is_empty();
                if matched || complete {
                    self.verdict(matched, false);
                }
            }
            _ => {}
        }
    }

    fn response(
        &mut self,
        r: &Response,
        text: Option<&str>,
        origin: &'static str,
        e: &Evidence,
        fixtures: &Value,
        forbidden: bool,
    ) {
        use Response::*;
        let spec = json!(r);
        let (method, arg) = spec.as_object().unwrap().iter().next().unwrap();
        self.method = method.clone();
        self.critical |= matches!(r, Satisfies { critical: true, .. });
        self.expected = arg.clone();
        if let Golden(id) = r {
            self.expected = fixtures
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == *id)
                .unwrap()["content"]
                .clone();
        }
        let Some(text) = text else { return };
        self.actual = json!(text);
        self.observation = origin;
        let matched = match r {
            Equals(s) => text == s,
            Contains(s) => text.contains(s),
            Matches(pattern) => regex::RegexBuilder::new(pattern)
                .size_limit(1 << 20)
                .build()
                .unwrap()
                .is_match(text),
            Golden(_) => self.expected == text,
            EqualsObservation(_) => {
                let Some(script) = &e.script else {
                    self.reason = "Missing captured stdout";
                    return;
                };
                self.expected = json!(script.stdout);
                text == script.stdout
            }
            Satisfies { .. } => {
                self.outcome = Outcome::Review;
                self.reason = "Human review required";
                return;
            }
            Decision(d) => {
                let (label, reason) = d.classify(text);
                if label.is_none() {
                    self.outcome = Outcome::Failed;
                    self.reason = reason.unwrap_or("Unrecognized decision");
                    return;
                }
                reason.is_none()
            }
            Field { .. } | Bounds { .. } | Schema(_) => {
                let Ok((Value::Object(map), _)) = decode::decode(text, true) else {
                    self.outcome = Outcome::Failed;
                    self.reason = "Expected one strict JSON object";
                    return;
                };
                match r {
                    Field { key, equals } => map.get(key) == Some(equals),
                    Bounds { key, min, max } => map
                        .get(key)
                        .and_then(Value::as_i64)
                        .is_some_and(|n| (*min..=*max).contains(&n)),
                    Schema(fields) => fields.iter().all(|(k, ty)| {
                        map.get(k).is_some_and(|v| match ty.as_str() {
                            "integer" => v.is_i64(),
                            "boolean" => v.is_boolean(),
                            "string" => v.is_string(),
                            _ => false,
                        })
                    }),
                    _ => unreachable!(),
                }
            }
        };
        self.verdict(matched, forbidden);
        if matches!(r, EqualsObservation(_)) && !matched && !forbidden {
            self.reason = "The response differs from the captured stdout.";
        }
    }
}
