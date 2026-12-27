# Test a Google ADK agent

Use the [greeting test](runtime-quickstart.md) with [a Python agent](../examples/runtime/google-adk/agent.py). Here, `run_ping` is a Python function. It returns the time as JSON. Check that the reply includes that same result.

## Prepare the image

Use a [local Docker image](runtime-safety.md) with Python 3.12 and Google ADK **2.17.0**. Leave credentials out of the project and image.

<details>
<summary>Build the example image for Linux AMD64</summary>

Start with the [Python image](runtime-safety.md#check-the-local-environment) on your machine. From the repository root, run `cd examples/runtime/adk-image`.

On Linux AMD64, download the [locked dependencies](../examples/runtime/adk-image/requirements.lock) if you need them.

```sh
python3.12 -m pip download --only-binary=:all: --require-hashes -r requirements.lock -d wheels
```

[Build the image](../examples/runtime/adk-image/Dockerfile) offline.

```sh
tag=agc-adk-example:2.17.0-$(date +%s)
docker build --network=none --pull=false -t "$tag" .
image=$(docker image inspect "$tag" --format '{{index .RepoDigests 0}}')
docker image inspect "$image"
```

If Docker reports no repository digest, use a trusted image that has one. A tag alone can change.

</details>

## Run the project

Set `image` to the full `repository@sha256:digest` from Docker. Return to the repository root in the same shell.

```sh
cp -R examples/runtime/hello-world ./adk-greeting
cp examples/runtime/google-adk/agent.py ./adk-greeting/
agc init ./adk-greeting --runtime google-adk --image "$image"
agc discover ./adk-greeting
agc review ./adk-greeting
agc carousel ./adk-greeting --mode all
```

Choose a local Ollama model with tools. Link the test to the skill and agent instructions. Check `agent.py` before approval. Python runs its top-level code on import.

## What runs where?

AGC selects the skill. This test cannot show which skill ADK would choose on its own.

ADK runs the agent in a fresh session. AGC checks each proposed call before the function runs.

A simulation returns a sample result. In real mode, a separate container runs the approved function. ADK receives the result.

AGC supports one `LlmAgent` exported as `root_agent` in `agent.py`, a text instruction and Python functions or `FunctionTool` objects. Custom callbacks, remote tools, multiple agents and persistent sessions fall outside this setup.
