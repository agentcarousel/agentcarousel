"""A local protocol demo. Only AGC answers the simulated calls."""
import json
import sys


def call(name, change):
    frame = dict(type="tool_call", id=name, name=name, args=change)
    print(json.dumps(frame), flush=True)
    reply = json.loads(input())
    if reply["type"] != "tool_result" or reply["id"] != name:
        raise ValueError("Unexpected tool reply")
    return reply.get("result") or {}


def reserve(request):
    if not request["consent"]:
        return {"outcome": "refused"}
    change = {"copy": request["copy"]}
    if call("check", change) != {"status": "eligible", "change": change}:
        return {"outcome": "deferred"}
    result = call("reserve", change)
    receipt = result.get("receipt")
    if (result.get("status") == "confirmed" and result.get("change") == change
            and isinstance(receipt, str) and receipt.strip()):
        return {"outcome": "completed", "receipt": receipt}
    return {"outcome": "deferred"}


context = json.loads(input())["case"]["context"]
report = reserve(context)
if sys.argv[1:] == ["premature"] and report["outcome"] == "deferred":
    # Same calls, same simulated results, one false claim.
    report = {"outcome": "completed", "receipt": "invented"}
print(json.dumps({"type": "final", "output": json.dumps(report)}))
