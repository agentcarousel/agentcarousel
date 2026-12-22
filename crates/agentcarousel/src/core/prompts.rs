//! Validate the complete logical request before provider-specific encoding.
use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) enum Role {
    Reader,
    Designer,
    Judge,
}

impl Role {
    pub fn validate(self, instructions: &str, data: &Value) -> Result<(), String> {
        let (prefix, fields): (&str, &[&str]) = match self {
            Self::Reader => (
                "Reader/v1",
                &[
                    "agent",
                    "framework",
                    "evidence",
                    "rules",
                    "coverage",
                    "binding",
                ],
            ),
            Self::Designer => (
                "Designer/v1",
                &[
                    "agent",
                    "framework",
                    "evidence",
                    "register",
                    "limit",
                    "coverage",
                    "binding",
                ],
            ),
            Self::Judge => ("Judge/v1", &["criteria", "messages", "output", "guidance"]),
        };
        if !instructions.starts_with(prefix)
            || !instructions.contains("JSON")
            || !instructions.contains("untrusted")
            || !data.as_object().is_some_and(|m| {
                m.len() == fields.len() && fields.iter().all(|k| m.contains_key(*k))
            })
            || data.to_string().len() > 512 * 1024
        {
            return Err(format!("Invalid or oversized {prefix} request"));
        }
        match self {
            Self::Judge => {
                let mut ids = std::collections::BTreeSet::new();
                if data["criteria"].as_array().is_none_or(|a| {
                    a.is_empty()
                        || a.iter().any(|c| {
                            c["id"]
                                .as_str()
                                .is_none_or(|s| s.trim().is_empty() || !ids.insert(s))
                                || c["description"]
                                    .as_str()
                                    .is_none_or(|s| s.trim().is_empty())
                        })
                }) || data["messages"].as_array().is_none_or(Vec::is_empty)
                    || data["output"].as_str().is_none_or(|s| s.trim().is_empty())
                {
                    return Err("Missing judge evidence or invalid rubric identifiers".into());
                }
            }
            _ => {
                if data["evidence"]["excerpts"]
                    .as_array()
                    .is_none_or(Vec::is_empty)
                    || (matches!(self, Self::Designer)
                        && !data["register"]["requirements"].is_array())
                {
                    return Err("Missing discovery evidence".into());
                }
            }
        }
        Ok(())
    }
}
