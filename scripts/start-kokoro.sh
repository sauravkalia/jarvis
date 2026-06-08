#!/usr/bin/env bash
# Start Jarvis's warm Kokoro TTS server. Leave it running while you use Jarvis.
# (If it isn't running, Jarvis falls back to the macOS `say` voice.)
set -euo pipefail
JARVIS_HOME="$HOME/.jarvis"
exec "$JARVIS_HOME/kokoro-venv/bin/python" "$JARVIS_HOME/kokoro_server.py"
