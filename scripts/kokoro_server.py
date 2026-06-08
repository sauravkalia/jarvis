#!/usr/bin/env python3
"""Tiny warm Kokoro-82M TTS server for Jarvis.

POST /tts  {"text": "...", "voice": "af_heart", "speed": 1.0}
  -> raw 16-bit little-endian PCM, mono, 24000 Hz  (Content-Type: application/octet-stream)
GET  /health -> "ok"

The model is loaded once and kept warm, so requests are ~sub-second. Jarvis
(Rust) POSTs here; macOS `say` is only used if this server is unreachable.

Env overrides: KOKORO_MODEL_DIR, KOKORO_HOST, KOKORO_PORT, KOKORO_VOICE, KOKORO_LANG
"""
import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import numpy as np
from kokoro_onnx import Kokoro

MODEL_DIR = os.environ.get("KOKORO_MODEL_DIR", os.path.expanduser("~/.jarvis/models/kokoro"))
MODEL = os.path.join(MODEL_DIR, "kokoro-v1.0.onnx")
VOICES = os.path.join(MODEL_DIR, "voices-v1.0.bin")
HOST = os.environ.get("KOKORO_HOST", "127.0.0.1")
PORT = int(os.environ.get("KOKORO_PORT", "8765"))
DEFAULT_VOICE = os.environ.get("KOKORO_VOICE", "af_heart")
LANG = os.environ.get("KOKORO_LANG", "en-us")

for path in (MODEL, VOICES):
    if not os.path.exists(path):
        sys.exit(f"[kokoro] missing model file: {path}\n  run scripts/setup-kokoro.sh first.")

print(f"[kokoro] loading model from {MODEL_DIR} ...", file=sys.stderr, flush=True)
kokoro = Kokoro(MODEL, VOICES)
# Warm the graph so the first real request isn't slow.
kokoro.create("ready", voice=DEFAULT_VOICE, speed=1.0, lang=LANG)
print(f"[kokoro] ready on http://{HOST}:{PORT} (voice={DEFAULT_VOICE})", file=sys.stderr, flush=True)


def synth_pcm(text: str, voice: str, speed: float) -> bytes:
    samples, sr = kokoro.create(text, voice=voice, speed=speed, lang=LANG)
    samples = np.asarray(samples, dtype=np.float32)
    if sr != 24000:
        # Linear resample to 24kHz so the Rust side can play it directly.
        n_out = int(round(len(samples) * 24000 / sr))
        if n_out > 0:
            x = np.linspace(0.0, 1.0, num=len(samples), endpoint=False)
            xi = np.linspace(0.0, 1.0, num=n_out, endpoint=False)
            samples = np.interp(xi, x, samples).astype(np.float32)
    pcm = np.clip(samples, -1.0, 1.0)
    return (pcm * 32767.0).astype("<i2").tobytes()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):  # silence default access logging
        pass

    def do_GET(self):
        if self.path == "/health":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
        else:
            self.send_response(404)
            self.end_headers()

    def do_POST(self):
        if self.path != "/tts":
            self.send_response(404)
            self.end_headers()
            return
        try:
            n = int(self.headers.get("Content-Length", 0))
            req = json.loads(self.rfile.read(n) or b"{}")
            text = (req.get("text") or "").strip()
            voice = req.get("voice") or DEFAULT_VOICE
            speed = float(req.get("speed") or 1.0)
            if not text:
                self.send_response(400)
                self.end_headers()
                return
            pcm = synth_pcm(text, voice, speed)
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(pcm)))
            self.end_headers()
            self.wfile.write(pcm)
        except Exception as e:  # noqa: BLE001 — never crash the server on one bad request
            print(f"[kokoro] error: {e}", file=sys.stderr, flush=True)
            self.send_response(500)
            self.end_headers()


if __name__ == "__main__":
    ThreadingHTTPServer((HOST, PORT), Handler).serve_forever()
