"""A single-process loopback example for one disposable evaluation."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import datetime
import json
import sys

sessions = {}


def step(frame):
    if frame["protocol"] != "agc-agent/2":
        raise ValueError()
    key = frame["invocation"]
    seq = frame["sequence"]
    body = frame["body"]
    if seq == 1 and body["type"] == "open" and key not in sessions:
        if len(sessions) >= 32:
            raise ValueError()
        sessions[key] = {"next": 3, "start": body, "pending": []}
        result = {"type": "ready", "capabilities": ["model", "tools", "final"]}
    else:
        state = sessions[key]
        if state["next"] != seq:
            raise ValueError()
        state["next"] += 2
        if body["type"] == "reply":
            if not body["calls"]:
                del sessions[key]
                return {"type": "final", "text": body["text"]}
            state["pending"].extend(body["calls"])
        elif body["type"] == "result":
            if body["id"] != state.pop("requested"):
                raise ValueError()
        elif body["type"] != "continue":
            raise ValueError()
        if state["pending"]:
            call = state["pending"].pop(0)
            state["requested"] = call["id"]
            result = dict(call, type="tool")
        else:
            start = state["start"]
            result = {"type": "model", "system": start["instructions"] or
                      "Run run_ping for a Hello World test. Quote its exact output.",
                      "user": start["prompt"]}
    return result


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        try:
            n = int(self.headers["Content-Length"])
            if not 0 < n <= 1048576 or self.path != "/agent":
                raise ValueError()
            f = json.loads(self.rfile.read(n))
            if f.get("type") == "execute":
                if f["tool"] != "run_ping" or f["arguments"] != {}:
                    raise ValueError()
                result = {"time": datetime.datetime.now(datetime.timezone.utc).isoformat()}
            else:
                result = {"protocol": "agc-agent/2", "invocation": f["invocation"],
                          "sequence": f["sequence"] + 1, "body": step(f)}
            data = json.dumps(result).encode()
        except (ValueError, KeyError, TypeError):
            self.send_error(400)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


if __name__ == "__main__":
    HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
