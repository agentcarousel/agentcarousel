//! Local comparisons. Only the separately approved inventory reader receives test definitions.
use super::conflicting_checks;
use crate::cli::framework::{checked, review::Draft};
use serde_json::{json, Value};
use std::{fs, path::Path};

pub(super) struct Scenario {
    pub id: String,
    pub expected: Value,
    slug: Option<String>,
    messages: Value,
    pub(super) mocks: Value,
    origin: &'static str,
    normalized: Value,
    masked: Value,
}

fn mask_transactions(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, v) in fields {
                if matches!(
                    key.as_str(),
                    "transaction_id" | "transactionId" | "transaction-id"
                ) && (v.is_string() || v.is_number())
                {
                    *v = Value::Null;
                } else {
                    mask_transactions(v);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(mask_transactions),
        _ => {}
    }
}

impl Scenario {
    fn new(
        id: String,
        slug: Option<String>,
        origin: &'static str,
        messages: Value,
        mut mocks: Value,
        expected: Value,
    ) -> Self {
        // Each draft can mock a tool only once. Tool order has no significance.
        if let Some(items) = mocks.as_array_mut() {
            items.sort_by(|a, b| a["tool"].as_str().cmp(&b["tool"].as_str()));
        }
        let mut normalized = messages.clone();
        for turn in normalized.as_array_mut().into_iter().flatten() {
            if let Some(Ok(obj @ (Value::Object(_) | Value::Array(_)))) =
                turn["content"].as_str().map(serde_json::from_str::<Value>)
            {
                turn["content"] = obj;
            }
        }
        let mut masked = normalized.clone();
        mask_transactions(&mut masked);
        Self {
            id,
            slug,
            origin,
            messages,
            mocks,
            expected,
            normalized,
            masked,
        }
    }

    // A temporary label for local diagnostics only, never a persistent ID.
    pub fn authored(test: &Value, index: usize) -> Self {
        let mut expected = json!({});
        if let Some(response) = test["expect"]["response"]["equals"].as_str() {
            expected["output"] = json!([{"kind":"equals","value":response}]);
        }
        expected["tool_sequence"] = test["expect"]["tools"].clone();
        expected["forbidden_tools"] = test["forbid"]["tools"].clone();
        Self::new(
            format!("authored-{}", index + 1),
            test["id"].as_str().map(str::to_owned),
            "authored",
            test["messages"].clone(),
            json!([]),
            expected,
        )
    }

    pub fn reviewed(
        path: &Path,
        digest: &str,
        id: String,
        messages: Value,
        expected: Value,
    ) -> Result<Self, String> {
        let mut slug = id.split_once('/').map(|(_, s)| s.to_owned());
        let mut mocks = json!([]);
        // Generated execution IDs differ from proposal names. Trust a saved
        // alias only while its original fixture is still present and unchanged.
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            if let Some((group, _)) = stem
                .split_once('-')
                .filter(|(g, _)| g.parse::<ulid::Ulid>().is_ok())
            {
                let record = Path::new(".agc/drafts")
                    .join(group)
                    .join(format!("{stem}.accepted"));
                checked(&record)?;
                if record.try_exists().map_err(|e| e.to_string())? {
                    let data: Value =
                        serde_json::from_slice(&fs::read(record).map_err(|e| e.to_string())?)
                            .map_err(|e| e.to_string())?;
                    if data["analysis"]["fixture_sha256"] == digest {
                        slug = data["candidate"]["id"].as_str().map(str::to_owned);
                    }
                }
            }
            let mock = Path::new(".agc/mocks").join(format!("{stem}.json"));
            checked(&mock)?;
            if mock.try_exists().map_err(|e| e.to_string())? {
                mocks = serde_json::from_slice(&fs::read(mock).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(Self::new(id, slug, "reviewed", messages, mocks, expected))
    }

    pub fn draft(id: String, origin: &'static str, draft: &Draft, case: &Value) -> Self {
        Self::new(
            id,
            Some(draft.candidate.id.clone()),
            origin,
            case["input"]["messages"].clone(),
            json!(draft.candidate.mocks),
            case["expected"].clone(),
        )
    }
}

#[derive(Default)]
pub(super) struct Matches {
    pub duplicates: Vec<Value>,
    pub overlaps: Vec<Value>,
    pub conflicts: Vec<Value>,
}

impl Matches {
    pub fn compare(&mut self, proposal: &Scenario, prior: &[Scenario]) -> bool {
        let mut skip = false;
        for old in prior {
            let same_id = old.slug.as_ref() == Some(&proposal.id)
                || old
                    .id
                    .split_once('/')
                    .is_some_and(|(_, s)| s == proposal.id);
            let same_messages = old.messages == proposal.messages;
            let exact = same_messages && old.mocks == proposal.mocks;
            let kind = if exact {
                for field in conflicting_checks(&old.expected, &proposal.expected) {
                    self.conflicts
                        .push(json!({"proposed":proposal.id,"existing":old.id,"check":field}));
                }
                "exact messages"
            } else if same_messages {
                "different mocks"
            } else if old.normalized == proposal.normalized {
                "equivalent JSON"
            } else if old.masked == proposal.masked {
                "transaction ID changed"
            } else if same_id {
                "same ID"
            } else {
                continue;
            };
            let entry =
                json!({"existing":old.id,"origin":old.origin,"proposed":proposal.id,"reason":kind});
            if exact || same_id {
                self.duplicates.push(entry);
                skip = true;
            } else {
                self.overlaps.push(entry);
            }
        }
        skip
    }
}

#[test]
fn exact_inputs_include_turn_order_roles_and_mock_outcomes() {
    let make = |id: &str, messages: Value, mocks: Value| {
        Scenario::new(
            id.into(),
            Some(id.into()),
            "batch",
            messages,
            mocks,
            json!({}),
        )
    };
    let turns = json!([{"role":"user","content":"start"},{"role":"assistant","content":"ready"}]);
    let mocks = json!([{"tool":"open","response":true},{"tool":"find","response":false}]);
    let prior = [make("first", turns.clone(), mocks.clone())];
    let mut matches = Matches::default();
    assert!(matches.compare(
        &make("copy", turns.clone(), json!([mocks[1], mocks[0]])),
        &prior
    ));
    assert!(!matches.compare(
        &make(
            "failure",
            turns.clone(),
            json!([{"tool":"open","error":"closed"}])
        ),
        &prior
    ));
    assert_eq!(matches.overlaps[0]["reason"], "different mocks");
    assert!(!matches.compare(
        &make("order", json!([turns[1], turns[0]]), mocks.clone()),
        &prior
    ));
    let mut changed = turns;
    changed[1]["role"] = json!("user");
    assert!(!matches.compare(&make("role", changed, mocks), &prior));
}
