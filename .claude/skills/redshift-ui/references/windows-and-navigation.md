# Window, sidebar and chat

## 1. The window

- One window (`app.rs`). Liquid Glass (`NSGlassEffectView`) fills it behind everything and shows what is behind the
  window. The sidebar and the top bar lie on that glass without a background of their own.
- The chat is a panel on the glass: `ColorRole.page`, panel radius, 8pt from the window's right and bottom edges, and
  from the left one when the sidebar is hidden. **No line anywhere between glass, sidebar and chat**; the split view's
  divider is clear and only drags.
- The top bar is 40pt; its content is centered on the window's own buttons (16pt from the top), and leaves 80pt for them.
- Sidebar 240–420pt wide (280 by default). ⌃⌘S and the button beside the window's buttons hide it.
- Closing the window keeps agents working; the Dock icon brings it back. Quitting while agents work asks first.

## 2. Sidebar (`Sidebar.swift`)

It follows the sidebar of Noctis: plain headers, rows set apart by spacing only, no lines, one quiet row to add.

- From the top: search, Bots, then the projects, 24pt apart. The search field stays while the rest scrolls.
- **Bots** are cards with symbol and name. A click starts a task with that bot in the current project; editing and
  deleting are in the context menu. A bot's color is one of five, the only free color in the app.
- **Project headers** are 28pt, body text in the secondary color with a chevron after the name; a click collapses. The
  number of tasks shows only while collapsed. Full path as the tooltip.
- **Task rows** have two lines: the project's monogram, the title (14pt) and a mark for the state; then the branch, the
  age and who works in it. While an approval waits, what it asks for replaces the branch. The title is semibold while there is something to look at.
- State marks: accent dot (waits for approval), yellow blinking dot (works; still with Reduce Motion), red exclamation
  mark (failed), green check mark (done and not seen yet). Each has a label.
- Each project ends with a quiet New Task row (24pt).
- Text on the glass in the secondary color uses `.materialInk()`.

## 3. Chat (`Chat.swift`)

- One column of at most 760pt, centered. User messages are bubbles on the right; the agent's text has none.
- What the agent did between two texts is one row ("Ran 2 commands · Changed 2 files") that opens to the calls. While it
  works, the running call shows under it. Paths inside the project are shown from its folder on.
- The view follows new text until the user scrolls away; a round button goes back to the end.
- **Approval card**: in the timeline, last. What is asked, then all of the command or change, then Deny, Allow and a
  menu with Allow for This Session, which shows what it covers. No key equivalents; no input for its first 0.6 s.
- **Composer**: grows with its text. Return sends, ⇧Return breaks the line, and keys never act on text an input method
  is composing. Empty while the agent works, its button stops; with text, it sends. Below: branch, approval mode, who
  works, model.
- "Next → ⌘J" over the composer appears while other tasks wait for approval.
