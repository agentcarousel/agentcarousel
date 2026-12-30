//! Render help from clap's fully built command tree, including inherited flags.
mod examples;
use clap::{Arg, Command, CommandFactory};
use console::measure_text_width as width;
use examples::examples;
use std::fmt::Write;

const BOLD: &str = "\x1b[1m";
const NAME: &str = "\x1b[1;36m";
const VALUE: &str = "\x1b[33m";
const DIM: &str = "\x1b[2m";
const GREEN: &str = "\x1b[32m";
const RESET: &str = "\x1b[0m";

// Directory projects have a separate parser. Reuse its actual argument
// definitions for help, shell completion and the machine command index.
pub(super) fn navigation() -> Command {
    let runtime = crate::runtime::project::DirectoryArgs::command();
    super::Cli::command().mut_subcommands(|mut cmd| {
        let flags: &[&str] = match cmd.get_name() {
            "init" => &[
                "runtime",
                "mode",
                "model",
                "endpoint",
                "preview",
                "image",
                "agent-endpoint",
            ],
            "discover" => &["runtime"],
            "review" => &[
                "preview",
                "runtime",
                "endpoint",
                "agent-endpoint",
                "mode",
                "repeat",
                "tools",
                "filter",
                "tag",
                "approve-expectations",
                "approve-execution",
                "approve-requests",
                "approve-baseline",
                "reject-additions",
            ],
            _ => return cmd,
        };
        for arg in runtime
            .get_arguments()
            .filter(|a| a.get_long().is_some_and(|n| flags.contains(&n)))
        {
            cmd = cmd.arg(arg.clone().help_heading("Directory projects"));
        }
        cmd
    })
}
pub(super) fn topics() -> Vec<clap_complete::CompletionCandidate> {
    use clap_complete::CompletionCandidate;
    let mut topics = vec![CompletionCandidate::new("advanced")];
    for cmd in super::Cli::command()
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
    {
        topics.push(CompletionCandidate::new(cmd.get_name().to_owned()));
        topics.extend(
            cmd.get_visible_aliases()
                .map(|s| CompletionCandidate::new(s.to_owned())),
        );
    }
    topics
}

pub(super) fn command() -> Command {
    let mut cmd = navigation();
    if std::env::var_os("NO_COLOR").is_some() || std::env::args_os().any(|arg| arg == "--no-color")
    {
        cmd = cmd.color(clap::ColorChoice::Never);
    }
    cmd.build();
    decorate(cmd)
}

fn decorate(mut cmd: Command) -> Command {
    if cmd.get_name() == "help" {
        return cmd;
    }
    let help = render(&mut cmd);
    cmd.override_help(help).mut_subcommands(decorate)
}

fn section(out: &mut String, name: &str) {
    writeln!(out, "\n{BOLD}{name}{RESET}").unwrap();
}

// Wrap before adding color so a line break never splits an escape sequence.
fn wrap(text: &str, column: usize) -> String {
    let mut result = String::new();
    let mut pos = column;
    for word in text.split_whitespace() {
        if pos > column {
            if pos + 1 + width(word) >= 80 {
                result.push('\n');
                result.push_str(&" ".repeat(column));
                pos = column;
            } else {
                result.push(' ');
                pos += 1;
            }
        }
        result.push_str(word);
        pos += width(word);
    }
    result
}

fn table(out: &mut String, title: &str, rows: Vec<(String, String, Vec<String>)>) {
    if rows.is_empty() {
        return;
    }
    section(out, title);
    let column = rows.iter().map(|r| width(&r.0)).max().unwrap() + 4;
    for (label, description, hints) in rows {
        write!(out, "  {label}").unwrap();
        let mut pos = 2 + width(&label);
        for (text, dim) in
            std::iter::once((description, false)).chain(hints.into_iter().map(|s| (s, true)))
        {
            if text.is_empty() {
                continue;
            }
            if pos >= column && pos + 1 + width(&text) >= 80 {
                out.push('\n');
                pos = 0;
            }
            let start = column.max(pos + 1);
            out.push_str(&" ".repeat(start - pos));
            let line = wrap(&text, start);
            if dim {
                write!(out, "{DIM}{line}{RESET}").unwrap()
            } else {
                out.push_str(&line)
            }
            pos = line
                .rsplit_once('\n')
                .map_or(start + width(&line), |(_, last)| width(last));
        }
        out.push('\n');
    }
}

fn argument(arg: &Arg) -> (String, String, Vec<String>) {
    let raw = arg.to_string();
    let label = if arg.is_positional() {
        let color = if arg.is_required_set() { BOLD } else { VALUE };
        format!("{color}{raw}{RESET}")
    } else {
        let prefix = match (arg.get_short(), arg.get_long()) {
            (Some(short), Some(_)) => format!("{NAME}-{short}{RESET}, "),
            (None, Some(_)) => "    ".to_string(),
            _ => String::new(),
        };
        let (flag, suffix) = raw.split_once(' ').unwrap_or((&raw, ""));
        let mut label = format!(
            "{prefix}{NAME}{}{RESET}{}",
            flag.trim_end_matches("..."),
            if flag.ends_with("...") { "..." } else { "" }
        );
        if !suffix.is_empty() {
            write!(label, " {VALUE}{suffix}{RESET}").unwrap();
        }
        label
    };
    let description = match arg.get_id().as_str() {
        "help" => "Print help".to_owned(),
        _ => arg
            .get_long_help()
            .or(arg.get_help())
            .map(ToString::to_string)
            .unwrap_or_default(),
    };
    let mut hints = Vec::new();
    if arg.get_action().takes_values() && !arg.is_hide_default_value_set() {
        let defaults: Vec<_> = arg
            .get_default_values()
            .iter()
            .map(|v| v.to_string_lossy())
            .collect();
        if !defaults.is_empty() {
            hints.push(format!("[default: {}]", defaults.join(", ")))
        }
    }
    if !arg.is_hide_possible_values_set() {
        let values = arg.get_possible_values();
        let names: Vec<_> = values
            .iter()
            .filter(|v| !v.is_hide_set())
            .map(|v| v.get_name())
            .collect();
        if !names.is_empty() {
            hints.push(format!("[possible values: {}]", names.join(", ")))
        }
    }
    (label, description, hints)
}

// Keep navigation tied to real command paths. Replace report subcommands
// when their top-level counterparts become available.
const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Getting started",
        &[
            ("init", "Set up a project"),
            ("discover", "Find and propose tests"),
            ("review", "Review tests and permissions"),
            ("carousel", "Run your tests (alias: run)"),
        ],
    ),
    (
        "Working with tests",
        &[
            ("validate", "Check test definitions"),
            ("config", "Configure your project"),
            ("doctor", "Diagnose problems"),
        ],
    ),
    (
        "Results",
        &[
            ("report list", "Browse previous runs"),
            ("report show", "Inspect a result"),
            ("compare", "Find regressions"),
        ],
    ),
    (
        "Evidence",
        &[
            ("export", "Export results and evidence"),
            ("verify", "Verify saved evidence"),
        ],
    ),
];

fn start() -> String {
    let narrow = super::view::Layout::stdout().width < 60;
    let tagline = if narrow {
        "Test how reliably your AI agents\nand skills behave."
    } else {
        "Test how reliably your AI agents and skills behave."
    };
    let mut out = format!("{NAME}AgentCarousel{RESET}\n\n{tagline}\n\n{NAME}Usage{RESET}\n  agc <command> [options]\n");
    for (title, rows) in GROUPS {
        writeln!(out, "\n{NAME}{title}{RESET}").unwrap();
        for (cmd, about) in *rows {
            if narrow {
                writeln!(out, "  {NAME}{cmd}{RESET}\n    {about}").unwrap();
            } else {
                writeln!(out, "  {NAME}{cmd:<14}{RESET}{about}").unwrap();
            }
        }
    }
    for (title, rows) in [
        (
            "Examples",
            &[
                "agc run",
                "agc run --offline",
                "agc run --repeat 10",
                "agc run --filter greeting",
            ][..],
        ),
        (
            "Learn more",
            &["agc help <command>", "agc help advanced"][..],
        ),
    ] {
        writeln!(out, "\n{NAME}{title}{RESET}").unwrap();
        for row in rows {
            writeln!(out, "  {NAME}{row}{RESET}").unwrap();
        }
    }
    out
}

pub(super) fn topic(path: Vec<String>, json: bool, tty: bool) -> i32 {
    let mut root = command();
    if path == ["advanced"] {
        let mut out = String::new();
        table(
            &mut out,
            "Advanced commands",
            root.get_subcommands()
                .filter(|c| {
                    !c.is_hide_set()
                        && c.get_name() != "help"
                        && !GROUPS
                            .iter()
                            .flat_map(|g| g.1)
                            .any(|row| row.0 == c.get_name())
                })
                .map(|c| {
                    (
                        format!("{NAME}{}{RESET}", c.get_name()),
                        c.get_about().unwrap().to_string(),
                        vec![],
                    )
                })
                .collect(),
        );
        root = root.override_help(out);
    }
    let mut args = vec!["agc".to_owned()];
    if path != ["advanced"] {
        args.extend(path);
    }
    args.push("--help".into());
    match root.try_get_matches_from(args) {
        Err(e) => super::parse_error(e, tty),
        Ok(_) => super::workflow::invalid(json || !tty, "Use agc help <command>"),
    }
}

fn render(cmd: &mut Command) -> String {
    let usage = cmd.render_usage().to_string();
    let path = cmd.get_bin_name().unwrap_or(cmd.get_name());
    let about = cmd.get_about().map(ToString::to_string).unwrap_or_default();
    let mut out = format!("{BOLD}agc{RESET} — {}\n", wrap(&about, 6));
    if path == "agc" {
        return start();
    }
    match path {
        "agc init"=>out.push_str("\n  Try agc run --offline --example without setup.\n"),
        "agc discover"=>out.push_str("\n  Preview the reader and designer separately. For existing tests, use\n  --include-tests --preview in a private terminal.\n"),
        "agc review"=>out.push_str("\n  For authored tests use agc review --suite tests/greetings.yaml.\n  For a directory project inspect agc review --preview.\n"),
        _=>()
    }
    section(&mut out, "Usage");
    if path != "agc carousel" {
        out.push_str("  ");
        for token in usage.trim_start_matches("Usage: ").split_whitespace() {
            if token != "agc" {
                out.push(' ');
            }
            match token {
                t if t.starts_with('<') => write!(out, "{BOLD}{t}{RESET}").unwrap(),
                t if t.starts_with('-') || path.split_whitespace().skip(1).any(|s| s == t) => {
                    write!(out, "{NAME}{t}{RESET}").unwrap()
                }
                t => out.push_str(t),
            }
        }
        out.push('\n');
    } else {
        out.push_str(&format!("  {NAME}agc carousel{RESET} [path] [options]\n  {NAME}agc run{RESET} [path] [options]\n"));
    }
    if let Some(long) = cmd.get_long_about() {
        for paragraph in long
            .to_string()
            .split("\n\n")
            .filter(|p| p.trim_end_matches('.') != about.trim_end_matches('.'))
        {
            writeln!(out, "\n  {}", wrap(paragraph, 2)).unwrap();
        }
    }
    table(
        &mut out,
        "Commands",
        cmd.get_subcommands()
            .filter(|s| !s.is_hide_set())
            .map(|s| {
                let desc = if s.get_name() == "help" {
                    "Show help for a command".to_string()
                } else if s.get_name() == "carousel" {
                    "Run your tests (alias: run)".to_string()
                } else {
                    s.get_about().map(ToString::to_string).unwrap_or_default()
                };
                (format!("{NAME}{}{RESET}", s.get_name()), desc, vec![])
            })
            .collect(),
    );
    table(
        &mut out,
        "Arguments",
        cmd.get_positionals()
            .filter(|a| !a.is_hide_set())
            .map(argument)
            .collect(),
    );
    let mut headings = vec!["Flags"];
    for a in cmd.get_arguments() {
        if let Some(h) = a.get_help_heading() {
            if !headings.contains(&h) {
                headings.push(h);
            }
        }
    }
    for heading in headings {
        let mut flags: Vec<_> = cmd
            .get_arguments()
            .filter(|a| {
                !a.is_positional()
                    && !a.is_hide_set()
                    && a.get_help_heading().unwrap_or("Flags") == heading
            })
            .collect();
        flags.sort_by_key(|a| {
            (
                matches!(a.get_id().as_str(), "help" | "version"),
                a.is_global_set(),
                a.get_display_order(),
            )
        });
        table(&mut out, heading, flags.into_iter().map(argument).collect());
    }
    if let Some(notes) = cmd.get_after_help() {
        for line in notes.to_string().lines() {
            match line {
                "Exit Codes" => section(&mut out, line),
                "" => (),
                l if l.starts_with("  ") => writeln!(out, "{l}").unwrap(),
                l => writeln!(out, "\n  {}", wrap(l, 2)).unwrap(),
            }
        }
    }
    section(&mut out, "Examples");
    for (comment, args) in examples(path) {
        writeln!(out, "  {DIM}# {comment}{RESET}").unwrap();
        write!(out, "  {GREEN}agc{RESET}").unwrap();
        let mut current = &*cmd;
        for part in path.split_whitespace().skip(1) {
            write!(out, " {NAME}{part}{RESET}").unwrap();
        }
        for part in args.split_whitespace() {
            if let Some(sub) = current.find_subcommand(part) {
                current = sub;
                write!(out, " {NAME}{part}{RESET}").unwrap();
            } else if part.starts_with('-') {
                write!(out, " {NAME}{part}{RESET}").unwrap();
            } else {
                write!(out, " {part}").unwrap();
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carousel_styles_values_and_aligns_long_flags() {
        let mut root = command();
        let eval = root.find_subcommand_mut("carousel").unwrap().render_help();
        let ansi = eval.ansi().to_string();
        for fragment in [
            "\x1b[33m<MODE>\x1b[0m",
            "\x1b[2m[default: rules]\x1b[0m",
            "\x1b[2m[possible values: instructions,",
            "simulated, real, all]\x1b[0m",
            "\x1b[32magc\x1b[0m \x1b[1;36mcarousel\x1b[0m",
        ] {
            assert!(ansi.contains(fragment), "{fragment:?}");
        }
        let plain = eval.to_string();
        assert!(plain.contains("\n      --no-color"));
        assert!(plain.contains("\n  -q, --quiet"));
    }

    #[test]
    fn every_help_page_fits_and_its_examples_parse() {
        fn check(cmd: &mut Command) {
            let styled = cmd.render_long_help();
            let ansi = styled.ansi().to_string();
            let plain = styled.to_string();
            assert_eq!(console::strip_ansi_codes(&ansi), plain);
            if cmd.get_name() == "agc" {
                for (_, rows) in GROUPS {
                    for (route, _) in *rows {
                        let mut current = &*cmd;
                        for word in route.split_whitespace() {
                            current = current.find_subcommand(word).unwrap();
                        }
                    }
                }
                for example in plain
                    .split_once("Examples\n")
                    .unwrap()
                    .1
                    .split("\n\n")
                    .next()
                    .unwrap()
                    .lines()
                {
                    super::super::Cli::command()
                        .try_get_matches_from(example.split_whitespace())
                        .unwrap();
                }
                for child in cmd.get_subcommands_mut().filter(|c| c.get_name() != "help") {
                    check(child);
                }
                return;
            }
            assert!(ansi.starts_with("\x1b[1magc\x1b[0m — "));
            assert!(ansi.contains("\x1b[1;36m--help\x1b[0m"));
            for line in plain.lines() {
                assert!(width(line) < 80, "{}: {line}", cmd.get_name());
            }
            let (body, examples) = plain.split_once("\nExamples\n").unwrap();

            if cmd.get_name() == "carousel" {
                assert!(examples.contains("agc carousel --target local --repeat 5"));
                assert!(body.contains("--agent-cmd"));
            }
            assert!(!examples.contains("--agent-cmd"));
            let mut lines = examples.lines();
            for _ in 0..3 {
                assert!(lines.next().unwrap().starts_with("  # "));
                let example = lines.next().unwrap();
                assert!(example.starts_with("  agc "));
                super::super::Cli::command()
                    .try_get_matches_from(shlex::split(example).expect("valid example quoting"))
                    .unwrap_or_else(|e| panic!("{example}: {e}"));
            }
            assert_eq!(lines.next(), None);
            for child in cmd.get_subcommands_mut().filter(|c| !c.is_hide_set()) {
                assert!(body.contains(&format!("  {} ", child.get_name())));
                if child.get_name() != "help" {
                    check(child);
                }
            }
        }
        check(&mut command());
    }
}
