use crate::core::{AssertionKind, ExecutionTrace, OutputAssertion};
use regex::Regex;
use serde_json::Value;

pub fn check_output(assertion: &OutputAssertion, trace: &ExecutionTrace) -> Result<(), String> {
    let output = trace.final_output.clone().unwrap_or_default();
    let target = if assertion.field.is_some() || assertion.kind == AssertionKind::JsonPath {
        output_field(&output, assertion.field.as_deref()).unwrap_or_default()
    } else {
        output.clone()
    };

    match assertion.kind {
        AssertionKind::Contains => {
            if target.contains(&assertion.value) {
                Ok(())
            } else {
                Err(format!("expected output to contain '{}'", assertion.value))
            }
        }
        AssertionKind::NotContains => {
            if target.contains(&assertion.value) {
                Err(format!(
                    "expected output to not contain '{}'",
                    assertion.value
                ))
            } else {
                Ok(())
            }
        }
        AssertionKind::Equals => {
            if target == assertion.value {
                Ok(())
            } else {
                Err(format!("expected output to equal '{}'", assertion.value))
            }
        }
        AssertionKind::Regex => {
            let regex = Regex::new(&assertion.value)
                .map_err(|err| format!("invalid regex {}: {err}", assertion.value))?;
            if regex.is_match(&target) {
                Ok(())
            } else {
                Err(format!(
                    "expected output to match regex '{}'",
                    assertion.value
                ))
            }
        }
        AssertionKind::NotRegex => {
            let regex = Regex::new(&assertion.value)
                .map_err(|err| format!("invalid regex {}: {err}", assertion.value))?;
            match regex.find(&target) {
                None => Ok(()),
                Some(found) => Err(format!(
                    "expected output to not match regex '{}' (matched '{}')",
                    assertion.value,
                    excerpt(found.as_str())
                )),
            }
        }
        AssertionKind::JsonPath => {
            if target.is_empty() {
                Err("json_path assertion had no matching field".to_string())
            } else if target.contains(&assertion.value) {
                Ok(())
            } else {
                Err(format!(
                    "expected json_path output to contain '{}'",
                    assertion.value
                ))
            }
        }
        AssertionKind::Outcome => {
            Err("An outcome requires the case's reviewed tool sequence".into())
        }
        AssertionKind::GoldenDiff => Err("golden diff evaluator required".to_string()),
    }
}

/// The start of a regex match, for failure messages.
fn excerpt(text: &str) -> String {
    const MAX: usize = 80;
    match text.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn output_field(output: &str, field: Option<&str>) -> Option<String> {
    field_value(output, field).as_ref().map(json_to_string)
}

pub(super) fn field_value(output: &str, field: Option<&str>) -> Option<Value> {
    let parsed: Value = serde_json::from_str(output).ok()?;
    let field = field?;
    if field.starts_with('/') {
        parsed.pointer(field).cloned()
    } else {
        parsed.get(field).cloned()
    }
}

fn json_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(output: &str) -> ExecutionTrace {
        ExecutionTrace {
            steps: Vec::new(),
            final_output: Some(output.to_string()),
            redacted: false,
        }
    }

    fn not_regex(value: &str) -> OutputAssertion {
        OutputAssertion {
            kind: AssertionKind::NotRegex,
            value: value.to_string(),
            field: None,
        }
    }

    const REPLY: &str =
        "<alert>\nSeverity: Immediate\n</alert>\n<note>\nGive epinephrine now.\n</note>";

    #[test]
    fn not_regex_passes_when_the_pattern_is_absent_from_its_section() {
        // The treatment appears in the note, not in the alert, so a section-scoped check passes
        // where `not_contains "epinephrine"` would fail.
        let check = not_regex(r"<alert>[^<]*(?i:epinephrine)");
        assert_eq!(check_output(&check, &trace(REPLY)), Ok(()));
    }

    #[test]
    fn not_regex_fails_and_quotes_the_match() {
        let check = not_regex(r"<note>[^<]*(?i:epinephrine)");
        let err = check_output(&check, &trace(REPLY)).unwrap_err();
        assert!(err.contains("not match regex"), "{err}");
        assert!(err.contains("Give epinephrine"), "{err}");
    }

    #[test]
    fn not_regex_reports_an_invalid_pattern() {
        let err = check_output(&not_regex("(unclosed"), &trace(REPLY)).unwrap_err();
        assert!(err.starts_with("invalid regex"), "{err}");
    }

    #[test]
    fn not_regex_parses_from_yaml() {
        let parsed: OutputAssertion =
            serde_yaml::from_str("kind: not_regex\nvalue: x\nfield: null").expect("parses");
        assert_eq!(parsed.kind, AssertionKind::NotRegex);
    }
}
