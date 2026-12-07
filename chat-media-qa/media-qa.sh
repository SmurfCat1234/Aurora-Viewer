#!/bin/sh
set -eu
if ! command -v pwsh >/dev/null 2>&1; then
    printf '%s\n' 'Install PowerShell 7, then run this launcher again.' >&2
    exit 1
fi
script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec pwsh -NoProfile -File "$script_dir/media-qa.ps1" "$@"
