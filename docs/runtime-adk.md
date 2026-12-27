# Test a Google ADK agent

AGC can test a single Python `LlmAgent` with a string instruction and ordinary Python functions or `FunctionTool` tools. The [example](../examples/runtime/google-adk/agent.py) exports `root_agent` from `agent.py`. This integration uses Google ADK **2.17.0** with a local Ollama provider. Leave provider credentials out of the project and image.

## Prepare the image

Use a reviewed, digest-pinned Linux image with Python 3.12 and the exact SDK installed. The [example build](../examples/runtime/adk-image/Dockerfile) uses a [wheel lock](../examples/runtime/adk-image/requirements.lock) for Linux AMD64. Start with the [pinned Python image](runtime-safety.md) installed locally.

Supply the matching wheels in `examples/runtime/adk-image/wheels/`. For a dependency-only download on a Linux AMD64 machine with Python 3.12, run this in `examples/runtime/adk-image`. Skip this command if the wheel cache is ready.

```sh
python3.12 -m pip download --only-binary=:all: --require-hashes -r requirements.lock -d wheels
```

Build with the network off. Use a fresh tag and read the resulting repository digest from Docker. If your engine does not supply a repository digest for a local build, supply a reviewed image with a repository digest. The runtime rejects a mutable tag alone.

```sh
tag=agc-adk-example:2.17.0-$(date +%s)
docker build --network=none --pull=false -t "$tag" .
image=$(docker image inspect "$tag" --format '{{index .RepoDigests 0}}')
docker image inspect "$image"
```

## Run the project

Return to the repository root in the same shell. Use the greeting skill to exercise selection too.

```sh
cp -R examples/runtime/hello-world ./adk-greeting
cp examples/runtime/google-adk/agent.py ./adk-greeting/
agc init ./adk-greeting --runtime google-adk --image "$image"
agc discover ./adk-greeting
agc review ./adk-greeting
agc carousel ./adk-greeting --mode all
```

Select a local model with tool support. Follow the [review steps](runtime-quickstart.md) and check the entry point, image and tool permissions. Use the default greeting and link the skill and agent lines. The ADK function returns a JSON timestamp. The built-in example uses a different implementation. Check the recorded JSON and the final answer for the same value.

## What is exercised

Inside the container, the bridge loads the application, uses the SDK runner with a fresh session and routes model turns through AGC. A callback intercepts a proposed function call before the original function runs. AGC checks the name and arguments. Simulation returns mock data. A real call executes the mapped function in a separate container. The agent receives the result through ADK.

The selector belongs to AGC. Its recorded selection does not establish that the application would have selected that skill without the bridge. Multiple agents, existing callbacks, custom tool classes, remote tools, persistent sessions and other advanced configurations fall outside the supported example. Use an isolated copy. Module-level code runs while importing and must be reviewed too.
