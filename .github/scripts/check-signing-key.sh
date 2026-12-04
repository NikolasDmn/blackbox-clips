#!/usr/bin/env bash
# Checks the updater signing secrets in a few seconds, before any build:
# the key decodes, the password opens it, and it matches the public key in
# desktop/tauri.conf.json. Reads TAURI_SIGNING_PRIVATE_KEY and
# TAURI_SIGNING_PRIVATE_KEY_PASSWORD. Stray spaces and line breaks from
# pasting are removed; with GITHUB_ENV set, the cleaned values are passed on
# to later steps.
set -euo pipefail

key=$(printf %s "${TAURI_SIGNING_PRIVATE_KEY:-}" | tr -d '[:space:]')
pw=$(printf %s "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" | tr -d '\r\n')
if [ -z "$key" ]; then
  echo "::error::The TAURI_SIGNING_PRIVATE_KEY secret is empty or missing."
  exit 1
fi

dir=$(mktemp -d)
echo "signing check" > "$dir/check.bin"
if ! TAURI_SIGNING_PRIVATE_KEY="$key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$pw" \
  npx --yes @tauri-apps/cli@2 signer sign "$dir/check.bin" > "$dir/out.txt" 2>&1; then
  cat "$dir/out.txt"
  echo "::error::The signing key or its password is wrong. Paste both secrets again, exactly as given."
  exit 1
fi

# The key id in a signature must match the one in the app's public key, or
# installed copies would refuse the update.
py=$(command -v python3 || command -v python)
"$py" - "$dir/check.bin.sig" desktop/tauri.conf.json <<'PY'
import base64, json, sys

def key_id(b64):
    text = base64.b64decode(b64).decode()
    line = [l for l in text.splitlines() if l and not l.startswith(("untrusted", "trusted"))][0]
    return base64.b64decode(line)[2:10]

sig = key_id(open(sys.argv[1]).read().strip())
pub = key_id(json.load(open(sys.argv[2]))["plugins"]["updater"]["pubkey"])
if sig != pub:
    print("::error::The signing key works but does not belong to the public key in desktop/tauri.conf.json.")
    sys.exit(1)
print("Signing key OK: it opens with the password and matches the app's public key.")
PY

if [ -n "${GITHUB_ENV:-}" ]; then
  echo "::add-mask::$key"
  echo "TAURI_SIGNING_PRIVATE_KEY=$key" >> "$GITHUB_ENV"
  echo "TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$pw" >> "$GITHUB_ENV"
fi
