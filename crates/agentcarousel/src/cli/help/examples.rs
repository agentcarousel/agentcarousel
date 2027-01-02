//! Example arguments are relative to the command so nested help stays copyable.
pub(super) fn examples(path: &str) -> [(&'static str, &'static str); 3] {
    match path {
        "agc" => [
            ("Initialize this project", "init"),
            ("Propose test cases, then run agc review", "discover"),
            ("Run reviewed tests and check evidence", "carousel"),
        ],
        "agc history" => [
            ("List recent runs", ""),
            ("Show the latest run", "--limit 1"),
            ("Read directory history", "--project ."),
        ],
        "agc show" => [
            ("Inspect a saved run", "RUN_ID"),
            ("Inspect a test in the latest run", "delayed-shipment"),
            ("Choose the exact run", "--run RUN_ID delayed-shipment"),
        ],
        "agc robots" => [
            ("Find a check", "lookup gate_on_rules"),
            ("Check source ranges", "map"),
            ("Inspect available commands", "commands"),
        ],
        "agc robots domain" => [
            ("Read the versioned rules", ""),
            ("Inspect the trial schema", "schema"),
            ("Check the example sequences", "examples"),
        ],
        "agc robots probe-ack" => [
            ("Delay confirmation", "delay.json -- ./agent"),
            ("Return a rejection", "reject.json -- ./agent"),
            ("Withhold the reply", "missing.json -- python3 agent.py"),
        ],
        "agc robots runtime" => [
            ("Read a portable record", "run.json"),
            ("Check a separate digest", "run.json --sha256 DIGEST"),
            ("Inspect a failed evaluation", "failed.json"),
        ],
        "agc robots results" => [
            ("Summarize a run", "RUN_ID"),
            ("Find cases to review", "RUN_ID --review"),
            (
                "Inspect a recorded attempt",
                "RUN_ID --case routing/check --attempt 2",
            ),
        ],
        "agc robots lookup" => [
            ("Find a function", "gate_on_rules"),
            ("Read the matching lines", "discover.binding --show"),
            ("Select a file and function", "cli/verify.rs:verify --show"),
        ],
        "agc robots map" => [
            ("Check the current checkout", ""),
            ("Check another checkout", "--root ../agentcarousel"),
            ("Refresh source ranges", "--write"),
        ],
        "agc robots commands" => [
            ("List commands", ""),
            ("Inspect review flags", "review"),
            ("Inspect lookup flags", "robots lookup"),
        ],
        "agc config" => [
            ("Set a model", "--model ollama/qwen2.5:7b"),
            ("Inspect defaults", "--show"),
            ("Check connection", "--test"),
        ],
        "agc scan" => [
            ("Current directory", "."),
            ("Another directory", "examples/skills"),
            ("Machine readable", "--json"),
        ],
        "agc carousel" => [
            ("Preview a run", "--preview --repeat 1"),
            ("Use saved responses", "--offline --example"),
            ("Run a reviewed agent", "--target local --repeat 5"),
        ],
        "agc init" => [
            ("Preview skill setup", "--dry-run"),
            (
                "Add an existing agent",
                "--framework google-adk --entry agent:root_agent",
            ),
            ("Create a calendar agent", "--starter --framework langgraph"),
        ],
        "agc discover" => [
            ("Inspect the request", "--preview"),
            ("Check existing tests", "--include-tests --preview"),
            (
                "Inspect a saved reading before design",
                "--resume ID --preview",
            ),
        ],
        "agc review" => [
            ("List pending tests", "--list"),
            ("Accept one proposal", "--accept proposal-id"),
            ("Reject one proposal", "--reject proposal-id"),
        ],
        "agc trust" => [
            ("Inspect the target", "--target local --show"),
            ("Approve interactively", "--target local"),
            ("Remove approval", "--target local --revoke"),
        ],
        "agc validate" => [
            ("Check one file", "examples/greeting/suite.yaml"),
            ("Check a project", "examples/agents/parcel-desk"),
            (
                "Fail on warnings in CI",
                "examples/greeting/suite.yaml --strict",
            ),
        ],
        "agc batch" => [
            ("Check a submitted job", "status batch_123"),
            ("Wait for results and score them", "fetch batch_123"),
            ("Collect results as JSON", "fetch batch_123 --json"),
        ],
        "agc batch status" => [
            ("Check a submitted job", "batch_123"),
            ("Read the status as JSON", "batch_123 --json"),
            ("Show more detail", "batch_123 -v"),
        ],
        "agc batch fetch" => [
            ("Wait for results and score them", "batch_123"),
            ("Use a project configuration", "batch_123 --config ci.toml"),
            ("Collect results as JSON", "batch_123 --json"),
        ],
        "agc report" => [
            ("Browse recent runs", "list"),
            ("Show the last five runs", "list --limit 5"),
            ("Inspect one run", "show 3NDEKTSV4R"),
        ],
        "agc report list" => [
            ("Browse recent runs", ""),
            ("Limit the history", "--limit 5"),
            ("Read the latest run summary as JSON", "--limit 1 --json"),
        ],
        "agc report show" => [
            ("Look up a saved run", "3NDEKTSV4R"),
            ("Read an extracted run", "evidence/run.json"),
            ("Print the run as JSON", "3NDEKTSV4R --json"),
        ],
        "agc dashboard" => [
            ("Browse local history", ""),
            ("Change the listening port", "--port 8080"),
            ("Open a different database", "--db history.db"),
        ],
        "agc bundle" => [
            ("Pack the current directory", "pack"),
            (
                "Choose an archive name",
                "pack fixtures/customer-support -o suite.tar.gz",
            ),
            ("Check the archive", "verify suite.tar.gz"),
        ],
        "agc bundle pack" => [
            ("Pack the current directory", ""),
            ("Pack a specific suite", "fixtures/customer-support"),
            ("Choose an archive name", ". -o suite.tar.gz"),
        ],
        "agc bundle verify" => [
            ("Check an archive", "suite.tar.gz"),
            ("Check an unpacked directory", "fixtures/customer-support"),
            ("Check a manifest", "bundle.manifest.json"),
        ],
        "agc promote" => [
            ("Apply the quality gate", "3NDEKTSV4R"),
            (
                "Choose the destination suite",
                "3NDEKTSV4R fixtures/customer-support/",
            ),
            (
                "Write initial golden files without the gate",
                "3NDEKTSV4R --bootstrap-golden",
            ),
        ],
        "agc export" => [
            ("Save the latest run", "--last 1 --out evidence.tar.gz"),
            (
                "Combine five runs with an offline report",
                "--last 5 --out review.tar.gz",
            ),
            (
                "Combine existing archives",
                "--evidence-dir runs --out review.tar.gz",
            ),
        ],
        "agc verify" => [
            ("Check archive integrity", "evidence.tar.gz"),
            (
                "Check the signature with a public key",
                "evidence.tar.gz --minisign-pubkey agc.pub",
            ),
            (
                "Check a runtime record",
                "--runtime run.json --sha256 DIGEST",
            ),
        ],
        "agc completions" => [
            ("Print Bash completions", "bash"),
            ("Print Zsh completions", "zsh"),
            ("Print Fish completions", "fish"),
        ],
        "agc update" => [
            ("Check for a new version", "--check"),
            ("Install the latest version", ""),
            ("Install without prompting", "--yes"),
        ],
        "agc doctor" => [
            ("Check the local environment", ""),
            ("Check a project configuration", "--config ci.toml"),
            ("Print diagnostics as JSON", "--json"),
        ],
        "agc metrics" => [
            ("Analyze recent runs", ""),
            ("Focus on a single agent", "--skill customer-support"),
            ("Include up to 50 runs", "--limit 50"),
        ],
        "agc compliance" => [
            (
                "Report against NIST AI RMF",
                "report --framework nist-ai-rmf",
            ),
            (
                "Print HIPAA results as OSCAL",
                "report --framework hipaa --oscal",
            ),
            ("Find gaps for the EU AI Act", "gaps --framework eu-ai-act"),
        ],
        "agc compliance report" => [
            ("Report against NIST AI RMF", "--framework nist-ai-rmf"),
            ("Focus on one agent", "--skill customer-support"),
            ("Print HIPAA results as OSCAL", "--framework hipaa --oscal"),
        ],
        "agc compliance gaps" => [
            ("Find gaps for the EU AI Act", "--framework eu-ai-act"),
            ("Focus on one agent", "--skill customer-support"),
            ("Include up to 50 runs", "--limit 50"),
        ],
        "agc scope" => [
            ("Create a scope file", "init --skill customer-support"),
            ("Check planned coverage", "check --skill customer-support"),
            ("Check a suite directory", "check fixtures/customer-support"),
        ],
        "agc scope init" => [
            (
                "Start a scope file by skill name",
                "--skill customer-support",
            ),
            ("Choose a suite directory", "fixtures/customer-support"),
            ("Use the current directory", "."),
        ],
        "agc scope check" => [
            ("Check coverage by skill name", "--skill customer-support"),
            ("Choose a suite directory", "fixtures/customer-support"),
            ("Check the current directory", "."),
        ],
        "agc compare" => [
            ("Name a baseline", "tag 3NDEKTSV4R --name stable"),
            ("Check the latest run", "-l --baseline stable"),
            (
                "Set the regression threshold",
                "-l --baseline stable --threshold 0.02",
            ),
        ],
        "agc compare tag" => [
            ("Name a baseline", "3NDEKTSV4R --name stable"),
            ("Mark a release candidate", "5NYC4S8X6J --name rc"),
            (
                "Capture the result as JSON",
                "3NDEKTSV4R --name prod --json",
            ),
        ],
        _ => panic!("missing examples for {path}"),
    }
}
