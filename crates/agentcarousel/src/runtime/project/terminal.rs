//! Human directory workflow. Prompts go to stderr, completed results to stdout.
use super::{catalog::SourceLine, design::Suite, report};
use crate::cli::view::{self, prompt, safe, Layout, Mark};
use console::style;
use serde_json::Value;
use std::io::{self, Write};

pub(super) fn ask(question: &str, options: &str) -> String {
    eprint!(
        "  {}  {} {}  {} ",
        prompt("?").bold().yellow(),
        prompt(question).bold(),
        prompt(options).dim(),
        prompt("›").cyan().bold()
    );
    let _ = io::stderr().flush();
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    answer.trim().to_owned()
}

pub(super) fn confirm(question: &str, value: &Value) -> bool {
    loop {
        match ask(question, "[yes/no/details]").as_str() {
            "yes" => return true,
            "details" => {
                let details = value;
                eprintln!(
                    "{}",
                    serde_json::to_string_pretty(&details).unwrap_or_default()
                );
            }
            _ => return false,
        }
    }
}

pub(super) fn choose_mode() -> String {
    eprintln!();
    for (i, (mode, purpose)) in [
        ("instructions", "Check replies without running tools"),
        ("simulated", "Use sample tool results"),
        ("real", "Run approved tools in isolation"),
        ("all", "Compare all three modes"),
    ]
    .iter()
    .enumerate()
    {
        eprintln!(
            "  {}  {}  {purpose}",
            prompt(i + 1).cyan().bold(),
            prompt(format!("{mode:<13}")).magenta()
        );
    }
    eprintln!();
    match ask("Choose a test mode", "[4]").as_str() {
        "1" => "instructions",
        "2" => "simulated",
        "3" => "real",
        "4" | "" => "all",
        mode => mode,
    }
    .to_owned()
}

pub(super) fn discover(
    files: &std::collections::BTreeMap<String, String>,
    lines: Option<&[SourceLine]>,
    request: &Value,
) -> bool {
    if let Some(lines) = lines {
        eprintln!(
            "\n  {}  Design tests from these instructions\n",
            prompt("2/2").cyan().bold()
        );
        for line in lines {
            eprintln!(
                "    {}  {}",
                prompt(format!("{}:{}", safe(&line.path), line.line)).magenta(),
                safe(&line.quote)
            );
        }
        eprintln!();
        confirm(
            "Send these lines and the skill catalog to the model?",
            request,
        )
    } else {
        view::heading("Discover");
        eprintln!(
            "\n  {}  Find the requirements\n",
            prompt("1/2").cyan().bold()
        );
        for (name, text) in files {
            eprintln!(
                "    {}  {}",
                prompt(safe(name)).magenta(),
                prompt(format!("{} lines", text.lines().count())).dim()
            );
        }
        eprintln!();
        if request["tests"].as_u64().unwrap_or_default() > 0 {
            view::detail("Existing tests", &request["tests"]);
            confirm(
                "Send the listed files and private test pages to the reader?",
                request,
            )
        } else {
            confirm("Send the listed files to the model?", request)
        }
    }
}

fn selection(input: &str, count: usize) -> Option<Vec<usize>> {
    if input.is_empty() || input == "all" {
        return Some((0..count).collect());
    }
    input
        .split(',')
        .map(|v| {
            v.trim()
                .parse::<usize>()
                .ok()?
                .checked_sub(1)
                .filter(|i| *i < count)
        })
        .collect()
}

pub(super) fn choose_cases(suite: &Suite) -> Option<Suite> {
    if suite.cases.len() < 2 {
        return None;
    }
    eprintln!("\n  {}\n", prompt("Proposed tests").cyan().bold());
    for (i, case) in suite.cases.iter().enumerate() {
        eprintln!(
            "    {}  {}  {}",
            prompt(i + 1).cyan(),
            prompt(format!("{:<11}", safe(&case.kind))).magenta(),
            safe(&case.prompt)
        );
    }
    eprintln!();
    loop {
        let input = ask("Tests to keep", "[all or numbers like 1,2]");
        if let Some(indices) = selection(&input, suite.cases.len()) {
            let mut chosen = suite.clone();
            chosen.cases = suite
                .cases
                .iter()
                .enumerate()
                .filter(|(i, _)| indices.contains(i))
                .map(|(_, c)| c.clone())
                .collect();
            return (chosen.cases.len() != suite.cases.len()).then_some(chosen);
        }
        eprintln!("  Enter test numbers separated by commas, or all.");
    }
}

pub(super) fn review(suite: &Suite, summary: &Value, instructions_only: bool) {
    view::heading("Review");
    for (i, case) in suite.cases.iter().enumerate() {
        eprintln!(
            "\n  {}  {}\n",
            prompt(format!("{}/{}", i + 1, suite.cases.len()))
                .cyan()
                .bold(),
            prompt(safe(&case.prompt)).bold()
        );
        if let Some(name) = &case.skill {
            view::detail(
                if case.direct {
                    "Load directly"
                } else {
                    "Select skill"
                },
                prompt(safe(name)).magenta(),
            );
        } else {
            view::detail("Skill", "None");
        }
        for value in &case.contains {
            view::detail("Reply includes", prompt(safe(value)).green());
        }
        for value in &case.forbidden {
            view::detail("Must exclude", safe(value));
        }
        if instructions_only {
            view::detail("Tool calls", "Not tested in instructions mode");
        } else {
            if let Some(end) = &case.confirmation {
                view::detail("Final line", safe(end));
            }
            if case.calls.is_empty() {
                view::detail("Tool calls", "None");
            }
        }
        for call in &case.calls {
            view::detail(
                "Tool call",
                format!(
                    "{} {}  exit {}",
                    safe(&call.name),
                    report::safe(&call.arguments),
                    call.exit
                ),
            );
        }
        let sources = case
            .links
            .iter()
            .map(|i| {
                let l = &suite.requirements[i - 1];
                format!("{}:{}", safe(&l.path), l.line)
            })
            .collect::<Vec<_>>();
        view::detail("Source", sources.join(", "));
    }
    eprintln!();
    view::heading("Review permissions");
    view::detail("Model requests", "Test prompts and skill instructions");
    view::detail("Repetitions", &summary["plan"]["repeat"]);
    view::detail(
        "Tool access",
        report::safe(&summary["plan"]["source"]["modes"]),
    );
    // Retain the full permission plan before approval when code or tools are involved.
    if summary["permissions"]["agent"].is_object()
        || summary["permissions"]["tools"]
            .as_array()
            .is_some_and(|t| !t.is_empty())
    {
        for key in ["permissions", "execution_manifest"] {
            eprintln!(
                "\n  {}\n{}",
                prompt(key).bold(),
                serde_json::to_string_pretty(&summary[key]).unwrap_or_default()
            );
        }
        eprintln!("  Requests can include tool definitions and returned data.");
    }
    eprintln!();
}

pub(super) fn next(message: &str, command: &str) {
    let ui = Layout::stdout();
    println!(
        "\n{}\n  {}  {}\n",
        ui.status(Mark::Pass, message),
        ui.metadata("Next"),
        ui.command(command)
    );
}

pub(super) fn case_heading(case: &super::design::Case, mode: crate::runtime::observations::Mode) {
    let mode = match mode {
        crate::runtime::observations::Mode::Instructions => "Instructions",
        crate::runtime::observations::Mode::Simulated => "Simulated",
        crate::runtime::observations::Mode::Real => "Real",
    };
    eprintln!(
        "\n  {}  {}\n",
        prompt(mode).magenta().bold(),
        prompt(safe(&case.prompt)).bold()
    );
}

fn outcome(ui: Layout, code: &Value) -> String {
    let mark = match code.as_i64() {
        Some(0) => Mark::Pass,
        Some(1 | 4) => Mark::Fail,
        Some(2 | 3) => Mark::Warn,
        _ => Mark::Review,
    };
    ui.status(mark, report::label(code))
}

pub(super) fn attempt(a: &super::attempt::Attempt, total: u32) {
    let row = report::rotation(a);
    let ui = Layout::stderr();
    let result = outcome(ui, &row["exit"]);
    let reply = row["response"]
        .as_str()
        .map(safe)
        .unwrap_or_else(|| "No reply".into());
    let skill = row["selection"]["selected"].as_str().map(safe);
    let skill = skill
        .map(|name| format!("{}  ", ui.identifier(&name)))
        .unwrap_or_default();
    eprintln!(
        "    {}   {result}   {skill}{reply}",
        prompt(format!("{}/{total}", a.id.attempt)).cyan()
    );
    for call in row["requests"].as_array().into_iter().flatten() {
        eprintln!(
            "          Tool  {}",
            report::safe(&call["action"]["tool"]["name"])
        );
    }
    for message in a.verdict.failures.iter().chain(&a.verdict.gaps) {
        eprintln!("          {}", prompt(safe(message)).yellow());
    }
}

pub(super) fn summary(v: &Value) {
    println!();
    for m in v["modes"].as_array().into_iter().flatten() {
        if let Some(reason) = m["blocked"].as_str() {
            println!(
                "  {}  {}",
                style(report::safe(&m["mode"])).bold(),
                style(safe(reason)).yellow()
            );
        }
        if m["comparison"] != "unavailable" {
            println!(
                "  {} baseline  {}",
                report::safe(&m["mode"]),
                report::safe(&m["comparison"])
            );
        }
    }
    if v["provisional"] == true {
        println!(
            "  {}",
            style("Provisional results. Review pending decisions.").yellow()
        );
    }
    let ui = Layout::stdout();
    for (label, key) in [
        ("Project", "project"),
        ("Target", "target"),
        ("Suite", "suite"),
    ] {
        println!("{}", ui.identifier_field(label, &report::safe(&v[key])))
    }
    println!("{}", crate::cli::results::render(&v["reliability"], ui));
    println!("{}", outcome(ui, &v["exit"]));
    println!("{}", ui.command(&report::safe(&v["next"])));
    println!(
        "{}",
        ui.field("Checks passed", &report::passed_rate(ui, v), None)
    );
    println!(
        "  {}  .agc/runtime/history/{}.html\n",
        style("Report").cyan(),
        report::safe(&v["run"])
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proposed_test_selection_is_one_based_and_bounded() {
        for input in ["all", ""] {
            assert_eq!(selection(input, 3), Some(vec![0, 1, 2]));
        }
        assert_eq!(selection("1, 3", 3), Some(vec![0, 2]));
        for input in ["0", "1,4", "1,", "1,-2", "name"] {
            assert!(selection(input, 3).is_none());
        }
    }
}
