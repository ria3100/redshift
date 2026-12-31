#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Runs every check, then builds the .app. Enters the nix devShell by itself. Failed checks and their
# output are listed at the end.
#
# Usage: scripts/check.sh [--fix] [--no-bundle]
#   --fix: format the code instead of only checking it.
#   --no-bundle: only check; do not build the .app.
set -uo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
format=(cargo fmt --all --check)
bundle=true
for arg in "$@"; do
    case "$arg" in
    --fix) format=(cargo fmt --all) ;;
    --no-bundle) bundle=false ;;
    *)
        echo "error: unknown option $arg" >&2
        exit 2
        ;;
    esac
done

if [[ -z "${IN_NIX_SHELL:-}" ]]; then
    exec nix develop "$root" -c "$root/scripts/check.sh" "$@"
fi
cd "$root" || exit 2

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
failed=()

# run <name> <command...>: runs one check, keeping its output and result.
run() {
    local name="$1"
    shift
    "$@" >"$logs/$name.log" 2>&1
    echo $? >"$logs/$name.status"
}

# finish <name...>: waits for the checks that are running and notes their results.
finish() {
    wait
    local name
    for name in "$@"; do
        [[ "$(cat "$logs/$name.status" 2>/dev/null)" == 0 ]] || failed+=("$name")
    done
}

# The host runs without a screen, so neither AppKit nor the app may get into it.
host_alone() {
    local crates
    crates="$(cargo tree --locked -e normal -p redshift-host --prefix none --format '{p}')" || return
    if grep -E '^(redshift-shell-|objc2-(app-kit|user-notifications) )' <<<"$crates"; then
        echo "error: crates/host relies on these; it must not" >&2
        return 1
    fi
}

run format "${format[@]}"
run licenses scripts/licenses.sh --check
run symbols scripts/symbols.sh --check
run host-alone host_alone
# Clippy has a target folder of its own, so the two do not wait for each other.
run tests cargo test -q --workspace &
run clippy env CARGO_TARGET_DIR=target/clippy cargo clippy -q --workspace --all-targets --message-format=short -- -D warnings &
finish format licenses symbols host-alone tests clippy

if $bundle && ((${#failed[@]} == 0)); then
    run bundle scripts/bundle.sh
    finish bundle
fi

for name in ${failed[@]+"${failed[@]}"}; do
    printf '\n==> %s failed\n' "$name"
    cat "$logs/$name.log"
done
if ((${#failed[@]} > 0)); then
    printf '\nFAILED: %s\n' "${failed[*]}"
    exit 1
fi
echo "OK"
if $bundle; then
    tail -n 1 "$logs/bundle.log"
fi
