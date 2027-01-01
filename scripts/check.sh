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

# What each crate may rely on; one that is not here is an error.
may_rely_on() {
    case "$1" in
    os | shape) echo "" ;;
    vt) echo "shape" ;;
    core | git | i18n) echo "os" ;;
    agent) echo "core" ;;
    protocol) echo "core os shape vt" ;;
    host) echo "agent core git i18n os protocol vt" ;;
    host-only) echo "host" ;;
    screen) echo "core i18n os protocol vt" ;;
    shell-macos) echo "host i18n os protocol screen vt" ;;
    *) return 1 ;;
    esac
}

# What only its tests may rely on besides.
tests_may_rely_on() {
    case "$1" in
    # One compares how the host and the screen read Markdown.
    shell-macos) echo "core" ;;
    esac
}

# The lines of Rust files, without their tests (at the end of a file), that match.
in_code() {
    local pattern="$1"
    shift
    find "$@" -name '*.rs' ! -name tests.rs -exec awk -v pattern="$pattern" '
        FNR == 1 { tests = 0 }
        /^(pub\([a-z]+\) )?mod tests/ { tests = 1 }
        !tests && $0 ~ pattern { print FILENAME ":" FNR ": " $0 }' {} +
}

boundaries() {
    local crate crates allowed edges name found=0
    for crate in crates/*/; do
        crate="$(basename "$crate")"
        if ! allowed="$(may_rely_on "$crate")"; then
            echo "error: say in scripts/check.sh what crates/$crate may rely on" >&2
            found=1
            continue
        fi
        for edges in normal,build dev; do
            [[ "$edges" == dev ]] && allowed="$allowed $(tests_may_rely_on "$crate")"
            crates="$(cargo tree --locked -e "$edges" --depth 1 -p "redshift-$crate" --prefix none --format '{p}')" || return
            for name in $(sed -n 's/^redshift-\([a-z0-9-]*\) .*/\1/p' <<<"$crates" | sort -u); do
                if [[ "$name" != "$crate" && " $allowed " != *" $name "* ]]; then
                    echo "error: crates/$crate relies on crates/$name; it must not ($edges)" >&2
                    found=1
                fi
            done
        done
        [[ "$crate" == shell-macos ]] && continue
        crates="$(cargo tree --locked -e normal -p "redshift-$crate" --prefix none --format '{p}')" || return
        if grep -E '^objc2-(app-kit|user-notifications) ' <<<"$crates"; then
            echo "error: crates/$crate relies on these; it must not" >&2
            found=1
        fi
        [[ "$crate" == os ]] && continue
        crates="$(cargo tree --locked -e normal --depth 1 -p "redshift-$crate" --prefix none --format '{p}')" || return
        # `line.rs` of the host waits for two sides at once with `poll`.
        [[ "$crate" == host ]] && crates="$(grep -v '^libc ' <<<"$crates")"
        if grep -E '^(libc|block2|objc2[a-z0-9-]*) ' <<<"$crates"; then
            echo "error: crates/$crate relies on these; it has to go through crates/os" >&2
            found=1
        fi
        if in_code 'std::os::|libc::|unsafe extern "C" [{]' "crates/$crate/src" |
            grep -vE '^crates/(host/src/line\.rs|vt/src/sys)'; then
            echo "error: these ask macOS directly; they have to go through crates/os" >&2
            found=1
        fi
    done
    if grep -rn 'target_os' crates --include='*.rs' --include=Cargo.toml | grep -v '^crates/os/'; then
        echo "error: only crates/os may ask which system it is; say there what differs" >&2
        found=1
    fi
    if in_code 'redshift_host' crates/shell-macos/src | grep -v '^crates/shell-macos/src/main\.rs:'; then
        echo "error: only main.rs may use crates/host; a screen talks to it through crates/protocol" >&2
        found=1
    fi
    # Rules that a screen needs too: which texts are the same, which addresses can be opened,
    # which characters would not show, what can be noted, and how sessions are ordered.
    if in_code 'redshift_core' crates/screen/src |
        sed -E 's/redshift_core::(address|fold|log|sidebar|text::visible)([^a-z_]|$)//g' | grep redshift_core; then
        echo "error: these are not among the parts of crates/core that a screen may use" >&2
        found=1
    fi
    if in_code '(Instant|SystemTime)::now|redshift_os::|redshift_protocol::(marks|reach)|Link(<|::)|thread_local!|std::(fs|process|thread)' \
        crates/screen/src | grep -v '^crates/screen/src/\(lib\|wire\|wire/machines\)\.rs:'; then
        echo "error: these do something or read the clock; in crates/screen only wire.rs and wire/machines.rs may" >&2
        found=1
    fi
    if in_code 'UnixListener' crates/protocol/src | grep .; then
        echo "error: who is let in is decided in crates/host" >&2
        found=1
    fi
    return "$found"
}

# Whether the host can be built without anything that draws. A dependency tree does not show what code
# links by itself.
host_only() {
    local libraries
    libraries="$(otool -L target/debug/redshift-host)" || return
    if grep -E 'AppKit|SwiftUI|UserNotifications|Sparkle|libswift' <<<"$libraries"; then
        echo "error: the host without the app loads these; it must not" >&2
        return 1
    fi
}

run format "${format[@]}"
run licenses scripts/licenses.sh --check
run symbols scripts/symbols.sh --check
run boundaries boundaries
# Clippy has a target folder of its own, so the two do not wait for each other.
run tests cargo test -q --workspace &
run clippy env CARGO_TARGET_DIR=target/clippy cargo clippy -q --workspace --all-targets --message-format=short -- -D warnings &
finish format licenses symbols boundaries tests clippy
# The tests build it.
run host-only host_only
finish host-only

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
