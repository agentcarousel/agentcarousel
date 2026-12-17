# Generate a note from the recording

This optional exercise runs two models on your computer. Whisper transcribes the simulated visit. Qwen drafts a note from that new transcript. AgentCarousel then checks the note. For a quick test without model downloads, use [Getting started](getting-started.md).

## What you need

Start at the repository root with agc 0.15.1, Python 3.11, [uv](https://docs.astral.sh/uv/), curl and [Ollama](https://ollama.com/download). Start Ollama locally on its default port 11434. No cloud credentials or paid inference are required.

Tested on Intel macOS with Python 3.11.17, faster-whisper 1.2.1 and Ollama 0.40.22 using CPU inference. Plan for about 10 GB of free disk space and 16 GB of system memory. The Qwen download alone is about 4.7 GB. The test machine reported 6.9 GB of loaded model memory. Other platforms need compatible CTranslate2 and PyAV wheels and have not been tested here.

Review the licenses before using or redistributing weights. The [converted Whisper tiny.en model](https://huggingface.co/Systran/faster-whisper-tiny.en) lists MIT and [Qwen2.5 7B](https://ollama.com/library/qwen2.5:7b) lists Apache 2.0. Check `ollama show qwen2.5:7b` for the installed license.

## Set up the models and input

```sh
uv venv --python 3.11 .venv-scribe
uv pip install --python .venv-scribe/bin/python faster-whisper==1.2.1
ollama pull qwen2.5:7b
ollama list
curl -fsSL https://agentcarousel.com/live-scribe/simulated-scribe-office-visit.wav -o simulated-scribe-office-visit.wav
shasum -a 256 simulated-scribe-office-visit.wav
```

Check for SHA-256 `1b7c7698937a1aed2d030ec3fd92fff5ff96b3fb9054dc44261474a94be446c9`. Keep the WAV and virtual environment out of commits. The first transcription downloads tiny.en if absent. The test used cached Whisper revision `0d3d19a32d3338f10357c0889762bd8d64bbdeba` and Ollama model ID `845dbda0ea48`. Model tags can change.

## Put the pipeline on the carousel

```sh
agc eval examples/scribe --execution-mode live \
  --agent-cmd ".venv-scribe/bin/python examples/scribe/local.py" \
  --runs 2 --concurrency 1 --timeout 600 --run-id local-two
agc report show local-two --verbose
```

[local.py](../examples/scribe/local.py) uses the same protocol as the [replay adapter](../examples/scribe/adapter.py). Each invocation loads the WAV, joins Whisper's English segments and posts a generic drafting instruction and the transcript to Ollama on loopback. It returns the generated text through `final`. The recording is the only clinical input. Neither the saved excerpts nor the scoring reference enter the prompt.

The two passes run serially with a 600-second case timeout. In the test run both failed the rules, and the reported note missed the expected spelling. A score failure exits 1. Check the actual reply before diagnosing the cause. If there is no reply, check Ollama, the WAV path, model downloads and timeout. Sampling can change wording even with identical audio. To retain each reply separately, use `--runs 1` and a fresh run ID for each pass.

## How this relates to the study

The [original archive](https://agentcarousel.com/live-scribe/audio-to-note-evidence.tar.gz) contains the recording, suite, Python adapter, JavaScript runner and grading code. The original adapter used Open Medical Scribe at revision `559b1e50f2d46be5398eaeb8bbd48c02076ea0d4`, with multiple recognition and drafting backends. Its runner depends on a separate service checkout, runtime assets and, for hosted pairs, credentials. This smaller pipeline preserves the audio-to-transcript-to-note sequence with a different runtime and prompt. It does not reproduce the historical outputs, transcript review, full grading procedure or performance measurements.
