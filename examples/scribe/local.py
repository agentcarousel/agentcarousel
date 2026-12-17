"""Optional audio-only example. See docs/scribe-local.md for dependencies."""
import json
from urllib.request import Request, urlopen

from faster_whisper import WhisperModel

from adapter import serve


def generate(case):
    model = WhisperModel("tiny.en", device="cpu", compute_type="int8")
    segments, _ = model.transcribe("simulated-scribe-office-visit.wav", language="en")
    transcript = " ".join(segment.text.strip() for segment in segments)
    body = {
        "model": "qwen2.5:7b",
        "prompt": "Draft a concise progress note from this visit. Include a plan.\n" + transcript,
        "stream": False,
        "options": {"num_predict": 384},
    }
    request = Request("http://127.0.0.1:11434/api/generate",
                      data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    with urlopen(request, timeout=480) as response:
        return json.load(response)["response"]


if __name__ == "__main__":
    serve("faster-whisper-tiny.en+ollama-qwen2.5:7b", generate)
