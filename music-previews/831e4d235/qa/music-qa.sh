#!/bin/sh
set -eu
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
exec pwsh -NoProfile -File "$script_dir/music-qa.ps1" -Mode menu "$@"
