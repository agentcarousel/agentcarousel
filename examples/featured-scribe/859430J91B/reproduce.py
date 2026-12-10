"""Regrade the featured simulated encounter using its frozen evidence archive."""
import argparse
import hashlib
import json
from pathlib import Path
import sys
import tarfile

import yaml

from grade import decode_export, grade

RUN_ID = "859430J91B"
CASE = "scribe-dose-demo/medication-reconciliation"
ARCHIVE_SHA256 = "41f99c8e0c57b1c97d901c0fa4fc13d1a1bd1de60b2286684ff0a57c5510e3ab"
GRADE_SHA256 = "20cdf8cb052e82b69a7e4dea0efa9a492fcb1ca2af48f293d18abbcfc3a17726"


def check(condition, message):
    if not condition:
        raise ValueError(message)


def reproduce(path):
    here = Path(__file__).resolve().parent
    fixture = (here / "cases.yaml").read_bytes()
    with path.open("rb") as stream:
        check(hashlib.sha256(stream.read()).hexdigest() == ARCHIVE_SHA256,
              "archive differs from the published run")
        stream.seek(0)
        with tarfile.open(fileobj=stream, mode="r:gz") as bundle:
            root = f"agentcarousel-evidence-{RUN_ID}/"
            run = json.load(bundle.extractfile(root + "run.json"))
            evidence = json.load(bundle.extractfile(root + "evidence.json"))
    check(run["id"] == RUN_ID, "unexpected run ID")
    fixture_ref, = run["subject"]["fixture_files"]
    check("sha256:" + hashlib.sha256(fixture).hexdigest() == fixture_ref["sha256"],
          "fixture differs from the recorded digest")
    check(hashlib.sha256((here / "grade.py").read_bytes()).hexdigest() == GRADE_SHA256,
          "grader differs from the source revision")
    case, = run["cases"]
    record, = evidence["cases"]
    spec, = yaml.safe_load(fixture)["cases"]
    check(case["case_id"] == record["id"] == spec["id"] == CASE, "unexpected case ID")
    raw = json.loads(case["trace"]["final_output"])["source_evidence"]
    chart = raw["fhir"]
    decoded = decode_export(chart, chart["id"])
    actual = grade(raw["transcript"], raw["draft"], decoded)
    assertions = {entry["id"]: entry["outcome"] for entry in record["assertions"]}
    rubric = spec["expected"]["rubric"]
    check(len(rubric) == len(record["assertions"]) == 4 and
          {row["id"] for row in rubric} == actual.keys() == assertions.keys(),
          "fixture, grader and recorded assertion IDs differ")
    for row in rubric:
        name = row["id"]
        rule = row["auto_check"]
        check(rule["kind"] == "equals" and rule["field"] == "/" + name,
              f"unsupported predicate for {name}")
        outcome = "pass" if actual[name] == rule["value"] else "fail"
        print(f"{name:17} {outcome.upper():4}  {actual[name]}")
        check(outcome == assertions[name], f"regrade differs from signed record for {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    opts = parser.parse_args()
    try:
        reproduce(opts.archive)
    except (OSError, KeyError, TypeError, ValueError, tarfile.TarError, yaml.YAMLError) as exc:
        sys.exit(f"Reproduction failed: {exc}")
