//! Human-readable and machine-readable **output**: terminal tables, JSON, and persisted
//! history (SQLite).

#[cfg(feature = "dashboard")]
pub mod dashboard;
mod grant;
mod history;
mod schema;
pub(crate) use history::policy;
pub(crate) use history::reservation::{bind_archive, Reservation};
pub(crate) mod inference;
pub(crate) mod terminal;

pub(crate) use history::{
    fetch_baseline, fetch_with_capture, history_path, inspect_keys, inspect_run, omit_responses,
    prepare_run, project_baseline_id, tag_with_pin, HISTORY_DB,
};
pub use history::{
    fetch_run, find_previous_run, find_tagged_run, list_full_runs, list_full_runs_by_skill,
    list_runs, persist_run, tag_run, HistoryError, RunListing,
};
pub use terminal::{print_terminal, print_terminal_summary};

pub fn print_json(run: &crate::core::Run) {
    let payload = serde_json::to_string_pretty(run).unwrap_or_else(|_| "{}".to_string());
    println!("{payload}");
}
