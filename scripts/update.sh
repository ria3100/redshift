#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Puts the last commit of the local `main` into /Applications/Redshift.app: builds it apart from the
# working tree, quits Redshift, swaps the app and opens it. Redshift asks first if agents are working.
# The app there was before is kept, the last one only.
#
# Usage: scripts/update.sh [--restore]
#   --restore: swaps the app with the one kept, without building. Doing it again undoes it.
#
# From the moment Redshift is asked to quit, the update goes on even if what started it ends, such as
# an agent in Redshift.
#
# If Redshift allows connections from other machines and has no window, this waits until the work is
# done and nothing runs in its terminals, for as long as that takes, and says how to give up or not to
# wait. Started by such an agent or in such a terminal itself, it goes on in the background then.
#
# REDSHIFT_UPDATE_TEST=<folder> tries it with a test build (<ID>.test), and with the app, the one kept
# and the data in that folder. Other test builds that run are left alone. REDSHIFT_UPDATE_MARK_SECONDS
# is how often a trial renews its mark.
set -euo pipefail

# Build output beyond this is deleted, the largest part first.
LIMIT_MB=3072
# For the user to answer whether agents may be stopped.
QUIT_SECONDS=180
# For the app to quit once its question is gone.
ANSWERED_SECONDS=5
LAUNCH_SECONDS=20
# For a host of the new app to end its work, before the app from before is put back.
HOST_SECONDS=20
# macOS refuses to open the app for as long as it lists the one that has ended, half a minute and more.
REFUSED_SECONDS=90
# It has to run this long to count as opened.
STEADY_SECONDS=3
# How often the mark of the update is renewed, which counts for ten minutes (crates/protocol/src/marks/update.rs).
MARK_SECONDS=60
KEPT_LOGS=5

root="$(cd "$(dirname "$0")/.." && pwd -P)"
self="$root/scripts/update.sh"
place="$root/target/update"
source="$place/source"
bundle_id="io.github.ria3100.redshift"
name="Redshift"
installed="/Applications/Redshift.app"
data="$HOME/Library/Application Support/redshift"
# Not named .app, so that macOS does not take it for a second Redshift.
kept="$place/Redshift.previous"
bundle_args=(--release)
open_args=()
if [[ -n "${REDSHIFT_UPDATE_TEST:-}" ]]; then
    mkdir -p "$REDSHIFT_UPDATE_TEST/Applications"
    trial="$(cd "$REDSHIFT_UPDATE_TEST" && pwd -P)"
    bundle_id="$bundle_id.test"
    name="Redshift Test"
    installed="$trial/Applications/Redshift.app"
    kept="$trial/Redshift.previous"
    bundle_args+=(--test)
    data="$trial/data"
    MARK_SECONDS="${REDSHIFT_UPDATE_MARK_SECONDS:-$MARK_SECONDS}"
    open_args=(-g --env "REDSHIFT_DATA=$data")
    [[ -z "${REDSHIFT_DEBUG_REGISTRATION:-}" ]] ||
        open_args+=(--env "REDSHIFT_DEBUG_REGISTRATION=$REDSHIFT_DEBUG_REGISTRATION")
fi
# Where the app was run from before it was installed.
developed="$root/target/debug/$name.app"
# Beside the app, so that a rename is enough to swap them.
incoming="$(dirname "$installed")/.Redshift.incoming"
outgoing="$(dirname "$installed")/.Redshift.outgoing"

say() { printf '%s\n' "$*"; }
fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

code_of() { codesign -dvvv "$1" 2>&1 | sed -n 's/^CDHash=//p'; }
id_of() { plutil -extract CFBundleIdentifier raw -o - "$1/Contents/Info.plist" 2>/dev/null || true; }

# check_ours <path>: stops unless there is nothing, or a Redshift.
check_ours() {
    [[ -e "$1" || -L "$1" ]] || return 0
    [[ ! -L "$1" && "$(id_of "$1")" == "$bundle_id" ]] || fail "$1 is not $name ($bundle_id); nothing was changed."
}

# The process ID and the path of each running Redshift; in a trial, only of its own app. macOS lists an
# app for up to half a minute after it has ended, and may not know its path any more.
running() {
    local pid path
    while IFS=$'\t' read -r pid path; do
        [[ -n "$pid" ]] && is_running "$pid" || continue
        [[ -z "${REDSHIFT_UPDATE_TEST:-}" || "$path" == "$installed" ]] || continue
        printf '%s\t%s\n' "$pid" "$path"
    done < <(listed)
}

listed() {
    osascript -l JavaScript - "$bundle_id" <<'JS'
ObjC.import("AppKit");
function run([id]) {
    return $.NSRunningApplication.runningApplicationsWithBundleIdentifier(id).js
        .map((app) => `${app.processIdentifier}\t${app.bundleURL.path?.js ?? ""}`).join("\n");
}
JS
}

ask_to_quit() {
    osascript -l JavaScript - "$1" >/dev/null <<'JS'
ObjC.import("AppKit");
function run([pid]) { $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(pid)).terminate; }
JS
}

# The numbers of the windows of the process <pid>; those of <all|shown>.
windows() {
    osascript -l JavaScript - "$1" "$2" <<'JS'
ObjC.import("AppKit");
ObjC.import("CoreGraphics");
function run([pid, which]) {
    return ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionAll, 0)))
        .filter((window) => window.kCGWindowOwnerPID === Number(pid) && (which === "all" || window.kCGWindowIsOnscreen))
        .map((window) => window.kCGWindowNumber).join("\n");
}
JS
}

is_running() { kill -0 "$1" 2>/dev/null; }

# The process IDs of the hosts of the app, which do its work and may outlive it.
hosts() {
    ps -axww -o pid=,command= | awk -v host="$installed/Contents/MacOS/redshift --host" '
        { pid = $1; sub(/^ *[0-9]+ /, "") } index($0 " ", host " ") == 1 { print pid }'
}

# Whether the host goes on without a window, and macOS starts it again.
is_shared() { [[ -e "$data/host.keeper" ]]; }

# check_trial <app>: a release build of a trial would register itself with macOS, once the data says so.
check_trial() {
    [[ -n "${REDSHIFT_UPDATE_TEST:-}" ]] && is_shared || return 0
    grep -q -a REDSHIFT_DEBUG_REGISTRATION "$1/Contents/MacOS/redshift" 2>/dev/null ||
        fail "$data/host.keeper is there, so $1, which is no debug build, would register itself with macOS. Nothing was changed; try it with --restore and two debug builds."
}

# While the mark is there, no host is started for the user, and one that is asked to end waits for its
# agents and the programs in its terminals. A host of the new app takes it away.
begin_mark() {
    : >"$data/host.update"
    [[ -z "$marker" ]] || return 0
    # Not longer than this update, however that ends.
    while sleep "$MARK_SECONDS" && kill -0 "$$" 2>/dev/null; do touch -c "$data/host.update"; done 2>/dev/null &
    marker=$!
    # Else bash tells when it is killed.
    disown "$marker"
}

end_mark() {
    [[ -n "$marker" ]] || return 0
    # It ignores what this ignored when it began.
    pkill -KILL -P "$marker" 2>/dev/null || true
    kill -KILL "$marker" 2>/dev/null || true
    marker=""
    rm -f "$data/host.update"
}

# told <text>: what the host waits for, from the text of its file: a number, and a line for each terminal
# with the names of what runs there. Nothing if it waits for nothing.
told() {
    local count names text=""
    count="$(sed -n 1p <<<"$1")"
    names="$(sed 1d <<<"$1" | awk 'NF { all = all (all == "" ? "" : ", ") $0 } END { print all }')"
    # A name is any text, so only what is a number is compared as one.
    [[ "$count" =~ ^[0-9]+$ ]] || return 0
    [[ "$count" == 0 ]] || text="what is still at work: $count"
    [[ -z "$names" ]] || text+="${text:+; }programs in the terminal: $names"
    printf '%s' "$text"
}

# Ends the shared host that works without a window, once its agents and the programs in its terminals
# are done.
end_shared_host() {
    local host waits text last="" is_told=false end=$((SECONDS + QUIT_SECONDS)) window
    host="$(cat "$data/host.lock" 2>/dev/null || true)"
    # From before hosts wrote this.
    [[ -n "$host" ]] || return 0
    if [[ "$(hosts)" != "$host" ]]; then
        [[ "$(ps -ww -o command= -p "$host" 2>/dev/null)" != *"/MacOS/redshift --host"* ]] ||
            fail "another copy of $name works with the same data (process $host); the app was not replaced. Quit it first."
        return 0
    fi
    trap 'say "Stopped waiting; the app was not replaced."; exit 130' TERM INT HUP
    kill -TERM "$host" 2>/dev/null || true
    while is_running "$host"; do
        waits="$(cat "$data/host.waits" 2>/dev/null || true)"
        if [[ -n "$waits" && "$waits" != "$last" ]]; then
            text="$(told "$waits")"
            if [[ -n "$text" ]]; then
                say "Waiting for $text"
                if ! $is_told; then
                    is_told=true
                    say "To give up the update:         kill $$"
                    say "To stop them and update now:   kill $host"
                    # An agent or a terminal that waits for this would be waited for.
                    [[ -z "${REDSHIFT_HOST:-}" ]] || : >"$result.apart"
                fi
            fi
            last="$waits"
        fi
        window="$(running)"
        if [[ "$waits" == 0 && "$window" == *$'\t'"$installed" ]]; then
            quit "${window%%$'\t'*}" "$installed"
        fi
        [[ -n "$last" ]] || ((SECONDS < end)) || fail "$name does not end; the app was not replaced."
        sleep 1
    done
    trap '' TERM INT HUP
}

# Only for hosts that this update has started.
end_hosts() {
    local end=$((SECONDS + HOST_SECONDS)) pid
    for pid in $(hosts); do kill -TERM "$pid" 2>/dev/null || true; done
    while [[ -n "$(hosts)" ]]; do
        if ((SECONDS >= end)); then
            for pid in $(hosts); do kill -KILL "$pid" 2>/dev/null || true; done
        fi
        sleep 0.3
    done
}

# quit <pid> <path>: ends the app the way the user does; stops if it stays.
quit() {
    local pid="$1" before question="" answered=0 end
    before="$(windows "$pid" all)"
    say "Quitting ${name}…"
    ask_to_quit "$pid"
    end=$((SECONDS + QUIT_SECONDS))
    while is_running "$pid"; do
        if [[ -z "$question" ]]; then
            # A window that was not there is its question.
            question="$(windows "$pid" shown | grep -vxF -e "$before" | head -n 1 || true)"
            if [[ -n "$question" ]]; then
                say "$name asks whether to stop the work that goes on. Waiting for the answer (${QUIT_SECONDS} s)…"
                open "$2"
            fi
        elif windows "$pid" all | grep -qxF "$question"; then
            answered=0
        else
            ((answered)) || answered=$SECONDS
            ((SECONDS - answered < ANSWERED_SECONDS)) || fail "$name did not quit yet. If you chose “Quit When Done”, run this again after it has quit. The app was not replaced."
        fi
        ((SECONDS < end)) || fail "$name did not quit within ${QUIT_SECONDS} s; the app was not replaced, and will not be if it quits later."
        sleep 0.3
    done
}

# launch <app>: opens it and waits until it runs steadily.
launch() {
    local pid="" since=0 start=$SECONDS end=$((SECONDS + LAUNCH_SECONDS)) ended error accepted=false waiting=false
    # Those that macOS still lists, so that a new one that ends at once is told from them.
    ended="$(listed | cut -f 1 | paste -sd ' ' -)"
    while ((SECONDS < end)); do
        if [[ -z "$pid" ]]; then
            if error="$(open ${open_args[@]+"${open_args[@]}"} "$1" 2>&1)"; then
                [[ -z "$error" ]] || say "$error"
                accepted=true
            elif [[ "$error" == *"error -600"* ]]; then
                # Refused after it was opened: it is this one that has ended.
                ! $accepted || return 1
                ((SECONDS - start < REFUSED_SECONDS)) || return 1
                $waiting || say "macOS still lists the $name that has ended. Waiting to open $1 (up to ${REFUSED_SECONDS} s)…"
                waiting=true
                end=$((SECONDS + LAUNCH_SECONDS))
            else
                say "$error"
            fi
            sleep 1
            pid="$(listed | awk -F '\t' -v app="$1" -v ended="$ended" '
                BEGIN { split(ended, pids, " "); for (i in pids) old[pids[i]] }
                $2 == app && !($1 in old) { print $1; exit }')"
            since=$SECONDS
        elif ! is_running "$pid"; then
            return 1
        elif ((SECONDS - since >= STEADY_SECONDS)); then
            return 0
        fi
        sleep 0.3
    done
    return 1
}

# An update that was cut off between its two renames left no app.
recover() {
    if [[ -d "$outgoing" && ! -e "$installed" ]]; then
        mv "$outgoing" "$installed"
        say "Put back the app that an earlier update had left aside."
    elif [[ -d "$outgoing" ]]; then
        rm -rf "$kept"
        mv "$outgoing" "$kept"
    fi
    rm -rf "$incoming"
}

build() {
    say "Building $(git -C "$root" log -1 --format='%h %s' refs/heads/main)…"
    [[ -d "$source/.git" ]] || git clone -q --no-checkout "$root" "$source"
    git -C "$source" fetch -q "$root" refs/heads/main
    # Leaves files that did not change as they are, so that only what did is built.
    git -C "$source" -c core.hooksPath=/dev/null checkout -q --force --detach FETCH_HEAD
    git -C "$source" clean -qfdx -e /target
    "$source/scripts/bundle.sh" "${bundle_args[@]}"
}

# Swaps in what is at `incoming`. The app that was there ends up at `outgoing`.
swap() {
    if [[ -e "$installed" ]]; then
        mv "$installed" "$outgoing" || return 1
    fi
    mv "$incoming" "$installed" && return 0
    put_back
    return 1
}

put_back() {
    if [[ -e "$outgoing" ]]; then
        rm -rf "$installed"
        mv "$outgoing" "$installed"
    fi
}

# Fails while a build or a check of this repository runs.
is_quiet() {
    local pids
    pids="$({ pgrep -x cargo; pgrep -f 'scripts/(check|bundle)\.sh'; } | paste -sd , -)"
    [[ -n "$pids" ]] || return 0
    ! lsof -a -d cwd -p "$pids" -Fn 2>/dev/null | sed -n 's/^n//p' | awk -v root="$root/" \
        'index($0 "/", root) == 1 { found = 1 } END { exit !found }'
}

# empty <folder>: deletes the build output in it but the apps, holding cargo's own lock.
empty() {
    [[ -f "$1/.cargo-lock" ]] || return 0
    # shellcheck disable=SC2016
    lockf -k -s -t 0 "$1/.cargo-lock" /bin/bash -c \
        'find "$1" -mindepth 1 -maxdepth 1 ! -name "*.app" ! -name ".cargo*lock" -exec rm -rf {} +' _ "$1"
}

size_mb() { du -sk "$1" 2>/dev/null | awk '{ print int($1 / 1024) }'; }

clean() {
    local total size folder
    total="$(size_mb "$root/target")"
    ((total > LIMIT_MB)) || return 0
    if [[ -L "$root/target" ]]; then
        return 0
    fi
    while read -r size folder; do
        ((total > LIMIT_MB)) || break
        if ! is_quiet || ! empty "$folder"; then
            say "Build output takes $total MB. It was not deleted, since something is being built; the next update tries again."
            return 0
        fi
        say "Deleted build output in $folder ($size MB)."
        total="$(size_mb "$root/target")"
    done < <(for folder in "$root"/target/{debug,release,clippy/debug} "$source"/target/{debug,release}; do
        [[ ! -d "$folder" ]] || echo "$(size_mb "$folder") $folder"
    done | sort -rn)
}

# work <new|restore> <pid of the caller>
work() {
    local what="$1" caller="$2" fresh="" old="" apps pid="" path=""
    mkdir -p "$place"
    recover
    check_ours "$installed"
    check_ours "$kept"
    [[ -w "$(dirname "$installed")" ]] || fail "$(dirname "$installed") cannot be written to."

    if [[ "$what" == restore ]]; then
        [[ -d "$kept" ]] || fail "there is no earlier app at $kept."
        check_trial "$kept"
        fresh="$kept"
    else
        build
        fresh="$source/target/release/$name.app"
    fi
    [[ "$(id_of "$fresh")" == "$bundle_id" ]] || fail "$fresh is not $name ($bundle_id)."
    ditto "$fresh" "$incoming"
    codesign --verify --strict "$incoming" || fail "the signature of the new app is not valid."

    if [[ -d "$installed" && "$(code_of "$installed")" == "$(code_of "$incoming")" ]]; then
        [[ "$(running)" == *$'\t'"$installed" ]] || say "It is not running: open $installed"
        say "Done: $installed is this version already. Nothing was changed."
        return
    fi

    apps="$(running)"
    [[ "$(grep -c . <<<"$apps" || true)" -le 1 ]] || fail "more than one $name is running; quit all but one:
$apps"
    if [[ -n "$apps" ]]; then
        IFS=$'\t' read -r pid path <<<"$apps"
        # It uses the same data, so the two must not run at once.
        [[ "$path" == "$installed" ]] || fail "$name is running from $path; quit it first."
    fi
    # Building takes a while, so look again.
    check_ours "$installed"
    is_running "$caller" || fail "what started the update has ended; the app was not replaced."
    trap '' TERM INT HUP
    ! is_shared || begin_mark
    [[ -z "$pid" ]] || quit "$pid" "$installed"
    ! is_shared || end_shared_host
    # Without its app, an agent still works there.
    [[ -z "$(hosts)" ]] || fail "$name is still at work without its window; the app was not replaced. Open $installed, quit it, and update again."

    say "Replacing ${installed}…"
    if ! swap; then
        [[ -z "$pid" ]] || launch "$installed" || true
        fail "the app could not be replaced; the one from before is in its place."
    fi
    if ! launch "$installed"; then
        [[ -z "$(running)" ]] || fail "$installed was replaced and is running, but not steadily. The one from before is at $outgoing until the next update."
        if [[ -e "$outgoing" ]]; then
            say "The new app did not start. Putting back the one from before…"
            # Its host took the mark away, and would be stopped for good without.
            [[ -z "$marker" ]] || begin_mark
            end_hosts
            put_back
        else
            end_hosts
            rm -rf "$installed"
        fi
        [[ -z "$pid" ]] || launch "$installed" ||
            fail "the new app did not start; the one from before is in its place, but did not open either. Open it by hand: $installed"
        fail "the new app did not start; the one from before is in its place."
    fi

    old="$outgoing"
    if [[ ! -e "$old" && ! -e "$kept" && "$(id_of "$developed")" == "$bundle_id" ]]; then
        old="$developed"
    fi
    if [[ -e "$old" ]]; then
        rm -rf "$kept"
        mv "$old" "$kept"
    fi
    clean || true
    say "Done: $installed is running."
    [[ ! -d "$kept" ]] || say "The one from before is at $kept. To go back to it: scripts/update.sh --restore"
}

# Prints what was added to the log since the last time.
follow() {
    local line
    while IFS= read -r line <&3; do printf '%s\n' "$line"; done
    printf '%s' "$line"
}

main() {
    if [[ "${1:-}" == --work ]]; then
        shift
        # The lock is held by lockf, which runs this.
        marker=""
        result="$3"
        trap 'status=$?; rm -rf "$incoming"; end_mark; rm -f "$result.apart"; echo "$status" >"$result"' EXIT
        trap 'say "Stopped; the app was not replaced."; exit 130' TERM INT HUP
        work "$1" "$2"
        return
    fi

    local what=new
    case "${1:-}" in
    "") ;;
    --restore) what=restore ;;
    *) fail "unknown option $1" ;;
    esac
    (($# <= 1)) || fail "too many arguments"
    [[ "$what" == restore ]] || check_trial "the app that would be built"

    # The build takes the toolchain of what it builds, and its own folders.
    unset IN_NIX_SHELL CARGO_TARGET_DIR GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
    mkdir -p "$place/logs"
    local log worker result old stopped=false
    log="$place/logs/$(date +%Y%m%d-%H%M%S)-$$.log"
    result="${log%.log}.status"
    : >"$log"
    say "Log: $log"
    # A session of its own, so that it outlives the terminal or the agent it was started from.
    worker="$(perl -MPOSIX -e '
        my $log = shift;
        my $pid = fork // die "fork: $!";
        if ($pid) { print $pid; exit }
        setsid;
        open STDIN, "<", "/dev/null";
        open STDOUT, ">>", $log;
        open STDERR, ">&", \*STDOUT;
        exec @ARGV or die "exec: $!"' "$log" \
        lockf -k -s -t 0 "$place/lock" "$BASH" "$self" --work "$what" "$$" "$result")"
    trap 'stopped=true; kill -TERM -- "-$worker" 2>/dev/null || true' INT TERM HUP
    exec 3<"$log"
    while is_running "$worker"; do
        follow
        if [[ -f "$result.apart" ]]; then
            rm -f "$result.apart"
            say "The update goes on in the background once this agent or terminal is done too. What comes of it: $log"
            exit 0
        fi
        sleep 0.3
    done
    if $stopped; then
        # lockf ends before what it runs, which says so and tidies up.
        for _ in {1..30}; do [[ -f "$result" ]] || sleep 0.1; done
    fi
    follow
    # Without a result, lockf did not get to run it.
    [[ -f "$result" ]] || fail "another update is running."
    local status
    status="$(cat "$result")"
    rm -f "$result"
    # Of runs whose caller ended first.
    find "$place/logs" -name '*.status' -mtime +1 -delete
    # shellcheck disable=SC2012
    /bin/ls -t "$place/logs"/*.log | tail -n "+$((KEPT_LOGS + 1))" | while read -r old; do rm -f "$old"; done
    exit "$status"
}

main "$@"
exit
