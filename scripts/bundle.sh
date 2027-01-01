#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Builds Redshift into target/<profile>/Redshift.app (a test build into Redshift Test.app).
#
# Usage: scripts/bundle.sh [--release] [--test] [--build-number <number>]
#   --build-number: CFBundleVersion, for a release (scripts/release.sh). The version without it.
#   --test: a test build, with the bundle ID <ID>.test. It always runs with a temporary profile, so it
#           keeps apart from the installed app's data.
# Run: open target/debug/Redshift.app
#      (run Contents/MacOS/redshift in it directly to see logs)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${IN_NIX_SHELL:-}" ]]; then
    exec nix develop "$root" -c "$root/scripts/bundle.sh" "$@"
fi

# macOS keys data and permissions to it, so it must not change after release.
BUNDLE_ID="io.github.ria3100.redshift"

name="Redshift"
profile="debug"
cargo_args=()
build_number=""
unset REDSHIFT_BUNDLE_ID
while (($# > 0)); do
    case "$1" in
    --release)
        profile="release"
        cargo_args+=(--release)
        ;;
    --test)
        BUNDLE_ID="$BUNDLE_ID.test"
        name="Redshift Test"
        export REDSHIFT_BUNDLE_ID="$BUNDLE_ID"
        ;;
    --build-number)
        build_number="${2:?--build-number needs a number}"
        shift
        ;;
    *)
        echo "error: unknown option $1" >&2
        exit 1
        ;;
    esac
    shift
done

# only_redshift <folder>: stops if a build before left another program there, which would be signed too.
only_redshift() {
    local others
    others="$(ls -A "$1" | grep -vx redshift || true)"
    if [[ -n "$others" ]]; then
        echo "error: only redshift may be in $1:" >&2
        echo "$others" >&2
        exit 1
    fi
}

cd "$root"
scripts/licenses.sh --check

if [[ "$profile" == release ]]; then
    # Panics name the source file they come from: without the folders of the Mac that built it.
    # Of prefixes that match, the last one counts.
    sysroot="$(rustc --print sysroot)"
    remaps=(
        "$HOME=/home"
        "${CARGO_HOME:-$HOME/.cargo}/registry/src=/cargo"
        "$sysroot=/rust"
        "$root=/redshift"
    )
    printf -v CARGO_ENCODED_RUSTFLAGS -- '--remap-path-prefix=%s\x1f' "${remaps[@]}"
    export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS%$'\x1f'}"
fi
cargo build -q -p redshift-shell-macos ${cargo_args[@]+"${cargo_args[@]}"}
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"

app="$root/target/$profile/$name.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
# Delete before copying: rewriting a signed file in place gets the app killed at launch.
rm -f "$contents/MacOS/redshift"
cp "$root/target/$profile/redshift" "$contents/MacOS/redshift"
only_redshift "$contents/MacOS"

# The Nix toolchain links its own copy of Apple's libiconv (same exports and compatibility version as the
# OS's); point the executable at the OS's. Stop if anything else outside the OS is loaded.
binary="$contents/MacOS/redshift"
while read -r dylib; do
    if [[ "$dylib" == /nix/store/*-libiconv-*/lib/libiconv.2.dylib ]]; then
        install_name_tool -change "$dylib" /usr/lib/libiconv.2.dylib "$binary" 2>&1 |
            { grep -v 'invalidate the code signature' >&2 || true; }
    fi
done < <(otool -L "$binary" | tail -n +2 | awk '{print $1}')
outside="$(otool -L "$binary" | tail -n +2 | awk '{print $1}' | grep -v -E '^(/usr/lib/|/System/)' || true)"
if [[ -n "$outside" ]]; then
    echo "error: redshift loads outside /usr/lib and /System:" >&2
    echo "$outside" >&2
    exit 1
fi

# Only a debug build may take an app of this Mac for one of another (`socket::AS_FAR`), or register its
# keeper without the user's settings (`registration::ARGUMENT`) or pretend to, or let this Mac connect to
# itself (`remote_login::OWN_MAC`), or run another program for `ssh` (`ssh::OTHER_SSH`). So a release has
# nothing that is named like what is for debugging.
if [[ "$profile" == release ]] &&
    known="$(LC_ALL=C grep -a -o -E -e '--as-far|--registration|REDSHIFT_DEBUG_[A-Z_]+' "$binary" | sort -u)"; then
    printf 'error: a release must not know %s\n' $known >&2
    exit 1
fi

plist="$contents/Info.plist"
cp "$root/crates/shell-macos/Info.plist" "$plist"
set_key() { plutil -replace "$1" -string "$2" "$plist"; }
set_key CFBundleIdentifier "$BUNDLE_ID"
set_key CFBundleExecutable redshift
set_key CFBundleDisplayName "$name"
set_key CFBundlePackageType APPL
set_key CFBundleShortVersionString "$version"
set_key CFBundleVersion "${build_number:-$version}"
set_key CFBundleDevelopmentRegion en
set_key LSMinimumSystemVersion 26.0
set_key NSPrincipalClass NSApplication
set_key CFBundleIconFile AppIcon
set_key CFBundleIconName AppIcon
plutil -replace NSHighResolutionCapable -bool true "$plist"
plutil -lint -s "$plist"

# Does nothing until the app registers it (`registration.rs`).
agents="$contents/Library/LaunchAgents"
rm -rf "$agents"
mkdir -p "$agents"
cp "$root/crates/shell-macos/Keeper.plist" "$agents/$BUNDLE_ID.keeper.plist"
plutil -replace Label -string "$BUNDLE_ID.keeper" "$agents/$BUNDLE_ID.keeper.plist"
plutil -lint -s "$agents/$BUNDLE_ID.keeper.plist"

# One .lproj per UI language, so macOS knows the app's localizations (the UI language follows them).
rm -rf "$contents/Resources"/*.lproj
for dir in "$root"/crates/shell-macos/locales/*/; do
    strings="$contents/Resources/$(basename "$dir").lproj"
    mkdir -p "$strings"
    cp "$dir/InfoPlist.strings" "$strings/"
done

# The icon, an Icon Composer document, takes a while to compile, so only when it changed.
icon="$root/crates/shell-macos/AppIcon.icon"
icon_out="$root/target/app-icon"
icon_args=(--platform macosx --minimum-deployment-target 26.0 --app-icon AppIcon
    --output-format human-readable-text --errors --warnings)
icon_hash="$({
    echo "${icon_args[*]}"
    cat "$icon/icon.json" "$icon"/Assets/*
} | shasum -a 256 | cut -d ' ' -f 1)"
if [[ "$(cat "$icon_out/hash" 2>/dev/null)" != "$icon_hash" ]]; then
    rm -rf "$icon_out"
    mkdir -p "$icon_out"
    # The nix shell points these at its own SDK, which has no actool. It can fail with status 0.
    if ! env -u SDKROOT -u DEVELOPER_DIR /usr/bin/xcrun actool "$icon" --compile "$icon_out" \
        --output-partial-info-plist "$icon_out/partial.plist" "${icon_args[@]}" >"$icon_out/log" 2>&1 ||
        [[ ! -s "$icon_out/Assets.car" || ! -s "$icon_out/AppIcon.icns" ]]; then
        cat "$icon_out/log" >&2
        echo "error: the icon could not be compiled (Xcode is required)" >&2
        exit 1
    fi
    echo "$icon_hash" >"$icon_out/hash"
fi
cp "$icon_out/Assets.car" "$icon_out/AppIcon.icns" "$contents/Resources/"

# Not registered with macOS: only the terminal takes it, by its file (`ShellLook.swift`).
cp crates/shell-macos/Symbols.ttf "$contents/Resources/"

# The app's menu opens the licenses. The font names its own.
cp LICENSE licenses/ThirdPartyLicenses.html licenses/RustStandardLibrary.html licenses/Symbols.txt "$contents/Resources/"

# Signed as a release is (scripts/release.sh), but ad hoc. A debugger may attach to a debug build.
entitlements="$root/target/$profile/Redshift.entitlements"
cp crates/shell-macos/Redshift.entitlements "$entitlements"
if [[ "$profile" == debug ]]; then
    /usr/libexec/PlistBuddy -c "Add :com.apple.security.get-task-allow bool true" "$entitlements"
fi
codesign --force --sign - --options runtime --entitlements "$entitlements" --identifier "$BUNDLE_ID" "$app" 2>&1 | { grep -v 'replacing existing signature' >&2 || true; }
echo "$app"
