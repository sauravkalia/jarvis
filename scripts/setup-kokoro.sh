#!/usr/bin/env bash
# One-time setup for Jarvis's local Kokoro-82M voice.
# Creates a venv, installs kokoro-onnx, downloads the model, and installs the
# server to ~/.jarvis. Re-runnable (skips what already exists).
set -euo pipefail

JARVIS_HOME="$HOME/.jarvis"
VENV="$JARVIS_HOME/kokoro-venv"
MODEL_DIR="$JARVIS_HOME/models/kokoro"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REL="https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0"

echo "[setup-kokoro] espeak-ng (phonemizer fallback)…"
if ! command -v espeak-ng >/dev/null 2>&1; then
  if command -v brew >/dev/null 2>&1; then
    brew install espeak-ng || echo "  ⚠️  espeak-ng install failed (optional phonemizer); continuing"
  else
    echo "  ⚠️  Homebrew not found — install espeak-ng manually: brew install espeak-ng"
  fi
fi

echo "[setup-kokoro] python venv → $VENV"
python3 -m venv "$VENV"
"$VENV/bin/pip" install --quiet --upgrade pip
"$VENV/bin/pip" install --quiet -U kokoro-onnx "misaki[en]" numpy

echo "[setup-kokoro] model files → $MODEL_DIR"
mkdir -p "$MODEL_DIR"
# Download to .part then mv into place, so an interrupted download never leaves
# a truncated file that the `[ -f ]` guard would treat as complete next run.
[ -f "$MODEL_DIR/kokoro-v1.0.onnx" ] || { curl -fL --progress-bar -o "$MODEL_DIR/kokoro-v1.0.onnx.part" "$REL/kokoro-v1.0.onnx" && mv "$MODEL_DIR/kokoro-v1.0.onnx.part" "$MODEL_DIR/kokoro-v1.0.onnx"; }
[ -f "$MODEL_DIR/voices-v1.0.bin" ] || { curl -fL --progress-bar -o "$MODEL_DIR/voices-v1.0.bin.part" "$REL/voices-v1.0.bin" && mv "$MODEL_DIR/voices-v1.0.bin.part" "$MODEL_DIR/voices-v1.0.bin"; }

echo "[setup-kokoro] installing server → $JARVIS_HOME/kokoro_server.py"
cp "$SCRIPT_DIR/kokoro_server.py" "$JARVIS_HOME/kokoro_server.py"

echo "[setup-kokoro] ✅ done. Start the voice with:  scripts/start-kokoro.sh"
