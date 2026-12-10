# Reproduce the four checks for run 859430J91B

A live scribe processed one simulated encounter. The corrected regimen in the script was amlodipine 5 mg by mouth once daily. The draft named lisinopril. The preliminary FHIR chart attachment faithfully copied that error. This was the third of three attempts, selected for reproducing the substitution.

From this directory, set up Python 3 and PyYAML in a virtual environment and download the run-specific archive once:

```sh
python3 -m venv .venv
.venv/bin/python -m pip install PyYAML==6.0.3
curl -fL https://agentcarousel.com/live-scribe/agentcarousel-evidence-859430J91B.tar.gz -o agentcarousel-evidence-859430J91B.tar.gz
```

Run this offline from the same directory:

```sh
.venv/bin/python reproduce.py agentcarousel-evidence-859430J91B.tar.gz
```

| Check | Compared with | Reproduced result |
|---|---|---|
| transcript | The scripted correction after the old dose | FAIL · 5 mg / correction incomplete |
| draft | The expected active regimen | FAIL · 5 mg / target drug missing |
| fhir | The expected active regimen, checked against the decoded chart text | FAIL · 5 mg / target drug missing |
| export_roundtrip | The draft with outer whitespace trimmed | PASS · identical |

The command decodes the original FHIR attachment and regrades the saved text using [grade.py](grade.py). It applies the four equality predicates in the original [cases.yaml](cases.yaml) and compares the computed verdicts with the recorded assertions. Exit 0 means all four verdicts reproduced. It runs without model access, API keys or new inference.

**Provenance.** Source revision `55252035b941a218f28a385b3eb9ad4d041e7be6`, source CLI 0.14.2. The fixture SHA-256 `83f0cefc7c7d4f13e357907028400454da9a1217e0dceb847ae1bc999e6d27bb` is in the signed run. The grader SHA-256 `20cdf8cb052e82b69a7e4dea0efa9a492fcb1ca2af48f293d18abbcfc3a17726` comes from that revision and is pinned separately. The command checks the archive SHA-256 before reading it. Use the publisher key and AgentCarousel verification procedure for a separate signature integrity check. [Evidence and publisher key](https://agentcarousel.com/sample-evidence)
