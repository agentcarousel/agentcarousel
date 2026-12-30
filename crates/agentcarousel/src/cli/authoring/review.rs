//! Local review only. Bind a decision to the exact file, ID choices and store
//! generation. Serialize writers and atomically replace the complete history.
use super::*;
use crate::cli::{
    framework::checked_under,
    output::{JsonError, JsonOutput},
    view::safe,
};
use std::{fs, io::Write};

const STORE: &str = ".agc/suites/history";
const LOCK: &str = ".agc/suites/write.lock";
fn stale() -> Issue {
    Issue::new(
        "review",
        "Source, binding or history changed. Review again before sealing.",
    )
}
fn storage() -> Issue {
    Issue::new(
        "history",
        "Check local suite history, permissions and available space.",
    )
}

/// Each record keeps an immutable ordered snapshot and the exact reviewed
/// source. A source-only edit needs new review but keeps semantic revisions.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    path: String,
    raw: String,
    source: String,
    suite: Value,
    digest: String,
}

fn records(data: &[u8]) -> Result<Vec<Record>, Issue> {
    let history: Vec<Record> = serde_json::from_slice(data).map_err(|_| storage())?;
    for entry in &history {
        if entry.digest != hash(entry.suite.to_string().as_bytes())
            || entry.source != hash(entry.raw.as_bytes())
        {
            return Err(storage());
        }
    }
    Ok(history)
}

// A sealed file outside tests/ is also in scope. A replaced revision of
// the same file is historical and never becomes another current test.
pub(in crate::cli) fn registered(root: &Path) -> Result<Vec<std::path::PathBuf>, Issue> {
    checked_under(root, Path::new(STORE)).map_err(|_| storage())?;
    let path = root.join(STORE);
    if !path.try_exists().map_err(|_| storage())? {
        return Ok(vec![]);
    }
    if !path.is_file() {
        return Err(storage());
    }
    let mut paths = BTreeSet::new();
    for record in records(&fs::read(path).map_err(|_| storage())?)? {
        let relative = Path::new(&record.path);
        checked_under(root, relative).map_err(|_| storage())?;
        paths.insert(root.join(relative));
    }
    Ok(paths.into_iter().collect())
}

pub(in crate::cli) fn review(
    path: &Path,
    bind: Option<&str>,
    seal: Option<&str>,
    json: bool,
) -> i32 {
    match process(path, bind, seal) {
        Ok(data) => {
            if json {
                JsonOutput::ok("review", data).print()
            } else {
                let l = Layout::stdout();
                println!(
                    "{}",
                    l.heading(if data["sealed"] == true {
                        "Sealed suite"
                    } else {
                        "Review suite"
                    })
                );
                for line in serde_json::to_string_pretty(&data["suite"])
                    .unwrap()
                    .lines()
                {
                    println!("{}", safe(line));
                }
                if let Some(token) = data["review"].as_str() {
                    println!("  {}", l.command(&format!("Repeat with --seal {token}")))
                }
            }
            0
        }
        Err(e) => {
            if json {
                let mut out =
                    JsonOutput::err("review", JsonError::new("validation_failed", e.message));
                out.data = Some(json!({"file":path.display().to_string(),"issue":e}));
                out.print();
            } else {
                e.show(&path.display().to_string())
            }
            2
        }
    }
}
fn process(path: &Path, bind: Option<&str>, seal: Option<&str>) -> Result<Value, Issue> {
    let root = std::env::current_dir().map_err(|_| storage())?;
    for p in [path, Path::new(STORE), Path::new(LOCK)] {
        checked_under(&root, p)
            .map_err(|_| Issue::new("path", "Use a project-relative file without symlinks."))?;
    }
    let normalized = path.components().collect::<std::path::PathBuf>();
    let file = normalized.to_str().ok_or_else(storage)?;
    let _lock = if seal.is_some() {
        fs::create_dir_all(".agc/suites").map_err(|_| storage())?;
        match fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(".agc/suites/.gitignore")
        {
            Ok(mut file) => file.write_all(b"*\n").map_err(|_| storage())?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(storage()),
        }
        let f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(LOCK)
            .map_err(|_| storage())?;
        f.lock().map_err(|_| storage())?;
        Some(f)
    } else {
        None
    };
    let raw = bytes(path)?;
    let preview = parse(path, &raw)?;
    let data = match fs::read(STORE) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => b"[]".to_vec(),
        Err(_) => return Err(storage()),
    };
    let mut history = records(&data)?;
    let token = hash(
        json!([file, preview.source, preview.digest, bind, hash(&data)])
            .to_string()
            .as_bytes(),
    );
    if seal.is_some_and(|s| s != token) {
        return Err(stale());
    }
    let mut suite = preview.definition;
    let previous = history.iter().rev().find(|r| r.path == file);
    // Reuse the reviewed mapping only for an exact file replay. For any
    // source edit the reviewer must supply all identities again.
    let replay = previous.filter(|r| r.source == preview.source);
    let n = suite["tests"].as_array().unwrap().len();
    let keys: Vec<_> = bind.map(|s| s.split(',').collect()).unwrap_or_default();
    if bind.is_some() && keys.len() != n + 1 {
        return Err(stale());
    }
    let changed = previous.is_some();
    let mut seen = BTreeSet::new();
    for index in 0..=n {
        let obj = if index == 0 {
            &mut suite
        } else {
            &mut suite["tests"][index - 1]
        };
        let saved = replay.map(|r| {
            if index == 0 {
                &r.suite
            } else {
                &r.suite["tests"][index - 1]
            }
        });
        let key = keys
            .get(index)
            .copied()
            .or_else(|| obj["id"].as_str())
            .or_else(|| saved.and_then(|old| old["id"].as_str()));
        if let Some(k) = key {
            if !id(k)
                || obj["id"].as_str().is_some_and(|v| v != k)
                || index > 0 && !seen.insert(k.to_owned())
            {
                return Err(stale());
            }
            obj["id"] = json!(k);
        } else if changed {
            return Err(Issue::new("id","Bind the suite and each test explicitly with --bind SUITE,TEST,... in current order."));
        } else if seal.is_some() {
            obj["id"] = json!(format!("a{}", ulid::Ulid::new()));
        }
    }
    if let Some(r) = previous {
        if suite["id"] != r.suite["id"] {
            return Err(stale());
        }
    }
    // Explicit rebinding of an unchanged record must not append a copy.
    if let Some(r) = replay {
        version(&mut suite);
        if suite != r.suite {
            return Err(stale());
        }
        return Ok(json!({"suite":suite,"digest":r.digest,"source":r.source,"sealed":true}));
    }
    if seal.is_none() {
        return Ok(json!({"suite":suite,"source":preview.source,"review":token,"sealed":false}));
    }
    version(&mut suite);
    let canonical = suite.to_string();
    if canonical.len() > LIMIT {
        return Err(Issue::syntax());
    }
    let digest = hash(canonical.as_bytes());
    let result = json!({"suite":suite,"digest":digest,"source":preview.source,"sealed":true});
    history.push(Record {
        path: file.into(),
        raw,
        source: preview.source,
        suite,
        digest,
    });
    let mut tmp = tempfile::NamedTempFile::new_in(".agc/suites").map_err(|_| storage())?;
    serde_json::to_writer(&mut tmp, &history).map_err(|_| storage())?;
    tmp.flush().map_err(|_| storage())?;
    tmp.as_file().sync_all().map_err(|_| storage())?;
    if bytes(path)? != history.last().unwrap().raw {
        return Err(stale());
    }
    tmp.persist(STORE).map_err(|_| storage())?;
    Ok(result)
}

fn version(suite: &mut Value) {
    for t in suite["tests"].as_array_mut().unwrap() {
        t["revision"] = json!(hash(t.to_string().as_bytes()));
    }
    suite["revision"] = json!(hash(suite.to_string().as_bytes()));
}

/// Reopen a sealed file at an independently pinned suite and source digest
/// from the current project root. Host supplies scoped project and positive
/// display version. Only unconditional exact responses with default severity
/// and no extra capabilities can enter the narrow selection view. On drift
/// review again, on unsupported checks retain the full suite for a capable
/// evaluator. No approval or execution is implied.
pub fn selection(
    path: &Path,
    source: &str,
    digest: &str,
    project: crate::cli::developer::ProjectId,
    display: std::num::NonZeroU32,
) -> Result<crate::cli::developer::Suite, Issue> {
    use crate::cli::developer::*;
    let record = process(path, None, None)?;
    if record["sealed"] != true || record["digest"] != digest || record["source"] != source {
        return Err(stale());
    }
    let suite = &record["suite"];
    let raw = bytes(path)?;
    if hash(raw.as_bytes()) != source {
        return Err(stale());
    }
    let mut tests = vec![];
    for t in suite["tests"].as_array().unwrap() {
        let unsupported = || {
            Issue::new("tests","Keep the complete suite. This selection view requires an unconditional exact response.")
        };
        if t["capabilities"] != json!(["response"])
            || t.get("forbid").is_some()
            || t.get("condition").is_some()
            || t["severity"] != "moderate"
            || t["target"] != "any"
            || t["origin"] != "authored"
            || t.get("requirement").is_some()
        {
            return Err(unsupported());
        }
        let response = t["expect"]["response"]["equals"]
            .as_str()
            .ok_or_else(unsupported)?;
        let definition = Definition {
            name: t["name"].as_str().unwrap().into(),
            setup: Setup::Unbound,
            assertions: vec![Assertion::Reply(response.into())],
            messages: serde_json::from_value(t["messages"].clone()).map_err(|_| storage())?,
            fixtures: t["fixtures"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| {
                    (
                        f["id"].as_str().unwrap().to_owned(),
                        f["content"].as_str().unwrap().as_bytes().to_vec(),
                    )
                })
                .collect(),
        };
        tests.push(
            Test::new(
                TestId::new(t["id"].as_str().unwrap()).map_err(|_| storage())?,
                TestRevision::new(t["revision"].as_str().unwrap()).map_err(|_| storage())?,
                display,
                raw.as_bytes(),
                definition,
            )
            .map_err(|_| unsupported())?,
        );
    }
    let key = suite["id"].as_str().unwrap();
    Ok(Suite {
        project,
        name: suite["name"].as_str().unwrap_or(key).into(),
        tests,
        pin: Revision::new(
            SuiteId::new(key).map_err(|_| storage())?,
            SuiteRevision::new(suite["revision"].as_str().unwrap()).map_err(|_| storage())?,
            display,
            raw.as_bytes(),
            suite.to_string().as_bytes(),
        ),
    })
}
