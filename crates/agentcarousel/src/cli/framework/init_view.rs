//! Shared terminal presentation for discovery, previews and interactive setup.
use console::style;
use std::path::Path;

pub(super) fn heading(title: &str) -> String {
    format!(
        "{}  {}  {}",
        style("AgentCarousel").bold().cyan(),
        style("›").dim(),
        style(title).bold()
    )
}

pub(super) fn section(title: &str) {
    eprintln!("\n{}", style(title).bold().cyan());
}

pub(super) fn field(label: &str, value: impl std::fmt::Display) {
    eprintln!("  {}  {value}", style(format!("{label:<14}")).cyan());
}

pub(super) fn option(number: usize, title: &str) -> String {
    format!(
        "  {}  {}",
        style(format!("[{number}]")).bold().cyan(),
        style(title).bold()
    )
}

pub(super) fn planned_file(path: &Path, new: bool, conflict: bool) -> String {
    let status = if conflict {
        style("Conflict").bold().red()
    } else if new {
        style("Create  ").green()
    } else {
        style("Keep    ").dim()
    };
    let purpose = match path.to_str() {
        Some(".agc/project.toml") => "Skill instructions or agent entry and local target",
        Some(".agc/.gitignore") => "Ignore drafts and temporary files",
        Some("agent.py") => "Calendar example",
        Some("requirements.txt") => "Python dependencies",
        Some(".agc/fixtures/calendar.yaml") => "Calendar test cases",
        Some(".agc/mocks/calendar.json") => "Simulated tool results",
        _ => "Connect the agent to AgentCarousel",
    };
    let width = console::Term::stderr().size().1 as usize;
    let indent = if width < 60 { "    " } else { "            " };
    let description = super::super::view::wrap(&format!("{indent}{purpose}"), width);
    format!(
        "  {status}  {}\n{}",
        style(path.display()).bold(),
        style(description).dim()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_plan_explains_each_status_in_plain_text() {
        let path = Path::new(".agc/project.toml");
        for (new, conflict, status) in [
            (true, false, "Create"),
            (false, true, "Conflict"),
            (false, false, "Keep"),
        ] {
            let line = planned_file(path, new, conflict);
            let text = console::strip_ansi_codes(&line);
            assert!(text.contains(status));
            assert!(text.contains(".agc/project.toml"));
            assert!(text.contains("local target"));
        }
    }
}
