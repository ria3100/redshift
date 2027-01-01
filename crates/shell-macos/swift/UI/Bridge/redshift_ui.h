// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Functions Rust exports to the Swift UI (src/swift_ui/mod.rs). Values cross as JSON in the
// shapes of crates/protocol/src/contract.rs (Swift: Generated/Contract.swift).

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/// Queues an action from a view. It runs on a later turn of the main run loop. It is about the machine with
/// this ID, or that of the view if it is null.
void redshift_ui_action(uint64_t view, const char *machine, const uint8_t *json, size_t len);

/// Puts UTF-8 on the clipboard.
void redshift_ui_copy(const uint8_t *text, size_t len);

/// Whether an address in UTF-8 that others wrote may be opened. Swift may ask at any time.
bool redshift_ui_can_open(const uint8_t *address, size_t len);

/// The place of the file that a link to `text` in UTF-8 leads to, or that `text` means as code, as
/// UTF-8 with a zero at its end. Null if it means none. Free it with `redshift_ui_free_string`. Swift
/// may ask at any time.
char *redshift_ui_file_in(const uint8_t *text, size_t len, bool is_link);

/// Opens it on a later turn of the main run loop, if it may be opened.
void redshift_ui_open(const uint8_t *address, size_t len);

/// The user sees an image that goes with a message of the session, both in UTF-8.
/// `redshift_ui_show_picture` is called once there is a picture of it.
void redshift_ui_sees_image(const uint8_t *session, size_t session_len, const uint8_t *path, size_t path_len);

/// Tells Rust a view is gone.
void redshift_ui_view_closed(uint64_t view);

/// A UI string in the app's language. `args` is null or a JSON object of Fluent arguments.
/// Free the result with redshift_ui_free_string.
char *redshift_ui_text(const char *key, const char *args);

/// UTF-8 with every character that would not show as its code, or null if it has none. Free the
/// result with redshift_ui_free_string.
char *redshift_ui_visible(const uint8_t *text, size_t len);
void redshift_ui_free_string(char *text);

/// What the screens name keys for.
typedef enum __attribute__((enum_extensibility(closed))) : uint8_t {
    RedshiftShortcutSettings,
    RedshiftShortcutAddProject,
    RedshiftShortcutNewSession,
    RedshiftShortcutSidebar,
    RedshiftShortcutChanges,
    RedshiftShortcutTerminal,
    RedshiftShortcutFindNext,
    RedshiftShortcutFindPrevious,
    RedshiftShortcutNextWaiting,
    RedshiftShortcutStop,
    RedshiftShortcutRunFirst,
    RedshiftShortcutSend,
    RedshiftShortcutSendLater,
    RedshiftShortcutEditLastQueued,
    RedshiftShortcutSendNextQueued,
    RedshiftShortcutChooseEffort,
    RedshiftShortcutUndo,
} RedshiftShortcut;

/// The keys as they are shown, as "⇧⌘D". Free the result with redshift_ui_free_string.
char *redshift_ui_shortcut(RedshiftShortcut which);
/// Whether an `NSEvent` of a key is of these keys.
bool redshift_ui_shortcut_matches(RedshiftShortcut which, const void *event);
/// The same for a choice of a question by its number, which counts from 1. Null if it has none.
char *redshift_ui_choice_shortcut(size_t number);
/// The number of the choice whose keys an `NSEvent` of a key is of, or 0.
uint8_t redshift_ui_choice(const void *event);

/// How often a text is in `whole`, both UTF-8. Writes where the first `room` of them are to `places`,
/// each as its start and its length in UTF-16 units.
size_t redshift_ui_places(const uint8_t *text, size_t text_len, const uint8_t *whole, size_t whole_len, uint32_t (*places)[2], size_t room);

/// What can be completed at an insertion point: from `start`, in UTF-16 units, to that point. It begins
/// with `/` if it is a command, and else with `@`.
typedef struct {
    size_t start;
    bool is_command;
    /// Before the name of a file that takes its place.
    bool needs_space;
} RedshiftTyped;

/// Looks at the text `before` an insertion point, in UTF-8. Returns whether there is something, and
/// writes only then.
bool redshift_ui_typed(const uint8_t *before, size_t len, RedshiftTyped *typed);

// Shells (src/shells.rs). Colors are alpha, red, green and blue, and 0 if there is none.

/// A line on the screen. Its cells are only there if `is_new`; else it looks as the last time that a
/// line with this ID was there.
typedef struct {
    uint64_t id[2];
    /// 0 is the first that is seen. There can be one before it, and one after the last.
    int32_t y;
    uint32_t first;
    uint32_t count;
    /// The cells that are selected, from the first to before the end.
    uint16_t selected[2];
    bool is_new;
} RedshiftShellRow;

/// One that shows something. `text` and `length` say where its character is, in UTF-8.
typedef struct {
    uint32_t text;
    uint32_t length;
    uint32_t foreground;
    uint32_t background;
    uint32_t underline;
    uint16_t x;
    /// Bits: 0 bold, 1 italic, 6 struck through, 7 a line above; 8 to 10 the number of the line below:
    /// 1 single, 2 double, 3 curly, 4 dotted, 5 dashed.
    uint16_t style;
    bool is_wide;
    /// A symbol that can reach into the next cell, which shows nothing.
    bool has_room;
} RedshiftShellCell;

/// One of the places where the text is that the user looks for: cells side by side in a row, from the
/// first to before the end. 0 is the first row that is seen.
typedef struct {
    int64_t row;
    uint16_t first;
    uint16_t end;
    /// The user is at it.
    bool is_current;
} RedshiftShellMark;

typedef struct {
    const RedshiftShellRow *rows;
    size_t row_count;
    const RedshiftShellCell *cells;
    size_t cell_count;
    const uint8_t *text;
    size_t text_length;
    const RedshiftShellMark *found;
    size_t found_count;
    /// Lines of the history and of the screen, the first that is seen, and how many are.
    uint64_t total;
    uint64_t first;
    uint64_t seen;
    uint16_t columns;
    uint16_t cursor_x;
    uint16_t cursor_y;
    /// 0 if there is none or it is hidden, 1 for a block, 2 for a bar, 3 for a line below.
    uint8_t cursor_shape;
    bool is_all_new;
    uint32_t cursor_color;
    /// Of what is under a block.
    uint32_t cursor_text;
    /// If a program chose one for all.
    uint32_t background;
    /// Why something that the user typed did not arrive, for them, in UTF-8. Empty if everything did.
    const uint8_t *notice;
    size_t notice_length;
} RedshiftShellFrame;

typedef struct {
    uint16_t columns;
    uint16_t rows;
    /// In pixels.
    uint32_t cell_width;
    uint32_t cell_height;
    bool is_dark;
    /// The user wants more contrast than usual.
    bool is_strong;
    /// Text, background, and the 16 that have names; each red, green and blue.
    uint8_t colors[18][3];
} RedshiftShellFit;

/// Shows the shell in `view` from now on, and in no other view; `redshift_ui_shell_changed` is called
/// when there is something new. The view stays until `redshift_shell_close`. Returns the ID for the
/// functions below, or 0.
uint64_t redshift_shell_open(const uint8_t *shell, size_t length, void *view);
void redshift_shell_close(uint64_t id);

/// The tab that the terminal shows from now on is that of the shell with this ID, or of none if that
/// is empty.
void redshift_shell_tab(const uint8_t *shell, size_t length);

/// Whether the user is to type into the shell as soon as the view is in a window. True only once;
/// `redshift_ui_shell_take_keyboard` is called if it already is in one.
bool redshift_shell_takes_keyboard(uint64_t id);

/// How the view would show the shell, whenever that changes and it can be seen.
void redshift_shell_fit(uint64_t id, const RedshiftShellFit *fit);

/// The view has nothing of the lines that it drew any more, so the next frame has all of them.
void redshift_shell_draw_anew(uint64_t id);

/// Whether keys go to the view now, whenever that changes.
void redshift_shell_focus(uint64_t id, bool has_focus);

/// What the view is to do about a key.
typedef enum __attribute__((enum_extensibility(closed))) : uint8_t {
    /// It is not for the shell.
    RedshiftShellKeyOther,
    /// Something was typed, so the view follows the end.
    RedshiftShellKeyTyped,
    RedshiftShellKeyNothing,
    RedshiftShellKeyPageUp,
    RedshiftShellKeyPageDown,
    RedshiftShellKeyStart,
    RedshiftShellKeyEnd,
    /// The word that is not entered yet goes.
    RedshiftShellKeyDiscard,
} RedshiftShellKey;

/// The user presses or releases a key in the view; `event` is the `NSEvent`.
RedshiftShellKey redshift_shell_key(uint64_t id, const void *event, bool option_is_meta);
/// The same with a key before the menu takes it.
RedshiftShellKey redshift_shell_key_equivalent(uint64_t id, const void *event);
/// The mouse does something in the view; `event` is the `NSEvent`. The place is in cells from the top
/// left of the screen, with parts of them. Returns whether it was for the program; else it selects.
bool redshift_shell_mouse(uint64_t id, const void *event, float x, float y);
/// Cells side by side in a row, from the first to before the end. 0 is the first row that is seen.
typedef struct {
    int64_t row;
    uint16_t first;
    uint16_t end;
} RedshiftShellSpan;
/// A page that something in the terminal leads to, with its real address in UTF-8.
typedef struct {
    const uint8_t *address;
    size_t length;
    const RedshiftShellSpan *spans;
    size_t span_count;
} RedshiftShellLink;
/// Returns whether there is one at the place, which is as for the mouse. What it points to is there
/// until the next call. A click with Command opens it, without the view doing anything.
bool redshift_shell_link(uint64_t id, float x, float y, RedshiftShellLink *link);
/// What the user selected in the view. The last two copy it, and put it into the message.
bool redshift_shell_has_selection(uint64_t id);
void redshift_shell_select_all(uint64_t id);
void redshift_shell_copy(uint64_t id);
void redshift_shell_quote(uint64_t id);
/// The user looks for a text in the view, in UTF-8. Without one that ends.
void redshift_shell_find(uint64_t id, const uint8_t *text, size_t length);
/// Goes to the next place, or to the one before.
void redshift_shell_find_beside(uint64_t id, bool forward);
/// Whether the field for that has the keyboard, whenever that changes.
void redshift_shell_finding(uint64_t id, bool is_finding);
typedef struct {
    /// What was looked for, in UTF-8.
    const uint8_t *text;
    size_t length;
    uint32_t total;
    /// Counts all from 1; 0 if there is nothing.
    uint32_t number;
    /// The user was taken there. Then `line` is what is there, in UTF-8.
    bool is_moved;
    const uint8_t *line;
    size_t line_length;
} RedshiftShellFound;
/// Returns whether there is something new, once the last frame is another. What it points to is there
/// until the next call.
bool redshift_shell_found(uint64_t id, RedshiftShellFound *found);
/// The same as `redshift_shell_mouse` with the wheel. `line` is how many points a line is high. The view
/// scrolls if it was not for the program.
bool redshift_shell_wheel(uint64_t id, const void *event, float x, float y, double line);
/// The user enters a text in the view, by pasting it or with an input method.
RedshiftShellKey redshift_shell_text(uint64_t id, const uint8_t *text, size_t length, bool is_pasted);
/// Whether the user is in the middle of a word that an input method makes, whenever that changes.
void redshift_shell_compose(uint64_t id, bool is_composing);
/// The user has read the notice of the frame.
void redshift_shell_close_notice(uint64_t id);

/// Has the line `first` of all be the first that is seen, or has the view follow the end.
void redshift_shell_scroll(uint64_t id, uint64_t first);
void redshift_shell_scroll_to_end(uint64_t id);

/// Takes in what came, when the view is to draw. Returns 0 if the frame is as the last one, 1 if it is
/// another, and 2 if the view is to ask again soon. What it points to is there until the next call.
uint8_t redshift_shell_frame(uint64_t id, RedshiftShellFrame *frame);
