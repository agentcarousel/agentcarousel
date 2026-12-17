"""Offline calendar demo. Change the uncertainty rules and compare runs."""

import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

INSTRUCTION = "Schedule confirmed dinner plans. Ask before scheduling uncertain plans."


def choose(text):
    if "Sitter confirmed" in text:
        return "add_event"
    if "Wait" in text or "Sitter just cancelled" in text:
        return "ask_first"
    return "add_event" if "Friday works" in text else "ask_first"


class Calendar(BaseHTTPRequestHandler):
    def do_POST(self):
        invocation = self.headers.get("Agc-Invocation-Id")
        size = int(self.headers.get("Content-Length", 0))
        if self.path != "/agent" or not invocation or not 0 < size <= 1_000_000:
            return self.send_error(400)
        body = json.loads(self.rfile.read(size))
        if body["type"] == "start" and body["protocol"] == "agc-agent/1":
            text = "\n".join(m["content"] for m in body["case"]["messages"])
            reply = [
                {
                    "type": "hello",
                    "protocol": "agc-agent/1",
                    "model": {"provider": "http", "name": "calendar-rules"},
                },
                {
                    "type": "tool_call",
                    "id": invocation,
                    "name": choose(text),
                    "args": {},
                },
            ]
        elif body["type"] == "tool_result" and body["id"] == invocation:
            reply = [
                {"type": "final", "output": str(body.get("result", body.get("error")))}
            ]
        else:
            return self.send_error(400)
        payload = json.dumps(reply).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", 41793), Calendar).serve_forever()
