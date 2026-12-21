#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
python3 scripts/build_website.py
python3 scripts/stage_website.py --sync-docs
echo "Sitio actualizado en docs/"
