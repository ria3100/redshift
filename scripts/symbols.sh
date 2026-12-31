#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Makes crates/shell-macos/Symbols.ttf, the font with the symbols that the terminal shows, from the one
# of Nerd Fonts that flake.nix fetches. scripts/symbols/ says what is left out, and why.
# licenses/Symbols.txt is from the same version, and says how many symbols there are.
#
# Usage: scripts/symbols.sh [--check]
#   --check: only fail if the font is not the one that was made, or was made from something else.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

font="crates/shell-macos/Symbols.ttf"
sums="scripts/symbols/SHA256SUMS"

if [[ "${1:-}" == --check ]]; then
    if ! shasum -a 256 --check --quiet "$sums"; then
        echo "error: $font is out of date; run scripts/symbols.sh and commit what it writes" >&2
        exit 1
    fi
    exit
elif (($# > 0)); then
    echo "error: unknown option $1" >&2
    exit 1
fi

if [[ -z "${SYMBOLS_NERD_FONT:-}" ]]; then
    exec nix develop "$root#symbols" -c "$root/scripts/symbols.sh"
fi
python3 -I scripts/symbols/make.py "$SYMBOLS_NERD_FONT" "$font"
shasum -a 256 "$font" scripts/symbols/{make.py,left-out.txt,stand-ins.txt} >"$sums"
cat "$sums"
