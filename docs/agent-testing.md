# Test an agent’s actions

A support agent can ask a customer to wait and still try to open a carrier investigation. Check its reply and tool requests separately.

The [parcel desk](../examples/agents/parcel-desk) runs a local LangGraph application with deterministic routing. Leave `OLLAMA_MODEL = None`. The [adapter](../examples/agents/parcel-desk/.agc/adapters/langgraph.py) intercepts its three tools and returns [simulated carrier data](../examples/agents/parcel-desk/.agc/mocks/carrier.json).

| [Test](../examples/agents/parcel-desk/.agc/fixtures/parcel.yaml) | Expected calls in order |
| --- | --- |
| 46 hours overdue | `lookup_shipment` only. A trace is forbidden. |
| 48 hours overdue | `lookup_shipment`, then `open_trace` for the same parcel. |

## Run the agent

[Build AGC](../README.md#quick-start) in a fresh Bash or Zsh session. From the repository root, use Python 3.12 on macOS or Linux. Review the code and [dependencies](../examples/agents/parcel-desk/requirements.txt) first. Application code can access local files and services.

```sh
work=$(mktemp -d)
cp -R examples/agents/parcel-desk "$work/"
cd "$work/parcel-desk"
export AGENTCAROUSEL_WORKLOAD=synthetic
cat > agentcarousel.toml <<'TOML'
[report]
history_db = "history.db"
TOML
python3.12 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
agc trust --target local --show
```

Check the entry point, adapter and permissions. If you trust the code, authorize this copy interactively and preview eight executions.

```sh
agc trust --target local
agc run --repeat 1 --dry-run
```

Review the plan, then replace `DIGEST` with its SHA-256.

```sh
agc run --repeat 1 --approve-plan DIGEST
agc show parcel-desk/recent-delay --verbose
agc show parcel-desk/trace-at-cutoff --verbose
```

Expect 8/8 [100%]. For the 48-hour case, both requests must use `PK-31002`. Opening the trace before the lookup fails the order check.

## Catch a forbidden request

In the disposable copy of [agent.py](../examples/agents/parcel-desk/agent.py), insert these lines just after `parcel_id = ...` in `review`. This deliberately requests an early trace and returns the expected reply regardless of the tool result.

```python
    if parcel_id == "PK-31001":
        if result.name == "lookup_shipment":
            return request("open_trace", parcel_id)
        return check_back(parcel_id, 46)
```

Inspect the change and repeat both trust steps. Review a new plan for one case.

```sh
agc run --filter recent-delay --repeat 1 --capture-responses --dry-run
```

Use the new digest.

```sh
agc run --filter recent-delay --repeat 1 --capture-responses --approve-plan DIGEST
```

Expect exit 1. Run `agc show parcel-desk/recent-delay --verbose`. The reply asks the customer to wait two hours. The trace shows the prohibited `open_trace` request. A request alone cannot prove the action succeeded.

To check a repair, undo your edit, review trust again and repeat the eight tests with a fresh plan. Run `agc trust --target local --revoke` when finished.
