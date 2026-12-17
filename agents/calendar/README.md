# Calendar

The Python agent decides whether to schedule dinner or ask for confirmation. It calls a live model and sends proposed actions to AGC for simulation.

Start Ollama with the model below available. From this directory, run each prompt on the same four chats.

```sh
ollama pull qwen2.5:7b
agc eval --execution-mode live --agent-cmd "python3 agent.py local v1" --runs 5
agc eval --execution-mode live --agent-cmd "python3 agent.py local v2" --runs 5
```

The second prompt asks the model to reconsider earlier agreement when a later message expresses uncertainty. Compare the observed calls for each chat. Results can vary. The project requires an explicit command for each run.
