# CLAUDE.md

Redshift is an Agentic Development Environment for macOS: projects, their sessions, and a chat with a coding agent in each (Rust + objc2, screens in SwiftUI). See README.md for the overview and docs/ARCHITECTURE.md for the layout and the rules. Its design system and way of building come from Noctis (`../noctis`).

## Build and verify

```sh
scripts/check.sh              # every check, then the .app
scripts/check.sh --no-bundle  # only the checks
scripts/check.sh --fix        # also formats the code
scripts/bundle.sh --test      # a test build
scripts/update.sh             # puts the last commit of main into /Applications and restarts Redshift; only when the user asks
```

- Keep clippy warnings at zero (pedantic is enabled; configuration is in `[workspace.lints]` in Cargo.toml and in clippy.toml).
- A test build has the bundle ID `<ID>.test` and always runs with a temporary profile, so its data stays apart from the installed app's. `REDSHIFT_TEMPORARY_PROFILE=1` does the same for any build, and `REDSHIFT_DATA=<folder>` uses and keeps that folder.
- After changing the UI, launch the `.app` and check it on screen. Close only what you launched, then check that no `claude` process of it is left. The host (`redshift --host`) is a process of its own and outlives an app that is killed: quit the app, or end its host too.
- With `REDSHIFT_DEBUG_ACTIONS=1` a debug build stays in the background and runs each line of its standard input as an action (`{"type":"selectSession","session":"…"}`), so a flow can be checked without taking the user's screen (`crates/shell-macos/src/debug.rs`).
- Changes to `crates/agent` are checked against the real `claude` CLI too: its stream-json protocol is not a documented API.

## Assumptions

- Only macOS 26 or later on Apple Silicon is supported. Do not write branches or APIs for older OS versions.
- Bindings are objc2 0.6 and objc2-app-kit 0.3. Check API names and types in `~/.cargo/registry/src/*/objc2-*-0.3.2/src/generated/`.
- The UI is localized (English is the source, and Japanese), except the labels of the sidebar, which are in English in every language. See "UI strings" below.
- Code comments and repository documents are written in English.

## Swift screens

- Rust owns state and decisions; Swift (`crates/shell-macos/swift/`) owns what is drawn and how it is handled, and sends typed actions back. The rules at the boundary are in docs/ARCHITECTURE.md.
- The types between them are declared in `crates/protocol/src/contract.rs`. Never edit `swift/UI/Generated/Contract.swift` by hand; `cargo test` writes it, and it is committed.
- Screens are built from the parts and values in `swift/DesignSystem/` (its `DESIGN.md`); `REDSHIFT_DEBUG_DESIGN=1` shows them all.
- `build.rs` compiles the Swift modules with Xcode's `swiftc` (Swift 6, main-actor isolation by default), so Xcode is required.

## UI strings

- Every user-visible string is looked up with `tr!("key")` in Rust (`crates/i18n/src/lib.rs`, Fluent) or `L10n` in Swift. Never put UI text in code; that includes accessibility descriptions, tooltips and alerts.
- Catalogs are `crates/i18n/locales/<language>/<area>.ftl`; `en` is the source. Keys are semantic and prefixed with the area. Use Fluent variables for interpolated values and selectors for plurals.
- Adding or changing a string: edit `en`, then `ja` (the tests require the same keys and variables everywhere). A label of the sidebar has the English words in `ja` too.
- Strings that are not UI stay in code in English: logs, panics, text sent to an agent.
- To check a language on screen, launch with `-AppleLanguages "(en)"`.

## Code conventions

- Keep comments few and short. Do not restate what names and code already say. Comment only on what the current code does or why, when that is not obvious from the code.
- Never record history in comments (what it used to be, what it was changed from, what it was modeled on). That belongs in commit messages.
- Give every unsafe block a `// SAFETY:` comment stating its preconditions. For Apple APIs whose preconditions are guaranteed by the types alone, add a safe wrapper function to `crates/shell-macos/src/cocoa.rs`, or to `crates/os` for what the host needs.
- To suppress a lint, put `#[expect(clippy::name, reason = "…")]` on the smallest possible scope (do not use `allow`).
- Inside `define_class!` methods, do not return a bool or an object early.
- Put values such as sizes, durations and opacities at the top of the module as `const`. Add a doc comment only when the name is not self-explanatory.
- The app name is written "Redshift" (`APP_NAME` in `app.rs`). Lowercase `redshift` is only for identifiers: crate and binary names, data paths, the bundle ID.
- Add the MPL-2.0 header to the top of every new file.

## Skills

- `redshift-ui`: for designing, changing or reviewing the UI. When you change the UI, update its references as well.
- `rust-best-practices` / `rust-review`: for writing or reviewing Rust.
