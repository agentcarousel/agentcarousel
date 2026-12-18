# Parcel Desk

This LangGraph agent handles eight synthetic missing-parcel tickets. AGC simulates carrier calls. The default uses Python rules and needs no model or carrier account. To let Qwen choose the next action, follow the [live Ollama walkthrough](../../docs/parcel-desk.md#run-parcel-desk-with-a-local-model).

From this directory, install the dependencies and inspect the integration.

```sh
uv venv --python 3.12 .venv
uv pip install --link-mode copy -r requirements.txt
agc validate
agc trust --target local --show
```

Review the Python code, adapter, interpreter and mocks. If you trust them, authorize this workspace and carousel the agent.

```sh
agc trust --target local
agc eval --target local --runs 5
```

Expect 40 attempts. Change the comparison from `hours < 48` to `hours <= 48` in a scratch copy to see the cutoff case catch the regression.
