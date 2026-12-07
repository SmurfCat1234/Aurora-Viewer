#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cases=$script_dir/music-qa-cases.txt
mode=menu
selected=
repo=$PWD
viewer=
dry_run=false

fail() { printf '%s\n' "$*" >&2; return 1; }

while [ "$#" -gt 0 ]; do
    case $1 in
        -Mode|--mode|-Case|--case|-Repo|--repo|-Viewer|--viewer)
            [ "$#" -ge 2 ] || { fail "Missing value for $1"; exit 2; }
            case $1 in
                -Mode|--mode) mode=$2 ;;
                -Case|--case) selected=$2 ;;
                -Repo|--repo) repo=$2 ;;
                -Viewer|--viewer) viewer=$2 ;;
            esac
            shift ;;
        -DryRun|--dry-run) dry_run=true ;;
        *) fail "Unknown argument: $1. Use -Mode list for available cases."; exit 2 ;;
    esac
    shift
done

find_repo() (
    [ -d "$1" ] || exit 1
    cd -- "$1"
    while :; do
        [ ! -f crates/aurora-viewer/Cargo.toml ] || { pwd -P; exit 0; }
        [ "$PWD" != / ] || exit 1
        cd ..
    done
)

find_viewer() {
    for path in "$script_dir/aurora-viewer" "$script_dir/Aurora Viewer.app" \
        "$script_dir/AuroraViewer.app" \
        "$repo_path/target/debug/aurora-viewer" "$repo_path/target/ci/aurora-viewer" \
        "$repo_path/target/release/aurora-viewer" "/Applications/Aurora Viewer.app" \
        "/Applications/AuroraViewer.app" "$HOME/Applications/Aurora Viewer.app" \
        "$HOME/Applications/AuroraViewer.app"; do
        if viewer_path "$path"; then return; fi
    done
    command -v aurora-viewer
}

viewer_path() (
    path=$1
    case $path in *.app) path=$path/Contents/MacOS/aurora-viewer ;; esac
    [ -f "$path" ] && [ -x "$path" ] || exit 1
    directory=$(CDPATH='' cd -- "$(dirname -- "$path")" && pwd -P)
    printf '%s/%s\n' "$directory" "$(basename -- "$path")"
)

run_demo() (
    scenario=$1
    if [ "$scenario" = all ]; then scenario=music; else scenario=music:$scenario; fi
    export AURORA_DEMO=1 AURORA_DEMO_SOUND=1 AURORA_DEMO_CONV=aurora:im
    export AURORA_DEMO_CONV_PREVIEWS="$scenario"
    unset AURORA_CAPTURE AURORA_CAPTURE_EXIT AURORA_DEMO_PREVIEW_PLAY

    if [ -n "$viewer" ]; then
        binary=$(viewer_path "$viewer") || { fail 'Viewer executable not found or not executable.'; exit 1; }
        cd -- "${repo_path:-$(dirname -- "$binary")}" || exit 1
        set -- "$binary" --title "Music QA $case_name"
    else
        [ -n "$repo_path" ] || { fail 'Choose an Aurora checkout or pass -Viewer for the Demo.'; exit 1; }
        cd -- "$repo_path" || exit 1
        set -- cargo run --locked -p aurora-viewer -- --title "Music QA $case_name"
    fi
    printf 'Demo: %s  [%s]\n%s\n' "$case_name" "$scenario" "$hint"
    if $dry_run; then
        printf 'AURORA_DEMO_CONV_PREVIEWS=%s\n' "$scenario"
        printf '%s\n' "$*"
        return 0
    fi
    command -v "$1" >/dev/null 2>&1 || { fail 'Cargo is needed to build from source. Use -Viewer to run a prebuilt Demo.'; exit 1; }
    exec "$@"
)

run_auto() (
    [ -n "$repo_path" ] || { fail 'Automated tests need a source checkout. Pass -Repo.'; exit 1; }
    cd -- "$repo_path" || exit 1
    if ! $dry_run; then command -v cargo >/dev/null 2>&1 || { fail 'Automated tests need the source checkout and its Rust toolchain.'; exit 1; }; fi

    if [ "$1" = workspace ]; then
        printf '%s\n' 'cargo test --locked --profile ci --workspace --no-fail-fast'
        $dry_run || exec cargo test --locked --profile ci --workspace --no-fail-fast
        exit 0
    fi

    IFS=, read -r first_filter remaining_filters <<EOF
$1
EOF
    while [ -n "$first_filter" ]; do
        set -- cargo test --locked --profile ci -p aurora-viewer "$first_filter"
        case $first_filter in *::) ;; *) set -- "$@" -- --exact ;; esac
        printf '%s\n' "$*"
        if ! $dry_run; then
            logs=$(mktemp -d "${TMPDIR:-/tmp}/aurora-music-qa.XXXXXXXX") || exit 1
            trap 'rm -f "$logs/status" "$logs/output"; rmdir "$logs"' EXIT
            # POSIX sh has no pipefail. Record Cargo's status before tee consumes it.
            ( code=0; "$@" 2>&1 || code=$?; printf '%s\n' "$code" > "$logs/status" ) | tee "$logs/output"
            code=$(cat "$logs/status")
            [ "$code" -eq 0 ] || exit "$code"
            grep -Eq '^running [1-9][0-9]* tests?$' "$logs/output" ||
                { fail "No tests matched $first_filter. Check the source revision."; exit 1; }
            rm -f "$logs/status" "$logs/output"
            rmdir "$logs"
            trap - EXIT
        fi
        IFS=, read -r first_filter remaining_filters <<EOF
$remaining_filters
EOF
    done
)

run_selection() {
    if [ "$case_mode" = demo ]; then run_demo "$target"; else run_auto "$target"; fi
}

if [ "$mode" = list ]; then
    awk -F '|' '!/^#/ && NF == 4 {printf "%-4s %-20s %s\n", $1, $2, $4}' "$cases"
    exit 0
fi

repo_path=$(find_repo "$repo" || :)
if [ -z "$viewer" ] && [ "$mode" != auto ]; then
    viewer=${AURORA_QA_VIEWER:-}
    if [ -z "$viewer" ]; then viewer=$(find_viewer || :); fi
fi
if [ "$mode" = demo ] || [ "$mode" = auto ]; then
    if [ "$mode" = auto ] && [ -z "$selected" ]; then selected=all; fi
    case "$mode:$selected" in
        demo:youtube) selected=youtube-playlist ;;
        demo:suno) selected=suno-track ;;
        demo:soundcloud-set) selected=soundcloud-album ;;
    esac
    row=$(awk -F '|' -v mode="$mode" -v name="$selected" '$1 == mode && $2 == name {print; exit}' "$cases")
    [ -n "$row" ] || { fail 'Unknown case. Run -Mode list for the available cases.'; exit 2; }
    if [ "$mode" = auto ] && [ -n "$viewer" ]; then fail 'Automated tests use -Repo without -Viewer.'; exit 2; fi
    IFS='|' read -r case_mode case_name target hint <<EOF
$row
EOF
    run_selection
    exit "$?"
fi
[ "$mode" = menu ] || { fail "Unknown mode: $mode"; exit 2; }

while :; do
    printf '\nAurora Music QA\n%-28s%s\n' 'Demo in the Viewer' 'Automated Rust tests'
    awk -F '|' '
        $1 == "demo" {demo[++d] = $2}
        $1 == "auto" {auto[++a] = $2}
        END {
            for (i = 1; i <= d || i <= a; i++) {
                left = i <= d ? sprintf("%2d  %s", i, demo[i]) : ""
                right = i <= a ? sprintf("%2d  %s", d + i, auto[i]) : ""
                printf "%-28s%s\n", left, right
            }
        }
    ' "$cases"
    printf 'Choose a number, or Q to quit: '
    IFS= read -r answer || exit 0
    case $answer in q|Q|'') exit 0 ;; *[!0-9]*) printf '%s\n' 'Choose a number from the menu.'; continue ;; esac
    row=$(awk -F '|' -v wanted="$answer" '!/^#/ && NF == 4 && ++n == wanted {print; exit}' "$cases")
    [ -n "$row" ] || { printf '%s\n' 'Choose a number from the menu.'; continue; }
    IFS='|' read -r case_mode case_name target hint <<EOF
$row
EOF
    if [ -z "$repo_path" ] && { [ "$case_mode" = auto ] || [ -z "$viewer" ]; }; then
        if [ "$case_mode" = demo ]; then
            printf 'Viewer executable, .app bundle or source checkout (Enter to go back): '
        else
            printf 'Aurora source checkout (Enter to go back): '
        fi
        IFS= read -r chosen || exit 0
        [ -n "$chosen" ] || continue
        if found_repo=$(find_repo "$chosen"); then
            repo_path=$found_repo
            if [ -z "$viewer" ]; then viewer=$(find_viewer || :); fi
        elif [ "$case_mode" = demo ] && found_viewer=$(viewer_path "$chosen"); then
            viewer=$found_viewer
        else
            printf '%s\n' 'The path does not point to a usable Viewer or checkout.'
            continue
        fi
    fi
    run_selection || printf '%s\n' 'The case did not complete. See the message above.'
done
