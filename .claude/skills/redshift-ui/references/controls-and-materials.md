# Menus, fields, materials, colors, and symbols

The parts, the values and the rules for glass are in
[DESIGN.md](../../../../crates/shell-macos/swift/DesignSystem/DESIGN.md). This page has what is particular to Redshift.

## 1. Menus

- The menu bar (`menu.rs`) is the catalog of every action. Its items go to `AppDelegate` through the responder chain.
- Help is the last menu, which macOS gives its search field. Its items, like the licenses, work without a host: how to use Redshift, a report of a problem, and its logs in the Finder.
- What is chosen below the message field (agent, model, thinking, permissions, workers, where to work) is in the Session
  menu too, as submenus with a mark at the current choice. They have no line of explanation, and those that cannot change
  now are dimmed. The host says what there is (`Setup` in `message.rs`, made by the same function as the chat's header), and `menus.rs`
  of `crates/screen` what is listed (`List`). A `List` is filled each time it opens, and has one dimmed item if there is nothing to choose.
- File > Remove Project lists all projects, with their folders if two have the same name, as one without anything in it goes
  without a question. Run Again, Quote Output in Message and Show Request list what there is too, the last one first; of the same
  name, those after the first have a number. Answer Question has a title, which is the question, and lines between its groups.
  Questions and choices are in one line there, cut at 60 characters.
- The choices of the notes above the message field (keep in the list, do not watch, do not resume, cancel starting over) are in the Session menu.
- Context menus list only what acts on the item at hand, frequent items first and deleting last, after a line.

## 2. Input fields

- Return commits, Esc cancels or closes. In a dialog, Esc and ⌘. choose Cancel or what comes to the same (`Choice::Cancel`), and close one that only tells something. Where no choice clearly is that, they do nothing (`cocoa.rs`). Keys never act on text an input method is still composing; `TextInput` and `MessageInput` handle this.

## 3. Materials

- The window's background is one `NSVisualEffectView` under a layer of the window color (`window_glass.rs`, which has
  the values). Liquid Glass is only for what floats: under a whole window it would carry the colors around the window
  far into the sidebar. Do not add a second material or glass on top of it for the sidebar or the top bars.
- It stays translucent when the window is inactive, and a little more so. `refresh_window_glass` matches it when the
  window becomes or stops being key or main, and when an accessibility setting changes; its colors follow the theme by
  themselves.
- Text and symbols on it use `.materialInk()`, also on the faint fills there (a selected row, a bot's cell), and
  `secondaryTextOnGlass` for the secondary color. Symbols in a color of their own (a status) are plain;
  `.symbolOnGlass(_:)` is for those that have one only at times. Parts that
  are on glass in one place and on a panel in another take `onGlass`.
- The panels of content (the conversation, the changes) are `.panel()`: the window color at 0.75, or 0.667 in an inactive
  window, and opaque with "Reduce transparency". The values are in `window_glass.rs`; Rust sends the one that applies.
  A panel has this layer once, and neither blur nor glass of its own.
- What lies on a panel (the approval card, the composer, code) is a light fill, not another layer. A control
  that floats over the conversation uses `.floatingGlass(.control, …)`.
- "Reduce transparency" makes floating glass opaque by itself; `window_glass` replaces the window's glass with an opaque
  gray.

## 4. Color

| Color | Use |
|---|---|
| `StatusColor` | the dot and the word of a session's state, of a schedule's run and of an errand in its panel, the dots on the Inbox tab and on the clock of the sidebar (blue), and the symbol of a pull request, of a command and of a shell, by what it means: red failed, green done, blue waits for the user, yellow works. What only is told is in the secondary color |
| Accent | besides switches and focus: the mark of a question and of a choice taken |
| Yellow, orange fill | a text that is looked for in the conversation, and the one the user is at (black text, and a frame around its row) |
| Warning | the shield of an approval card |
| Danger | errors, deleting, and a tool call that failed |
| Success | an agent in the settings that can be used |

Bots have no color: they are told apart by symbol and name, everywhere in the secondary color. Many small marks in strong
colors beside each other look like no one thing.

## 5. SF Symbols

- Use the same symbol for the same meaning. Give every symbol a label, or hide it from accessibility when it only decorates.
