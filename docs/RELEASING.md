# Releasing

A release is a notarized disk image on GitHub, and a Homebrew cask in a tap that downloads it. **Nothing has been released yet.**

`scripts/update.sh` has nothing to do with it: it puts the last commit of `main` into `/Applications` of the Mac it runs on.

## Once

1. Join the Apple Developer Program and make a **Developer ID Application** certificate (Xcode > Settings > Accounts > Manage Certificates). `security find-identity -v -p codesigning` lists it.
2. Save what `notarytool` signs in with under a name of your choice, with an app-specific password from account.apple.com: `xcrun notarytool store-credentials <profile>`.
3. Create the repository `ria3100/homebrew-tap` with a folder `Casks`.
4. Make [the key for updates](#the-key-for-updates).

The names of the certificate and the profile stay out of the repository.

## Each time

1. Set the version, `<number>.<number>.<number>`, in `[workspace.package]` of `Cargo.toml`, run `scripts/check.sh`, commit and push to `main`.
2. Make the disk image:

   ```sh
   REDSHIFT_SIGN_IDENTITY="Developer ID Application: <name> (<team ID>)" \
   REDSHIFT_NOTARY_PROFILE=<profile> \
   scripts/release.sh --notes <file>
   ```

   It writes `target/dist/Redshift-<version>.dmg`, `target/dist/appcast.xml`, and `target/dist/redshift.rb`, the cask with the version and the SHA-256. The notes are Markdown, and Sparkle shows them before it updates. `--identity` and `--notary-profile` do the same as the variables.
3. Copy the image to a Mac that has never had Redshift, open it there and start the app.
4. Tag the commit and push the tag: `git tag -a v<version> -m "Redshift <version>"`, `git push origin v<version>`.
5. Create a GitHub release for the tag as a **draft**, attach the disk image and `appcast.xml`, unchanged and under these names, and then publish it, not as a prerelease. Every copy of Redshift looks for updates at `releases/latest/download/appcast.xml`, so from then on a release without the appcast leaves them all with an error.
6. Check that `curl -fsSL https://github.com/ria3100/redshift/releases/latest/download/appcast.xml` is the new appcast, and update from the version before in the app.
7. Copy `target/dist/redshift.rb` to `Casks/redshift.rb` in the tap, check it with `brew style` and `brew audit --cask --online ria3100/tap/redshift`, and push.

`scripts/release.sh --unsigned` tries all but the signing, without a certificate and without sending anything. Its image has `UNSIGNED-NOT-FOR-DISTRIBUTION` in its name.

## Updates in the app

[Sparkle](https://sparkle-project.org) looks for updates and installs them. Only `scripts/release.sh` puts it into the app; other builds do not have it, and no command for it in the menu. The script downloads the version it names and stops if the SHA-256 differs. To take another version, change both, copy its `LICENSE` to `licenses/Sparkle.txt` and run `scripts/licenses.sh`.

- `FEED` in `scripts/release.sh` is where every released copy looks. If it has to change, the old address has to go on working until nobody has the old copies.
- GitHub does not count drafts and prereleases as the latest release, so they are offered to nobody. A release can also be [marked as the latest](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository) by hand; do not do that to an older one.
- The update and the appcast are both signed with the key below, and the appcast names the bundle ID. The app refuses anything else, before it unpacks it.
- While agents work or commands run, Redshift asks whether to update when they are done or now. If the user cancels, the update is dropped and offered again at the next check. While it waits, Sparkle’s window is closed, and “Check for Updates…” asks the same again. One that waits and is put off with “Update Later” is installed when Redshift quits. If only commands that never end run, it asks whether to stop them.
- The system profile that Sparkle can send is off, and stays off.

To try an update, make two versions with `--unsigned --test`, a throwaway key in a file (`--key`, `--public-key`) and a server on this Mac (`--feed http://127.0.0.1:<port>/appcast.xml`). A test build has its own ID, so the installed Redshift is left alone. Never use the real key for that.

### The key for updates

Whoever has this key and can change the releases can give every user another app. It is made once, by the person who releases, on the Mac that releases:

1. Run `scripts/release.sh`. It downloads Sparkle to `target/sparkle/<version>` and stops because there is no key.
2. `target/sparkle/<version>/bin/generate_keys --account redshift` makes the key, keeps the private half in the login keychain and prints the public half.
3. Write the public half to `PUBLIC_KEY` in `scripts/release.sh` and commit it. It is not a secret.
4. `target/sparkle/<version>/bin/generate_keys --account redshift -x <file>` writes the private half to a file. Keep it in a password manager or on an encrypted disk that is not this Mac, and delete the file. Never put it into the repository, a chat or an agent's reach. `-f <file>` reads it into the keychain of another Mac.

**If it is lost**, updates go on with a new key as long as the Developer ID certificate stays the same: make a new one, replace `PUBLIC_KEY`, and release as usual with the notarized disk image. Copies with the old key cannot check the new appcast, and show an error at first. 20 days after the first one (`SUSignedFeedFailureExpirationInterval`) Sparkle offers the update without its notes, and accepts it because of the certificate. Do not set that interval to 0, nor `SUAllowsKeyRotationBeforeExtraction` to false: either forbids this.

**If it has leaked**, Sparkle has no way to revoke it. Secure the GitHub account first, since the key is of no use without a way to change the releases. Then replace the key in the same way. Copies that have not updated go on trusting the old one, so say on the release page and in the README that they should be replaced by hand.

**Never change the key and the certificate in the same release.** Copies that are out there could then check neither, and their users would have to download the app again. Between the two changes, leave time for users to update.

## Versions

`CFBundleShortVersionString` is the version. `CFBundleVersion` of a release is the number of commits up to it. It always grows, because `scripts/release.sh` stops unless the commit builds on every `v*` tag and is none of them; so never rewrite the history of `main` after a release. A shallow clone is refused, since it has fewer commits.

Other builds have the version in both: with the number of commits, `scripts/update.sh` would restart Redshift for a commit that changes nothing in the app.

## Signature

Every build has the Hardened Runtime, as notarization requires, so what it forbids shows during development. `crates/shell-macos/Redshift.entitlements` says what is allowed, and why. Debug builds also have `get-task-allow`, for debuggers, and a trial release with Sparkle has `disable-library-validation`: without a certificate macOS would not load it. A signed release never has it.

Without a certificate the signature is ad hoc, and different for every build. macOS then asks again for what it allows by signature, such as folders and controlling other apps. With a Developer ID the user is asked once. Notifications and saved data go by the bundle ID, `BUNDLE_ID` in `scripts/bundle.sh`; do not change it after the first release.

## Paths of the Mac that built it

Release builds replace them (`--remap-path-prefix` in `scripts/bundle.sh`), and `scripts/release.sh` stops if one is left. A panic still names its place: `crates/…` in this repository, `/cargo/…` in a crate, `/rust/…` in the standard library. The names of functions stay in the executable for crash reports.

## What only debug builds have

A release has no variable `REDSHIFT_DEBUG_…` and no argument for trials, as some of them go around who may get in. `scripts/bundle.sh --release` stops if the name of one is left in the executable, so `scripts/release.sh` does too. What is not finished is kept out in the same way, with `cfg!(debug_assertions)`: OpenCode, connections from other machines and to them, and `redshift host start`.

## Licenses

`licenses/` has the licenses of what is linked into the app; Redshift > Third-Party Licenses opens them. After a dependency or Rust changed, run `scripts/licenses.sh` and commit what it writes; `scripts/check.sh` and `scripts/bundle.sh` stop until then. It stops at a license that is not in `licenses/about.toml`: add one there only if it may go into an app under the MPL-2.0. Code that is not a Rust crate, such as Sparkle, has to be added to `scripts/licenses.py` by hand.
