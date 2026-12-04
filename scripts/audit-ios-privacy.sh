#!/bin/bash
# Gate the generated public target graph and, unless explicitly source-only, its built app.
set -euo pipefail
# Synced build trees and source archives need no Git metadata to run the gate.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
python3 -I "$root/scripts/audit-ios-privacy.py" "$root" "$@"
