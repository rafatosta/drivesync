#!/bin/sh
# Regenerate native screenshots with isolated fictional data.
set -eu
project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
if [ "$#" -eq 0 ]; then
    python3 "$project_dir/scripts/capture-screenshots.py" --language en_US
    exec python3 "$project_dir/scripts/capture-screenshots.py" --language pt_BR
fi
exec python3 "$project_dir/scripts/capture-screenshots.py" "$@"
