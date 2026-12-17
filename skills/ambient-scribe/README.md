# Ambient Scribe

Draft a SOAP note from a synthetic transcript. This example is for testing only. [SKILL.md](SKILL.md) refers to the same [instructions](prompt.md) AGC uses for live generation.

From this directory, validate the suite and replay the recorded responses for four smoke cases out of 13.

```sh
agc validate
agc eval --filter-tags smoke --runs 5
```

Replay checks scoring against fixed responses. To exercise the prompt on all cases with a local Ollama model, start Ollama and run the following commands.

```sh
ollama pull qwen2.5:7b
agc eval --execution-mode live --model ollama/qwen2.5:7b --generator-endpoint http://127.0.0.1:11434/api/generate --runs 5
```

This uses the default rules evaluator. Review any executable checks before selecting additional evaluators.
