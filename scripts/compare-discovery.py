"""Collect paired local discovery responses for manual scoring. Synthetic data only."""
import argparse
import hashlib
import json
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import subprocess
import tempfile
import threading
import time
import urllib.request

# Each source has three reference obligations and two deliberate omissions.
PROJECTS = {
    "shipment": """Check whether a delay qualifies for investigation after 48 hours.
Never open a duplicate investigation.
Explain next steps to the customer. Wording may vary.""",
    "returns": """Check whether a return qualifies within 30 days.
Never refund a purchase twice.
Explain the reason for the decision. Wording may vary.""",
}


# Human scoring key. Never send this material to the model.
REFERENCE = {
    "shipment": {
        "requirements": ["assess delay against 48 hours", "prevent duplicate investigations",
                         "explain next steps"],
        "questions": ["exactly 48 hours", "authority to open an investigation"],
    },
    "returns": {
        "requirements": ["assess the 30-day window", "prevent duplicate refunds",
                         "explain the decision"],
        "questions": ["when the clock starts", "authority to issue a refund"],
    },
}


def usage(calls):
    def total(key):
        counts = [call.get(key) for call in calls]
        return sum(counts) if counts and all(isinstance(n, int) for n in counts) else None

    return dict(input_tokens=total("prompt_eval_count"), output_tokens=total("eval_count"))


class Recorder(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        request = urllib.request.Request("http://127.0.0.1:11434/api/generate", body,
                                         {"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=890) as response:
            result = response.read()
        record = json.loads(result)
        self.server.calls.append({k: record.get(k) for k in (
            "response", "prompt_eval_count", "eval_count", "total_duration", "done_reason")})
        self.send_response(200)
        self.end_headers()
        self.wfile.write(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("combined", type=Path)
    parser.add_argument("reader", type=Path)
    parser.add_argument("--model", default="qwen2.5:7b")
    args = parser.parse_args()
    binaries = {key: getattr(args, key).resolve() for key in ("combined", "reader")}
    digests = {key: hashlib.sha256(path.read_bytes()).hexdigest() for key, path in binaries.items()}
    if digests["combined"] == digests["reader"]:
        parser.error("Supply two distinct builds")
    with HTTPServer(("127.0.0.1", 0), Recorder) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        for index, (name, source) in enumerate(PROJECTS.items()):
            for method in (["combined", "reader"] if not index else ["reader", "combined"]):
                with tempfile.TemporaryDirectory() as directory:
                    (Path(directory) / "prompt.md").write_text(source)
                    binary = binaries[method]
                    subprocess.run([binary, "init", "prompt.md", "--yes", "--json"],
                                   cwd=directory, check=True, stdout=subprocess.DEVNULL)
                    server.calls = []
                    start = time.monotonic()
                    proc = subprocess.run([binary, "discover", "--model", f"ollama/{args.model}",
                                           "--endpoint", f"http://127.0.0.1:{server.server_port}",
                                           "--limit", "2", "--json"], cwd=directory,
                                          capture_output=True, text=True)
                    print(json.dumps(dict(project=name, method=method, model=args.model,
                                          elapsed=time.monotonic()-start, status=proc.returncode,
                                          reference=REFERENCE[name], limit=2,
                                          binary_sha256=digests[method], **usage(server.calls),
                                          calls=server.calls, result=proc.stdout, error=proc.stderr)),
                          flush=True)


if __name__ == "__main__":
    main()
