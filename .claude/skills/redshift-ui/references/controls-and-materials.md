# Menus, fields, materials, colors, and symbols

The parts, the values and the rules for glass are in
[DESIGN.md](../../../../crates/shell-macos/swift/DesignSystem/DESIGN.md). This page has what is particular to Redshift.

## 1. Menus

- The menu bar (`menu.rs`) is the catalog of every action. Its items go to `AppDelegate` through the responder chain.
- Context menus list only what acts on the item at hand, frequent items first and deleting last, after a line.

## 2. Input fields

- Return commits, Esc cancels or closes. Keys never act on text an input method is still composing; `TextInput` and `MessageInput` handle this.

## 3. Materials

- The window's background is one `NSGlassEffectView` over a layer of color (`window_glass.rs`, which has its style and
  its values). The layer is clear, except with "Increase contrast". Do not add a second material or glass on top of it
  for the sidebar or the top bars.
- It stays translucent when the window is inactive. `refresh_window_glass` matches it when the window becomes or stops
  being key or main, and when an accessibility setting changes; its colors follow the theme by themselves.
- Text and symbols on it in the secondary color use `secondaryTextOnGlass` with `.windowGlassInk()`, also on the faint
  fills there (a selected row, a bot's cell); primary text and colored symbols are plain. A field on it gets
  `.onWindowGlass()`. Parts that are on glass in one place and on a panel in another take `onGlass`.
- Content (the conversation, the approval card, the composer) is opaque or a light fill on the page color. A control
  that floats over the conversation uses `.floatingGlass(.control, …)`.
- "Reduce transparency" makes floating glass opaque by itself; `window_glass` replaces the window's glass with an opaque
  gray.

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
