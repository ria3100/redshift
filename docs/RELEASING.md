# Releasing

A release is a notarized disk image on GitHub, and a Homebrew cask in a tap that downloads it. **Nothing has been released yet.**

`scripts/update.sh` has nothing to do with it: it puts the last commit of `main` into `/Applications` of the Mac it runs on.

## Once

1. Join the Apple Developer Program and make a **Developer ID Application** certificate (Xcode > Settings > Accounts > Manage Certificates). `security find-identity -v -p codesigning` lists it.
2. Save what `notarytool` signs in with under a name of your choice, with an app-specific password from account.apple.com: `xcrun notarytool store-credentials <profile>`.
3. Create the repository `ria3100/homebrew-tap` with a folder `Casks`.

The names of the certificate and the profile stay out of the repository.

## Each time

1. Set the version, `<number>.<number>.<number>`, in `[workspace.package]` of `Cargo.toml`, run `scripts/check.sh`, commit and push to `main`.
2. Make the disk image:

   ```sh
   REDSHIFT_SIGN_IDENTITY="Developer ID Application: <name> (<team ID>)" \
   REDSHIFT_NOTARY_PROFILE=<profile> \
   scripts/release.sh
   ```

   It writes `target/dist/Redshift-<version>.dmg` and `target/dist/redshift.rb`, the cask with the version and the SHA-256. `--identity` and `--notary-profile` do the same as the variables.
3. Copy the image to a Mac that has never had Redshift, open it there and start the app.
4. Tag the commit and push the tag: `git tag -a v<version> -m "Redshift <version>"`, `git push origin v<version>`.
5. Create a GitHub release for the tag with the disk image.
6. Copy `target/dist/redshift.rb` to `Casks/redshift.rb` in the tap, check it with `brew style` and `brew audit --cask --online ria3100/tap/redshift`, and push.

`scripts/release.sh --unsigned` tries all but the signing, without a certificate and without sending anything. Its image has `UNSIGNED-NOT-FOR-DISTRIBUTION` in its name.

## Versions

`CFBundleShortVersionString` is the version. `CFBundleVersion` of a release is the number of commits up to it. It always grows, because `scripts/release.sh` stops unless the commit builds on every `v*` tag and is none of them; so never rewrite the history of `main` after a release. A shallow clone is refused, since it has fewer commits.

Other builds have the version in both: with the number of commits, `scripts/update.sh` would restart Redshift for a commit that changes nothing in the app.

## Signature

Every build has the Hardened Runtime, as notarization requires, so what it forbids shows during development. `crates/shell-macos/Redshift.entitlements` says what is allowed, and why. Debug builds also have `get-task-allow`, for debuggers.

Without a certificate the signature is ad hoc, and different for every build. macOS then asks again for what it allows by signature, such as folders and controlling other apps. With a Developer ID the user is asked once. Notifications and saved data go by the bundle ID, `BUNDLE_ID` in `scripts/bundle.sh`; do not change it after the first release.

## Paths of the Mac that built it

Release builds replace them (`--remap-path-prefix` in `scripts/bundle.sh`), and `scripts/release.sh` stops if one is left. A panic still names its place: `crates/…` in this repository, `/cargo/…` in a crate, `/rust/…` in the standard library. The names of functions stay in the executable for crash reports.

## Licenses

`licenses/` has the licenses of what is linked into the app; Redshift > Third-Party Licenses opens them. After a dependency or Rust changed, run `scripts/licenses.sh` and commit what it writes; `scripts/check.sh` and `scripts/bundle.sh` stop until then. It stops at a license that is not in `licenses/about.toml`: add one there only if it may go into an app under the MPL-2.0. Code that is not a Rust crate has to be added to `scripts/licenses.py` by hand.
