#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Makes the disk image of a release from a clean working tree: builds, signs with a Developer ID, has
# Apple notarize the image, and checks it the way Gatekeeper does. Writes the image and the cask for
# Homebrew to target/dist and prints the SHA-256. Tagging and publishing are done by hand
# (docs/RELEASING.md).
#
# Usage: scripts/release.sh [--identity <name>] [--notary-profile <name>]
#        scripts/release.sh --unsigned
#   --identity: the "Developer ID Application" certificate (or REDSHIFT_SIGN_IDENTITY).
#   --notary-profile: the keychain profile of notarytool (or REDSHIFT_NOTARY_PROFILE).
#   --unsigned: only tries it, without a certificate. Nothing is sent to Apple, and the image says in
#               its name that it is not for distribution.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${IN_NIX_SHELL:-}" ]]; then
    exec nix develop "$root" -c "$root/scripts/release.sh" "$@"
fi
cd "$root"

fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}
# The nix shell points these at its own SDK, which has no notarytool.
xcode() { env -u SDKROOT -u DEVELOPER_DIR /usr/bin/xcrun "$@"; }

identity="${REDSHIFT_SIGN_IDENTITY:-}"
notary_profile="${REDSHIFT_NOTARY_PROFILE:-}"
signed=true
while (($# > 0)); do
    case "$1" in
    --identity)
        identity="${2:?--identity needs a name}"
        shift
        ;;
    --notary-profile)
        notary_profile="${2:?--notary-profile needs a name}"
        shift
        ;;
    --unsigned) signed=false ;;
    *) fail "unknown option $1" ;;
    esac
    shift
done

[[ -z "$(git status --porcelain)" ]] || fail "the working tree has changes; commit them first."
[[ "$(git rev-parse --is-shallow-repository)" == false ]] || fail "this is a shallow clone, so its commits cannot be counted."
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "the version $version is not <number>.<number>.<number>."
if $signed; then
    [[ -n "$identity" && -n "$notary_profile" ]] || fail "name the certificate and the notarytool profile, or pass --unsigned."
    security find-identity -v -p codesigning | grep -qF "\"$identity\"" || fail "the certificate is not in the keychain."
    git fetch -q --tags origin || fail "the released versions could not be fetched."
fi

# The number of commits: greater than that of every release, since this one builds on all of them.
build_number="$(git rev-list --count HEAD)"
while read -r tag; do
    [[ -n "$tag" ]] || continue
    [[ "$tag" != "v$version" ]] || fail "$version is released already; set the next version in Cargo.toml."
    git merge-base --is-ancestor "$tag" HEAD || fail "this commit does not build on the release $tag."
    (($(git rev-list --count "$tag") < build_number)) || fail "this commit is the release $tag itself."
done < <(git tag --list 'v[0-9]*')

app="$(scripts/bundle.sh --release --build-number "$build_number" | tail -n 1)"

# Nothing in the app may tell about the Mac that built it.
if leaks="$(LC_ALL=C grep -raoE "(/Users/|/nix/store/|$HOME)[[:graph:]]{0,120}" "$app")"; then
    head -n 20 <<<"$leaks" >&2
    fail "the app contains paths of this Mac."
fi

if $signed; then
    codesign --force --timestamp --options runtime --sign "$identity" \
        --entitlements crates/shell-macos/Redshift.entitlements "$app"
fi
codesign --verify --deep --strict "$app"

dist="$root/target/dist"
name="$(basename "$app" .app)"
image="$dist/$name-$version.dmg"
$signed || image="$dist/$name-$version-UNSIGNED-NOT-FOR-DISTRIBUTION.dmg"
mkdir -p "$dist"
staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT
ditto "$app" "$staging/$name.app"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname "$name $version" -srcfolder "$staging" -format UDZO -ov "$image"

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

sha256="$(shasum -a 256 "$image" | cut -d ' ' -f 1)"
echo "$name $version ($build_number)"
echo "$sha256  $image"
if $signed; then
    cask="$dist/redshift.rb"
    sed -e "s/^  version \".*\"$/  version \"$version\"/" -e "s/^  sha256 \".*\"$/  sha256 \"$sha256\"/" \
        packaging/homebrew/redshift.rb >"$cask"
    grep -qF "$sha256" "$cask" || fail "the SHA-256 did not get into the cask."
    echo "$cask"
else
    echo "Not signed or notarized: do not distribute it." >&2
fi
