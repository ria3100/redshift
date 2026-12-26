# Menus, fields, materials, colors, and symbols

The parts, the values and the rules for glass are in
[DESIGN.md](../../../../crates/shell-macos/swift/DesignSystem/DESIGN.md). This page has what is particular to Redshift.

## 1. Menus

- The menu bar (`menu.rs`) is the catalog of every action. Its items go to `AppDelegate` through the responder chain.
- Context menus list only what acts on the item at hand, frequent items first and deleting last, after a line.

## 2. Input fields

- Return commits, Esc cancels or closes. Keys never act on text an input method is still composing; `TextInput` and `MessageInput` handle this.

## 3. Materials

- The window's background is one `NSGlassEffectView` (`app.rs`). Do not add a second material or glass on top of it for
  the sidebar or the top bar.
- Text and symbols on it in a secondary color use `.materialInk()`; primary text is plain.
- Content (the conversation, the approval card, the composer) is opaque or a light fill on the page color. A control
  that floats over the conversation uses `.floatingGlass(.control, …)`.
- "Reduce transparency" makes the glass opaque by itself.

## 4. Color

| Color | Use |
|---|---|
| Green, orange, yellow, blue, purple | a bot's symbol |
| Accent | besides switches and focus: the dot of a session that waits for the user, the mark of a question and of a choice taken |
| Yellow | the dot of a session that works |
| Warning | the shield of an approval card |
| Danger, success | a session that failed, a session that is done |

## 5. SF Symbols

- Use the same symbol for the same meaning. Give every symbol a label, or hide it from accessibility when it only decorates.
