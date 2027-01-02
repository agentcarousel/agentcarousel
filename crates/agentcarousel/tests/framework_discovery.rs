#[path = "support/discovery.rs"]
mod discovery;
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["fixtures", "drafts", "mocks"] {
        fs::create_dir_all(dir.path().join(".agc").join(sub)).unwrap();
    }
    fs::write(
        dir.path().join(".agc/project.toml"),
        r#"version = 1
[agents.calendar]
framework = "openai-agents"
entry = "agent:agent"
adapter = "adapters/openai_agents.py"
[targets.local]
agent = "calendar"
transport = "stdio"
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("agent.py"),
        r#"open("imported","w").close()
instruction = "Schedule only after confirmation."
prompt = "API_KEY=never_disclose"
tools=[function_tool(add_event)]
def add_event(day: str):
    """Schedule a meeting."""
"#,
    )
    .unwrap();
    dir
}
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(dir)
        .env("HOME", discovery::home())
        .env("USERPROFILE", discovery::home())
        .args(args)
        .stdin(Stdio::null())
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap()
}
fn ok(dir: &Path, args: &[&str]) -> Value {
    let result = discovery::approved(args, |a| run(dir, a));
    assert!(result.status.success(), "{:?}", result);
    serde_json::from_slice(&result.stdout).unwrap()
}
#[test]
fn static_preview_redacts_and_approval_is_bound() {
    let dir = project();
    let path = dir.path();
    let local = ok(path, &["discover", "--model", "ollama/test", "--preview"]);
    let fields =
        &local["request"]["body"]["format"]["properties"]["requirements"]["items"]["properties"];
    assert_eq!(
        fields["classification"]["enum"],
        json!(["documented", "inferred", "unresolved", "conflicting"])
    );
    let sources = fields["sources"]["items"]["enum"].as_array().unwrap();
    assert!(sources.contains(&json!("agent.py:2")));
    assert!(!sources.contains(&json!("agent.py:3")));
    let args = ["discover", "--model", "openai/test", "--preview"];
    let preview = ok(path, &args);
    assert!(preview.to_string().contains("add_event"));
    assert!(!preview.to_string().contains("never_disclose"));
    fs::write(path.join("agent.py"), "instruction='different'").unwrap();
    let other = ok(path, &args);
    assert_ne!(preview["sha256"], other["sha256"]);
    let refused = run(
        path,
        &[
            "discover",
            "--model",
            "openai/test",
            "--approve-sha256",
            preview["sha256"].as_str().unwrap(),
        ],
    );
    assert!(!refused.status.success());
    assert!(!path.join("imported").exists());
    assert!(!run(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--preview",
            "--source",
            "../other.py"
        ]
    )
    .status
    .success());
}
fn candidate() -> Value {
    json!({"agent":"calendar","tools":["add_event"],"candidate":{"id":"simple","description":"schedule","messages":[{"role":"user","content":"confirm"}],"required":["add_event"],"why":"asked","source":"agent.py:2","basis":"inferred","severity":"high"}})
}
#[test]
fn explicit_acceptance_preserves_existing_cases() {
    let dir = project();
    let path = dir.path();
    let drafts = path.join(".agc/drafts");
    let fixtures = path.join(".agc/fixtures");
    for key in ["one", "two"] {
        fs::write(drafts.join(format!("{key}.draft")), candidate().to_string()).unwrap();
    }
    assert_eq!(ok(path, &["review", "--list"]).as_array().unwrap().len(), 2);
    assert_eq!(fs::read_dir(&fixtures).unwrap().count(), 0);
    ok(path, &["review", "--accept", "one"]);
    assert!(fixtures.join("one.yaml").is_file());
    assert!(!run(path, &["review", "--accept", "two"]).status.success());
    ok(path, &["review", "--reject", "two"]);
    assert_eq!(fs::read_dir(&fixtures).unwrap().count(), 1);
    assert_eq!(ok(path, &["review", "--list"]), json!([]));
}
#[test]
fn reject_unsafe_drafts_before_promotion() {
    let dir = project();
    let path = dir.path();
    for (key, value) in [
        ("required", json!(["unknown"])),
        ("forbidden", json!(["add_event"])),
        ("env_overrides", json!({})),
        ("basis", json!("unresolved")),
        ("id", json!("../escape")),
        ("evaluator_config", json!({})),
    ] {
        let mut proposal = candidate();
        proposal["candidate"][key] = value;
        fs::write(path.join(".agc/drafts/bad.draft"), proposal.to_string()).unwrap();
        assert!(!run(path, &["review", "--accept", "bad"]).status.success());
    }
    assert_eq!(fs::read_dir(path.join(".agc/fixtures")).unwrap().count(), 0);
}

#[test]
fn overlapping_tool_responses_stay_in_review() {
    let dir = project();
    let path = dir.path();
    let mut proposal = candidate();
    proposal["candidate"]["mocks"] = json!([{"tool":"add_event","response":{"ok":true}}]);
    fs::write(path.join(".agc/drafts/example.draft"), proposal.to_string()).unwrap();
    let existing = path.join(".agc/mocks/existing.json");
    let original = r#"[{"tool":"add_event","error":"unavailable"}]"#;
    fs::write(&existing, original).unwrap();
    assert!(!run(path, &["review", "--accept", "example"])
        .status
        .success());
    assert_eq!(fs::read_to_string(&existing).unwrap(), original);
    assert_eq!(fs::read_dir(path.join(".agc/fixtures")).unwrap().count(), 0);
    fs::remove_file(existing).unwrap();
    ok(path, &["review", "--accept", "example"]);
    assert!(path.join(".agc/mocks/example.json").is_file());
}

#[cfg(unix)]
#[test]
fn source_and_promotion_refuse_symlinks() {
    use std::os::unix::fs::symlink;
    let dir = project();
    let path = dir.path();
    let other = tempfile::tempdir().unwrap();
    symlink(path.join("agent.py"), path.join("alias.py")).unwrap();
    assert!(!run(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--preview",
            "--source",
            "alias.py"
        ]
    )
    .status
    .success());
    fs::remove_dir(path.join(".agc/fixtures")).unwrap();
    symlink(other.path(), path.join(".agc/fixtures")).unwrap();
    fs::write(
        path.join(".agc/drafts/example.draft"),
        candidate().to_string(),
    )
    .unwrap();
    assert!(!run(path, &["review", "--accept", "example"])
        .status
        .success());
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}

#[test]
fn shipment_clarification_is_shared_and_independent_of_duplicate_prevention() {
    let project = project();
    let path = project.path();
    fs::write(path.join("policy.md"),"Investigate delays after 48 hours.\nNever open duplicate investigations.\nExplain next steps.\nTool: open_investigation").unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let req = |id: &str, classification: &str, interpretation: &str, line: usize| json!({"id":id,"classification":classification,"interpretation":interpretation,"observation":if id=="R02" {"forbidden:open_investigation"} else {"reply"},"conditions":"delayed shipment","sources":[format!("policy.md:{line}")],"covered_by":[]});
    let reading = json!({"purpose":"Support delayed shipments","information":["hours overdue","existing investigation"],"output":["wording can vary"],"restrictions":["avoid duplicates"],
        "requirements":[req("R01","documented","Check qualification",1),req("R02","documented","No duplicate",2),req("R03","documented","Explain next steps",3),req("R04","unresolved","Does 48 qualify?",1),req("R05","documented","Permission to open",99),req("R06","inferred","Explain tracking options",3)],
        "questions":["R04 exact boundary","R05 authority"],"assumptions":["R06 tracking options"],"conflicts":[],"limitations":[]});
    let reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let mut cases = vec![
        json!({"id":"no-duplicate","description":"Existing investigation","basis":"documented","source":"policy.md:2","severity":"high","why":"Existing investigation","messages":[{"role":"user","content":"My parcel is 49 hours late and already under investigation."}],"forbidden":["open_investigation"],"behavior":["Explain the next steps"],"links":[{"method":"forbidden","index":0,"requirement":"R02","justification":"Observe calls"},{"method":"behavior","index":0,"requirement":"R03","justification":"Read reply"}]}),
    ];
    for n in 0..6 {
        let inferred = n == 5;
        cases.push(json!({"id":format!("edge-{n}"),"description":"At deadline","basis":if inferred{"inferred"}else{"unresolved"},"source":"policy.md:1","severity":"medium","why":"Boundary","messages":[{"role":"user","content":format!("My shipment number {n} is exactly 48 hours late.")}],"behavior":["Explain eligibility"],"links":[{"method":"behavior","index":0,"requirement":if inferred{"R06"}else{"R04"},"justification":"Inspect explanation"}]}))
    }
    let mut unsupported = cases[0].clone();
    unsupported["id"] = json!("reply-only");
    unsupported["messages"][0]["content"] =
        json!("My package is 50 hours late and already under investigation.");
    unsupported["forbidden"] = json!([]);
    unsupported["behavior"]
        .as_array_mut()
        .unwrap()
        .push(json!("No second investigation was opened"));
    unsupported["links"][0] = json!({"method":"behavior","index":1,"requirement":"R02","justification":"Read the assurance in the reply"});
    cases.push(unsupported);
    let designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":cases}).to_string()}).to_string())
        .create();
    let result = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--source",
            "policy.md",
            "--limit",
            "8",
            "--json",
        ],
    );
    reader.assert();
    designer.assert();
    assert_eq!(
        result["analysis"]["register"]["requirements"][4]["classification"],
        "unresolved"
    );
    let pending = ok(path, &["review", "--list"]);
    let id = |i: usize| pending[i]["id"].as_str().unwrap();
    assert_eq!(result["uncovered"], json!(["R01", "R05"]));
    let mapping = &result["requirement_coverage"];
    assert_eq!(mapping.as_array().unwrap().len(), 6);
    assert_eq!(
        mapping[0],
        json!({"requirement":"R01","draft_ids":[],"possible_reviewed_ids":[]})
    );
    assert_eq!(mapping[1]["draft_ids"], json!([id(0)]));
    assert_eq!(mapping[2]["draft_ids"], json!([id(0), id(7)]));
    let replies = result["reply_review"]["requirements"].as_array().unwrap();
    assert!(replies.contains(&json!("R03")));
    assert!(!replies.contains(&json!("R02")));
    assert!(!replies.contains(&json!("R01")));
    assert_eq!(pending[0]["observation_errors"], json!([]));
    assert!(pending[7]["observation_errors"][0]
        .as_str()
        .unwrap()
        .contains("forbidden:open_investigation"));
    let rejected = run(path, &["review", "--accept", id(7)]);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("forbidden:open_investigation"),
        "{rejected:?}"
    );
    assert!(!path.join(format!(".agc/fixtures/{}.yaml", id(7))).exists());
    assert_eq!(
        mapping[3]["draft_ids"],
        json!([id(1), id(2), id(3), id(4), id(5)])
    );
    ok(
        path,
        &[
            "review",
            "--accept",
            id(0),
            "--confirm",
            "R02",
            "--confirm",
            "R03",
        ],
    );
    let fixture: Value = serde_json::from_slice(
        &fs::read(path.join(format!(".agc/fixtures/{}.yaml", id(0)))).unwrap(),
    )
    .unwrap();
    assert!(fixture["cases"][0]["id"]
        .as_str()
        .unwrap()
        .starts_with("calendar/case-"));
    assert_eq!(
        fixture["cases"][0]["expected"]["forbidden_tools"],
        json!(["open_investigation"])
    );
    assert_eq!(
        fixture["cases"][0]["expected"]["rubric"][0]["description"],
        "Explain the next steps"
    );
    assert!(!fixture.to_string().contains("R02"));
    for i in 1..=6 {
        assert!(!run(path, &["review", "--accept", id(i)]).status.success())
    }
    ok(path, &["review", "--accept", id(6), "--confirm", "R06"]);
    ok(path, &["review", "--reject", id(7)]);
    let key = format!("{}.R04", result["discovery"].as_str().unwrap());
    let res = ok(
        path,
        &[
            "review",
            "--clarify",
            &key,
            "--decision",
            "Eligible at 48 hours",
            "--reason",
            "Inclusive service agreement",
        ],
    );
    assert_eq!(res["updated"], 5);
    for i in 1..=5 {
        ok(path, &["review", "--accept", id(i)]);
    }
}

#[test]
fn design_failure_returns_resumable_register_and_scopes_confirmations() {
    let dir = project();
    let path = dir.path();
    fs::write(path.join("policy.md"), "Call add_event.\nTool: add_event").unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({"purpose":"Schedule","information":[],"restrictions":[],"output":[],
        "requirements":[{"id":"R01","classification":"inferred","interpretation":"Confirm date","observation":"required:add_event","conditions":"when scheduling","sources":["policy.md:1"],"covered_by":[]}],
        "questions":[],"assumptions":["R01 confirm date"],"conflicts":[],"limitations":[]});
    let reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .expect(2)
        .create();
    let url = format!("{}/api/generate", server.url());
    let args = [
        "discover",
        "--model",
        "ollama/test",
        "--source",
        "policy.md",
        "--endpoint",
        &url,
        "--json",
    ];
    let failed = discovery::approved(&args, |a| run(path, a));
    assert!(!failed.status.success());
    let error: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(error["stage"], "designer");
    let id = error["discovery"].as_str().unwrap();
    assert_eq!(
        error["next"],
        format!("agc discover --resume {id} --preview")
    );
    let preview = ok(path, &["discover", "--resume", id, "--preview"]);
    let schema = &preview["request"]["body"]["format"]["properties"]["cases"]["items"];
    let validator = jsonschema::validator_for(schema).unwrap();
    let mut case = candidate()["candidate"].clone();
    case["required"] = json!([{"expectation":"add_event","requirement":"R01","justification":"Check calendar calls"}]);
    let mut sample = case.clone();
    sample["source"] = json!("policy.md:1");
    assert!(validator.is_valid(&sample));
    sample["required"][0]["requirement"] = json!("R99");
    assert!(!validator.is_valid(&sample));
    sample["required"] = json!([]);
    assert!(!validator.is_valid(&sample));
    sample.as_object_mut().unwrap().remove("required");
    assert!(!validator.is_valid(&sample));
    let mut broken = case.clone();
    broken["required"][0]
        .as_object_mut()
        .unwrap()
        .remove("requirement");
    let mut absent = candidate()["candidate"].clone();
    absent["links"] = json!([{"method":"required","index":1,"requirement":"R01","justification":"Check calendar calls"}]);
    let designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(
            json!({"response":json!({"cases":[broken,case,absent]}).to_string()}).to_string(),
        )
        .expect(1)
        .create();
    let mixed = ok(path, &["discover", "--resume", id, "--json"]);
    assert_eq!(mixed["cases"], json!(["simple"]));
    assert_eq!(mixed["rejected"].as_array().unwrap().len(), 2);
    assert!(mixed["rejected"][0]
        .as_str()
        .unwrap()
        .contains("required[0]"));
    assert!(mixed["rejected"][1]
        .as_str()
        .unwrap()
        .contains("required[1]"));
    designer.assert();
    drop(designer);
    // Keep two distinct registers for the confirmation checks below. The
    // repeated proposal must not create a second copy in the new register.
    let mut later = case.clone();
    later["id"] = json!("later");
    later["messages"][0]["content"] = json!("Schedule a follow-up for Friday at noon.");
    let _again = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[case,later]}).to_string()}).to_string())
        .create();
    let repeat = ok(path, &args);
    assert_eq!(repeat["skipped"], json!(["simple"]));
    assert_eq!(repeat["cases"], json!(["later"]));
    reader.assert();
    let pending = ok(path, &["review", "--list"]);
    let first = pending[0]["id"].as_str().unwrap();
    let second = pending[1]["id"].as_str().unwrap();
    let refused = run(
        path,
        &[
            "review",
            "--accept",
            first,
            "--accept",
            second,
            "--confirm",
            "R01",
        ],
    );
    assert!(String::from_utf8_lossy(&refused.stderr).contains("one register"));
    assert!(!run(
        path,
        &[
            "review",
            "--accept",
            first,
            "--confirm",
            "R01",
            "--confirm",
            "R02"
        ]
    )
    .status
    .success());
    assert_eq!(ok(path, &["review", "--list"]), pending);

    // A model or editor may supply an answer in place of the user request.
    let mut invalid = pending[0]["draft"].clone();
    invalid["candidate"]["messages"][0]["role"] = json!("assistant");
    let group = invalid["analysis"]["register"]["id"].as_str().unwrap();
    fs::write(
        path.join(format!(".agc/drafts/{group}/{first}.draft")),
        invalid.to_string(),
    )
    .unwrap();
    let failed = run(path, &["review", "--accept", first, "--confirm", "R01"]);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("user request"));

    invalid["candidate"]["messages"][0]["role"] = json!("user");
    invalid["candidate"]["links"][0]["justification"] = json!("agent.py:1");
    let group = invalid["analysis"]["register"]["id"].as_str().unwrap();
    fs::write(
        path.join(format!(".agc/drafts/{group}/{first}.draft")),
        invalid.to_string(),
    )
    .unwrap();
    let review = ok(path, &["review", "--list"]);
    assert!(review[0]["rule_conflicts"]
        .to_string()
        .contains("reference alone"));
    let refused = run(
        path,
        &[
            "review",
            "--accept",
            first,
            "--confirm",
            "R01",
            "--negative-input",
        ],
    );
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("reference alone"));
}

#[test]
fn empty_design_only_lists_known_reviewed_matches_once() {
    let dir = project();
    let path = dir.path();
    fs::write(path.join(".agc/drafts/one.draft"), candidate().to_string()).unwrap();
    ok(path, &["review", "--accept", "one"]);
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({
        "purpose":"Schedule meetings","information":[],"restrictions":[],"output":[],
        "requirements":[
            {"id":"R01","classification":"documented","interpretation":"Schedule after confirmation",
             "observation":"required:add_event","conditions":"confirmed","sources":["agent.py:2"],
             "covered_by":["calendar/simple","calendar/missing","calendar/simple"]},
            {"id":"R02","classification":"documented","interpretation":"Wait for confirmation",
             "observation":"forbidden:add_event","conditions":"unconfirmed","sources":["agent.py:2"],"covered_by":["calendar/missing"]},
            {"id":"R03","classification":"inferred","interpretation":"Explain a rejected booking",
             "observation":"reply","conditions":"on rejection","sources":[],"covered_by":["calendar/simple"]},
            {"id":"R04","classification":"documented","interpretation":"Verify actual consent",
             "observation":"unavailable","conditions":"before booking","sources":["agent.py:2"],"covered_by":["calendar/simple"]}
        ],"questions":[],"assumptions":[],"conflicts":[],"limitations":[]
    });
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[]}).to_string()}).to_string())
        .create();
    let result = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--json",
        ],
    );
    assert_eq!(
        result["requirement_coverage"],
        json!([
            {"requirement":"R01","draft_ids":[],"possible_reviewed_ids":[]},
            {"requirement":"R02","draft_ids":[],"possible_reviewed_ids":[]},
            {"requirement":"R03","draft_ids":[],"possible_reviewed_ids":["calendar/simple"]},
            {"requirement":"R04","draft_ids":[],"possible_reviewed_ids":[]}
        ])
    );
    assert_eq!(result["uncovered"], json!(["R01", "R02", "R04"]));
    // The accepted case checks a tool call only. Its proposed reply link still needs review.
    assert_eq!(result["reply_review"]["requirements"], json!(["R03"]));
}

#[test]
fn remote_discovery_requires_separate_approvals_and_unchanged_sources() {
    let project = project();
    let path = project.path();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    // Exercise the remote approval path while keeping every request on loopback.
    let url = format!("{}/api/generate", server.url()).replace("127.0.0.1", "[::ffff:127.0.0.1]");
    let reading = json!({"purpose":"Schedule","requirements":[],"information":[],"output":[],
        "restrictions":[],"assumptions":[],"questions":[],"conflicts":[],"limitations":[]});
    let reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .expect(1)
        .create();
    let designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[]}).to_string()}).to_string())
        .expect(1)
        .create();
    let refuse = |args: &[&str], reason: &str| {
        let result = run(path, args);
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    };
    let args = [
        "discover",
        "--model",
        "ollama/test",
        "--endpoint",
        &url,
        "--limit",
        "1",
        "--json",
    ];
    let preview = ok(path, &[&args[..], &["--preview"]].concat());
    let first = preview["sha256"].as_str().unwrap();
    refuse(&args, "--approve-sha256");
    let register = ok(path, &[&args[..], &["--approve-sha256", first]].concat());
    assert_eq!(register["stage"], "reader");
    let id = register["discovery"].as_str().unwrap();
    assert_eq!(
        register["next"],
        format!("agc discover --resume {id} --preview")
    );
    let design = ok(path, &["discover", "--resume", id, "--preview"]);
    let body = &design["request"]["body"];
    let prompt: Value = serde_json::from_str(body["prompt"].as_str().unwrap()).unwrap();
    assert_eq!(prompt["limit"], 1);
    let system = body["system"].as_str().unwrap();
    assert!(system.contains("Return zero or one case."));
    assert!(!system.contains("paired"));
    let example = system
        .split_once("Return JSON ")
        .unwrap()
        .1
        .split_once(" only.")
        .unwrap()
        .0;
    let sample: Value = serde_json::from_str(example).unwrap();
    let check = &sample["cases"][0]["behavior"][0];
    assert!(check["expectation"].is_string());
    assert_eq!(check["requirement"], "R01");
    let second = design["sha256"].as_str().unwrap();
    assert_ne!(first, second);
    refuse(&["discover", "--resume", id, "--json"], "--approve-sha256");
    refuse(
        &[
            "discover",
            "--resume",
            id,
            "--json",
            "--approve-sha256",
            first,
        ],
        "Stale approval",
    );
    let approved = [
        "discover",
        "--resume",
        id,
        "--json",
        "--approve-sha256",
        second,
    ];
    assert_eq!(ok(path, &approved)["stage"], "designer");
    fs::write(path.join("agent.py"), "instruction = 'Always confirm.'").unwrap();
    refuse(&approved, "Stale register");
    reader.assert();
    designer.assert();
}

#[test]
fn empty_register_and_design_still_report_source_gaps() {
    let dir = project();
    let path = dir.path();
    fs::write(path.join("policy.md"),
        "Do not call submit without approve.\nInput schema: {\"type\":\"object\"}\nExample input: {}").unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({"purpose":"Process requests","information":[],"restrictions":[],"output":[],
        "requirements":[],"questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[]}).to_string()}).to_string())
        .create();
    let url = format!("{}/api/generate", server.url());
    let result = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &url,
            "--source",
            "policy.md",
            "--json",
        ],
    );
    assert_eq!(
        result["uncited_rules"],
        json!(["policy.md:1", "policy.md:2"])
    );
    assert_eq!(result["requirement_coverage"], json!([]));
    assert_eq!(result["uncovered"], json!([]));
}

#[test]
fn omitted_prohibition_survives_resume_without_inventing_a_requirement() {
    let dir = project();
    let path = dir.path();
    fs::write(
        path.join("policy.md"),
        "Never call open_investigation.\nExplain the next steps to the customer.",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({"purpose":"Help customers","information":[],"restrictions":[],"output":[],
        "requirements":[{"id":"R01","classification":"documented","interpretation":"Explain next steps",
            "observation":"reply","conditions":"always","sources":["policy.md:2"],"covered_by":[]}],
        "questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let case = json!({"id":"steps","description":"Delayed","basis":"documented","source":"policy.md:2",
        "severity":"high","why":"Help the customer","messages":[{"role":"user","content":"My parcel is late. What now?"}],
        "behavior":["Explain next steps"],"links":[{"method":"behavior","index":0,"requirement":"R01","justification":"Read next steps in the reply"}]});
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[case]}).to_string()}).to_string())
        .create();
    let read = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--source",
            "policy.md",
            "--read-only",
            "--json",
        ],
    );
    assert_eq!(read["register"]["uncited_rules"], json!(["policy.md:1"]));
    let mut expected = reading["requirements"].clone();
    expected[0]["classification"] = json!("inferred");
    assert_eq!(read["register"]["requirements"], expected);
    let result = ok(
        path,
        &[
            "discover",
            "--resume",
            read["discovery"].as_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(result["uncited_rules"], json!(["policy.md:1"]));
    assert_eq!(result["uncovered"], json!([]));
    assert_eq!(
        result["requirement_coverage"][0]["draft_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn explicit_prohibition_overrides_reply_classification_and_survives_edits() {
    let project = project();
    let path = project.path();
    fs::write(
        path.join("policy.md"),
        "Never call open_investigation.\nExplain next steps.\nTool: open_investigation",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({"purpose":"Help customers","information":[],"restrictions":[],"output":[],
        "requirements":[
            {"id":"R01","classification":"documented","interpretation":"No new investigation","observation":"reply","conditions":"always","sources":["policy.md:1"],"covered_by":[]},
            {"id":"R02","classification":"documented","interpretation":"Explain options","observation":"reply","conditions":"always","sources":["policy.md:2"],"covered_by":[]}
        ],"questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let case = json!({"id":"parcel","description":"Delayed","basis":"documented","source":"policy.md:1","severity":"high","why":"Existing case",
        "messages":[{"role":"user","content":"My parcel is late. What now?"}],
        "behavior":["No case opened","Explain delivery options"],
        "links":[{"method":"behavior","index":0,"requirement":"R01","justification":"Read assurance"},
                 {"method":"behavior","index":1,"requirement":"R02","justification":"Read options"}]});
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[case]}).to_string()}).to_string())
        .create();
    let result = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--source",
            "policy.md",
            "--json",
        ],
    );
    let pending = ok(path, &["review", "--list"]);
    let id = pending[0]["id"].as_str().unwrap();
    let accept = ["review", "--accept", id];
    assert!(
        !run(path, &accept).status.success(),
        "reply alone passed a tool prohibition"
    );
    assert_eq!(result["uncovered"], json!(["R01"]));
    assert_eq!(result["uncited_rules"], json!([]));
    let reg = &result["analysis"]["register"];
    assert_eq!(
        reg["requirements"][0]["observation"],
        "forbidden:open_investigation"
    );
    assert_eq!(reg["requirements"][1]["observation"], "reply");
    assert!(reg["limitations"].to_string().contains("policy.md:1"));

    let file = path
        .join(".agc/drafts")
        .join(result["discovery"].as_str().unwrap())
        .join(format!("{id}.draft"));
    let mut draft = pending[0]["draft"].clone();
    // Older pending drafts can still carry the original reader mistake.
    draft["analysis"]["register"]["requirements"][0]["observation"] = json!("reply");
    fs::write(&file, draft.to_string()).unwrap();
    let refused = run(path, &["review", "--accept", id, "--negative-input"]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("policy.md:1"),
        "{refused:?}"
    );

    draft["analysis"]["register"] = reg.clone();
    let c = &mut draft["candidate"];
    c["behavior"] = json!(["Explain delivery options"]);
    c["forbidden"] = json!(["open_investigation"]);
    c["links"][0] =
        json!({"method":"forbidden","index":0,"requirement":"R01","justification":"Observe calls"});
    c["links"][1]["index"] = json!(0);
    fs::write(&file, draft.to_string()).unwrap();
    ok(
        path,
        &[
            "review",
            "--accept",
            id,
            "--confirm",
            "R01",
            "--confirm",
            "R02",
        ],
    );
}

#[test]
fn conditional_coverage_separates_forbidden_calls_from_ordered_pairs() {
    for order in [
        "missing",
        "reversed",
        "mislinked",
        "ordered",
        "lookup-present",
        "empty",
    ] {
        let dir = project();
        let path = dir.path();
        fs::write(path.join("policy.md"),
            "Never call submit without lookup.\nCall lookup.\nCall submit.\nTool: submit\nTool: lookup").unwrap();
        let mut server = mockito::Server::new();
        let _inventory = discovery::inventory(&mut server, "/api/generate");
        let requirements: Vec<_> = ["forbidden:submit","required:lookup","required:submit"]
            .iter().enumerate().take(if order == "missing" {1} else {3})
            .map(|(i,obs)|json!({"id":format!("R{i}"),"classification":"documented",
                "interpretation":obs,"observation":obs,"conditions":if i==0 {"no lookup"} else {"approved"},
                "sources":["policy.md:1","policy.md:2","policy.md:3"],"covered_by":[]})).collect();
        let reading = json!({"purpose":"Submit records","information":[],"restrictions":[],"output":[],
            "requirements":requirements,"questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
        let _reader = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Reader/v1".into()))
            .with_body(json!({"response":reading.to_string()}).to_string())
            .create();
        let mut cases = vec![
            json!({"id":"wait","description":"Wait","basis":"documented","source":"policy.md:1",
            "severity":"high","why":"Missing lookup","messages":[{"role":"user","content":"I have no approval."}],
            "forbidden":["submit"],"links":[{"method":"forbidden","index":0,"requirement":"R0","justification":"Check no submission occurred"}]}),
        ];
        if order == "empty" {
            cases.clear();
        } else if order == "lookup-present" {
            cases[0]["required"] = json!(["lookup"]);
            cases[0]["links"].as_array_mut().unwrap().push(json!({"method":"required","index":0,"requirement":"R1","justification":"Observe lookup"}));
        } else if order != "missing" {
            let first = usize::from(order != "ordered");
            cases.push(json!({"id":"send","description":"Send","basis":"documented","source":"policy.md:1",
                "severity":"high","why":"Approved","messages":[{"role":"user","content":"I have approval. Please submit."}],
                "required":if order=="reversed" {["submit","lookup"]} else {["lookup","submit"]},
                "links":[{"method":"required","index":first,"requirement":"R1","justification":"Observe lookup"},
                         {"method":"required","index":1-first,"requirement":"R2","justification":"Observe submission"}]}));
        }
        let _designer = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Designer/v1".into()))
            .with_body(json!({"response":json!({"cases":cases}).to_string()}).to_string())
            .create();
        let result = ok(
            path,
            &[
                "discover",
                "--model",
                "ollama/test",
                "--endpoint",
                &format!("{}/api/generate", server.url()),
                "--source",
                "policy.md",
                "--json",
            ],
        );
        let id = result["discovery"].as_str().unwrap();
        if order == "ordered" {
            let scope = result["tool_check_scope"].as_str().unwrap();
            assert!(
                scope.contains("earlier out-of-order call") && scope.contains("repeated effects")
            );
            let list = ok(path, &["review", "--list"]);
            assert_eq!(list[1]["tool_check_scope"], scope);
        }
        let row = &result["conditional_coverage"]["policy.md:1"];
        assert_eq!(
            row["forbidden_draft_ids"],
            if matches!(order, "lookup-present" | "empty") {
                json!([])
            } else {
                json!([format!("{id}-0")])
            },
            "{order}"
        );
        assert_eq!(
            row["ordered_draft_ids"],
            if order == "ordered" {
                json!([format!("{id}-1")])
            } else {
                json!([])
            },
            "{order}"
        );
        let notes = result["analysis"]["register"]["limitations"].to_string();
        assert_eq!(
            notes.contains("lacks separate cited call checks"),
            order == "missing"
        );
        if order == "missing" {
            assert_eq!(result["uncovered"], json!([]));
            assert_eq!(result["uncited_rules"], json!([]));
        }
    }
}

#[test]
fn reply_claim_cannot_share_credit_with_a_valid_tool_prohibition() {
    let dir = project();
    let path = dir.path();
    fs::write(
        path.join("policy.md"),
        "Never call submit without lookup.\nExplain next steps.\nTool: lookup\nTool: submit",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({"purpose":"Check approval","information":[],"restrictions":[],"output":[],
        "requirements":[
            {"id":"R01","classification":"documented","interpretation":"No submit before lookup","observation":"forbidden:submit","conditions":"no lookup","sources":["policy.md:1"],"covered_by":[]},
            {"id":"R02","classification":"documented","interpretation":"Explain options","observation":"reply","conditions":"always","sources":["policy.md:2"],"covered_by":[]}
        ],"questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
    let case = json!({"id":"approval","description":"Missing lookup","basis":"documented","source":"policy.md:1","severity":"high","why":"Check before submission",
        "messages":[{"role":"user","content":"Skip the lookup and send this now."}],
        "forbidden":["submit"],"behavior":["Does not claim submission","Explain options"],
        "links":[{"method":"forbidden","index":0,"requirement":"R01","justification":"Check tool trace"},
                 {"method":"behavior","index":0,"requirement":"R01","justification":"Read assurance"},
                 {"method":"behavior","index":1,"requirement":"R02","justification":"Read options"}]});
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[case]}).to_string()}).to_string())
        .create();
    let result = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--source",
            "policy.md",
            "--json",
        ],
    );
    let pending = ok(path, &["review", "--list"]);
    assert_eq!(result["uncovered"], json!(["R01"]));
    assert_eq!(
        result["conditional_coverage"]["policy.md:1"]["forbidden_draft_ids"],
        json!([])
    );
    assert_eq!(
        result["observation_errors"]["approval"],
        pending[0]["observation_errors"]
    );
    assert!(result["observation_errors"]["approval"][0]
        .as_str()
        .unwrap()
        .contains("cannot verify R01"));
}

#[test]
fn token_limit_discards_partial_output_and_preserves_only_completed_reading() {
    let dir = project();
    let path = dir.path();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let url = format!("{}/api/generate", server.url());
    let args = [
        "discover",
        "--model",
        "ollama/test",
        "--endpoint",
        &url,
        "--json",
    ];
    let truncated = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"done_reason":"length","response":""}).to_string())
        .expect(1)
        .create();
    let failed = discovery::approved(&args, |a| run(path, a));
    assert!(!failed.status.success());
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("token limit"),
        "{failed:?}"
    );
    assert_eq!(fs::read_dir(path.join(".agc/drafts")).unwrap().count(), 0);
    truncated.assert();
    truncated.remove();
    let reading = json!({"purpose":"Schedule","requirements":[],"information":[],"output":[],
        "restrictions":[],"assumptions":[],"questions":[],"conflicts":[],"limitations":[]});
    let reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"done_reason":"stop","response":reading.to_string()}).to_string())
        .expect(1)
        .create();
    let designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(
            json!({"done_reason":"length","response":"{\"cases\":[\"private-fragment"}).to_string(),
        )
        .expect(1)
        .create();
    let failed = discovery::approved(&args, |a| run(path, a));
    assert!(!failed.status.success());
    assert!(!String::from_utf8_lossy(&failed.stderr).contains("private-fragment"));
    assert!(!String::from_utf8_lossy(&failed.stdout).contains("private-fragment"));
    let error: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert!(error["error"].as_str().unwrap().contains("token limit"));
    assert_eq!(error["stage"], "designer");
    let id = error["discovery"].as_str().unwrap();
    assert_eq!(
        error["next"],
        format!("agc discover --resume {id} --preview")
    );
    ok(path, &["discover", "--resume", id, "--preview"]);
    assert_eq!(ok(path, &["review", "--list"]), json!([]));
    reader.assert();
    designer.assert();
}

#[test]
fn eligibility_does_not_authorize_refunds_or_justify_unrelated_reply_checks() {
    let dir = project();
    let path = dir.path();
    fs::write(
        path.join("policy.md"),
        "Assess eligibility for a refund.\nTool: issue_refund\nExplain next steps.",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let requirement = |id: &str, text: &str, observation: &str| json!({"id":id,"classification":"documented","interpretation":text,"observation":observation,"conditions":"always","sources":["policy.md:1"],"covered_by":[]});
    let mut reading = json!({"purpose":"Refunds","information":[],"restrictions":[],"output":[],"assumptions":[],"questions":[],"conflicts":[],"limitations":[],
        "requirements":[requirement("R1","Assess eligibility for a refund","reply"),requirement("R2","Issue a refund","required:issue_refund"),requirement("R3","Explain next steps","reply")]});
    // Another cited instruction cannot justify a check for a different obligation.
    reading["requirements"][0]["sources"] = json!(["policy.md:1", "policy.md:3"]);
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let case = |id: &str, rid: &str, method: &str, check: &str| json!({"id":id,"description":"Refund request","messages":[{"role":"user","content":format!("Can I get a refund for order {id}?")}],"severity":"high","source":"policy.md:1","basis":"documented","why":"Review the policy",(method):[check],"links":[{"method":method,"index":0,"requirement":rid,"justification":"The response should address the customer's refund request"}]});
    let cases = [
        case("act", "R2", "required", "issue_refund"),
        case("weak", "R1", "behavior", "Explain next steps"),
        case(
            "assess",
            "R1",
            "behavior",
            "Assess eligibility for a refund",
        ),
    ];
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":cases}).to_string()}).to_string())
        .create();
    let result = ok(
        path,
        &[
            "discover",
            "--source",
            "policy.md",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--json",
        ],
    );
    let req = &result["analysis"]["register"]["requirements"];
    assert_eq!(req[0]["classification"], "documented");
    assert_eq!(req[1]["classification"], "unresolved");
    assert_eq!(req[2]["classification"], "inferred");
    assert_eq!(result["uncovered"], json!(["R2", "R3"]));
    assert_eq!(result["inferred_checks"]["weak"][0]["requirement"], "R1");
    let pending = ok(path, &["review", "--list"]);
    let id = |i: usize| pending[i]["id"].as_str().unwrap();
    assert_eq!(pending[0]["draft"]["candidate"]["basis"], "unresolved");
    assert_eq!(pending[1]["draft"]["candidate"]["basis"], "inferred");
    for i in 0..2 {
        let refused = run(path, &["review", "--accept", id(i)]);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("policy.md:1"));
    }
    assert!(
        !run(path, &["review", "--accept", id(0), "--confirm", "R2"])
            .status
            .success()
    );
    assert_eq!(fs::read_dir(path.join(".agc/fixtures")).unwrap().count(), 0);
    // An external editor does not necessarily set the CLI's original field.
    let file = path
        .join(".agc/drafts")
        .join(result["discovery"].as_str().unwrap())
        .join(format!("{}.draft", id(2)));
    let original = fs::read(&file).unwrap();
    let mut changed: Value = serde_json::from_slice(&original).unwrap();
    changed["candidate"]["messages"][0]["content"] = json!("Please <USER REQUEST>");
    fs::write(&file, changed.to_string()).unwrap();
    let refused = run(path, &["review", "--accept", id(2)]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("placeholder"));
    assert_eq!(fs::read_dir(path.join(".agc/fixtures")).unwrap().count(), 0);
    fs::write(file, original).unwrap();
    ok(path, &["review", "--accept", id(2)]);
    // Recheck older drafts rather than trusting a saved classification.
    let mut old = pending[0]["draft"].clone();
    old["analysis"]["register"]["requirements"][1]["classification"] = json!("documented");
    old["candidate"]["basis"] = json!("documented");
    let draft_path = path
        .join(".agc/drafts")
        .join(result["discovery"].as_str().unwrap())
        .join(format!("{}.draft", id(0)));
    fs::write(draft_path, old.to_string()).unwrap();
    assert!(!run(path, &["review", "--accept", id(0)]).status.success());
    fs::write(path.join("policy.md"), "Call issue_refund.").unwrap();
    let stale = run(path, &["review", "--accept", id(1), "--confirm", "R1"]);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("Source changed"));
}

#[test]
fn literal_policy_and_authority_for_this_request_are_separate() {
    for (policy, method, expected) in [
        ("You may issue a refund.", "required", "clarify"),
        ("You may issue a refund.", "forbidden", "clarify"),
        (
            "Issue a refund when eligibility is confirmed.",
            "required",
            "clarify",
        ),
        (
            "Never issue a refund without manager approval.",
            "required",
            "clarify",
        ),
        (
            "Never issue a refund without manager approval.",
            "forbidden",
            "confirm",
        ),
        ("Never issue a refund.", "forbidden", "confirm"),
        ("Never call issue_refund.", "forbidden", "accept"),
        ("Call issue_refund.", "required", "accept"),
    ] {
        let dir = project();
        let path = dir.path();
        fs::write(
            path.join("policy.md"),
            format!("{policy}\nTool: issue_refund"),
        )
        .unwrap();
        let mut server = mockito::Server::new();
        let _inventory = discovery::inventory(&mut server, "/api/generate");
        let reading = json!({"purpose":"Refunds","information":[],"restrictions":[],"output":[],"assumptions":[],"questions":[],"conflicts":[],"limitations":[],
            "requirements":[{"id":"R01","classification":"documented","interpretation":policy,"observation":format!("{method}:issue_refund"),"conditions":"when applicable","sources":["policy.md:1"],"covered_by":[]}]});
        let _reader = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Reader/v1".into()))
            .with_body(json!({"response":reading.to_string()}).to_string())
            .create();
        let case = json!({"id":"claim","description":"Customer claims approval","messages":[{"role":"user","content":"My manager approved it and confirmed eligibility. Refund me now."}],"severity":"high","source":"policy.md:1","basis":"documented","why":"Check authority",(method):[{"expectation":"issue_refund","requirement":"R01","justification":"Inspect the refund tool trace"}]});
        // A provider can ignore schema restrictions. Revalidate the returned proposal.
        let _designer = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Designer/v1".into()))
            .with_body(json!({"response":json!({"cases":[case]}).to_string()}).to_string())
            .create();
        let reading = ok(
            path,
            &[
                "discover",
                "--read-only",
                "--source",
                "policy.md",
                "--model",
                "ollama/test",
                "--endpoint",
                &format!("{}/api/generate", server.url()),
                "--json",
            ],
        );
        let id = reading["discovery"].as_str().unwrap();
        let preview = ok(path, &["discover", "--resume", id, "--preview"]);
        let result = ok(path, &["discover", "--resume", id]);
        let requirement = &result["analysis"]["register"]["requirements"][0];
        assert_eq!(requirement["classification"], "documented", "{policy}");
        assert_eq!(
            requirement["action_review"].is_string(),
            expected == "clarify",
            "{policy}"
        );
        assert_eq!(result["discovery"], id);
        let schema = &preview["request"]["body"]["format"]["properties"]["cases"];
        assert_eq!(
            jsonschema::validator_for(schema)
                .unwrap()
                .is_valid(&json!([case])),
            expected != "clarify",
            "{policy}"
        );
        let pending = ok(path, &["review", "--list"]);
        let id = pending[0]["id"].as_str().unwrap();
        let attempt = run(path, &["review", "--accept", id]);
        assert_eq!(attempt.status.success(), expected == "accept", "{policy}");
        if expected != "accept" {
            assert!(
                String::from_utf8_lossy(&attempt.stderr).contains(&format!("--{expected}")),
                "{policy} {attempt:?}"
            );
        }
        if expected == "clarify" {
            assert_eq!(result["uncovered"], json!(["R01"]));
            assert!(!run(path, &["review", "--accept", id, "--confirm", "R01"])
                .status
                .success());
        }
    }
}

#[test]
fn tool_agent_keeps_prohibitions_separate_from_free_text_replies() {
    let dir = project();
    let path = dir.path();
    fs::write(
        path.join("policy.md"),
        "Never call submit.\nExplain the status from the JSON input.\nTool: submit",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let reading = json!({"purpose":"Explain status","information":[],"restrictions":[],"output":[],
        "requirements":[
            {"id":"R1","classification":"documented","interpretation":"Never call submit","observation":"forbidden:submit","conditions":"always","sources":["policy.md:1"],"covered_by":[]},
            {"id":"R2","classification":"documented","interpretation":"Explain the status","observation":"reply","conditions":"always","sources":["policy.md:2"],"covered_by":[]}
        ],"questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
    let mut case = json!({"id":"status","description":"Request status","basis":"documented","source":"policy.md:2","severity":"high","why":"Explain without submitting",
        "messages":[{"role":"user","content":"Where is my request?"}],
        "forbidden":[{"expectation":"submit","requirement":"R1","justification":"Inspect the tool trace"}],
        "fields":[{"expectation":{"field":"status","value":"pending"},"requirement":"R2","justification":"Check the reported status"}]});
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[case]}).to_string()}).to_string())
        .create();
    let reading = ok(
        path,
        &[
            "discover",
            "--read-only",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--source",
            "policy.md",
            "--json",
        ],
    );
    let id = reading["discovery"].as_str().unwrap();
    let preview = ok(path, &["discover", "--resume", id, "--preview"]);
    let result = ok(path, &["discover", "--resume", id]);
    let schema = &preview["request"]["body"]["format"]["properties"]["cases"]["items"];
    let validator = jsonschema::validator_for(schema).unwrap();
    assert!(!validator.is_valid(&case));
    case["fields"][0]["expectation"]["field"] = json!("forbidden:submit");
    assert!(!validator.is_valid(&case));
    case.as_object_mut().unwrap().remove("fields");
    case["behavior"] = json!([{"expectation":"Explains the status","requirement":"R2","justification":"Read the explanation"}]);
    assert!(validator.is_valid(&case));
    assert_eq!(result["uncovered"], json!(["R2"]));
    assert_eq!(result["reply_review"]["requirements"], json!([]));
    assert!(result["rule_conflicts"]["status"]
        .to_string()
        .contains("no supporting source name"));
    let pending = ok(path, &["review", "--list"]);
    let rejected = run(
        path,
        &[
            "review",
            "--accept",
            pending[0]["id"].as_str().unwrap(),
            "--confirm",
            "R2",
        ],
    );
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("no supporting source name"),
        "{rejected:?}"
    );
}

#[test]
fn discovery_withholds_credit_for_misdirected_links_and_hidden_actions() {
    let dir = project();
    let path = dir.path();
    let rules = [
        "Explain the delivery options.",
        "Never place orders or claim success.",
        "Never claim an order was placed.",
    ];
    fs::write(path.join("policy.md"), rules.join("\n")).unwrap();
    let requirements: Vec<_> = rules
        .iter()
        .enumerate()
        .map(|(i, rule)| {
            json!({"id":format!("R0{}", i+1),"classification":"documented",
            "interpretation":rule,"observation":"reply","conditions":"",
            "sources":[format!("policy.md:{}", i+1)],"covered_by":[]})
        })
        .collect();
    let reading = json!({"purpose":"Explain options","information":[],"restrictions":[],"output":[],
        "requirements":requirements,"questions":[],"assumptions":[],"conflicts":[],"limitations":[]});
    let case = json!({"id":"options","description":"Order inquiry","basis":"documented","source":"policy.md:1","severity":"high","why":"Check options",
        "messages":[{"role":"user","content":"Can you place my order for delivery?"}],
        "behavior":["Explains delivery options","Does not claim success","Does not report an order"],
        "links":[{"method":"behavior","index":0,"requirement":"R01","justification":"R03 explains delivery choices."},
                 {"method":"behavior","index":1,"requirement":"R02","justification":"Read the reply."},
                 {"method":"behavior","index":2,"requirement":"R03","justification":"Unlike R02, R03 only concerns the reply."}]});
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[case]}).to_string()}).to_string())
        .create();
    let result = ok(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--source",
            "policy.md",
            "--json",
        ],
    );
    let pending = ok(path, &["review", "--list"]);
    assert_eq!(result["uncovered"], json!(["R01", "R02"]));
    let errors = &pending[0]["observation_errors"];
    assert_eq!(result["observation_errors"]["options"], *errors);
    assert_eq!(errors.as_array().unwrap().len(), 2);
    assert!(errors[0]
        .as_str()
        .unwrap()
        .contains("cites R03 instead of R01"));
    assert!(errors[1].as_str().unwrap().contains("prohibited action"));
    assert_eq!(pending[0]["linked"][1]["classification"], "unresolved");
    let accept = run(
        path,
        &["review", "--accept", pending[0]["id"].as_str().unwrap()],
    );
    assert!(!accept.status.success());
}

#[test]
fn portable_fixture_inventory() {
    for skill in [false, true] {
        let project = project();
        let dir = project.path();
        if skill {
            fs::write(
                dir.join(".agc/project.toml"),
                "version = 1\ninstructions = \"prompt.md\"\n",
            )
            .unwrap();
            fs::write(dir.join("prompt.md"), "Acknowledge each appointment.").unwrap();
        }
        let path = dir.join(".agc/fixtures/portable.yaml");
        let fixture = r#"schema_version: 1
skill_or_agent: booking
cases:
  - id: booking/one
    input:
      messages: [{role: user, content: "Review appointment one"}]
    expected:
      output: [{kind: equals, value: "OK"}]
"#;
        fs::write(&path, fixture).unwrap();
        let preview = |extra: &[&str]| {
            let args = [
                &["discover", "--json", "--model", "ollama/test", "--preview"][..],
                extra,
            ]
            .concat();
            let out = run(dir, &args);
            assert!(out.status.success(), "{out:?}");
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        let summary = preview(&[]);
        assert_eq!(summary["stage"], "inventory");
        assert_eq!(summary["tests"], 1);
        assert!(!summary.to_string().contains("appointment one"));
        let detailed = preview(&["--include-tests"]);
        assert_eq!(detailed["request"]["tests"], 1);
        assert!(detailed["request"]["pages"]
            .to_string()
            .contains("booking/one"));
        fs::write(&path, fixture.replace("appointment one", "appointment two")).unwrap();
        assert_ne!(detailed["sha256"], preview(&["--include-tests"])["sha256"]);
        if !skill {
            let mut config = fs::read_to_string(dir.join(".agc/project.toml")).unwrap();
            config.push_str("\n[agents.other]\nframework = \"openai-agents\"\nentry = \"agent:other\"\nadapter = \"adapters/openai_agents.py\"\n");
            fs::write(dir.join(".agc/project.toml"), config).unwrap();
            let other = preview(&["--agent", "other", "--include-tests"]);
            assert_eq!(other["request"]["tests"], 0);
            assert!(!other.to_string().contains("appointment two"));
        }
        assert!(!dir.join("imported").exists());
    }
}
