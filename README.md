# Redshift

An Agentic Development Environment for macOS. Projects hold sessions, and each session is a chat with Claude Code working in a Git worktree or in the project's folder. Bots are agents with instructions, skills and a memory of their own.

Requires macOS 26 on Apple Silicon, Xcode, Nix, and the [Claude Code](https://claude.com/claude-code) CLI, signed in. Pull requests need the [GitHub CLI](https://cli.github.com), signed in.

```sh
scripts/check.sh                   # checks, then builds the .app
open target/debug/Redshift.app
scripts/update.sh                  # puts the last commit of main into /Applications and restarts Redshift
```

`scripts/update.sh` leaves the working tree alone, keeps the app from before (`--restore` goes back to it), and deletes old build output in `target` once it is over 3 GB.

## What works

- Bots at the top of the sidebar, your own and those in the project's `.agents/bots`: a folder each, with a `SOUL.md`, skills, and what the bot remembers on this Mac
- Below them, projects and their sessions with branch, state and age
- Watching a pull request: the agent fixes failed checks, conflicts and what reviewers ask, and you push the fixes, or let Redshift push them
- What needs you across all projects in one list, with macOS notifications; sessions can be snoozed or archived
- Several sessions working at once; a session that waits for approval or an answer is marked, and ⌘J goes to the next one
- Files (`@`) and commands (`/`) completed while typing; images and files attached by paste, drop or choice
- Messages that wait until the agent is done, sent one by one
- Streaming answers in Markdown, and what the agent ran and changed, with outputs and differences
- Approving, approving for the session, or denying; writing a message denies and says what to do instead
- Starting over from a message you sent: the conversation goes back, in a worktree the files and commits that were not pushed too, and it can be undone once
- Approval mode and model per session, stopping, and going on with a conversation after a restart
- Commands of a project, such as a server or its tests, run in each session's folder with one press (⌘R), with their output beside the chat (⇧⌘D) and a port of its own for every session
- A worktree and branch for each session, prepared by a command of the project and cleaned up by another before it is deleted, or work directly in the project's folder (⇧⌘N) for small things
- The changes beside the chat (⌘D): not committed, the whole branch, or one turn; comments on lines go to the agent with the next message
- The way to GitHub from the chat's top bar: commit, push, create a pull request, see its checks and conflicts, and have the agent fix them. To go on with an existing pull request, ask the agent to `gh pr checkout` it

Sessions that work in the project's folder see each other's changes.

## Layout

| Path | What |
|---|---|
| `crates/core` | Projects, sessions, bots, the timeline of a chat, and saving them |
| `crates/agent` | The agents: what each can do, and its protocol (the `claude` CLI, and the Agent Client Protocol for Antigravity) |
| `crates/git` | Worktrees, differences, going back and pushing, with the `git` command |
| `crates/shell-macos` | The app: windows, processes, and the SwiftUI screens in `swift/` |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Data is in `~/Library/Application Support/redshift`, worktrees are in `~/.redshift/worktrees`, your own bots and the memory of all bots in `~/.redshift/bots`.

MPL-2.0. The chat was designed with [T3 Code](https://github.com/pingdotgg/t3code) as a reference.
