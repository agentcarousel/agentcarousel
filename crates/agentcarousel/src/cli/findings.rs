//! Unsigned local annotations. Match the exact reviewed fixture before attribution.
use super::framework::checked_under;
use crate::core::{CaseStatus, Run};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

fn hash(bytes: &[u8]) -> String {
    crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
}

pub(super) fn contract(path: &Path, bytes: &[u8]) -> Option<Value> {
    let stem = path.file_stem()?.to_str()?;
    let (group, n) = stem.split_once('-')?;
    group.parse::<ulid::Ulid>().ok()?;
    n.parse::<usize>().ok()?;
    if path.canonicalize().ok()?
        != Path::new(".agc/fixtures")
            .join(path.file_name()?)
            .canonicalize()
            .ok()?
    {
        return None;
    }
    let archive = Path::new(".agc/drafts")
        .join(group)
        .join(format!("{stem}.accepted"));
    checked_under(Path::new("."), &archive).ok()?;
    if fs::metadata(&archive).ok()?.len() > 1024 * 1024 {
        return None;
    }
    let d: Value = serde_json::from_slice(&fs::read(archive).ok()?).ok()?;
    let a = &d["analysis"];
    let reg = &a["register"];
    if reg["id"] != group || a["fixture_sha256"] != hash(bytes) {
        return None;
    }
    let candidate = &d["candidate"];
    Some(
        json!({"register":group,"requirements":reg["requirements"],"sources":reg["sources"],"questions":reg["questions"],"limitations":reg["limitations"],"confirmed":reg["confirmed"],"resolution":d["resolution"],"literal_reason":a["reviewed_literal_reason"],"fixture_sha256":a["fixture_sha256"],"links":candidate["links"],"title":candidate["description"],"forbidden":candidate["forbidden"],"required":candidate["required"]}),
    )
}

pub(super) fn guidance(contract: &Value) -> Value {
    let mut guidance = json!({});
    for link in contract["links"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["method"] == "behavior")
    {
        let Some(i) = link["index"].as_u64() else {
            continue;
        };
        if let Some(r) = contract["requirements"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["id"] == link["requirement"])
        {
            guidance[format!("behavior-{}", i.saturating_add(1))] = json!({"interpretation":r["interpretation"],"conditions":r["conditions"],"classification":r["classification"]});
        }
    }
    guidance
}

pub(super) fn summarize(run: &Run, mode: &str, contracts: &BTreeMap<String, Value>) -> Value {
    let mut rows = BTreeMap::<String, Value>::new();
    let mut drift = std::collections::BTreeSet::new();
    let mut unavailable = vec![];
    for case in &run.cases {
        let id = &case.case_id.0;
        let Some(contract) = contracts.get(id) else {
            unavailable.push(id);
            continue;
        };
        for (file, digest) in contract["sources"].as_object().into_iter().flatten() {
            let path = Path::new(file);
            if checked_under(Path::new("."), path).is_err()
                || !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 131072)
                || !fs::read(path).is_ok_and(|b| hash(&b) == *digest)
            {
                drift.insert(file);
            }
        }
        for r in contract["requirements"].as_array().into_iter().flatten() {
            let key = format!(
                "{}.{}",
                contract["register"].as_str().unwrap_or_default(),
                r["id"].as_str().unwrap_or_default()
            );
            let row=rows.entry(key).or_insert_with(||json!({"requirement":r,"reviewed":false,"scenarios":[],"attempts":0,"satisfied":0,"violated":0,"awaiting_judgment":0,"observations":[]}));
            let links = contract["links"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["requirement"] == r["id"])
                .collect::<Vec<_>>();
            if links.is_empty() {
                continue;
            }
            row["requirement"] = r.clone();
            row["reviewed"] = json!(true);
            row["scenarios"]
                .as_array_mut()
                .unwrap()
                .push(json!({"case":id,"checks":links}));
            for attempt in case.metrics.rotations_v1.iter().flat_map(|r| &r.attempts) {
                if attempt.status == CaseStatus::Skipped {
                    continue;
                }
                let mut verdict = Some(true);
                for l in &links {
                    let index = l["index"].as_u64().unwrap_or_default() as usize;
                    let observed =
                        attempt
                            .diagnostics
                            .as_ref()
                            .and_then(|d| match l["method"].as_str()? {
                                "decision" => d.decision_passed,
                                "equals" | "contains" | "fields" => {
                                    d.assertions.get(index).copied()
                                }
                                "required" => d.required_tools_passed.filter(|pass| {
                                    *pass
                                        || contract["required"]
                                            .as_array()
                                            .is_some_and(|a| a.len() == 1)
                                }),
                                "forbidden" if d.tools_observable == Some(true) => contract
                                    ["forbidden"][index]
                                    .as_str()
                                    .map(|tool| !attempt.observed_calls.iter().any(|t| t == tool)),
                                _ => None,
                            });
                    if observed == Some(false) {
                        verdict = Some(false);
                        break;
                    }
                    if observed.is_none() {
                        verdict = None
                    }
                }
                let outcome = match verdict {
                    Some(true) => "satisfied",
                    Some(false) => "violated",
                    None => "awaiting_judgment",
                };
                for k in ["attempts", outcome] {
                    row[k] = json!(row[k].as_u64().unwrap() + 1)
                }
                let d = attempt.diagnostics.as_ref();
                row["observations"].as_array_mut().unwrap().push(json!({"case":id,"attempt":attempt.number,"outcome":outcome,"calls":attempt.observed_calls,"decision":d.and_then(|d|d.decision.as_ref()),"assertions":d.map(|d|&d.assertions)}));
            }
        }
    }
    let reviewed = rows.values().filter(|r| r["reviewed"] == true).count();
    let exercised = rows.values().filter(|r| r["attempts"] != 0).count();
    let pending = rows
        .values()
        .filter(|r| {
            r["reviewed"] == false
                && matches!(
                    r["requirement"]["classification"].as_str(),
                    Some("unresolved" | "conflicting" | "inferred")
                )
        })
        .count();
    json!({"notice":"Unsigned local annotations outside signed evidence. Only retained checks support attribution. Replays measure recordings.","mode":mode,"source_drift":drift,"provenance_unavailable":unavailable,"identified":rows.len(),"reviewed":reviewed,"exercised":exercised,"reviewed_untested":reviewed-exercised,"awaiting_clarification":pending,"requirements":rows,"contracts":contracts})
}

pub(super) fn show(v: &Value, verbose: bool) {
    if v.is_null() {
        return;
    }
    if v["source_drift"].as_array().is_some_and(|a| !a.is_empty()) {
        println!(
            "Source drift at {}. Results measure the previously approved contract.",
            v["source_drift"]
        )
    }
    if v["provenance_unavailable"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        println!(
            "No requirement mappings for {} cases",
            v["provenance_unavailable"].as_array().unwrap().len()
        )
    }
    if v["identified"] == 0 {
        return;
    }
    println!("Requirements (unsigned local annotations)  {} identified · {} reviewed · {} exercised · {} awaiting clarification",v["identified"],v["reviewed"],v["exercised"],v["awaiting_clarification"]);
    for (key, row) in v["requirements"].as_object().into_iter().flatten() {
        println!(
            "{}  {}  {} satisfied · {} violated · {} awaiting judgment",
            super::view::safe(key),
            row["requirement"]["interpretation"],
            row["satisfied"],
            row["violated"],
            row["awaiting_judgment"]
        );
        if verbose {
            println!(
                "Sources {}\nChecks {}\nEvidence {}",
                row["requirement"]["sources"], row["scenarios"], row["observations"]
            )
        }
    }
}
