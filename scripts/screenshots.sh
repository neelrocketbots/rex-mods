#!/bin/sh
# Regenerates the README's screenshots in docs/images/ from demo data: a
# throwaway repo with fake GitHub and Linear, the real palettes run in a Rex
# server of its own (a temp socket, stopped after), drawn in Rex's palette
# style and shot with headless Chrome. Needs rex and Google Chrome (or
# CHROME=<binary>). Never touches your Rex sessions, config or caches.
set -eu
cd "$(dirname "$0")/.."
command -v rex >/dev/null 2>&1 || { echo "screenshots: rex isn't installed" >&2; exit 1; }
cargo build --release --quiet
exec node scripts/screenshots.mjs "$@"
