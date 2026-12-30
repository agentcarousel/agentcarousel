//! Approve each synthetic loopback request separately, as a CLI user would.
use serde_json::{json, Value};
use std::process::Output;

pub fn home() -> std::path::PathBuf {
    thread_local! {static HOME:tempfile::TempDir=tempfile::tempdir().unwrap();}
    HOME.with(|d| d.path().to_owned())
}

pub fn inventory(server: &mut mockito::Server, path: &str) -> mockito::Mock {
    server.mock("POST",path).match_body(mockito::Matcher::Regex("Inventory/v1".into()))
        .with_body_from_request(|request|{
            let data:Value=serde_json::from_slice(request.body().unwrap()).unwrap();
            let rows:Vec<Value>=serde_json::from_str(data["prompt"].as_str().or_else(||data["messages"][1]["content"].as_str()).unwrap()).unwrap();
            let reply=json!({"coverage":rows.iter().map(|r|json!({"revision":r["revision"],"behavior":"Checks the synthetic response"})).collect::<Vec<_>>()}).to_string();
            json!({"response":reply,"message":{"content":reply}}).to_string().into_bytes()
        }).create()
}

pub fn approved(args: &[&str], invoke: impl Fn(&[&str]) -> Output) -> Output {
    if args.first() != Some(&"discover")
        || args.contains(&"--preview")
        || args.contains(&"--approve-sha256")
    {
        return invoke(args);
    }
    let send = |a: &[&str]| {
        let p = invoke(&[a, &["--preview", "--include-tests"]].concat());
        if !p.status.success() {
            return p;
        }
        let preview: Value = serde_json::from_slice(&p.stdout).unwrap();
        assert!(preview["request"]["destination"]
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1:"));
        invoke(
            &[
                a,
                &[
                    "--include-tests",
                    "--approve-sha256",
                    preview["sha256"].as_str().unwrap(),
                ],
            ]
            .concat(),
        )
    };
    let read = send(args);
    if !read.status.success() || args.contains(&"--resume") || args.contains(&"--read-only") {
        return read;
    }
    let reg: Value = serde_json::from_slice(&read.stdout).unwrap();
    send(&["discover", "--resume", reg["discovery"].as_str().unwrap()])
}
