# Accessibility, keyboard, and motion

## 1. Keyboard navigation

**Idea**: every action must be possible without a mouse.

- **Menus and shortcuts**: every action can be invoked from the menu bar, and frequent ones have shortcuts (`menu.rs`).
  Which keys do what is in the table of `shortcuts.rs` only; a tooltip or a text takes them from there (`Shortcut` in Swift).
  Don't change the meaning of standard shortcuts.
  ⌘Z right after archiving or snoozing undoes that, also in a field, until another key or a change of a text. The Edit menu
  has an item of its own for it then, with the key; Undo of the fields has the key at all other times.
- **Input fields**: Return commits, Esc cancels or closes.
- **Focus movement**: Tab moves through controls in order, and Shift-Tab back, out of fields for several lines too;
  Option-Tab types a tab there. Whatever the mouse can press takes the focus and shows the focus ring that fits its
  shape. A list that can get long, such as a diff, a conversation or tabs, is one stop: arrows go through it. `ListKeys` has the
  keys, and `.listStop` makes a part show the ring without having the focus.
- **Scrolling**: a key that moves the focus scrolls the part into view; a click never does. System controls need
  `.revealsFocus()` for it (`SettingsRow` has it), the design system's parts do it with their ring. Moving away from the end
  of a conversation stops following it, moving within what shows there does not.
- **Order**: a scroll view next to other parts gets `.focusSection()`. Without it, Tab mixes the rows that are scrolled
  away with the parts above and below.
- **Going back**: after a sheet, the part that had the focus has it again. AppKit does this as long as the part is
  there; when it went away behind the sheet, the message field takes the focus (`takesLostFocus`).
- **Keyboard navigation**, a system setting, is off by default: Tab then moves only between text fields, and stays in one that
  is alone. Check with it on as well.
- Both windows recalculate their key view loop by themselves (`autorecalculatesKeyViewLoop`), since their parts come and go,
  the main window's in several hosting views. Without it, Tab leaves out panels, Shift-Tab what was added, and the settings
  let nothing out of a pop-up button.
- That does not notice a control that SwiftUI draws by itself, such as a button of the design system. So the loop is also
  recalculated right before Tab or Shift-Tab moves the focus, in both windows and their sheets (`cocoa::keep_tab_order`),
  but not while text is being converted. A part has nothing to do for it.
- In a shell, Tab and ⇧Tab are for the program. ⌃Tab goes to the next control and ⌃⇧Tab to the one before, as macOS has it
  for fields that take Tab.
- If a control goes with the focus, its part decides who has the focus next: in the settings, the switch that the button
  belongs to.

## 2. VoiceOver

- Standard controls and the design system's parts are read as they are. Something drawn in a screen needs a label, a
  role (a `Button`, or traits) and, for a choice, its selected state.
- A view that handles presses itself (a gesture, or a hosting view that takes the mouse) needs an accessibility action
  that does the same as a click: `.accessibilityAction`. Combining or ignoring children drops the ones they had.
- A row with a menu offers Show Menu, and buttons that appear only under the pointer are named actions of the row.
- Each row of a list conveys its name and whether it is selected. Don't put the role in the name.
- Hide decorative images (`.accessibilityHidden(true)`). A fully transparent control leaves the accessibility tree, so show
  controls revealed on hover whenever VoiceOver or Full Keyboard Access is on. A copy button on each code block would be
  too much: it shows where the keyboard is, and Copy is a named action of the code.
- SwiftUI builds a hosting view's accessibility tree only once an assistive app asks for it, so check with one on.

## 3. Display settings

| Setting | SwiftUI | Rust (`NSWorkspace`) | What to do |
|---|---|---|---|
| Reduce transparency | `accessibilityReduceTransparency` | `accessibilityDisplayShouldReduceTransparency` | floating glass and materials turn opaque by themselves; `window_glass` does it for the window's glass and the panels on it; own translucent fills must too |
| Reduce motion | `accessibilityReduceMotion` | `accessibilityDisplayShouldReduceMotion` | drop movement and scaling, or fade instead; the `Motion` roles do this |
| Increase contrast | `colorSchemeContrast` | `accessibilityDisplayShouldIncreaseContrast` | stronger separators and light fills; `Fill` does this, with `.selectedEdge(in:)` around `Fill.selected` |
| Differentiate without color | `accessibilityDifferentiateWithoutColor` | `accessibilityDisplayShouldDifferentiateWithoutColor` | never convey state with color alone, whatever the setting |

`REDSHIFT_DEBUG_ACCESSIBILITY` (`contrast`, `opaque`, `still`) draws screens as with these settings on, and the window's glass for
`contrast` and `opaque`.

## 4. Motion

- Use animation only to communicate a change of state, with the roles of `Motion` (0.15 or 0.25 s).
- When "Reduce motion" is on, movement becomes an instant switch or a fade.
- Don't make the user wait for an animation to finish: accept the next action even mid-animation, and turn back from where things are.

## HIG

[Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility),
[Keyboards](https://developer.apple.com/design/human-interface-guidelines/keyboards),
[VoiceOver](https://developer.apple.com/design/human-interface-guidelines/voiceover),
[Motion](https://developer.apple.com/design/human-interface-guidelines/motion)
