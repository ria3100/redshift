#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Makes the disk image of a release from a clean working tree: builds, adds Sparkle, signs with a
# Developer ID, has Apple notarize the image, and checks it the way Gatekeeper does. Writes the image,
# the appcast that tells Sparkle about it and the cask for Homebrew to target/dist, and prints the
# SHA-256. Tagging and publishing are done by hand (docs/RELEASING.md).
#
# Usage: scripts/release.sh [--notes <file>] [--identity <name>] [--notary-profile <name>]
#        scripts/release.sh --unsigned [--notes <file>] [--test] [--key <file> --public-key <key> --feed <URL>]
#   --notes: what is new, in Markdown; Sparkle shows it before it updates.
#   --identity: the "Developer ID Application" certificate (or REDSHIFT_SIGN_IDENTITY).
#   --notary-profile: the keychain profile of notarytool (or REDSHIFT_NOTARY_PROFILE).
#   --unsigned: only tries it, without a certificate. Nothing is sent to Apple, and the image says in
#               its name that it is not for distribution. It has Sparkle only with a --key.
#   --test: a test build (scripts/bundle.sh).
#   --key, --public-key, --feed: a throwaway key in a file, and where this Mac serves the appcast, with
#               the image beside it.
set -euo pipefail

REPOSITORY="https://github.com/ria3100/redshift"
# Where the app looks for updates: beside the image of the latest release. Every copy that was released
# goes on looking there, so do not change it lightly after the first release.
FEED="$REPOSITORY/releases/latest/download/appcast.xml"
# Of the key that signs updates and the appcast (docs/RELEASING.md). No release is made without it.
PUBLIC_KEY=""
# The name of its private half in the keychain.
KEY_ACCOUNT="redshift"
SPARKLE_VERSION="2.11.1"
SPARKLE_SHA256="d1ab0b72bb04127d1bc3c530a65521a69399149c772d18937e4b5a18a73ade98"

root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${IN_NIX_SHELL:-}" ]]; then
    exec nix develop "$root" -c "$root/scripts/release.sh" "$@"
fi

fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}
# The nix shell points these at its own SDK, which has no notarytool.
xcode() { env -u SDKROOT -u DEVELOPER_DIR /usr/bin/xcrun "$@"; }

identity="${REDSHIFT_SIGN_IDENTITY:-}"
notary_profile="${REDSHIFT_NOTARY_PROFILE:-}"
signed=true
notes=""
bundle_args=(--release)
key=""
public_key="$PUBLIC_KEY"
feed="$FEED"
# An option that is only for --unsigned.
trial=""
while (($# > 0)); do
    case "$1" in
    --unsigned) signed=false ;;
    --test)
        bundle_args+=(--test)
        trial="$1"
        ;;
    --notes | --identity | --notary-profile | --key | --public-key | --feed)
        (($# > 1)) || fail "$1 needs a value."
        case "$1" in
        --notes) notes="$(realpath "$2")" ;;
        --identity) identity="$2" ;;
        --notary-profile) notary_profile="$2" ;;
        --key) key="$(realpath "$2")" trial="$1" ;;
        --public-key) public_key="$2" trial="$1" ;;
        --feed) feed="$2" trial="$1" ;;
        esac
        shift
        ;;
    *) fail "unknown option $1" ;;
    esac
    shift
done
cd "$root"

[[ -z "$(git status --porcelain)" ]] || fail "the working tree has changes; commit them first."
[[ "$(git rev-parse --is-shallow-repository)" == false ]] || fail "this is a shallow clone, so its commits cannot be counted."
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "the version $version is not <number>.<number>.<number>."
updates=false
if $signed || [[ -n "$key" ]]; then
    updates=true
fi
sparkle="$root/target/sparkle/$SPARKLE_VERSION"
if $updates && [[ ! -d "$sparkle" ]]; then
    rm -rf "$sparkle.new"
    mkdir -p "$sparkle.new"
    curl -fsSL -o "$sparkle.tar.xz" \
        "https://github.com/sparkle-project/Sparkle/releases/download/$SPARKLE_VERSION/Sparkle-$SPARKLE_VERSION.tar.xz"
    [[ "$(shasum -a 256 "$sparkle.tar.xz" | cut -d ' ' -f 1)" == "$SPARKLE_SHA256" ]] ||
        fail "$sparkle.tar.xz is not the Sparkle that is expected."
    tar -xf "$sparkle.tar.xz" -C "$sparkle.new"
    mv "$sparkle.new" "$sparkle"
fi
if $updates; then
    cmp -s "$sparkle/LICENSE" licenses/Sparkle.txt ||
        fail "licenses/Sparkle.txt is not that of Sparkle $SPARKLE_VERSION; copy $sparkle/LICENSE there and run scripts/licenses.sh."
fi

if $signed; then
    [[ -z "$trial" ]] || fail "$trial is only for --unsigned."
    [[ -n "$PUBLIC_KEY" ]] || fail "PUBLIC_KEY in scripts/release.sh is empty. $sparkle/bin/generate_keys makes the key; see \"The key for updates\" in docs/RELEASING.md first."
    [[ -n "$identity" && -n "$notary_profile" ]] || fail "name the certificate and the notarytool profile, or pass --unsigned."
    security find-identity -v -p codesigning | grep -qF "\"$identity\"" || fail "the certificate is not in the keychain."
    git fetch -q --tags origin || fail "the released versions could not be fetched."
elif [[ -n "$key" ]]; then
    [[ -n "$public_key" && "$feed" != "$FEED" ]] || fail "--key goes with --public-key and --feed."
fi

# The number of commits: greater than that of every release, since this one builds on all of them.
build_number="$(git rev-list --count HEAD)"
while read -r tag; do
    [[ -n "$tag" ]] || continue
    [[ "$tag" != "v$version" ]] || fail "$version is released already; set the next version in Cargo.toml."
    git merge-base --is-ancestor "$tag" HEAD || fail "this commit does not build on the release $tag."
    (($(git rev-list --count "$tag") < build_number)) || fail "this commit is the release $tag itself."
done < <(git tag --list 'v[0-9]*')

built="$(scripts/bundle.sh "${bundle_args[@]}" --build-number "$build_number" | tail -n 1)"
name="$(basename "$built" .app)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# A copy, so that what scripts/bundle.sh builds never has Sparkle.
mkdir "$work/image" "$work/offer"
app="$work/image/$name.app"
ditto "$built" "$app"

sign() {
    if $signed; then
        codesign --force --timestamp --options runtime --sign "$identity" "$@"
    else
        codesign --force --options runtime --sign - "$@" 2>&1 | { grep -v 'replacing existing signature' >&2 || true; }
    fi
}
entitlements="$work/entitlements"
cp crates/shell-macos/Redshift.entitlements "$entitlements"
if $updates; then
    framework="$app/Contents/Frameworks/Sparkle.framework"
    mkdir "$app/Contents/Frameworks"
    ditto "$sparkle/Sparkle.framework" "$framework"
    # For sandboxed apps, and for compiling with it.
    for part in XPCServices Headers PrivateHeaders Modules; do
        rm -rf "${framework:?}/$part" "$framework/Versions/B/$part"
    done
    plist="$app/Contents/Info.plist"
    plutil -replace SUFeedURL -string "$feed" "$plist"
    plutil -replace SUPublicEDKey -string "$public_key" "$plist"
    # The appcast has to be signed as well, and for this app.
    for setting in SUVerifyUpdateBeforeExtraction SURequireSignedFeed SURequireFeedBundleIdentifier; do
        plutil -replace "$setting" -bool true "$plist"
    done
    # From the inside out; --deep would sign all of it alike.
    sign "$framework/Versions/B/Autoupdate"
    sign "$framework/Versions/B/Updater.app"
    sign "$framework"
    # Without a certificate macOS cannot tell that Sparkle belongs to the app, and would not load it.
    $signed || /usr/libexec/PlistBuddy -c "Add :com.apple.security.cs.disable-library-validation bool true" "$entitlements"
fi
sign --entitlements "$entitlements" "$app"
codesign --verify --deep --strict "$app"

# Nothing in the app may tell about the Mac that built it.
if leaks="$(LC_ALL=C grep -raoE "(/Users/|/nix/store/|$HOME)[[:graph:]]{0,120}" "$app")"; then
    head -n 20 <<<"$leaks" >&2
    fail "the app contains paths of this Mac."
fi

dist="$root/target/dist"
file="$name-$version"
$signed || file="$file-UNSIGNED-NOT-FOR-DISTRIBUTION"
# Without the space of a test build's name, for its address.
image="$dist/${file// /-}.dmg"
mkdir -p "$dist"
# What an earlier run left there may not be mistaken for parts of this one.
rm -f "$dist/appcast.xml" "$dist/redshift.rb"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -volname "$name $version" -srcfolder "$work/image" -format UDZO -ov "$image"

if $signed; then
    codesign --force --timestamp --sign "$identity" "$image"
    answer="$(xcode notarytool submit "$image" --keychain-profile "$notary_profile" --wait --output-format json)"
    status="$(plutil -extract status raw -o - - <<<"$answer" || true)"
    if [[ "$status" != Accepted ]]; then
        printf '%s\n' "$answer" >&2
        fail "Apple did not notarize it ($status). For the reasons: xcrun notarytool log <id> --keychain-profile <profile>"
    fi
    xcode stapler staple "$image"
    spctl --assess --type open --context context:primary-signature --verbose "$image"
    spctl --assess --type execute --verbose "$app"
fi

if $updates; then
    # It lists every image in the folder, so this one is alone there.
    cp "$image" "$work/offer/"
    [[ -z "$notes" ]] || cp "$notes" "$work/offer/$(basename "$image" .dmg).md"
    appcast_args=(--download-url-prefix "$REPOSITORY/releases/download/v$version/" --account "$KEY_ACCOUNT")
    $signed || appcast_args=(--download-url-prefix "$(dirname "$feed")/" --ed-key-file "$key")
    "$sparkle/bin/generate_appcast" "${appcast_args[@]}" --embed-release-notes --maximum-deltas 0 \
        --link "$REPOSITORY" -o "$dist/appcast.xml" "$work/offer"
    grep -q 'sparkle:edSignature="' "$dist/appcast.xml" || fail "the update in the appcast is not signed; the private key does not belong to the public one."
fi

sha256="$(shasum -a 256 "$image" | cut -d ' ' -f 1)"
echo "$name $version ($build_number)"
echo "$sha256  $image"
! $updates || echo "$dist/appcast.xml"
if $signed; then
    cask="$dist/redshift.rb"
    sed -e "s/^  version \".*\"$/  version \"$version\"/" -e "s/^  sha256 \".*\"$/  sha256 \"$sha256\"/" \
        packaging/homebrew/redshift.rb >"$cask"
    grep -qF "$sha256" "$cask" || fail "the SHA-256 did not get into the cask."
    echo "$cask"
else
    echo "Not signed or notarized: do not distribute it." >&2
fi
