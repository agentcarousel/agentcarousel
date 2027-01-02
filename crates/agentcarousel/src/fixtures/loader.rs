use crate::core::FixtureFile;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fs;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, Copy)]
pub enum FixtureSource {
    Yaml,
    Toml,
}

#[derive(Debug, Error)]
pub enum FixtureLoadError {
    #[error("path traversal detected: {0}")]
    PathTraversal(PathBuf),
    #[error("unsupported fixture extension: {0}")]
    UnsupportedExtension(PathBuf),
    #[error("failed to read fixture: {0}")]
    ReadError(PathBuf),
    #[error("failed to parse fixture: {0}")]
    ParseError(String),
}

pub fn load_fixture(path: &Path) -> Result<FixtureFile, FixtureLoadError> {
    let fixture: FixtureFile = load_typed(path)?;
    reject_removed_fields(&fixture)?;
    Ok(fixture)
}

/// Explain how to handle a criterion a check cannot fully decide.
pub fn fuzzy_removed_message(case_id: &str, item_id: &str) -> String {
    format!(
        "case {case_id}: rubric item {item_id} uses unsupported `fuzzy`. Omit `fuzzy`. \
         If the check covers only part of the criterion, omit `auto_check` too. \
         An item without a check or judge score needs human review."
    )
}

/// Reject unsupported fields before they can change what passes.
fn reject_removed_fields(fixture: &FixtureFile) -> Result<(), FixtureLoadError> {
    for case in &fixture.cases {
        case.expected
            .outcome()
            .map_err(|e| FixtureLoadError::ParseError(format!("case {}: {e}", case.id.0)))?;
        if let Some(d) = &case.expected.decision {
            d.validate().map_err(FixtureLoadError::ParseError)?;
        }
        for item in case.expected.rubric.iter().flatten() {
            if item.fuzzy.is_some() {
                return Err(FixtureLoadError::ParseError(fuzzy_removed_message(
                    &case.id.0, &item.id,
                )));
            }
        }
    }
    Ok(())
}

pub fn load_fixture_value(path: &Path) -> Result<Value, FixtureLoadError> {
    load_typed(path)
}

fn load_typed<T: DeserializeOwned>(path: &Path) -> Result<T, FixtureLoadError> {
    guard_path(path)?;
    let contents =
        fs::read_to_string(path).map_err(|_| FixtureLoadError::ReadError(path.to_path_buf()))?;

    match detect_source(path)? {
        FixtureSource::Yaml => serde_yaml::from_str(&contents)
            .map_err(|err| FixtureLoadError::ParseError(err.to_string())),
        FixtureSource::Toml => {
            toml::from_str(&contents).map_err(|err| FixtureLoadError::ParseError(err.to_string()))
        }
    }
}

fn detect_source(path: &Path) -> Result<FixtureSource, FixtureLoadError> {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    match extension {
        "yaml" | "yml" => Ok(FixtureSource::Yaml),
        "toml" => Ok(FixtureSource::Toml),
        _ => Err(FixtureLoadError::UnsupportedExtension(path.to_path_buf())),
    }
}

fn guard_path(path: &Path) -> Result<(), FixtureLoadError> {
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(FixtureLoadError::PathTraversal(path.to_path_buf()));
    }
    Ok(())
}
