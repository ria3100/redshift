# Redshift

An Agentic Development Environment for macOS. Projects hold tasks, and each task is a chat with Claude Code working in the project's folder. Bots are agents with instructions of their own.

Requires macOS 26 on Apple Silicon, Xcode, Nix, and the [Claude Code](https://claude.com/claude-code) CLI, signed in.

```sh
scripts/check.sh                   # checks, then builds the .app
open target/debug/Redshift.app
```

## What works

- Bots at the top of the sidebar, then projects and their tasks with branch, state and age
- Several tasks working at once; a task that waits for approval is marked, and ⌘J goes to the next one
- Streaming answers in Markdown, and what the agent ran and changed
- Approving, approving for the session, or denying; writing a message denies and says what to do instead
- Approval mode and model per task, stopping, and going on with a conversation after a restart

A task works directly in the project's folder, so tasks of one project see each other's changes.

## Layout

| Path | What |
|---|---|
| `crates/core` | Projects, tasks, bots, the timeline of a chat, and saving them |
| `crates/agent` | The protocol of the `claude` CLI |
| `crates/shell-macos` | The app: windows, processes, and the SwiftUI screens in `swift/` |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Data is in `~/Library/Application Support/redshift`.

MPL-2.0. The chat was designed with [T3 Code](https://github.com/pingdotgg/t3code) as a reference.
