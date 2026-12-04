#!/usr/bin/env python3
"""Accept the versioned crosswalk using the original signed W3RT8KQ6ZD sample."""

import argparse
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile


def check(binary, source, source_key, work, schemas):
    baseline = Path(__file__).resolve().parents[1] / "docs/frameworks/clinical-scribe-crosswalk.json"
    source_digest = hashlib.sha256(source.read_bytes()).hexdigest()

    def agc(*args, check=True):
        return subprocess.run([binary, "--json", *args], check=check, capture_output=True, text=True)

    def load(root, name):
        return json.loads((root / name).read_text())

    verified = json.loads(agc("verify", source, "--minisign-pubkey", source_key).stdout)["data"]
    assert verified["signature"] == "valid_untrusted"  # Ed25519 is integrity-only (spec 0.2.1 SIG-001)
    assert verified["status"] == "integrity_only"
    assert verified["conformance"] == "conformant"

    refused = agc("compliance", "report", "--baseline", baseline, "--evidence", source,
                  "--minisign-pubkey", source_key, "--out", work / "refused", check=False)
    assert refused.returncode != 0 and "--accept-untrusted-ed25519" in refused.stderr + refused.stdout

    selection = ("--baseline", baseline, "--evidence", source, "--minisign-pubkey", source_key,
                 "--accept-untrusted-ed25519")
    first, second = work / "first", work / "second"
    for output in (first, second):
        agc("compliance", "report", *selection, "--out", output)
    assert {p.name: p.read_bytes() for p in first.iterdir()} == {
        p.name: p.read_bytes() for p in second.iterdir()
    }

    scope = load(first, "assessment-scope.json")
    assert scope["mapping_sha256"] == "sha256:" + hashlib.sha256(baseline.read_bytes()).hexdigest()
    assert [run["run_id"] for run in scope["runs"]] == ["W3RT8KQ6ZD"]
    assert scope["runs"][0]["model"] == "claude-sonnet-5-5"
    manifest = scope["runs"][0]["source_manifest_sha256"]
    assert manifest == "sha256:a78859b0df20778c1d9f3c08126794bcc1f427f176afd5f9d5c8b47bcdbe6ca9"
    assert scope["runs"][0]["source_signature"] == "ed25519_untrusted"
    assert len(scope["superseded_findings"]) == 5
    with tarfile.open(source) as archive:
        signed_run_path = "agentcarousel-evidence-W3RT8KQ6ZD/run.json"
        signed_run = archive.extractfile(signed_run_path).read()
    assert scope["runs"][0]["run_sha256"] == "sha256:" + hashlib.sha256(signed_run).hexdigest()

    cases = load(first, "case-evidence.json")
    assert len({case["case_id"] for case in cases}) == 18
    assert sum(case["attempts"] for case in cases) == 90
    assert all(case["attempts"] == 5 for case in cases)
    expected_ids = {case["observation_id"] for case in cases}
    known_mappings = {
        "eu-ai-act": "art-9-8-evidence",
        "nist-ai-rmf": "measure-2-1-evidence",
        "iso-42001": "a-6-2-4-evidence",
    }
    for framework, statement_id in known_mappings.items():
        prefix = f"compliance_{framework}"
        ar = load(first, f"{prefix}.assessment-results.oscal.json")["assessment-results"]
        plan = load(first, ar["import-ap"]["href"])["assessment-plan"]
        ssp = load(first, plan["import-ssp"]["href"])["system-security-plan"]
        catalog = load(first, ssp["import-profile"]["href"])["catalog"]
        selection = plan["reviewed-controls"]["control-selections"][0]["include-controls"]
        control_ids = {control["id"] for control in catalog["controls"]}
        assert {entry["control-id"] for entry in selection} <= control_ids
        statements = {
            part["id"] for control in catalog["controls"] for part in control["parts"]
            if part["name"] == "statement"
        }
        result = ar["results"][0]
        assert result["reviewed-controls"] == plan["reviewed-controls"]
        observations = {obs["uuid"]: obs for obs in result["observations"]}
        for finding in result["findings"]:
            assert finding["target"]["type"] == "statement-id"
            assert finding["target"]["target-id"] in statements
            assert "Clause determination is open" in finding["target"]["description"]
            assert {obs["observation-uuid"] for obs in finding["related-observations"]} <= observations.keys()
        finding = next(item for item in result["findings"] if item["target"]["target-id"] == statement_id)
        assert {obs["observation-uuid"] for obs in finding["related-observations"]} == expected_ids
        for observation in observations.values():
            href = observation["relevant-evidence"][0]["href"]
            filename, index = href.split("#/")
            assert filename == "case-evidence.json"
            assert cases[int(index)]["observation_id"] == observation["uuid"]
        for document in (ar, plan, ssp, catalog):
            assert document["metadata"]["oscal-version"] == "1.2.3"
        if schemas:
            for model in ("assessment-results", "assessment-plan", "system-security-plan", "catalog"):
                schema_model = "ssp" if model == "system-security-plan" else model
                subprocess.run([
                    "check-jsonschema", "--schemafile", schemas / f"oscal_{schema_model}_schema.json",
                    first / f"{prefix}.{model}.oscal.json",
                ], check=True)

    with (first / "compliance_eu-ai-act.csv").open(newline="") as stream:
        rows = {row["clause"]: row for row in csv.DictReader(stream)}
    assert rows["Article 9(5)"]["evidence_status"] == "evidence missing"
    assert rows["Article 9(7)"]["evidence_status"] == "excluded"
    threshold = rows["Article 9(8)"]
    assert threshold["evidence_status"] == "partial evidence"
    assert "probabilistic thresholds" in threshold["review_needed"]
    assert "18 distinct cases" in threshold["evidence_by_run_and_model"]
    assert "90/90 recorded attempts" in threshold["evidence_by_run_and_model"]

    # Exercise declared threshold handling using the same verified run. This
    # test baseline does not supply threshold evidence for the real sample.
    threshold_baseline = load(first, "baseline.json")
    eu_clauses = next(f for f in threshold_baseline["frameworks"] if f["id"] == "eu-ai-act")["clauses"]
    for clause in eu_clauses:
        if clause["id"] in ("art-9-6", "art-9-8"):
            clause["attempt_success_threshold"] = {
                "minimum": 0.95,
                "recorded_at": ("2026-11-21T19:00:00Z" if clause["id"] == "art-9-6"
                                else "2026-11-21T18:00:00Z"),
                "source": "Acceptance test declaration",
            }
    threshold_file = work / "threshold-baseline.json"
    threshold_file.write_text(json.dumps(threshold_baseline))
    threshold_output = work / "thresholds"
    agc("compliance", "report", "--baseline", threshold_file, "--evidence", source,
        "--minisign-pubkey", source_key, "--accept-untrusted-ed25519", "--out", threshold_output)
    with (threshold_output / "compliance_eu-ai-act.csv").open(newline="") as stream:
        rows = {row["clause"]: row for row in csv.DictReader(stream)}
    assert "met the declared threshold" in rows["Article 9(8)"]["evidence_by_run_and_model"]
    assert "does not predate the run" in rows["Article 9(6)"]["evidence_by_run_and_model"]
    assert rows["Article 9(8)"]["evidence_status"] == "partial evidence"

    pubkey, signing_key = work / "test.pub", work / "test.key"
    subprocess.run(["minisign", "-G", "-W", "-p", pubkey, "-s", signing_key],
                   check=True, capture_output=True)
    rejected = agc(
        "compliance", "report", "--baseline", baseline, "--evidence", source,
        "--minisign-pubkey", pubkey, "--accept-untrusted-ed25519", "--out", work / "untrusted",
        check=False,
    )
    assert rejected.returncode != 0
    replacement = work / f"agentcarousel-evidence-{scope['report_id']}.tar.gz"
    agc("export", "--baseline", baseline, "--evidence", source, "--minisign-pubkey", source_key,
        "--accept-untrusted-ed25519", "--sign-key", signing_key, "--out", replacement)
    receipt = agc("verify", replacement, "--minisign-pubkey", pubkey)
    assert json.loads(receipt.stdout)["data"]["signature"] == "valid_untrusted"
    with tarfile.open(replacement) as archive:
        for report in first.iterdir():
            exported = archive.extractfile(f"agentcarousel-evidence-{scope['report_id']}/{report.name}")
            assert exported.read() == report.read_bytes(), report.name
    assert hashlib.sha256(source.read_bytes()).hexdigest() == source_digest
    print(f"Verified original W3RT8KQ6ZD and replacement workflow ({scope['report_id']}).")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("agc", type=Path)
    parser.add_argument("sample", type=Path)
    parser.add_argument("publisher_key", type=Path)
    parser.add_argument("--oscal-schemas", type=Path, help="Directory of NIST OSCAL 1.2.3 schemas")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temporary:
        check(args.agc.resolve(), args.sample.resolve(), args.publisher_key.resolve(),
              Path(temporary), args.oscal_schemas)
