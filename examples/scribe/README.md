# Test a Scribe note

Can a scribe preserve a medication instruction? From the repository root, run
the same case twice with Python 3 and [AgentCarousel](../../docs/getting-started.md).
The first command intentionally exits 1. The second exits 0.

```sh
agc eval examples/scribe --execution-mode live --agent-cmd "python3 examples/scribe/adapter.py failing"
agc eval examples/scribe --execution-mode live --agent-cmd "python3 examples/scribe/adapter.py passing"
```

[adapter.py](adapter.py) reads a saved sentence. Only [cases.yaml](cases.yaml)
defines the checks. No model, audio, third-party Python package or key is needed.

## Where the sentences came from

Each file quotes just the first Plan sentence of the synthetic `note` column
in the [published CSV](https://agentcarousel.com/live-scribe/audio-to-note-runs.csv).

| File | Source run ID | Original note passed |
|---|---|---|
| [failing.txt](failing.txt) | `whisper-base--gemma4-e2b--1` | False |
| [passing.txt](passing.txt) | `whisper-large-v3-turbo-q5_0--gemma4-e2b--1` | True |

These short factual excerpts contain no patient identifiers. The public
[study archive](https://agentcarousel.com/live-scribe/audio-to-note-evidence.tar.gz)
includes full notes, transcripts and grading code. Public access alone grants no
blanket license to redistribute that archive. This example includes only the
two instructions needed for comparison. Pattern matches cannot establish
clinical safety or replicate the study review.

See [local inference](../../docs/scribe-local.md) for the optional audio adapter.
Run `python3 examples/scribe/test_tutorial.py` to test replay and the
[CI script](check.sh) against the agc on PATH.
