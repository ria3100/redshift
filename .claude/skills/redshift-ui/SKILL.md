---
name: redshift-ui
description: Guidelines for designing, changing, or reviewing the Redshift macOS UI (the SwiftUI screens in crates/shell-macos/swift and the windows and menus Rust makes around them). Use for work on the window, sidebar, chat, approvals, menus, sheets, buttons and input controls, colors, SF Symbols, Liquid Glass, and keyboard / VoiceOver support. Not for Rust implementation or logic changes that leave the look and behavior unchanged.
---

# The Redshift UI

The screens are SwiftUI (`crates/shell-macos/swift/UI`), built from the parts and values of a design system
(`crates/shell-macos/swift/DesignSystem`). Rust owns the window, the menu bar and every decision, and
sends each screen a snapshot to draw; the screen sends typed actions back.
This skill summarizes the ideas of Apple's HIG for Redshift in our own words, and says where things are and which
behaviors to keep. It does not copy the HIG text; links point to the sources.

## Prerequisites

- **Supported OS: macOS 26 and later.** 26.0 APIs can be used without OS checks. **Do not mix in information about
  pre-26 looks or APIs (older HIG versions, old articles).**
- Swift is compiled by Xcode's `swiftc` from `build.rs` (Swift 6, main-actor isolation by default).
- Rust uses objc2-app-kit 0.3.2. Before using an API, check its name and types in
  `~/.cargo/registry/src/*/objc2-app-kit-0.3.2/src/generated/`.

## How to use

| Task | Read |
|---|---|
| Values (spacing, text, color, motion), parts, glass | [DESIGN.md](../../../crates/shell-macos/swift/DesignSystem/DESIGN.md) |
| How a screen talks to Rust, and how agents run | [docs/ARCHITECTURE.md](../../../docs/ARCHITECTURE.md) |
| How the window, sidebar, chat and approvals look and behave | [references/windows-and-navigation.md](references/windows-and-navigation.md) |
| Menus, fields, the window's glass, Redshift's own colors, SF Symbols | [references/controls-and-materials.md](references/controls-and-materials.md) |
| Keyboard, VoiceOver, accessibility settings, motion | [references/accessibility.md](references/accessibility.md) |
| UI review | The "Review checklist" below and the relevant references |

Structure proposals and implementations as: **what to show and how → which parts → what Rust sends and which actions come back → constraints**.

## Principles

1. **Content comes first.** Keep the sidebar and top bar understated so they don't get in the way of the conversation.
   Glass is the window's background and controls floating over content, never content itself.
2. **Reach for standard controls first**, then for a part of the design system, and only then draw something new.
3. **Put every action in the menu bar.** Don't create actions that exist only in the toolbar, a context menu, or a button.
   Don't change the meaning of standard shortcuts.
4. **Usable with the keyboard alone.** Return / Esc in input fields, Tab to move focus, actions from menus and shortcuts.
5. **Respect user settings.** Honor "Reduce transparency", "Reduce motion", and "Increase contrast".
6. **Be consistent.** Use the named steps; match how the same thing works elsewhere.

## Making or changing a screen

1. Declare what the screen shows and what it can ask for in `crates/protocol/src/contract.rs`. `cargo test`
   writes `swift/UI/Generated/Contract.swift`; commit it, never edit it.
2. Write the screen in `swift/UI/Sources/<Screen>.swift`: a model that keeps the snapshot and what only the screen
   knows (typed text, hover), the view, and an `@_cdecl` function that returns the hosting view (`SwiftScreenHost`).
3. Declare that function in `src/swift_ui/mod.rs` and keep the view in `src/views.rs`. Add its part to
   `crates/protocol/src/message.rs`. In `crates/host`, build the snapshot in `src/snapshot.rs`, send it from `src/controller/show.rs` and run the actions in
   `src/controller.rs`. Check in Rust that an action still applies: what it names may be gone.
4. Every action is also a menu item (`menu.rs`) unless it only concerns the item under the pointer.
5. Dimensions, durations and symbol names used once are constants at the top of the Swift file; anything shared comes
   from the design system.

For calls that objc2 marks unsafe but whose preconditions are guaranteed by the types alone, add a safe wrapper to
`cocoa.rs`. Calls whose preconditions the caller must uphold (delegates) are written in place with a
`// SAFETY:` comment.

## UI text

- Every user-visible string is in the Fluent catalogs (`crates/i18n/locales/<language>/<area>.ftl`; see "UI strings" in CLAUDE.md): `L10n.<name>` in Swift, `tr!` in Rust. English is the source; edit `en`, then every other language.
- The labels of the sidebar are in English in every language: do not translate them. What VoiceOver and tooltips say, menus, dialogs and sentences are translated.
- English: Title Case for menu items, buttons and window titles; sentence case for descriptions, tooltips and messages. Short verb phrases or nouns ("New Session", "Add Project…").
- One thing has one word, and one kind of text one form: see "Words" below.
- Items that ask for further input or confirmation when clicked end with "…" (a single ellipsis character) in every language.
- Use Fluent variables for inserted values and selectors for plurals, so translations can reorder and inflect; never join translated fragments in code.
- Symbol-only buttons get a label, which is also the tooltip unless the tooltip says more.
- Confirmation sheets state in the title what will happen, and the button for an irreversible action is a verb ("Delete").
- Check that text fits in both languages (`-AppleLanguages "(en)"`). If it does not, let it wrap, widen the field or shorten the wording.

### Words

| Japanese | English | Used for |
|---|---|---|
| 対応待ち | Needs Attention | What the sidebar shows as Needs You: also what failed or waits to be pushed. Its visible labels are in English in every language |
| 確認待ち | Waiting for you | One errand or run whose agent waits for an answer, whatever it asks |
| 許可待ち / 質問あり / 再開の確認 | Needs approval / Question / Resume? | What VoiceOver and the tooltip say of a session; its row has Approval, Question, Resume? |
| 許可 / 拒否 | Allow / Deny | Letting an agent do what it asks for (never 「承認」) |
| 質問 / 回答 | Question / Answer | What an agent asks / what the user says to it |
| 停止 | Stop, Stopped | The user stops something, and what comes of it (never 「止める」 as a choice) |
| 停止処理中 | Stopping | It was told to stop and has not ended (never 「停止中」, which also reads as stopped) |
| 中断 | Cut off | Work that ended halfway because Redshift ended |
| 終了 | Quit; End | Redshift or a program ends |
| 書き直す | Start over | Going back to a message to write it anew (「やり直す」 is Redo) |
| 片付ける / 削除前のコマンド | Archive / Cleanup | Putting a session away / the command that runs before a worktree is deleted |
| 削除 / 取り除く | Delete / Remove | It is gone / it only leaves a list |
| ○○からの依頼 / ○○への依頼 | Request from … / Request to … | A row of the conversation for what somebody other than the user asked the agent for / for what a bot or a Worker was asked for |
| 「○○」 | “…” | The name of a bot inside a text. None around `@name`, or where the name stands alone |
| PR | pull request | Never 「プルリクエスト」; a space on both sides (「PR を見守る」) |
| メッセージ / 指示 | message / — | What the user sends / only in the hints of the fields that it is written in |
| 送信待ち / 保留中 | Queued / On hold | A message that goes by itself / one that goes only when the user resumes |
| 再開 / 続ける | Resume / Continue | Going on with what was held until some time / asking for the rest of what was cut off |

| Text, except the labels of the sidebar | Form in Japanese |
|---|---|
| Explanations in dialogs, settings, panels and cards | です・ます, with 「。」 |
| Rows of the conversation, and notes and states of one line | No 「。」 at the end, only between two sentences; a sentence is in です・ます |
| Buttons and menu items | A short verb or noun (「作業を続ける」「プロジェクトを追加…」) |
| Tooltips and names of states | A short noun phrase, no 「。」 |
| Questions | 「…しますか？」 |

A count has a space before its unit (「3 件」「2 回」「16 MB」); a date, a time and 「1つ」 have none (「14日後」「約2分ごと」).

In English, a note of one sentence has no period, and one of two sentences has them.

## Review checklist

After changing the UI, build, launch a test build, and check it on screen (screenshots capture the window only).

- [ ] In light and dark, text is readable and separators are visible
- [ ] The window looks right when inactive
- [ ] Nothing breaks when the theme changes while it is open
- [ ] Nothing breaks with the sidebar shown/hidden or the window shrunk
- [ ] Text fits its fields in English and Japanese (no truncation)
- [ ] The same action is available from the menu bar and its shortcut works; everything works with the keyboard alone
- [ ] Every control has a name and a role for VoiceOver, and pressing it through accessibility does what a click does
- [ ] Still usable with "Reduce transparency", "Reduce motion", and "Increase contrast" (`REDSHIFT_DEBUG_ACCESSIBILITY=opaque,still,contrast`)
- [ ] Glass stays readable over a light and a dark window behind it
- [ ] No glass on content, no stacked glass
- [ ] `scripts/check.sh` passes

## HIG (sources)

- [Designing for macOS](https://developer.apple.com/design/human-interface-guidelines/designing-for-macos)
- [Layout](https://developer.apple.com/design/human-interface-guidelines/layout),
  [Writing](https://developer.apple.com/design/human-interface-guidelines/writing)
- Topic pages are listed at the end of each reference
