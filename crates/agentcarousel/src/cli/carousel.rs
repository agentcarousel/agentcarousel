//! Evidence carousels (RFC 0004). Export and verification derive the same
//! artifacts from verified run bytes, the declared plan and the review log.
use super::export::{
    attachment_names, copy_attachments, sha256_file_hex, write_json, ExportOptions,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub(super) const VERSION: &str = "0.1.0";
const MAX_BYTES: u64 = 512 * 1024 * 1024;
const FIXED: [&str; 3] = [
    "evidence/carousel.json",
    "report.html",
    "evidence/results.csv",
];
const SCHEMA: &str = include_str!("../../schemas/assurance/carousel/0.1/carousel.schema.json");
fn validator(key: Option<&str>) -> jsonschema::Validator {
    let doc: Value = serde_json::from_str(SCHEMA).expect("embedded JSON");
    jsonschema::options()
        .offline()
        .build(key.map_or(&doc, |k| &doc["properties"][k]))
        .expect("carousel schema")
}
static INDEX: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator(None));
static REVIEWS: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator(Some("reviews")));
static PLAN: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator(Some("plan")));

fn validate(schema: &jsonschema::Validator, doc: &Value) -> Result<(), String> {
    schema
        .validate(doc)
        .map_err(|e| format!("CAR-001 {}: {e}", e.instance_path()))
}
fn read(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}
fn io(e: std::io::Error) -> String {
    e.to_string()
}

struct Run {
    entry: Value,
    cases: BTreeMap<String, String>,
}
impl Run {
    fn load(path: &Path) -> Result<(String, Self), String> {
        let (report, e) = super::verify::carousel_member(path)?;
        let id = e["execution"]["run_id"].as_str().ok_or("missing run ID")?;
        if id.is_empty()
            || id.len() > 192
            || !id.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_alphanumeric() || b == b'_' || i > 0 && matches!(b, b'.' | b'-')
            })
        {
            return Err(format!("CAR-002: unsupported run id {id}"));
        }
        let entry = json!({"run_id":id,"started_at":e["execution"]["started_at"],"finished_at":e["execution"]["finished_at"],
            "sha256":sha256_file_hex(path)?,"spec_version":report["spec_version"],"signature":report["signature"],
            "subject":e["subject"],"mode":e["execution"]["mode"],"limitations":e["limitations"]});
        let mut cases = BTreeMap::new();
        for case in e["cases"].as_array().ok_or("missing cases")? {
            let key = case["id"].as_str().ok_or("missing case id")?;
            if cases
                .insert(
                    key.into(),
                    case["status"].as_str().ok_or("missing status")?.into(),
                )
                .is_some()
            {
                return Err(format!("CAR-002: duplicate case {key}"));
            }
        }
        Ok((id.into(), Self { entry, cases }))
    }
}

type Runs = BTreeMap<String, Run>;
#[derive(serde::Serialize)]
struct Counts {
    planned: Option<u64>,
    executed: u64,
    completed: u64,
    errors: u64,
    unexecuted: Option<u64>,
    original: BTreeMap<String, u64>,
    reviewed: BTreeMap<String, u64>,
}
impl Counts {
    fn new(planned: Option<u64>) -> Self {
        let empty: BTreeMap<_, _> = [
            "passed",
            "failed",
            "error",
            "timed_out",
            "not_tested",
            "flaky",
            "needs_human_review",
        ]
        .into_iter()
        .map(|s| (s.to_owned(), 0))
        .collect();
        Self {
            planned,
            executed: 0,
            completed: 0,
            errors: 0,
            unexecuted: planned,
            original: empty.clone(),
            reviewed: empty,
        }
    }
    fn record(&mut self, run: &Run, reviewed: &BTreeMap<String, String>) -> Result<(), String> {
        self.executed += 1;
        if let Some(n) = self.planned {
            self.unexecuted = Some(
                n.checked_sub(self.executed)
                    .ok_or("CAR-003: executed exceeds planned")?,
            );
        }
        let mut error = false;
        for (key, status) in &run.cases {
            error |= matches!(status.as_str(), "error" | "timed_out");
            *self.original.get_mut(status).ok_or("unknown status")? += 1;
            *self
                .reviewed
                .get_mut(&reviewed[key])
                .ok_or("unknown review status")? += 1;
        }
        if error {
            self.errors += 1;
        } else {
            self.completed += 1;
        }
        Ok(())
    }
}
struct Documents {
    index: Value,

    report: String,
    csv: String,
}
fn csv_field(s: &str) -> String {
    let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", s.replace('"', "\"\""))
}
fn derive(runs: &Runs, plan: Value, reviews: &Value, signed: bool) -> Result<Documents, String> {
    let mut hash = Sha256::new();
    for run in runs.values() {
        hash.update(run.entry["sha256"].as_str().unwrap());
        hash.update(b"\n");
    }
    let id = format!(
        "sha256:{}",
        crate::core::hex_util::hex_lower(&hash.finalize())
    );
    let mut index = json!({"spec":{"name":"agentcarousel-spec/carousel","version":VERSION},"id":id,"plan":plan,"reviews":reviews,
        "runs":runs.values().map(|r|&r.entry).collect::<Vec<_>>()});
    validate(&PLAN, &plan)?;
    validate(&REVIEWS, reviews)?;
    let mut reviewed: BTreeMap<_, _> = runs
        .iter()
        .map(|(id, r)| (id.as_str(), r.cases.clone()))
        .collect();
    for change in reviews["decisions"].as_array().unwrap() {
        let rid = change["run_id"].as_str().unwrap();
        let cid = change["case_id"].as_str().unwrap();
        let current = reviewed
            .get_mut(rid)
            .and_then(|cases| cases.get_mut(cid))
            .ok_or("CAR-004: unknown review target")?;
        let revised = change["revised"].as_str().unwrap();
        let reviewable =
            |s: &str| matches!(s, "passed" | "failed" | "needs_human_review" | "flaky");
        if current != change["original"].as_str().unwrap()
            || current == revised
            || !reviewable(current)
            || !reviewable(revised)
        {
            return Err(format!("CAR-004: invalid transition at {rid}/{cid}"));
        }
        *current = revised.into();
    }
    let groups = plan["groups"].as_array().unwrap();
    let mut totals = Counts::new(if groups.is_empty() { None } else { Some(0) });
    let mut grouped = BTreeMap::new();
    let mut assignments = BTreeMap::new();
    for group in groups {
        let key = group["id"].as_str().unwrap();
        let n = group["planned"].as_u64().ok_or("invalid planned count")?;
        if grouped.insert(key, Counts::new(Some(n))).is_some() {
            return Err("CAR-003: duplicate group".into());
        }
        totals.planned = Some(
            totals
                .planned
                .unwrap()
                .checked_add(n)
                .ok_or("planned count overflow")?,
        );
        for rid in group["run_ids"].as_array().unwrap() {
            let rid = rid.as_str().unwrap();
            if !runs.contains_key(rid) || assignments.insert(rid, key).is_some() {
                return Err(format!("CAR-003: duplicate or unknown run {rid}"));
            }
        }
    }
    let mut csv = "run_id,group_id,case_id,original,reviewed\n".to_string();
    for (rid, r) in runs {
        let outcomes = &reviewed[rid.as_str()];
        totals.record(r, outcomes)?;
        let group = if groups.is_empty() {
            ""
        } else {
            let name = *assignments
                .get(rid.as_str())
                .ok_or("CAR-003: missing group assignment")?;
            grouped.get_mut(name).unwrap().record(r, outcomes)?;
            name
        };
        for (cid, status) in &r.cases {
            csv.push_str(
                &[rid, group, cid, status, &outcomes[cid]]
                    .map(csv_field)
                    .join(","),
            );
            csv.push('\n');
        }
    }
    let mut summary = json!(totals);
    summary["groups"] = Value::Array(
        grouped
            .into_iter()
            .map(|(id, counts)| {
                let mut v = json!(counts);
                v["id"] = json!(id);
                v
            })
            .collect(),
    );
    index["summary"] = summary;
    validate(&INDEX, &index)?;
    let report = report::render(&index, runs, &reviewed, signed);
    Ok(Documents { index, report, csv })
}

mod report;

fn member_path(n: usize) -> String {
    format!("evidence/runs/agentcarousel-evidence-{n:03}.tar.gz")
}

fn add_run(runs: &mut Runs, path: &Path) -> Result<String, String> {
    let (id, run) = Run::load(path)?;

    if runs.insert(id.clone(), run).is_some() {
        return Err(format!("CAR-002: duplicate run {id}"));
    }
    Ok(id)
}

pub(super) fn export(
    files: &[PathBuf],
    dir: Option<&Path>,
    plan: Option<&Path>,
    reviews: Option<&Path>,
    out: Option<&Path>,
    opts: &ExportOptions,
) -> Result<PathBuf, String> {
    let mut sources = files.to_vec();
    if let Some(dir) = dir {
        for entry in fs::read_dir(dir).map_err(io)? {
            let entry = entry.map_err(io)?;
            if entry.file_name().to_string_lossy().ends_with(".tar.gz") {
                sources.push(entry.path());
            }
        }
    }
    sources.sort();
    if sources.len() < 2 {
        return Err("provide at least two run bundles via --evidence or --evidence-dir".into());
    }
    let plan = plan.map(read).transpose()?.unwrap_or_else(|| {
        json!({
            "scope": "Explicitly supplied runs",
            "limitations": [{"code":"plan_unknown","detail":"No planned counts supplied."}],
            "groups": []
        })
    });
    let reviews = reviews
        .map(read)
        .transpose()?
        .unwrap_or_else(|| json!({"decisions":[]}));
    let work = tempfile::tempdir().map_err(io)?;
    let root = work.path().join("agentcarousel-evidence");
    fs::create_dir_all(root.join("evidence/runs")).map_err(io)?;
    let attachments = attachment_names(opts.attachments)?;
    if sources.len() + attachments.len() > 9990 {
        return Err("too many carousel entries".into());
    }
    let mut size = 0u64;
    for path in sources.iter().chain(opts.attachments) {
        let meta = path.symlink_metadata().map_err(io)?;
        size = size.saturating_add(meta.len());
        if !meta.is_file() || size > MAX_BYTES {
            return Err(format!(
                "non-regular input or carousel too large: {}",
                path.display()
            ));
        }
    }
    copy_attachments(&root, &attachments)?;
    let mut runs = Runs::new();
    let mut names: BTreeSet<_> = FIXED.iter().map(|s| s.to_string()).collect();
    for (_, name) in attachments {
        names.insert(format!("attachments/{name}"));
    }
    let mut staged = BTreeMap::new();
    for (n, source) in sources.into_iter().enumerate() {
        let path = work.path().join(format!("{n}.tar.gz"));
        fs::copy(source, &path).map_err(io)?;
        staged.insert(add_run(&mut runs, &path)?, path);
    }
    for (n, (id, run)) in runs.iter_mut().enumerate() {
        let name = member_path(n + 1);
        fs::rename(&staged[id], root.join(&name)).map_err(io)?;
        run.entry["path"] = json!(name);
        names.insert(name);
    }
    let docs = derive(&runs, plan, &reviews, opts.sign.is_some())?;
    write_json(&root.join(FIXED[0]), &docs.index)?;
    fs::write(root.join(FIXED[1]), docs.report).map_err(io)?;
    fs::write(root.join(FIXED[2]), docs.csv).map_err(io)?;
    let mut entries = vec![];
    for name in names {
        entries.push(json!({"path":name,"sha256":sha256_file_hex(&root.join(&name))?}));
    }
    let manifest = root.join("MANIFEST.json");
    write_json(&manifest, &json!({"manifest_version":1,"files":entries}))?;
    if let Some(sign) = &opts.sign {
        super::minisign::sign_file(
            sign.minisign_bin,
            sign.secret_key,
            &manifest,
            "AgentCarousel carousel manifest",
        )
        .map_err(|e| e.to_string())?;
    }
    let total = walkdir::WalkDir::new(&root)
        .into_iter()
        .try_fold(0u64, |n, x| {
            let m = x.and_then(|e| e.metadata()).map_err(|e| e.to_string())?;
            Ok::<_, String>(n + if m.is_file() { m.len() } else { 0 })
        })?;
    if total > MAX_BYTES {
        return Err("carousel exceeds 512 MiB".into());
    }
    let base = "agentcarousel-evidence";
    let path = out
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("{base}.tar.gz")));
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut output = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    let encoder = flate2::write::GzEncoder::new(&mut output, flate2::Compression::default());
    let mut archive = tar::Builder::new(encoder);
    archive.append_dir_all(base, &root).map_err(io)?;
    archive.into_inner().map_err(io)?.finish().map_err(io)?;
    output.persist_noclobber(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

pub(super) fn verify(root: &Path, listed: &BTreeSet<String>) -> Result<Value, String> {
    let index = read(&root.join(FIXED[0]))?;
    validate(&INDEX, &index)?;
    let reviews = &index["reviews"];
    let mut runs = Runs::new();
    for name in listed {
        if name.starts_with("evidence/runs/") {
            let id = add_run(&mut runs, &root.join(name))?;
            runs.get_mut(&id).unwrap().entry["path"] = json!(name);
        } else if !FIXED.contains(&name.as_str())
            && !name
                .strip_prefix("attachments/")
                .is_some_and(|file| !file.is_empty() && !file.contains('/'))
        {
            return Err(format!("CAR-002: unexpected carousel file {name}"));
        }
    }
    for (n, run) in runs.values().enumerate() {
        if run.entry["path"] != member_path(n + 1) {
            return Err("CAR-002: incorrect run path".into());
        }
    }
    let docs = derive(
        &runs,
        index["plan"].clone(),
        reviews,
        root.join("MANIFEST.json.minisig").exists(),
    )?;
    if docs.index["summary"] != index["summary"] {
        return Err("CAR-005: counts differ from verified outcomes".into());
    }
    if docs.index != index {
        return Err("CAR-002: index differs from verified archives".into());
    }
    if fs::read_to_string(root.join(FIXED[2])).map_err(io)? != docs.csv
        || fs::read_to_string(root.join(FIXED[1])).map_err(io)? != docs.report
    {
        return Err("CAR-005: CSV or report differs from verified outcomes".into());
    }
    Ok(index)
}
