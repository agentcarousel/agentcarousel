//! Exercise the public walkthrough with synthetic files and isolated history.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

const REFERENCE: &str = include_str!("../../../docs/reference.md");
const README: &str = include_str!("../../../README.md");

fn cli(root: &Path, command: &str, code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_agc"))
        .env_clear()
        .env("HOME", root)
        .env("USERPROFILE", root)
        .current_dir(root)
        .args(command.strip_prefix("agc ").unwrap().split_whitespace())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{command}: {output:?}");
    assert!(!output.stdout.contains(&27));
    serde_json::from_slice(&output.stdout).unwrap()
}

fn block(guide: &'static str, language: &str) -> &'static str {
    guide
        .split_once(&format!("```{language}\n"))
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0
}

#[test]
fn written_test() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("SKILL.md"), block(REFERENCE, "markdown")).unwrap();
    cli(p, "agc init --dry-run", 0);
    cli(p, "agc init --yes", 0);
    fs::create_dir_all(p.join("tests")).unwrap();
    let mut digests = vec![];
    for format in ["yaml", "json"] {
        let file = format!("tests/greetings.{format}");
        fs::write(p.join(&file), block(REFERENCE, format)).unwrap();
        let data = cli(p, &format!("agc validate {file}"), 0);
        let suites = data["data"]["suites"].as_object().unwrap();
        let suite = suites.values().next().unwrap();
        assert_eq!(
            suite["definition"]["tests"][0]["expect"]["response"]["equals"],
            "Hello!"
        );
        digests.push(suite["digest"].as_str().unwrap().to_owned());
        cli(p, &format!("agc review --suite {file}"), 0);
        fs::remove_file(p.join(file)).unwrap();
    }
    assert_eq!(digests[0], digests[1]);
    fs::write(
        p.join("tests/old.yaml"),
        block(REFERENCE, "yaml").replace("response:", "reply:"),
    )
    .unwrap();
    cli(p, "agc validate tests/old.yaml", 2);
}

#[test]
fn greeting_repair() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/greeting");
    for swap in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::write(
            p.join("agentcarousel.toml"),
            "[report]\nhistory_db = \"history.db\"\n",
        )
        .unwrap();
        for folder in ["before", "after"] {
            fs::create_dir(p.join(folder)).unwrap();
            let file = format!("{folder}/answers.json");
            fs::copy(source.join(&file), p.join(file)).unwrap();
        }
        fs::copy(source.join("suite.yaml"), p.join("suite.yaml")).unwrap();
        let step = |line: &str, code| {
            assert!(
                README.lines().chain(REFERENCE.lines()).any(|s| s == line),
                "{line}"
            );
            let cmd = if !swap {
                line.to_string()
            } else if line.starts_with("agc carousel ") {
                line.replacen("agc carousel", "agc run", 1)
            } else {
                line.replacen("agc run ", "agc carousel ", 1)
            };
            cli(p, &cmd, code)
        };
        step("agc validate suite.yaml", 0);
        let before = step(
            "agc run suite.yaml --offline --mock-dir before --repeat 5 --run-id original --capture-responses --evidence before.tar.gz",
            1,
        );
        let id = before["data"]["id"].as_str().unwrap();
        assert_eq!(
            step("agc history --limit 1", 0)["data"]["runs"][0]["id"],
            id
        );
        let show = step("agc show greeter/greeting --verbose", 0);
        let third = &show["data"]["detail"]["attempts"][2];
        assert_eq!(third["repetition"], 3);
        assert_eq!(third["reply"], "Hi!");
        assert_eq!(
            step("agc verify before.tar.gz", 0)["data"]["evaluation"],
            "fail"
        );
        step(
            "agc run suite.yaml --offline --mock-dir after --filter greeting --repeat 1",
            0,
        );
        let after = step(
            "agc run suite.yaml --offline --mock-dir after --repeat 5 --run-id fixed --evidence after.tar.gz",
            0,
        );
        let latest = after["data"]["id"].as_str().unwrap();
        assert_eq!(step("agc history", 0)["data"]["runs"][0]["id"], latest);
        assert_eq!(step("agc verify after.tar.gz", 0)["data"]["run_id"], latest);
        let pair = cli(
            p,
            &format!("agc compare {latest} --baseline {id} --json"),
            0,
        );
        let scope = &pair["data"]["scope"];
        assert_eq!(scope["full"], true);
        for (side, passed, perfect) in [("previous", 4, 0), ("latest", 5, 1)] {
            assert_eq!(scope[side]["passed"], passed);
            assert_eq!(scope[side]["planned"], 5);
            assert_eq!(scope[side]["perfect"], perfect);
            assert_eq!(scope[side]["selected"], 1);
        }
    }
}

#[test]
fn active_examples() {
    use agentcarousel::cli::Cli;
    use clap::{error::ErrorKind, Parser};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let links = regex::Regex::new(r"\]\(([^)]+)\)").unwrap();
    let docs = fs::read_dir(root.join("docs"))
        .unwrap()
        .map(|e| e.unwrap().path());
    for path in docs
        .chain([root.join("README.md"), root.join("CHANGELOG.md")])
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
    {
        let text = fs::read_to_string(&path).unwrap();
        for link in links.captures_iter(&text) {
            let url = &link[1];
            if url.contains("://") {
                continue;
            }
            let (file, anchor) = url.split_once('#').unwrap_or((url, ""));
            let target = if file.is_empty() {
                path.clone()
            } else {
                path.parent().unwrap().join(file)
            };
            assert!(target.exists(), "{path:?}: {url}");
            if !anchor.is_empty() && target.extension().is_some_and(|e| e == "md") {
                let source = fs::read_to_string(target).unwrap();
                assert!(
                    source.lines().filter(|s| s.starts_with('#')).any(|s| s
                        .trim_start_matches('#')
                        .trim()
                        .to_lowercase()
                        .replace(' ', "-")
                        == anchor),
                    "{path:?}: {url}"
                );
            }
        }
        for command in text.lines().filter(|l| l.starts_with("agc ")) {
            let args = command.split_whitespace().take_while(|word| *word != "#");
            if let Err(error) = Cli::try_parse_from(args) {
                assert!(
                    matches!(
                        error.kind(),
                        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                    ),
                    "{path:?}: {command}: {error}"
                );
            }
        }
    }
}

#[test]
fn candidate_version() {
    let root = tempfile::tempdir().unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let output = Command::new(env!("CARGO_BIN_EXE_agc"))
        .env_clear()
        .current_dir(root.path())
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(output.stdout, format!("agc {version}\n").as_bytes());
    assert!(include_str!("../../../README.md").contains(&format!("Build {version} ")));
    let release = include_str!("../../../CHANGELOG.md")
        .lines()
        .find(|line| line.starts_with("## "))
        .expect("changelog has a release heading");
    assert!(release.starts_with(&format!("## {version} ")));
}

#[test]
fn alias_in_ci() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/greeting");
    fs::create_dir(root.join("before")).unwrap();
    for file in ["suite.yaml", "before/answers.json"] {
        fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let run = |name: &str| {
        let command = format!("agc {name} suite.yaml --offline --mock-dir before --repeat 5 --ci");
        let mut result = cli(root, &command, 1);
        let data = &mut result["data"];
        assert_eq!(data["agentcarousel_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(data["summary"]["command_line"], command);
        // Keep all observations, conditions and scores. Only the invocation,
        // run identity and elapsed times may differ between these processes.
        for field in ["id", "started_at", "finished_at"] {
            assert!(data
                .as_object_mut()
                .unwrap()
                .remove(field)
                .unwrap()
                .is_string());
        }
        let summary = data["summary"].as_object_mut().unwrap();
        summary.remove("command_line");
        summary.remove("mean_latency_ms");
        for case in data["cases"].as_array_mut().unwrap() {
            let metrics = case["metrics"].as_object_mut().unwrap();
            for field in [
                "total_latency_ms",
                "latency_stddev_ms",
                "latency_variance_ms2",
            ] {
                metrics.remove(field);
            }
        }
        result
    };
    assert_eq!(run("carousel"), run("run"));
}

#[test]
fn release_smoke_commands() {
    let suite = "examples/skills/prompt-injection-detector";
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (workflow, binary) in [
        (
            include_str!("../../../.github/workflows/releasing.yml"),
            r#""${BIN}" "#,
        ),
        (
            include_str!("../../../.github/workflows/smoke.yml"),
            "${RUN} ${AGC} ",
        ),
    ] {
        let args = workflow
            .lines()
            .filter_map(|line| line.trim().strip_prefix(binary))
            .find(|args| args.contains("--offline"))
            .unwrap()
            .replace(r#""$suite/""#, &format!("{suite}/"));
        let home = tempfile::tempdir().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_agc"))
            .env_clear()
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("CI", "1")
            .env("AGENTCAROUSEL_HISTORY_DB", home.path().join("runs.db"))
            .current_dir(&repo)
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert!(output.status.success(), "{args}: {output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        let counts = &result["data"]["summary"]["reliability"];
        assert_eq!(counts["planned"], 1);
        assert_eq!(counts["passed"], 1);
    }
}
