use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Serialize)]
pub struct JsonOutput {
    pub ok: bool,
    pub command: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonError>,
}

#[derive(Debug, Serialize)]
pub struct JsonError {
    pub code: &'static str,
    pub message: String,
    pub suggestions: Vec<String>,
}

impl JsonOutput {
    pub fn ok(command: &'static str, data: impl Serialize) -> Self {
        Self {
            ok: true,
            command,
            data: Some(serde_json::to_value(data).unwrap_or(Value::Null)),
            error: None,
        }
    }

    pub fn err(command: &'static str, error: JsonError) -> Self {
        Self {
            ok: false,
            command,
            data: None,
            error: Some(error),
        }
    }

    pub fn print(&self) {
        println!(
            "{}",
            serde_json::to_string(self).unwrap_or_else(|_| r#"{"ok":false}"#.to_string())
        );
    }
}

impl JsonError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            suggestions: vec![match code {
                "config_error" => "agc doctor",
                "not_found" | "run_not_found" | "history_error" => "agc report list",
                "validation_failed" | "no_fixtures" | "no_fixtures_found" => "agc validate --help",
                "verification_failed" | "nonconformant" => "agc verify --help",
                _ => "agc robots commands",
            }
            .into()],
        }
    }

    pub fn with_suggestions(mut self, suggestions: impl IntoIterator<Item = String>) -> Self {
        let values: Vec<_> = suggestions.into_iter().collect();
        if !values.is_empty() {
            self.suggestions = values;
        }
        self
    }
}

/// Preserve the string error used by project commands and earlier robot clients.
pub(super) fn legacy_error(code: &str, message: &str, hint: &str) -> Value {
    serde_json::json!({"error":message,"code":code,"message":message,"suggestions":[hint]})
}

/// Retain diagnostics for existing callers that read stderr.
pub(super) fn failure(
    json: bool,
    command: &'static str,
    status: super::exit_codes::ExitCode,
    message: String,
) -> i32 {
    use super::exit_codes::ExitCode;
    if json {
        let code = match status {
            ExitCode::NotFound => "not_found",
            ExitCode::ConfigError => "config_error",
            _ => "runtime_error",
        };
        JsonOutput::err(
            command,
            JsonError::new(code, &message).with_suggestions([format!("agc {command} --help")]),
        )
        .print();
    }
    eprintln!("error: {message}");
    status.as_i32()
}

pub(super) fn history_read_error(
    command: &'static str,
    json: bool,
    error: crate::reporters::HistoryError,
) -> i32 {
    if json {
        JsonOutput::err(command, JsonError::new("history_error", error.to_string())).print();
    } else {
        eprintln!("{} {error}", console::style("⚠").yellow().for_stderr());
    }
    super::exit_codes::ExitCode::RuntimeError.as_i32()
}
