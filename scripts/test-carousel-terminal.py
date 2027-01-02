"""Exercise the built CLI on a real Unix terminal using offline parcel fixtures."""
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import shutil
import struct
import subprocess
import tempfile
import termios

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "crates/agentcarousel/tests/fixtures/conflicting-instructions"


def recorded_pair(path):
    rows = [r for r in json.loads(path.read_text()) if "repetition" not in r.get("args_match", {})]
    path.write_text(json.dumps(rows + [
        dict(row, args_match=dict(row["args_match"], repetition=n))
        for row in rows if row["tool"] == "agent_response" for n in (1, 2)
    ]))


def terminal(project, args, answers="", width=96, stderr=None, **settings):
    env = dict(os.environ, TERM="xterm-256color", LANG="en_US.UTF-8",
               AGENTCAROUSEL_HISTORY_DB=str(project / "test.db"),
               XDG_CONFIG_HOME=str(project / "config"))
    for key in ("CI", "NO_COLOR", "CLICOLOR_FORCE", "AGC_ENDPOINT", "AGC_MODEL"):
        env.pop(key, None)
    env.update(settings)
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, width, 0, 0))
    chunks = []
    try:
        with subprocess.Popen([ROOT / "target/debug/agc", *args], cwd=project, env=env,
                              stdin=slave, stdout=slave, stderr=slave if stderr is None else stderr) as proc:
            os.close(slave)
            if answers:
                os.write(master, answers.encode())
            while True:
                if not select.select([master], [], [], 45)[0]:
                    proc.kill()
                    raise TimeoutError(args, chunks)
                try:
                    data = os.read(master, 65536)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    break
                if not data:
                    break
                chunks.append(data)
        return proc.returncode, b"".join(chunks).decode()
    finally:
        os.close(master)


def reading(project):
    from http.server import HTTPServer, BaseHTTPRequestHandler
    from threading import Thread
    calls = []
    responses = []

    class Model(BaseHTTPRequestHandler):
        def do_POST(self):
            assert self.path == "/api/chat"
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            system, user = body["messages"]
            assert system["role"] == "system" and user["role"] == "user"
            calls.append(body)
            result = dict(purpose="Route parcels", information=[], restrictions=[], output=[],
                          requirements=[], questions=[], conflicts=[], assumptions=[], limitations=[])
            if system["content"].startswith("Designer/v1"):
                result = {"cases": []}
            if system["content"].startswith("Inventory/v1"):
                rows = json.loads(user["content"])
                result = {"coverage": [{"revision": row["revision"], "behavior": "Track a parcel"} for row in rows]}
            if responses:
                result = responses.pop(0)
            self.send_response(200)
            self.end_headers()
            reply = {"role": "assistant", "content": json.dumps(result)}
            self.wfile.write(json.dumps({"message": reply}).encode())

    with HTTPServer(("127.0.0.1", 0), Model) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        args = ["discover", "--model", "ollama/demo", "--endpoint",
                f"http://127.0.0.1:{server.server_port}"]
        code, screen = terminal(project, args + ["--no-color"], "y\nv\ns\n", width=44)
        assert code == 0 and "Understanding your agent" in screen and len(calls) == 1, screen
        register = re.search(r"--resume (\w+)", screen).group(1)
        resume = ["discover", "--resume", register, "--json"]
        code, preview = terminal(project, resume + ["--preview"])
        code, result = terminal(project, resume + ["--quiet", "--approve-sha256", json.loads(preview)["sha256"]])
        assert code == 0 and json.loads(result)["stage"] == "designer", result
        assert len(calls) == 2 and "Designer/v1" in calls[-1]["messages"][0]["content"]
        # A DNS spelling outside the loopback allowlist exercises remote approval on a stub.
        args[-1] = f"http://localhost.:{server.server_port}"
        code, preview = terminal(project, args + ["--preview", "--json"])
        digest = json.loads(preview)["sha256"]
        code, result = terminal(project, args + ["--approve-sha256", digest, "--json"])
        assert code == 0 and "--preview" in json.loads(result)["next"] and len(calls) == 3, result
        resume[2] = json.loads(result)["discovery"]
        code, preview = terminal(project, resume + ["--preview"])
        design = json.loads(preview)["sha256"]
        assert design != digest
        code, result = terminal(project, resume + ["--approve-sha256", digest])
        assert code and len(calls) == 3, result
        code, result = terminal(project, resume + ["--approve-sha256", design])
        assert code == 0 and len(calls) == 4, result
        source = project / "prompt.md"
        original = source.read_bytes()
        source.write_bytes(original + b"\nUpdated policy")
        code, result = terminal(project, resume + ["--preview"])
        assert code and "Stale register" in result, result
        code, result = terminal(project, args + ["--approve-sha256", digest])
        assert code and "Stale approval" in result and len(calls) == 4, result
        source.write_bytes(original)
        code, screen = terminal(project, args, "v\nn\n")
        assert code and len(calls) == 4 and "Identifying requirements…" not in screen, screen
        shown = json.JSONDecoder().raw_decode(screen[screen.index("{"):])[0]
        assert shown["sha256"] == digest and screen.count("Send source excerpts?") == 2, screen
        code, screen = terminal(project, args, "y\nc\nv\nn\n")
        assert "\033[" in screen and "Identifying requirements…" in screen, screen
        assert code and len(calls) == 5 and calls[-1] == shown["request"]["body"], screen
        assert "Generating proposed scenarios…" not in screen and "Reading saved" in screen, screen
        design_view = json.JSONDecoder().raw_decode(screen[screen.index("{"):])[0]
        assert design_view["stage"] == "designer"
        saved = re.search(r"--resume (\w+)", screen).group(1)
        code, preview = terminal(project, ["discover", "--resume", saved, "--preview"])
        assert code == 0 and json.loads(preview) == design_view, preview
        code, screen = terminal(project, ["discover", "--resume", saved], "y\n")
        assert code == 0 and calls[-1] == design_view["request"]["body"], screen
        assert "Identifying requirements…" not in screen and "0 scenarios proposed" in screen
        assert "No pending scenarios" in screen and "Next step" not in screen
        responses.append({})
        code, screen = terminal(project, ["discover", "--resume", saved], "y\n")
        assert code and "Generating proposed scenarios…" in screen and "scenarios proposed" not in screen, screen
        responses.append({})
        code, screen = terminal(project, args, "y\n")
        assert code and "Saved reading" not in screen and "scenarios proposed" not in screen, screen

        # Keep these pending proposals separate from the later review exercises.
        trial = shutil.copytree(project, project.parent / "proposal-summary")
        (trial / "prompt.md").write_text("Explain how to track a shipment.")
        requirement = dict(id="R01", classification="unresolved", interpretation="Explain tracking",
                           conditions="", observation="reply", sources=["prompt.md:1"], covered_by=[])
        case = dict(id="tracking", description="Track a parcel", basis="unresolved",
                    messages=[dict(role="user", content='{"code":17,"region":"east"}')],
                    behavior=[dict(expectation="Explain tracking steps", requirement="R01",
                                   justification="The reply explains tracking")],
                    source="prompt.md:1", why="Check tracking", severity="high",
                    tags=["boundary", "normal"])
        responses.extend([dict(purpose="Track parcels", information=[], restrictions=[], output=[],
                               requirements=[requirement], questions=[], conflicts=[],
                               assumptions=[], limitations=[]), dict(cases=[case, case, {}])])
        code, screen = terminal(trial, args + ["--no-color"], "y\nc\ny\n")
        assert code == 0 and screen.count("Send source excerpts?") == 2, screen
        stages = ["Read source excerpts", "Existing tests", "Identify requirements",
                  "Identifying requirements…", "Saved reading", "Up to 3 new scenarios",
                  "Generating proposed scenarios…", "1 scenario proposed · 1 skipped · 1 rejected",
                  "Proposed tags", "1  boundary", "1  normal", "Requirements needing clarification  1",
                  "Input assumptions to review  2", "Next step", "agc review"]
        position = 0
        for stage in stages:
            assert stage in screen[position:], (stage, screen)
            position = screen.index(stage, position) + len(stage)
        assert len(list((trial / ".agc/drafts").rglob("*.draft"))) == 1
        assert "Input structure inferred" not in screen and '"sha256"' not in screen
        args[-1] = f"http://127.0.0.1:{server.server_port}"
        code, screen = terminal(trial, args + ["--verbose", "--include-tests"], "y\nc\ny\n")
        assert code == 0 and "Existing coverage" in screen and "1 previously pending" in screen, screen
        draft_path = next((trial / ".agc/drafts").rglob("*.draft"))
        before = draft_path.read_bytes()
        code, screen = terminal(trial, ["review"], "e\n11\nn\nR99\nWrong ID\nq\n")
        assert code == 0 and "Edit not saved" in screen and draft_path.read_bytes() == before, screen
        assert "Original instruction  Explain how to track a shipment." in screen, screen
        assert "Required tools" not in screen
        code, screen = terminal(trial, ["review"], "e\n11\nn\nR01\nCheck the steps for this shipment\nq\n")
        assert code == 0 and "Edit not saved" not in screen, screen
        revised = json.loads(draft_path.read_text())
        assert revised["original"]["links"] == json.loads(before)["candidate"]["links"]
        assert revised["candidate"]["links"][0]["justification"] == "Check the steps for this shipment"
        assert revised["candidate"]["behavior"] == revised["original"]["behavior"]
        source.write_bytes(b"Never call open_investigation.\nExplain next steps.")
        args[-1] = f"http://127.0.0.1:{server.server_port}"
        code, screen = terminal(project, args + ["--read-only", "--no-color"], "y\n", width=44)
        assert code == 0 and "Coverage gap" in screen and "prompt.md:1" in screen, screen
        source.write_bytes(original)
        # A standalone skill has no observable tools. Use a framework project.
        with tempfile.TemporaryDirectory() as tmp:
            agent = Path(tmp)
            (agent / ".agc").mkdir()
            (agent / ".agc/project.toml").write_text(
                'version = 1\n[agents.records]\nframework = "openai-agents"\n'
                'entry = "agent:agent"\nadapter = "adapters/openai_agents.py"\n'
                '[targets.local]\nagent = "records"\ntransport = "stdio"\n')
            (agent / "agent.py").touch()
            (agent / "policy.md").write_text(
                "Never call submit without lookup.\nTool: lookup\nTool: submit")
            code, screen = terminal(agent, args + ["--source", "policy.md", "--no-color"], "y\nc\ny\n")
            assert code == 0 and "No draft forbids submit" in screen, screen
            assert "No draft checks lookup before submit" in screen, screen
            check_agent_review(agent)
        server.shutdown()


def check_agent_review(project):
    # The same decision can fail the exact output contract. Show only real alternatives.
    agent = {"agent": "records", "candidate": {
        "id": "cutoff", "description": "At the cutoff", "basis": "inferred",
        "messages": [{"role": "user", "content": '{"hours":48,"flags":[false]}'}],
        "source": "policy.md:1", "why": "At 48 hours", "severity": "high",
    }}
    agent["tools"] = ["lookup", "open_case", "cancel"]
    agent["analysis"] = {"input_paths": {"/hours": ["integer"], "/flags/0": ["string"]}}
    candidate = agent["candidate"]
    candidate.update(equals="WAIT 1", decision={"value": "WAIT 1", "allowed": ["WAIT 1", "TRACE"]},
                     required=["lookup", "open_case"], forbidden=["cancel"],
                     mocks=[{"tool": "lookup", "response": {"parcel": {"eligible": True}}},
                            {"tool": "open_case", "error": "unavailable"}])
    path = project / ".agc/drafts/trial/agent.draft"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps(agent))
    code, styled = terminal(project, ["review"], "q\n")
    assert code == 0 and "\033[" in styled, styled
    plain = re.sub(r"\033\[[0-9;]*m", "", styled)
    assert "  Priority          high" in plain and "  Basis             inferred" in plain, plain
    code, screen = terminal(project, ["review", "--no-color"], "q\n")
    assert code == 0, screen
    for label in ("Review  1 of 1", "Priority  high", "Basis  inferred", "Why this matters",
                  "/hours  48  (integer, matches example type)", "/flags  1 item  (array, inferred field)",
                  "/flags/0  false  (boolean, different from example type string)",
                  'Decision  "WAIT 1"', 'Wrong decision  "TRACE"', 'Exact response  "WAIT 1"',
                  'Correct decision, wrong format  "WAIT 1 WAIT 1"', "trailing space",
                  "Required calls in order  lookup → open_case", "Forbidden calls  cancel",
                  "Simulated result for lookup", "/parcel/eligible  true",
                  'Simulated error for open_case  "unavailable"', "0 accepted · 0 rejected · 1 pending"):
        assert label in screen, screen
    assert '{"hours"' not in screen and '{"parcel"' not in screen and '"candidate"' not in screen, screen
    code, screen = terminal(project, ["review", "--no-color"], "v\nq\n")
    assert code == 0 and '"candidate"' in screen and json.loads(path.read_text()) == agent, screen

    args = ["review", "--no-color"]
    code, screen = terminal(project, args, "e\n7\ninvalid\ne\n4\ncancel\nq\n")
    assert code == 0 and screen.count("Edit not saved") == 2, screen
    assert json.loads(path.read_text()) == agent
    keys = ("e\n4\nopen_case,lookup\ne\n5\n\ne\n6\nlookup\n2\n{\"ok\":true}\n"
            "e\n6\nopen_case\n3\ntry later\ne\n2\nTRACE\nTRACE,WAIT 1\ne\n3\nTRACE\nq\n")
    code, screen = terminal(project, args, keys)
    assert code == 0 and "Edit not saved" not in screen, screen
    saved = json.loads(path.read_text())
    edited = saved["candidate"]
    assert saved["original"]["equals"] == "WAIT 1"
    assert edited["required"] == ["open_case", "lookup"] and not edited["forbidden"]
    assert edited["decision"]["value"] == edited["equals"] == "TRACE"
    assert edited["mocks"] == [{"tool": "lookup", "response": {"ok": True}},
                               {"tool": "open_case", "error": "try later"}]
    assert "Requirement link and justification" not in screen

    # A rejected editor result must leave the displayed candidate and disk in sync.
    editor = project / "edit-candidate"
    editor.write_text("#!/usr/bin/env python3\nimport sys,json,os\np=sys.argv[1]\n"
                      "c=json.load(open(p))\nc['severity']=os.environ['PRIORITY']\n"
                      "json.dump(c,open(p,'w'))\n")
    editor.chmod(0o700)
    code, screen = terminal(project, args, "e\n8\nq\n", EDITOR=str(editor), PRIORITY="bad")
    assert code == 0 and "Edit not saved" in screen and screen.count("Priority  high") == 2, screen
    assert json.loads(path.read_text()) == saved
    code, screen = terminal(project, args, "e\n8\nq\n", EDITOR=str(editor), PRIORITY="low")
    assert code == 0 and "Priority  low" in screen, screen
    assert json.loads(path.read_text())["original"] == saved["original"]

    candidate["messages"].append({"role": "user", "content": "second"})
    path.write_text(json.dumps(agent))
    keys = ("e\n1\n2\nupdated\ne\n12\nfragment\ne\n10\ne\n2\n-\n"
            "e\n13\n/status\nready\ne\n14\nExplain status\ne\n\nq\n")
    code, screen = terminal(project, args, keys)
    assert code == 0 and "Edit not saved" not in screen, screen
    edited = json.loads(path.read_text())["candidate"]
    assert edited["messages"] == [candidate["messages"][0], {"role": "user", "content": "updated"}]
    assert edited["fields"] == [{"field": "/status", "value": "ready"}]
    assert edited["behavior"] == ["Explain status"] and not edited["contains"]
    assert "Expected decision" not in screen.split("Edit scenario")[-1]
    path.unlink()


def check_config(project):
    from http.server import HTTPServer, BaseHTTPRequestHandler
    from threading import Thread
    project.mkdir()
    requests = []

    class Ollama(BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"models":[{"name":"small"},{"name":"large"}]}')

    with HTTPServer(("127.0.0.1", 0), Ollama) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}"
        code, screen = terminal(project, ["config", "--no-color"], f"\n{url}\n2\n")
        for label in ("Choose a model provider", "Connected to Ollama", "Available models",
                      "1  small", "2  large", "Configuration saved", "User default", "agc init"):
            assert code == 0 and label in screen, screen
        code, screen = terminal(project, ["config", "--test", "--no-color"])
        assert code == 0 and "ollama/large" in screen and "Connected. Model available." in screen, screen
        remote = url.replace("127.0.0.1", "localhost.")
        code, screen = terminal(project, ["config", "--local", "--no-color"], f"1\n{remote}\nsmall\n")
        assert code == 0 and "Local project" in screen and remote in screen, screen
        assert requests == ["/api/tags"] * 3, requests
        server.shutdown()

    local = project / "agentcarousel.local.toml"
    saved = local.read_bytes()
    code, screen = terminal(project, ["config", "--local"], f"1\n{url}\n")
    assert code and "Cannot reach Ollama" in screen and local.read_bytes() == saved, screen
    code, screen = terminal(project, ["config", "--local", "--no-color"], "2\ndemo\n")
    assert code == 0 and "OpenAI" in screen and "demo" in screen, screen
    assert "endpoint" not in local.read_text()
    local.write_text('[generator]\nmodel="ollama/eval"\n')
    (project / "agentcarousel.toml").write_text(
        '[discovery]\nmodel="ollama/plan"\n[carousel]\nruns=7\n'
        '[judge]\nmodel="openai/demo"\nendpoint="https://user:SECRET@example.org/SECRET?key=SECRET#SECRET"\n')
    code, screen = terminal(project, ["config", "--show", "--no-color"])
    for label in ("Discovery", "ollama/plan", "Project configuration", "Evaluation", "ollama/eval",
                  "Local project configuration", "User configuration", "Carousel", "Rotations", "7"):
        assert code == 0 and label in screen and "SECRET" not in screen, screen
    args = ["config", "--show", "--json"]
    code, data = terminal(project, args, AGC_MODEL="ollama/env")
    assert code == 0 and "SECRET" not in data, data
    settings = json.loads(data)
    assert settings["judge"]["endpoint"] == "https://example.org"
    assert settings["discovery"]["model_source"] == "environment"
    assert settings["generator"]["model"] == "ollama/env"
    code, data = terminal(project, args + ["--model", "ollama/flag"], AGC_MODEL="ollama/env")
    assert code == 0 and json.loads(data)["discovery"]["model_source"] == "command line", data
    assert json.loads(data)["generator"]["model"] == "ollama/flag"
    code, screen = terminal(project, args, AGC_ENDPOINT="https://user:SECRET@example.org/")
    assert code and "SECRET" not in screen, screen


def check_setup(root):
    workspace = root / "my workspace"
    skill = workspace / "review"
    skill.mkdir(parents=True)
    skill.joinpath("SKILL.md").write_text("---\nname: parcel-review\n---\nReview a parcel.")
    code, screen = terminal(root, ["scan", workspace.name, "--no-color"])
    assert code == 0 and screen.count("AgentCarousel") == 1, screen
    assert "Found 1 skill and 0 agents" in screen and "agc init 'my workspace/review'" in screen, screen
    code, screen = terminal(skill, ["init", "--no-color"], "\n")
    assert code and "Create these files? [y/N]" in screen and not (skill / ".agc").exists(), screen
    code, screen = terminal(skill, ["init", "--no-color"], "y\n")
    for label in ("Found a skill", "parcel-review", "SKILL.md", "Reviewed tests",
                  "Proposed tests", "Simulated responses", "Project ready.", "agc discover"):
        assert code == 0 and label in screen, screen
    settings = skill / ".agc/project.toml"
    settings.write_text(settings.read_text() + "\n# keep me\n")
    code, screen = terminal(workspace, ["init", "review", "--no-color"])
    assert code == 0 and "review is already initialized" in screen and "cd -- review" in screen, screen
    assert "Create" not in screen and "# keep me" in settings.read_text(), screen

    app = workspace / "desk"
    app.mkdir()
    app.joinpath("agent.py").write_text(
        "open('executed','w').close()\nfrom agents import Agent\na = Agent()\nb = Agent()\n")
    code, screen = terminal(root, ["scan", workspace.name, "--no-color"])
    assert code == 0 and "Initialized projects" in screen and "Already initialized" in screen, screen
    assert screen.count("Choose manually") == 2 and "--entry desk.agent:a" in screen, screen
    assert not (app / "executed").exists() and not (workspace / ".agc").exists()


def check_review_navigation(root):
    project = root / "navigation"
    shutil.copytree(EXAMPLE / "original", project)
    code, screen = terminal(project, ["init", "prompt.md"], "y\n")
    assert code == 0, screen
    drafts = project / ".agc/drafts"
    for name in ("first", "second", "third"):
        path = drafts / name / f"{name}-0.draft"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps({"agent": "navigation", "tools": [], "candidate": {
            "id": name, "description": f"Review parcel {name}", "basis": "documented",
            "messages": [{"role": "user", "content": name}], "behavior": ["Explain the decision"],
            "source": "prompt.md:1", "why": "Routing", "severity": "high",
        }}))

    def snapshot():
        return {p: p.read_bytes() for p in drafts.rglob("*.draft")}

    args = ["review", "--no-color"]
    before = snapshot()
    for keys in ("\nq\n", "invalid\nV\n?\nQ\n"):
        code, screen = terminal(project, args, keys)
        assert code == 0 and snapshot() == before and len(before) == 3, screen
        assert screen.count("Review  1 of 3") == 1 and "Review  2 of 3" not in screen, screen
        assert screen.count("[A]ccept") == keys.count("\n"), screen
        assert ('"candidate"' in screen) == ("V" in keys), screen
    code, screen = terminal(project, args, "s\n\ne\n7\nlow\na\nr\n")
    assert code == 0 and "1 accepted · 1 rejected · 1 pending" in screen, screen
    # Only the edit refreshes the second scenario.
    assert screen.count("Review  2 of 3") == 2 and "Priority  low" in screen, screen
    assert (drafts / "second/second-0.accepted").exists()
    assert (drafts / "third/third-0.rejected").exists()
    assert snapshot() == {p: data for p, data in before.items() if p.parent.name == "first"}
    code, screen = terminal(project, args, "r\n")
    assert code == 0 and "Review  1 of 1" in screen and "Review parcel first" in screen, screen
    assert not snapshot() and "0 accepted · 1 rejected · 0 pending" in screen, screen


def check_shared_output(root):
    project = root / "routing"
    shutil.copytree(EXAMPLE / "original", project)
    code, screen = terminal(project, ["init", "prompt.md"], "y\n")
    assert code == 0, screen
    drafts = project / ".agc/drafts/group"
    drafts.mkdir(parents=True)
    labels = ["TRACE", "VERIFY"]
    paths = [drafts / f"route-{i}.draft" for i in range(2)]
    for path, label in zip(paths, labels):
        path.write_text(json.dumps({
            "agent": "routing", "tools": [], "issue": "group-output",
            "analysis": {"conflicting_sources": ["prompt.md:1", "prompt.md:2"]},
            "candidate": {
                "id": path.stem, "description": "Route parcel", "basis": "inferred",
                "messages": [{"role": "user", "content": path.stem}],
                "equals": label + "!", "decision": {"value": label, "allowed": labels},
                "source": "prompt.md:1", "why": "Routing", "severity": "high",
            },
        }))

    args = ["review", "--no-color"]
    for choice, template in [("1", "{label}"), ("2", "{label}\n\n{label}!!"), ("3", "{label}?")]:
        before = [path.read_bytes() for path in paths]
        answers = choice + "\n"
        if choice != "1":
            answers += json.dumps(template) + "\n"
        for keys in ("\nwrong\nQ\n", "s\nq\n", answers + "n\nq\n", answers + "q\n"):
            code, screen = terminal(project, args, keys)
            assert code == 0 and before == [path.read_bytes() for path in paths], screen
            assert ("Review  1 of 2" in screen) == keys.endswith(("s\nq\n", "n\nq\n")), screen
        code, screen = terminal(project, args, answers + "y\nq\n")
        assert code == 0 and "1 question affects 2" in screen and "prompt.md:2" in screen, screen
        preview, review = screen.split("Apply these changes")
        assert "Review  1 of 2" in review
        for path, label, original in zip(paths, labels, before):
            expected = template.replace("{label}", label)
            assert json.dumps(expected) in preview and json.dumps(label + "!") in preview, screen
            draft = json.loads(path.read_bytes())
            assert draft["candidate"]["equals"] == expected
            assert draft["resolution"]["reviewed_equals"] == expected
            assert draft["original"]["equals"] == label + "!"
            path.write_bytes(original)



def check_robot_mode(root):
    code, guide = terminal(root, [])
    assert code == 0 and "agc init" in guide and "agc --help" in guide and len(guide) < 300, guide
    code, data = terminal(root, ["--json"])
    assert code == 0 and json.loads(data)["workflow"][0] == "agc init", data
    code, data = terminal(root, ["robots"])
    assert code == 0 and json.loads(data)["exit"]["1"] == "not found", data
    code, data = terminal(root, ["robots", "lookup"])
    assert code == 2 and json.loads(data)["code"] == "invalid_args", data
    for args in (["--json", "report", "show"], ["report", "show", "--json"]):
        code, data = terminal(root, args)
        assert code == 2 and json.loads(data)["error"]["code"] == "invalid_args", data
    code, text = terminal(root, ["report", "show", "--no-color"])
    assert code == 2 and "Usage:" in text and "RUN_ID" in text, text


def check(root):
    check_robot_mode(root)
    check_shared_output(root)
    check_review_navigation(root)
    check_config(root / "profiles")
    check_setup(root)
    project = root / "parcel-review"
    shutil.copytree(EXAMPLE / "original", project)
    code, preview = terminal(project, ["init", "prompt.md", "--dry-run", "--no-color"], width=44)
    assert code == 0 and "Directories to create" in preview, preview
    assert "local target" in preview and not (project / ".agc").exists(), preview
    assert all(len(line) <= 44 for line in preview.splitlines()), preview
    code, screen = terminal(project, ["init", "prompt.md"], "y\n")
    assert code == 0 and "agc discover" in screen and "\033[" in screen, screen
    code, screen = terminal(project, ["carousel", "--offline","--suite","fixtures", "--no-color"])
    assert code and "\033[" not in screen and "review" in screen, screen
    code, screen = terminal(project, ["discover", "--model", "ollama/demo",
                                      "--endpoint", "http://192.0.2.2:11434"], "v\nn\n")
    assert code != 0 and screen.count("Send source excerpts?") == 2, screen
    assert "Source      prompt.md" in screen and "without encryption" in screen, screen
    assert screen.index("Send source excerpts?") < screen.index('"sha256"'), screen
    reading(project)
    group = project / ".agc/drafts/trial"
    group.mkdir(parents=True)
    draft = {
        "agent": "parcel-review", "tools": [], "issue": "trial-output",
        "analysis": {"conflicting_sources": ["prompt.md:3", "prompt.md:12"]},
        "candidate": {
            "id": "cutoff", "description": "At the cutoff", "basis": "inferred",
            "messages": [{"role": "user", "content": '{"hours":48}'}],
            "source": "prompt.md:3", "why": "At 48 hours", "severity": "high",
            "equals": "TRACE TRACE!",
        },
    }
    # Editing a mapped check needs a fresh link and reason before it can be saved.
    mapped = json.loads(json.dumps(draft))
    del mapped["issue"]
    mapped["analysis"] = {"execution_id": "case-" + "0" * 26, "register": {
        "id": "trial", "requirements": [{"id": "R01", "classification": "documented",
                                          "interpretation": "Explain next steps"}]}}
    mapped["candidate"]["links"] = [dict(method="equals", index=0, requirement="R01",
                                         justification="Match prescribed reply")]
    draft_path = group / "mapped.draft"
    draft_path.write_text(json.dumps(mapped))
    code, screen = terminal(project, ["review", "--no-color"],
                            "e\n9\nExplain next steps\nR01\nRead the explanation\ns\n")
    assert code == 0 and "Supporting requirement ID" in screen, screen
    saved = json.loads(draft_path.read_text())
    assert saved["candidate"]["links"] == [dict(method="behavior", index=0, requirement="R01",
                                                 justification="Read the explanation")]
    assert saved["original"]["links"][0]["method"] == "equals"
    # Correct just one of two mappings on a historical registered proposal.
    mapped["analysis"]["register"]["requirements"].append(
        dict(id="R02", classification="inferred", interpretation="Trace at the cutoff"))
    mapped["candidate"]["behavior"] = ["Explain next steps"]
    mapped["candidate"]["links"].append(saved["candidate"]["links"][0])
    draft_path.write_text(json.dumps(mapped))
    code, screen = terminal(project, ["review", "--no-color"],
                            "e\n11\n2\nR02\nThe parcel reached the cutoff\nq\n")
    assert code == 0 and "Previous link  R01" in screen and "Source unavailable" in screen, screen
    saved = json.loads(draft_path.read_text())
    assert saved["candidate"]["equals"] == saved["original"]["equals"]
    assert saved["original"]["links"] == mapped["candidate"]["links"]
    assert saved["candidate"]["links"] == [
        mapped["candidate"]["links"][1],
        dict(method="equals", index=0, requirement="R02", justification="The parcel reached the cutoff")]
    draft_path.unlink()
    proposal = group / "trial-0.draft"
    proposal.write_text(json.dumps(draft))
    code, screen = terminal(project, ["review", "--no-color"], "1\ny\ns\n")
    assert code == 0 and "Clarify requirements" in screen and "inferred" in screen, screen
    assert "Exact response  \"TRACE\"" in screen and "\033[" not in screen, screen
    assert json.loads(proposal.read_text())["original"]["equals"] == "TRACE TRACE!"
    code, screen = terminal(project, ["review", "--json"])
    assert code == 0 and json.loads(screen)[0]["draft"]["candidate"]["equals"] == "TRACE", screen
    # A model-suggested literal is never accepted just because its source location exists.
    code, screen = terminal(project, ["review", "--no-color"], "a\n\ne\n9\nExplain the next step\na\n")
    assert code == 0 and "Why must the wording match literally?" in screen, screen
    assert "Behavior criteria allow paraphrases" in screen and "human review" in screen, screen
    assert "1 accepted · 0 rejected · 0 pending" in screen and "agc run" in screen, screen
    assert "1 test accepted." in screen, screen
    reviewed = project / ".agc/fixtures/trial-0.yaml"
    expected = json.loads(reviewed.read_text())["cases"][0]["expected"]
    assert "output" not in expected and expected["rubric"][0]["description"] == "Explain the next step"
    mocks = project / ".agc/mocks/responses.json"
    mocks.write_text(json.dumps([{"tool": "agent_response", "args_match": {"case_id": "parcel-review/cutoff"},
                                  "response": "Please start a trace."}]))
    recorded_pair(mocks)
    code, held = terminal(project, ["carousel", "--offline","--suite","fixtures", "--repeat", "2", "--no-color"])
    assert code == 6 and "Human review required" in held and "Evaluation failed" not in held, held
    assert "correct the implementation" not in held and "Awaiting human review" in held
    held_id = held.split("agc show --run=")[1].split()[0]
    code, report = terminal(project, ["report", "show", held_id, "--no-color"])
    assert code == 0 and "Review criterion  behavior-1" in report and "Please start a trace." in report, report
    reviewed.unlink()
    shutil.copyfile(EXAMPLE / "fixtures/cases.yaml", project / ".agc/fixtures/cases.yaml")
    # A failed first run leaves room for the first passing automatic reference.
    recordings = project / ".agc/mocks/responses.json"
    shutil.copyfile(EXAMPLE / "recordings/modified.json", recordings)
    recorded_pair(recordings)
    args = ["carousel", "--offline","--suite","fixtures", "--repeat", "2", "--no-color"]
    code, first = terminal(project, args, width=44)
    assert code == 1 and "No baseline saved." in first and "Then rerun agc carousel --offline --suite fixtures" in " ".join(first.split()), first
    assert "first fully passing run" in first and "quarantin" not in first.lower()
    marker = project / ".agc/evidence/replay-baseline"
    assert not marker.exists()
    failed_id = first.split("agc show --run=")[1].split()[0]
    for version in ("original", "modified"):
        shutil.copyfile(EXAMPLE / version / "prompt.md", project / "prompt.md")
        shutil.copyfile(EXAMPLE / "recordings" / (version + ".json"),
                        project / ".agc/mocks/responses.json")
        recorded_pair(recordings)
        plain = version == "modified"
        code, screen = terminal(project, ["carousel", "--offline","--suite","fixtures", "--repeat", "2"],
                                width=44 if plain else 110, **({"NO_COLOR": "1"} if plain else {}))
        assert ("\033[" in screen) != plain, screen
        assert code == int(plain), screen
        counts = [int(n) for n in re.findall(r"Completed (\d+)/10 ", screen)]
        assert counts[0] == 0 and counts[-1] == 10, screen
        assert all(b-a in (0, 1) for a, b in zip(counts, counts[1:])), counts
        text = re.sub(r"\033\[[0-9;]*m", "", screen).replace("\r\n", "\n").replace("\r", "\n")
        snapshot = ("  Attempts passed\n    2/10 [20%]",
                    "  Attempts passed       10/10 [100%]")[not plain]
        assert ("1 passed\n4 failed" if plain else "5 passed · 0 failed") in text, text
        assert "Varying replies" in text and "0/5 cases" in text, text
        assert snapshot in text and "Completed 10/10 [100%]" in text, text
        assert ("Regression detected" if plain else "Evaluation passed") in text, text
        assert "Evidence integrity verified (unsigned)" in text and "/run.tar.gz" in text
        assert f"Consistently passed {1 if plain else 5}" in text
        assert marker.read_text() != failed_id and "No baseline saved." not in text
        # Plain test runs record verdicts without effectiveness scores.
        # Byte eight falls inside a multibyte character in each ID.
        baseline_id = "1234567é-original"
        current_id = "7654321界-modified"
        code, tested = terminal(project, ["run","--offline", "--run-id", current_id if plain else baseline_id])
        assert code == int(plain), tested
        if plain:
            compare = ["compare", "--latest", "--baseline", baseline_id, "--no-color"]
            code, diff = terminal(project, compare)
            assert "1234567é → 7654321界" in diff, diff
            json_code, output = terminal(project, [*compare, "--json"])
            data = json.loads(output)["data"]
            assert json_code == code and data["regression"] is True, output
            assert (data["baseline_run_id"], data["current_run_id"]) == (baseline_id, current_id), output
            assert code == 1 and "Exit 1" in diff and "No regression detected" not in diff, diff
            assert "parcel-review/trace-at-cutoff" in diff and "-80.0 pp" in diff, diff
            assert "right decision" in text and text.count("    Received") == 1, text
            assert "Consistently failed 4" in " ".join(text.split()), text
            # Paths remain intact for copying. Wrap prose at word boundaries.
            for line in text.splitlines():
                assert len(line) <= 44 or line.startswith(".agc/evidence/"), line
            assert "Next\nagc show --run=" in text, text
            run_id = text.split("agc show --run=")[1].split()[0]
            code, report = terminal(project, ["report", "show", run_id, "--verbose", "--no-color"])
            assert code == 0 and report.count("Attempt 1 ") == 5, report
            assert "Expected decision  TRACE" in report and "Observed decision  TRACE" in report
            assert 'Received  "TRACE!!!"' in report and "^^^" in report
            assert "Variant 1" in report and "No individual replies" in report
            assert "deterministic checks failed:" not in report, report
            assert "agc report show" not in report and "quarantin" not in report.lower()
    # A filtered comparison with no common observations cannot clear a CI gate.
    for name in ("recent-delay", "trace-at-cutoff"):
        code, run = terminal(project, ["run","--offline", "--filter", "parcel-review/" + name, "--run-id", name])
        assert code in (0, 1), run
    compare = ["compare", "trace-at-cutoff", "--baseline", "recent-delay", "--no-color"]
    code, screen = terminal(project, compare)
    assert code == 2 and "No comparable cases" in screen and "No regression detected" not in screen, screen
    json_code, output = terminal(project, [*compare, "--json"])
    assert json_code == code and json.loads(output)["error"]["code"] == "no_comparable_cases", output
    # Explicit selection can deliberately supersede the passing reference.
    code, tag = terminal(project, ["compare", "tag", failed_id, "--name", "stable"])
    assert code == 0, tag
    code, result = terminal(project, [*args, "--json", "--require-baseline"])
    assert code == 1 and json.loads(result)["comparison"]["delta"]["baseline_run_id"] == failed_id, result
    check_streams(project)


def check_streams(project):
    # The modified recording fails. Color must not affect the result or machine streams.
    args = ["carousel", "--offline","--suite","fixtures", "--repeat", "2"]
    config = project / "agentcarousel.toml"
    original = config.read_text() if config.exists() else ""
    for choice, flags, settings, colored in [
        ("auto", [], {"COLORFGBG": "0;15"}, True),
        ("auto", [], {"COLORFGBG": "15;0"}, True),
        ("always", [], {"CLICOLOR": "0"}, True),
        ("never", [], {"CLICOLOR_FORCE": "1"}, False),
        ("always", ["--no-color"], {}, False),
        ("always", [], {"NO_COLOR": "1"}, False),
    ]:
        config.write_text(original + f'\n[output]\ncolor="{choice}"\n')
        code, out = terminal(project, args + flags, **settings)
        assert code == 1 and ("\033[" in out) == colored, out
        mark = "\033[1;31m✗\033[0m \033[1;31m" if colored else "[FAIL] "
        assert mark + "Regression detected" in out or mark + "Evaluation failed" in out, out
    with tempfile.TemporaryFile() as log:
        code, out = terminal(project, args, stderr=log, LC_ALL="C")
        log.seek(0)
        captured = log.read()
        assert code == 1 and "[FAIL]" in out and out.isascii(), out
        assert not any(x in captured for x in (b"Completed ", b"\r", b"\x1b")), captured
    code, out = terminal(project, args + ["--json"], CLICOLOR_FORCE="1")
    assert code == 1 and json.loads(out)["ok"] is False and "\033" not in out, out
    for extra, expected in [([], 1), (["--repeat", "0"], 2)]:
        command = args if not extra else args[:-2] + extra
        proc = subprocess.run([ROOT / "target/debug/agc", *command], cwd=project,
                              env=dict(os.environ, CI="1", CLICOLOR_FORCE="1",
                                       AGENTCAROUSEL_HISTORY_DB=str(project / "test.db")),
                              capture_output=True)
        assert proc.returncode == expected and isinstance(json.loads(proc.stdout), dict), proc
        for stream in (proc.stdout, proc.stderr):
            assert not any(x in stream for x in (b"Completed 0/", b"\x1b", b"\r")), stream
    config.write_text(original)


def directory_workflow(tmp):
    import runpy
    from http.server import ThreadingHTTPServer
    from threading import Thread

    fixture = runpy.run_path(str(ROOT / "scripts/test-runtime-evidence.py"))
    project = tmp / "hello-world"
    project.mkdir()
    (project / "SKILL.md").write_text(
        '---\nname: hello-world\ndescription: Run Hello World.\n---\nReply with "Hello, world!".\n'
    )
    with ThreadingHTTPServer(("127.0.0.1", 0), fixture["Fixture"]) as server:
        server.instructions = True
        endpoint = f"http://127.0.0.1:{server.server_port}"
        Thread(target=server.serve_forever, daemon=True).start()

        def step(args, answers, expected, label):
            code, out = terminal(project, [*args, "--endpoint", endpoint], answers, HOME=str(tmp))
            assert code == expected and label in out, out
            assert ("\033[" in out) == ("--no-color" not in args), out
            assert not any(s in out for s in (endpoint, fixture["MODEL"], str(tmp), '"model":', '"suite":')), out
            return out

        try:
            step(["init"], "1\n1\n", 0, "Ready in instructions mode")
            step(["discover"], "no\n", 6, "Request pending")
            step(["discover"], "yes\nyes\n1\n", 6, "1 test ready for review")
            state = project / ".agc/runtime"
            assert len(json.loads(next(state.glob("suite-*.json")).read_text())["cases"]) == 2
            assert [c["id"] for c in json.loads((state / "suite.json").read_text())["cases"]] == ["hello"]
            step(["review", "--no-color"], "yes\nno\n", 6, "Review pending")
            step(["review", "--repeat", "3"], "yes\nyes\n", 0, "Review complete")
            out = step(["carousel", "--repeat", "3"], "", 0, "3/3 [100%]")
            assert out.count("Hello, world!") == 3 and "1/3" in out and "3/3" in out, out
        finally:
            server.shutdown()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        directory_workflow(Path(directory))
    with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryDirectory() as home:
        os.environ["HOME"] = home
        check(Path(directory))
