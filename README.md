# Redshift

An Agentic Development Environment for macOS. Projects hold sessions, and each session is a chat with Claude Code, Antigravity or Codex working in a Git worktree or in the project's folder. Bots are agents with instructions, skills and a memory of their own.

## Install

**Redshift has not been released yet**, so neither of these works today; [build it](#build) instead.

- Disk image: download `Redshift-<version>.dmg` from the [releases](https://github.com/ria3100/redshift/releases), open it and drag Redshift to Applications.
- Homebrew: `brew install --cask ria3100/tap/redshift`

Either way Redshift then updates itself. At its second launch it asks whether to look for updates by itself; Redshift > Check for Updates… does it at any time.

Requires macOS 26 on Apple Silicon and at least one agent, signed in: the [Claude Code](https://claude.com/claude-code) CLI 2.1.325 or later, the [Antigravity](https://antigravity.google/docs/getting-started?tab=cli) CLI 1.6.4 or later, or the [Codex](https://learn.chatgpt.com/docs/auth) CLI 0.156.0 or later. Redshift shows what is missing and the commands for it. Pull requests need the [GitHub CLI](https://cli.github.com), signed in.

## Build

Requires Xcode and Nix as well. The scripts enter the Nix development shell by themselves. For `cargo` alone, run `nix develop` first (or use direnv): the shell has the Rust toolchain and sets `LIBGHOSTTY_VT` to the terminal library, without which the build stops and says so. The first time it downloads both; after that a build needs no network.

```sh
scripts/check.sh                   # checks, then builds the .app
open target/debug/Redshift.app
scripts/update.sh                  # puts the last commit of main into /Applications and restarts Redshift
```

`scripts/update.sh` leaves the working tree alone, keeps the app from before (`--restore` goes back to it), and deletes old build output in `target` once it is over 3 GB. How a release is made is in [docs/RELEASING.md](docs/RELEASING.md).

## What works

- A sidebar with two tabs: Inbox has the sessions of all projects by what needs you, is done or is at work, and Projects has them by project; each with its branch, state and age
- Bots at the bottom of the sidebar, your own and those in the project's `.agents/bots`: a folder each, with a `SOUL.md`, skills, and what the bot remembers on this Mac
- Watching a pull request: the agent fixes failed checks, conflicts and what reviewers ask, and you push the fixes, or let Redshift push them
- What bots remember, in files that you can read and change; `@` with a bot's name in a message has the agent ask it
- Workers: when you turn that on, the agent of a session plans and checks, and leaves the changes to another agent in the same folder
- Schedules: an agent or a bot begins a session at the times you choose, never with full access, while Redshift is open
- What needs you across all projects in one list, with macOS notifications; sessions can be snoozed or archived
- Several sessions working at once; a session that waits for approval or an answer is marked, and ⌘J goes to the next one; the choices of a question can be taken with ⌃1 to ⌃9 and sent with Return
- Files (`@`) and commands (`/`) completed while typing; images and files attached by paste, drop or choice
- Messages that wait until the agent is done, sent one by one
- Streaming answers in Markdown, and what the agent ran and changed, with outputs and differences
- Approving, approving for the session, or denying; writing a message denies and says what to do instead
- Starting over from a message you sent: the conversation goes back, in a worktree the files and commits that were not pushed too, and it can be undone once
- A text can be looked for in a conversation or a terminal (⌘F), however long it is
- Agent, approval mode and model per session; which agents can be used, and what new sessions begin with, in the settings (⌘,)
- Stopping, and going on with a conversation after a restart
- How much of the agent's allowance is used, and for Claude Code going on after a usage limit is reset, when you ask for it or always
- Commands of a project, such as a server or its tests, run in each session's folder with one press (⌘R), with their output in tabs below the chat (⇧⌘D) and a port of its own for every session
- A worktree and branch for each session, begun at the latest main branch of the remote, prepared by a command of the project and cleaned up by another before it is deleted, or work directly in the project's folder (⇧⌘N) for small things
- The worktree of an archived session is deleted after 14 days if nothing in it would be lost, unless you turn that off
- The changes beside the chat (⌘D): not committed, the whole branch, or one turn; comments on lines go to the agent with the next message
- The way to GitHub from the chat's top bar: commit, push, create a pull request, see its checks and conflicts, and have the agent fix them. A new session can begin with an open pull request, in a worktree of its own, or with an issue, whose text you see before the agent gets it
- Terminals in the folder of a session, beside the output of its commands
- The Mac stays awake while agents work, unless you turn that off
- A log without names, paths or conversations, which stays on this Mac (Help > Show Logs in Finder) and which “Report a Problem…” shows for you to copy
- From a terminal: `/Applications/Redshift.app/Contents/MacOS/redshift host status` says what is at work, and `host stop` stops it

Sessions that work in the project's folder see each other's changes.

## From other machines

Not finished, so a release has none of it: using the sessions of this Mac from Redshift on another one, over SSH. Only debug builds have the settings for it.

**What this does not protect against.** Redshift lets in only connections that come through this Mac’s Remote Login from another machine, so an agent cannot simply connect to its own Mac and answer its own requests for permission. It cannot prevent this if the agent can already do as it likes on your account:

- An agent that may write outside its folder can change files that your shell reads at login, such as `~/.zshenv`. What it puts there runs the next time you connect.
- An agent that can log in to another of your machines may be able to come back to this Mac from there.

In the modes that ask before commands and edits, both need your permission. Rules that you gave the agent yourself can allow more without asking. In Auto the agent decides what to ask, and with Full access nothing is asked. Leave connections from other machines off if you use those modes with work you do not trust.

## Layout

| Path | What |
|---|---|
| `crates/core` | Projects, sessions, bots, the timeline of a chat, and saving them |
| `crates/agent` | The agents: what each can do, and its protocol (the `claude` CLI, the Agent Client Protocol for Antigravity, and the app-server of Codex) |
| `crates/git` | Worktrees, differences, going back and pushing, with the `git` command |
| `crates/vt` | A terminal without a screen, from [libghostty-vt](https://ghostty.org) |
| `crates/os` | What the crates without a screen need of the system: processes, private files, the login shell, images |
| `crates/host` | What Redshift does: its state, the running agents and commands, and the UI strings |
| `crates/host-only` | The host as a program without the app, which shows that it needs no screen |
| `crates/screen` | What a screen decides by itself, whatever draws it |
| `crates/shell-macos` | The app: windows, dialogs, and the SwiftUI screens in `swift/` |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Data is in `~/Library/Application Support/redshift`, worktrees are in `~/.redshift/worktrees`, your own bots and the memory of all bots in `~/.redshift/bots`.

MPL-2.0. The chat was designed with [T3 Code](https://github.com/pingdotgg/t3code) as a reference.
