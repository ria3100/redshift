# Window, sidebar, chat and changes

## 1. The window

- One window (`app.rs`). One piece of frosted glass (`window_glass.rs`) lies behind everything and shows what is behind the
  window, a little more of it while the window is inactive. The sidebar and the top bars lie on it without a background of their own.
- The chat is a panel on the glass: `.panel()` (`Panel.swift`: a dense layer of the window color), panel radius, 8pt from the window's right and bottom edges, and
  from the left one when the sidebar is hidden. **No line anywhere between glass, sidebar and chat**; the split view's
  divider is clear and only drags. Between the chat, the third column and the terminal the whole 8pt gap drags. At the
  sidebar only its edge does, since its scroll bar lies beside it.
- The top bar is 40pt; its content is centered on the window's own buttons (16pt from the top), and leaves 80pt for them.
- Sidebar 240–460pt wide (300 by default). ⌃⌘S and the button beside the window's buttons hide it. The top bar above it
  has nothing else.
- The third column shows the changes or what a bot was asked, one at a time; closed at every launch, at least 320pt
  wide and 480 when it first opens. ⌘D and the button at the right end of the chat's top bar open and close the changes.
  What a bot was asked has no button there: its row in the chat opens it.
- The terminal (section 5) lies below the chat and the third column, not below the sidebar, and can be open with either.
  Closed at every launch, 270pt high when it first opens and at least 120; its height is remembered. ⇧⌘D, ⌃` and the button
  beside that of the changes open and close it; in a bar below 640pt that button is in the run menu instead. The chat
  keeps 300pt under the window's title bar, so the terminal gives way first.
- The message field grows to 10 lines, or to as many as the chat has room for, and scrolls beyond that.
- Closing the window keeps agents working; the Dock icon brings it back. Quitting while work goes on asks first. Return
  stands for quitting once it is done, and “Quit Now” is red and has no key. At a logout only “Quit Now” and Cancel are
  there, and Return cancels. While changes cannot be saved, the question says that they would be lost. If nothing else goes
  on, it has only “Quit” and Cancel, Return cancels, and a logout does not ask. If only programs in the terminal
  run, it asks whether to quit, and there is nothing to wait for.
- A sheet or a dialog does not hold up quitting. If something in it was changed, a question comes over it, after that about
  the work: “Discard” is red, and Return keeps the text, the sheet and the app. Every sheet with fields has `holdsText`, and
  asks by the same answer when it is cancelled (`asksToDiscard`). If Redshift was stopped from elsewhere, the question says
  that it starts again if the text is kept. The sheet stays with its text if the host is started again.
- While the app waits for that, a line at the top of the chat's panel says so (`Departure.swift`), whatever is selected. It
  says too if a session waits for the user, with a button that goes round those, if a program runs in the terminal that the
  question did not name, if changes cannot be saved, or if a dialog is open. The same line is
  there for an update.
- Delete and Remove from Redshift are disabled while the session, or one of the project's, is being deleted or starts over.
- Without the host (`Connection.swift`), what shows is dimmed and disabled after half a second (`.needsHost()`), and a line
  above the field says that it connects again. The field stays as it is, but does not send. Text that may have been sent
  is back in its field, with a line that says so until it is closed or something is sent. In a panel only the content is
  dimmed, not its background, so that all panels stay alike.
- While the host does not answer, a line at the same place says so, and nothing is dimmed: what the user does arrives
  once it answers. After 20 s an alert asks whether to wait, which is the default, or to stop and restart. Who waits
  finds that as a button in the line.
- Another build of Redshift that still has the data is named with the place of its app. Ending it is never the default,
  and is asked for once more with the number of agents that it stops.
- An update asks the same way as quitting, with the same three buttons and keys: “when done” is the default, and after
  Cancel nothing is updated until the user asks for it again. While it waits, Sparkle has no window open, and “Check for
  Updates…” asks the same again. If only commands that never end run, they are named and Return updates; if changes
  cannot be saved, Return cancels. Either is one question.

## 2. Sidebar (`Sidebar.swift`, `SidebarHeadings.swift`, `SessionRow.swift`)

From the top: two tabs, the list of the chosen one, and a bar at the bottom. The host decides under which
heading a session stands (`core/sidebar.rs`), `crates/screen/src/sidebar.rs` makes the lists and keeps what is open, and
Swift only draws them. Headings are plain, groups are set apart by spacing only, without lines.

- **Language**: the visible labels are in English in every language (tabs, headings, states, times as `3h`), with strings of
  their own (`sidebar-…`) in both catalogs. Tooltips, menus, alerts and what VoiceOver reads are in the user's language.
- **Tabs** (`SidebarTabs`): Inbox and Projects, also in the View menu, where choosing one shows a hidden sidebar. The
  last one is kept. Changing it changes neither the open session nor what is being written. While Projects is shown, a blue dot
  (`StatusColor.waiting`) on Inbox says that a session calls the user; its label says it too.
- **Inbox** has the sessions of all projects: Needs You (asks, failed, was cut off, waits to be pushed), Done (not seen), Working,
  Sessions, Inactive, Archived. An empty heading is not shown, but Sessions always is, with a plus that asks for the
  project if there are several. What stands for the project is at the left of each row. ⌘J goes through Needs You and Done.
- The selected session keeps its heading and its place until another one is selected.
- **Projects** has a heading for each project, with its sessions, Inactive and Archived, and “Add Project” at the end. The
  rows are not indented: they begin where the project's icon does.
- No session is listed twice in a tab.
- **Other machines** (`MachineMark`): what is on another machine has the symbol of a display, and nothing stands for this Mac. In
  Inbox it is before the branch. In Projects it is after the name of the project, with the name of the machine if there is room for both,
  and the rows below have none. A bot has it at the right, where “…” comes with the pointer, and a schedule before its times. The tooltip and
  VoiceOver name the machine, with its address if two have the same name.
- **Going to a session of another machine**: its row is selected at once. The conversation from before stays for up to 0.3 s, then only the
  title shows (`Blank.swift`) until the other one comes; no other session of that machine shows meanwhile. The keyboard goes to
  the new message field if it was in the old one. Each machine keeps its scroll position and its fields. Without a connection the
  conversation stays as it was last, and what is sent is back in its field with a line that says why.
- **Going through the sessions** (⌘J, ⇧⌘[, ⇧⌘], ⌘1 to ⌘9, and the next one after one was put away) goes by the rows as they show, whatever
  machine they are of. Those of a machine without a connection are passed over, and their numbers cannot be chosen. The keys also lead
  away from a session whose machine is not connected.
- **A session that is begun on another machine** shows once its host has it; until then the chat stays as it is. If the user goes
  elsewhere meanwhile, they stay there. The menu for removing a project lists those of all machines, with the name of the machine.
- **A sheet of another machine** has the name of the machine above its title, whatever is in front. Without a connection it says so there,
  nothing can be saved, and what was typed stays; it can be closed. The plus of bots and of schedules asks for the machine if there are
  several (`AddOnHost`). New Schedule in the menu bar is for this Mac.
- **The same repository on several machines** is one heading in Projects, with the name and the icon of the copy on this Mac. The heading
  has no mark then, but each row of another machine has. Its tooltip lists where the copies are. Its plus asks for the machine
  (`PlusMenu`), and “…” has the menu of each copy under the name of its machine. “Show the same repository as one project” in the
  settings of the machines turns that off; it shows once there is another machine.
- **Order**: projects and sessions by the last message of the user. Working agents move nothing.
- **Headings** (`FoldHeading`) are 28pt: a chevron after the name, except for Inbox's Inactive and Archived, which have it in
  the column of the icons. A click folds, and that is kept. The number shows while folded, for Inactive and Archived always. The
  plus is always there; “…” shows with the pointer or the keyboard, and has the same menu as a right click (`MoreMenu`).
- **The bar at the bottom** (`SidebarBar`) stays while the list scrolls: Settings and Schedules, each in the middle of its half,
  32pt with a symbol of 16, without names, background or line. A blue dot on the clock, set off from it, says that something keeps a schedule
  from running; label and tooltip say it too.
- **Schedules** take the place of tabs and list. The bar is then “← Back”, and Esc does the same where nothing else has a use for it
  (`LastCancelButton`). Selecting or beginning a session, also by ⌘J or ⌘N, goes back too, and so does every launch.

- **Bots** are at the end of both tabs, a row each with symbol and name, the description in the tooltip. A click starts a session with that bot in the
  current project; editing, its memory, its schedules, showing it in the Finder and deleting are in its menu. The Session menu has
  the first two for the bot of the session (Edit Bot…, Bot Memory…); the editor shows a hidden sidebar, which it is on. Bots have
  no color of their own; the symbol tells them apart.
- **Bots of the project** come first, with a small folder after the name. If one of the user's own has the same name,
  both are there, with the project's name and "yours" after the name in its place. A bot whose folder cannot be used is gray with a warning triangle, and its tooltip says why.
- **Agreement** (`BotAgreement`): before a project's bot is used for the first time, and when one of its files has
  changed, a sheet lists `SOUL.md` and every file of its skills and shows the chosen one as plain text, with hidden
  characters as codes. The text keeps its height so that the list does not move. The button that agrees has no key; Esc
  cancels.
- The bot editor asks where a new bot is available: in all projects, or in this one, which makes a folder. If something was entered, Cancel and Esc ask
  as in the schedule editor (`asksToDiscard`). The first
  paragraph of the instructions is the description, so it has no field. Agent is Not Set at first; the menu of models shows once one
  is chosen. An agent that cannot be used is off with the reason, as in the schedule editor. For a bot of the project a line says that
  this is set on this Mac only. The instructions have room for a page and scroll; in a low window they get lower, so that the
  buttons show (`withinWindow`). The same goes for the notes of the memory. The editor stays open with the reason when the
  file cannot be written.
- **Memory** (`MemoryEditor`, on the chat, which is always there): the notes as text, a line each, and a menu for the
  topics when there are any. A topic is deleted when the sheet is saved, and until then that can be undone. What a
  session remembers meanwhile is kept.
- **A project whose folder is gone** has "Choose Folder Again…" in its menu in the place of "Show in Finder". Showing or
  copying that folder says that it was moved or deleted, with the same button. The card of the last turn has it too, if that could not begin.
  It opens the panel for a folder; what is refused has a dialog with the reason, and a folder that nothing is known to compare with is asked about, as is one
  that would cut worktrees off, with the names of their sessions. Cancel is the default.
- ⇧⌘[ and ⇧⌘] go to the previous and the next session that the chosen tab shows, from top to bottom and round again
  (`Workspace::beside`), past what is folded.
- ⌘1 to ⌘9 go to the first nine of the same list, counted from the top with the selected one. They are listed under
  "Go to Session" in the Session menu, off where there is no session of that number.
- **Rename…** in the same menus asks for a name in a dialog, with the present one selected. The given name stands
  everywhere before the automatic one, which goes on by itself and comes back when the field is left empty
  (`Session::name`). It is off until something was sent. The branch and the folder keep their names.
- A session's menu, and the Session menu, copy the path of its folder and show it in the Finder. Both are off while its
  worktree is not made yet or was deleted (`Workspace::folder_to_show`); on another Mac only the path can be copied.
- **Inactive** has the sessions whose age is a day or more and where nothing goes on, waits, is new or is unsent. The one where something
  happened last comes first.
- **Archived** has the last one archived first, and the time in a row is when it was archived.
- Both are there only if they have sessions, start folded and stay as the user leaves them. The selected session is not hidden by them
  when it gets there. VoiceOver says how many sessions there are and whether the list is expanded.
- **Snoozed** sessions stay where they are, with a moon and how long it still takes in place of the age; the tooltip has the time. The time can be chosen
  in an alert with a date field.
- **Mark as Unread** is in the same two menus, before Archive. It gives a row its Done or Failed back, also while the
  session is on the screen; a click on the row takes it away. It is off unless the last request ended by itself, and
  while the row says something else.
- Archive (⇧⌘S, which also brings back) and Snooze are in a row's context menu and in the Session menu, off when they do not apply. Archiving the
  selected session selects the next one that the sidebar shows, round again, as deleting does; never one in a closed
  list, an archived or a snoozed one. While commands run there, the
  item is called Archive and Stop Commands, and so is the button after a merge.
- After either, a note says so for 5 s, with Undo (`PutAway.swift`), above the bar at the bottom of the sidebar: over no row, in both
  tabs and beside the schedules. That commands and terminals were stopped and do not come
  back stands beside it in the text color, and is never cut off. While the sidebar is hidden, the note floats in the lower left of the chat, on
  reading glass over the composer. Once undone it goes, unless some had changed: then it says how many stayed.
- **Several sessions** are picked with ⌘-click, and with ⇧-click all from the last one picked, in the order of the rows that show. The open
  one is picked with the first. Picked rows are filled and have an edge in the accent color; the open one is not filled then unless it
  is picked. ⌘↩ and ⇧↩ do the same on a row that has the keyboard, ⌥⌘↑ and ⌥⌘↓ from anywhere, and VoiceOver has an action on each row and says
  how many are picked. The context menu of a picked row, and the same items of the Session menu, are for all of them (`PickedMenu`): each says to how
  many it can be done, and the others are left out and told of in the note. One Undo brings all back. Deleting
  asks once and says how many go, what is stopped, and how many worktrees stay because something would be lost with them; those who are not
  deleted stay picked. The menu of a row that is not picked is for
  that one, and the others stay picked. Esc leaves them, as do a click on a row, going to another session, the other tab, the schedules,
  hiding the sidebar, and what was done to them.
- **Project headers** have the full path as the tooltip, and count the inactive sessions too while folded.
  A small spinner before the plus, "Checking worktrees", stands there while the question about removing the project takes
  longer than usual; Remove Project… and the project in File > Remove Project are off meanwhile. A schedule whose sessions are to be deleted shows the same after its
  bot's name and in its editor.
- **What stands for a project** is `ProjectIcon(id:monogram:)`: its icon, or two letters (`Monogram`) without one, 18pt with
  a corner radius of 4pt in both cases. VoiceOver skips it, as the name is beside it.
- **Session rows** have two lines. The title (14pt) has the first for itself. In the second are the branch with its symbol, small and
  in the secondary color, then the marks of commands, workers and the pull request, and at the right end the state or the age. A session in the project's
  folder has the branch of that folder; one in a worktree has a folder with a branch in its corner as the symbol (`WorktreeSymbol`).
  Without Git the place stays empty, and the row as high. What is asked for, whether it works in a worktree or in the project's folder, the bot and the agent (Claude Code is not named)
  are in the tooltip and read by VoiceOver. The title is semibold while the session calls the user (`needs_user`).
  The number of the pull request is a button of its own, for the keyboard and VoiceOver too: it goes to the session and opens the panel with
  its pull request (`PullButton`), as does an item of the context menu. With ⌘ or ⇧ it picks the row, as anywhere on it.
  A title that does not fit ends in "…", a branch has it in the middle; state, times and marks always show, and the tooltip has the whole of each name. No text
  in a row has a fixed size that it could outgrow: one row that is too wide moves the whole sidebar out of view.
  It is the start of the first message until the agent that names the branch gives a better one; a session without a
  worktree of its own keeps it.
- **State** (`States.swift`): a short word and a dot of 7pt at the right end of the second line, both in the
  color of what the state means (`StatusColor`). The host says what it means (`StateMeaning`); the screen has the words and the colors. The dot has
  no other shapes or sizes. It blinks while the agent works, but not with Reduce Motion. The whole of what the word says is its tooltip and what
  VoiceOver reads, once. An idle or snoozed session has neither. When there is no room, the word stays and the branch gives way.

  | Meaning | Color | Words |
  |---|---|---|
  | failed | red | Failed, Not fixed (the watch gave up) |
  | done | green | Done (and not seen yet) |
  | waits for the user | blue | Approval, Question, Waiting, Cut off, Resume?, To push, Paused (the watch), Unfinished (starting over), Snooze over |
  | works | yellow | Working, Stopping |
  | only told | secondary | Until reset, PR ended |
- **Commands**: a small terminal symbol before the state mark while one runs, red and filled after one failed unseen. It
  never takes the place of the agent's mark.
- **Workers**: a small person in a circle and their number in the same place, only while they work.
- Each project ends with a quiet New Session row (24pt).
- Text on the glass uses `.materialInk()`, in the secondary color `secondaryTextOnGlass`.

## 3. Chat (`Chat.swift`)

- One column of at most 760pt, centered. User messages are bubbles on the right; the agent's text has none.
- What the agent did between two texts is one row ("Ran 2 commands · Changed 2 files") that opens to the calls. A
  red cross follows it if the last of them failed; the agent went on after one before it. Under each
  call is what came of it: 4 lines of an output's start and 6 of its end, 14 lines of a change, or which lines were read;
  a gray row in the gap shows the rest, or says how many lines were not kept. Opening keeps the row where it is. While it
  works, the running call shows under it. Paths inside the project are shown from its folder on.
- **Quotes that went with a message** (`SentQuotes`) are cards in its bubble, under the text, closed at first: the place and who wrote it, with a chevron.
  What the user should know of one, as that its writers are not confirmed, shows while it is closed too. Open, it shows all that the agent got, as plain
  text that does not scroll by itself. A search that goes to a place in one opens it. Each is a stop for the keyboard after the message.
- **What the app asked** (`RequestRow`) is a gray row that opens to the whole message: with an eye, "Request from the watch",
  with a clock, "Request from a schedule", with a tray, "Report from Workers", or with a play symbol, "Resumed after the usage limit" or
  "Continued after being cut off".
  It is the app's and not the user's, so it is no bubble.
- **Work that did not end**: "You stopped the agent" with a stop symbol. If the app quit or crashed, the row has a power
  symbol, says which it was, and has "Continue Work" as long as nothing else was said, also in the Session menu.
- **Bots in a message**: `@` lists the bots before the files, with their symbol and, before the description,
  whose each is: "Your Bot" or "Bot of shop". A chosen one is marked in the text, in the composer and in the bubble, with a
  light gray fill; its tooltip and VoiceOver say "Your Bot" or "Project’s Bot". If the user typed a name that one of their
  bots and one of the project have, an alert asks which one before the message goes, once for it and its comments.
  Elsewhere a bot's name has an addition only if another has the same name: "Review (shop)", "Review (yours)". Before a message goes to a project's bot for the first time, the agreement sheet says "Agree and
  Send"; Cancel puts the message back. A comment on a line works the same: its bots are marked in its field and its card,
  and are agreed to with the message that it goes with. The comment stays when the user cancels.
- **An errand** (`ErrandRow` in `Errands.swift`) is one row with the bot's symbol: "Request to “Critic” · Working for 2m",
  with a stop button after it while the host says that it can be stopped alone, then
  "Request to “Critic” · Done in 2m" or how it ended, and small the agent and
  model if the bot has others than the session ("Codex · GPT-5"), and what was remembered. Where that does not fit, these
  go below, and only the name is cut: the state always shows. The tooltip has all of it. An answer that the agent does not have yet is
  a second, small line. It is no session in the sidebar and has no notification of its own.
- **A Worker** has the same row with a person in a circle, or the symbol of the bot that it is: "Request to
  Worker “Fix the cart” · Working for 2m", its title in quotes, with the same stop button; then how it ended. A report that the agent does not have yet
  is the second line. While only the Worker works, the last row says "Waiting for the Worker for 2m".
- **The agent's own subagents** have no row. While only they work after the agent's turn, the last row says "Waiting for
  subagents for 2m", also for a workflow, the sidebar shows the session as working, and the button stops them. A Worker or
  a bot that works comes first in that row.
- "Worker" and "Coordinator" are names: with a capital, and in Latin letters in Japanese. The session's agent is the
  Coordinator only where it is about its Workers, and "the agent" everywhere else.
- The time a request took is one row at its end, with its changes; the turns in between have none. After the time comes how
  many tokens it took, if all of it is known: in the same quiet text ("12.4k tokens"), and a button of its own that shows the
  kinds in a popover (`Tokens.swift`). What was read from the cache is there below the total, marked as not part of it. In
  the list the number is a stop before the changes; Esc closes the popover first. VoiceOver says the exact number.
- The row opens **the errand's panel** (`ErrandsScreen`), whose bar has the bot's name, a menu of all errands if there are more,
  and a close button. Under it come the state (a dot and a word as in the sidebar, with the time it takes or took), the request, the changes it was given in one row that opens, and the bot's
  work with the same rows as the chat. That of a Worker has its title, a stop button while it works, and all that it was
  told, one after the other; the menu has each Worker once. The panel is only for reading: approvals show in the chat. It closes with a session that has none.
- What a bot **remembered** is a row of its own, never folded into the others: "Remembered", the note in full, the topic
  if there is one, and a button that opens the memory. What could not be kept is told the same way with the reason.
- **Find** (`FindBar` in `Find.swift`; ⌘F): a glass bar at the top right of the chat with the field, "3/12" or
  "No matches", the previous, the next and a close button. The first place is the nearest one upwards from what shows, as
  the user mostly looks for what was said before. Return and ⌘G go to the next, ⇧Return and ⇧⌘G to the previous, round at the
  ends; Esc closes and goes to the message field. ⌘F again selects what is in the field. What an input
  method composes is not looked for until the user accepts it. Wide code and tables also scroll sideways to the place. All places are marked yellow, the
  one the user is at orange with black text, and its row has an orange frame. These two colors are only for this: a fill
  of the text color could not be told from inline code. While it is open the conversation has room at the top for the bar.
  VoiceOver reads the place and its text when the user typed or moved, not when an answer changes the count. It closes when another session is selected.
- **Find in a terminal**: while the keys go to a terminal or to its bar, ⌘F, ⌘G and ⇧⌘G are for that (`ShellSearch` in `Shell.swift`).
  The same bar shows at the top right of the terminal, and its field says "Search terminal". The history is searched too. Places are
  marked in the same colors, and one that is not seen is scrolled to the middle. Output goes on meanwhile and moves nobody. Esc goes
  back to the terminal; another tab ends the search.
- The view follows new text until the user scrolls away, opens something or goes up by key; a round button goes back to
  the end.
- **Only the rows around what shows are placed** (`RowList` in `Conversation.swift`), so a long conversation costs no more
  than a short one. `RowsLayout` puts them around one row whose place is given, and leaves room for the others: as high as they
  were drawn, or a guess. Which row that is changes as the user scrolls; its place then comes from the layout (`RowPlaces`), never
  from what a view measured, which is rounded to pixels and would move everything a little each time. So rows come and go without moving what shows or changing the whole height, which the momentum of
  a scroll and the scroll bar would not bear; the room is corrected only while nothing scrolls. When the width changes, the row
  at the top of what shows stays, at the same part of its height. After a leap by the scroll bar nothing shows for a moment.
  Text that was selected is no longer when its row is more than three heights of the view away. What a row has to remember
  belongs in its `RowModel`, not in its view. No `LazyVStack` here: it can lay itself out without end when rows come while it
  is scrolled.
- **Rows that are not here yet** (`RowList.earlier`, only on another Mac): they are asked for as soon as fewer than 1.5
  heights of the view are left above. What shows stays where it is when they come. A capsule at the top says "Loading earlier
  messages…" while the user is at the top or waits to get there. ↑, ⌥↑ and Home that lead to something that is not here ask for it
  and go there once it is; scrolling, another key or a new message calls that off.
- **Keyboard**: the conversation is one stop for Tab (`ListKeys`). ↑ ↓ go through everything in it that can be pressed, a code
  block's Copy too, ⌥↑ ⌥↓ through the user's messages, → opens, ← closes (from inside the row's own button first), Return or Space
  press, Esc goes to the message field. Home, End, Page Up and Page Down scroll. The first time, it begins at the lowest thing
  that shows. Going up stops following the end, ↓ after the last thing goes there. Approvals and questions are not part of
  it: each of their buttons is a stop for Tab. The errand's panel is the same.
- **Copying**: the row where a turn ended has a button for the answer, which is what the agent said after the last of its
  work, as Markdown (`Timeline::answer`; the host sends it, as the screen may not have all rows). Every copy button is a
  `CopyButton`, a check for a moment once it is pressed, and VoiceOver says "Copied". `front::copy` alone writes to the
  clipboard.
- **Links** in Markdown are only pages (`http`, `https`) and mails. An address of another kind, or one that looks
  like another (a user name before the host, hidden characters) stays as the text it is, with no sign of a link. A tooltip
  over a link says where it leads (`LinkedText`).
- **Files in a reply**: what an agent links to without a scheme, and code that looks like a file (`src/main.rs:12`, not
  `cargo test` or a name alone), are links too, but not in what others wrote on GitHub. A press shows the file in a
  window of its own (`Preview.swift`), whose title is where the file really is. Esc, Space and ⌘W close it. Pictures, PDFs, films and sound look as in Quick
  Look, everything else is text. Nothing there opens or runs the file, so it is not the panel of Quick Look. If it cannot be shown, the line over the composer says why.
- **Question card**: in the timeline, last. Each question with its choices (round marks for one, square for several) and
  a field for another answer, then Skip and Answer, which waits until every question has an answer. What is filled in
  stays while the user looks at other sessions. The composer's placeholder says that a message answers too, if it would.
  ⌃1 to ⌃9 take the choices of one question, which has the keys beside them: the one with the keyboard, else the next without
  an answer. After a question with several choices the keys stay until the user answers another. They go by the place of the
  digit, work while the keyboard is in the chat and nothing is composed, and never send. Return sends: in a field of the
  card its answers, and in the empty message field all of them, once every question has an answer, nothing is attached and
  the questions showed for 0.6 s; the placeholder says so then. It never answers an approval. All of this is decided in
  `crates/screen` (`questions.rs`); Swift keeps only the text of the fields.
  The choices of a question are one stop for Tab, also without the system's Keyboard Navigation: ↑ ↓ go through them, Space
  takes one, Return does what it does in the empty message field, and Esc goes there. It begins at the choice taken, or the first. When the card goes, the
  message field has the keyboard.
  Session > Answer Question has the same question with its choices, Previous and Next Question, Answer and Skip, without
  keys. Skip and Answer are for the whole card.
- **Approval card**: in the timeline, last. What is asked, then all of the command or change, then Deny, Allow and a
  menu with Allow for This Session, which says what it covers: the agent's rules, only this same command, or edits in
  the folder and where not. No key equivalents; no input until its buttons were in view for 0.6 s. That of a bot on an errand has the bot's
  name, that of a Worker "Worker" and its title, and the menu covers only the errand. The texts for bots and Workers are
  keys of their own, since only their names are in quotes.
- **What was said before**: ↑ in an empty composer brings back the last message, ↑ again the one before, ↓ the one after and
  at last the empty field. In a text of several lines ↑ and ↓ move first, and go on from its first and last line. A change ends it, and what
  the user writes is never replaced. The list of completions and an input method have the keys first, and a name at the end of
  what came back opens no list. Files and comments do not come back, and with either in the composer, or a question that waits,
  nothing does.
- **Composer**: grows with its text. Return sends, ⇧Return breaks the line, and keys never act on text an input method
  is composing. Empty while the agent works, its button stops; with text, it sends. Below: branch, approval mode, whether to use Workers, who
  works, model, and how much it thinks if the agent has told the choices (⇧⌘E opens them). Until the first message, a menu in place of the branch chooses a new worktree or the project's folder,
  and who works is a menu of the agents. One that needs setup is off in it, with the reason under its name; the last item opens the settings.
  In a session with a bot, one that cannot work as a bot is off in the same way.
  If the chosen agent needs setup or cannot work as the bot, its name has the orange warning triangle. A model the agent no longer lists shows its ID. The detail under "Accept edits" says what goes without asking with this agent: edits, only those in the folder, or also commands in a sandbox. The default one
  has the name of what it turned out to be in parentheses, once the agent told it.
- **Go to Message Field** (⌘L, in the View menu) takes the keyboard to the composer from anywhere, also from a shell, the changes or
  the settings. It is off while no session is chosen.
- **What sending does to approvals** stands in one line over the composer, also when it has text: that it denies them (the
  button is then "Deny and Send"), that it answers the question, or that something came while the user wrote and stays,
  with "Deny and Send" in the line. Without text, the line counts the approvals out of view, with "Show". The meaning never changes with time.
  The Session menu has Allow, Deny and "Go to Approval or Question", without shortcuts. That only scrolls to an approval; without one the keyboard goes to the
  choices of the question. The first two are for the oldest
  approval, and off until it was in view for 0.6 s.
- **Whether to use Workers** is a menu of three with a line under each: "No Workers", "Workers when useful", "Always
  Workers". It is off while anything works, and says why. Agents that cannot have Workers have no such menu.
  If it shows only when the agent starts that there can be none, a line in the conversation says why, once.
- While changes cannot be saved, a line over the composer of every session says so, with what the user can do if the disk is
  full. Without a selected session it is at the bottom of the panel. It goes by itself.
- When the agent and its Workers went back and forth many times, a line over the composer asks whether to go on, with "Stop
  Here" and "Continue". The Session menu has "Stop Worker", which reads
  "Stop Bot" while a bot works, and "Continue with Workers".
- When the row below does not fit, the names of the place, the approval mode and the choice about Workers go (VoiceOver still reads them) and a branch is cut in
  its middle; if that is not enough, agent, model and thinking get a line of their own.
- **Room in the conversation** (`ContextLabel` in `Context.swift`): "Conversation 85% full", before the agent (in a narrow chat in the line above), only from 80% on, and
  in the red of what failed from 90% on. The tooltip and VoiceOver have the tokens, and where the agent summarizes by itself if it
  tells that. A summary leaves a line in the conversation, "The conversation was summarized".
- **Usage** (`UsageButton` in `Usage.swift`) is a small ring and the highest percentage, last in the row; orange from 90%. Its
  tooltip and VoiceOver name every window. Pressing it opens a popover with each window's percentage, bar and reset, the
  models it is for if not all, and when the values are from. Without a value it is not there. The button takes only the
  values and an action, so it can be put anywhere.
- **A usage limit** (`LimitNote` in `Limit.swift`) has a line over the composer with the reset and "Resume After Reset", then with
  the time it resumes and "Don't Resume". After a restart it asks, with both. Before the reset there is also
  "Try Now", after it "Resume Work". The line is away while the agent works. The turn's card is titled "Usage limit
  reached" with a gauge, not in red. The Session menu has the same actions with the same names.
- **A lost conversation** (`Lost.swift`): when the agent has no record of it, the turn's card says so, and a line over the
  composer has "Continue in a New Conversation", also in the Session menu, and that part of what was said is given to
  it. Messages wait in the queue until then, whose title says so, without Send Now; only messages that do not need the
  lost conversation, as the first, have the arrow to start over. The row "Continued in a new conversation, …" opens to all that was given,
  like what the app asked.
- The title of a failed turn's card says what failed: the agent, the start of the work (its folder), the usage limit or a
  lost conversation.
- A turn that failed because its agent is missing, too old or signed out has a button that opens the settings with the
  commands for that agent showing.
- **No projects yet**: the page has the button that adds one, and under it the agents as in the settings. The commands show at once
  only if no agent can be used. Nothing there keeps the user from adding a project.
- Comments on changes show in the composer as one chip with their number, which opens the panel; they can be sent
  without text.
- The end of a turn has a button with what it changed ("2 files changed +5 −1"), which shows it in the panel.
- **Where to work** is a menu under the input until the session begins: a new worktree or the project's folder, each with a line that
  says what it is for. The one for a worktree names what it begins at: the latest `origin/main`, or without a remote the branch that is
  checked out. Choose Starting Branch… opens a popover (`Branches.swift`) with a field that searches and the branches: the latest main
  branch, the one that is checked out, those on this Mac, then those only at a remote, the newest first. A check marks the chosen one,
  and the menu then reads "From main". ↑ ↓ choose while the keyboard stays in the field, Return takes, Esc clears the field, then closes.
  A chosen branch that is gone or cannot be fetched keeps the session from beginning, and its conversation says why.
- **From a Pull Request or Issue…** in the same menu, and New Session from Pull Request or Issue… in the File menu, open a sheet (`Pick.swift`):
  the kind, a field for a number, a URL or words, of which a number or URL finds either kind, and the open ones of the project's repository, the newest first. ↑ ↓ choose while the keyboard stays in the
  field, Return takes. Badges tell a fork, a draft and one that has a session, for which the button reads Show Session. A merged or closed
  one is found by its number only and cannot be taken. One whose
  branch is checked out in a folder without a session cannot be taken either. The line under the list says so with the folder, or that the
  user cannot push to it. For code of someone
  else from a fork a dialog asks once, after the sheet is closed. The menu then reads "From #12"; all else waits for the first message.
- An issue does not choose the place. Its title and text stand above the message as a card (`Quotes.swift`), in the very text that the agent
  will get and not as Markdown, with a cross and a note that they go when the user sends. The field says "Please work on this issue." if it was
  empty. Nothing is sent by itself.
- "Preparing the worktree" stands where "Working" does until the agent begins. It covers fetching the main
  branch too. Where a new worktree began elsewhere than at the latest main branch, or left out commits of the main branch here, the line for the
  session's worktree above the input says so.
- **Run controls** (`Commands.swift`) stand first among the buttons of the top bar: the project's first command as one
  button, and a menu with all of them, stopping, the terminal and Edit Commands…. While the first one runs, its button shows
  the terminal. The name is left out in a bar below 640pt; below 380pt only the menu is left, which then has the changes
  too, and the project's icon goes. Without commands there is only an outlined play symbol that opens the editor. When nothing
  can run, the tooltip and the menu say why. The Run menu has the same: ⌘R, ⌥⌘R stops.
- **The command editor** is one sheet with the commands in their order, setup and cleanup. If they were changed on another
  screen since it was opened, saving keeps it open with a warning above the buttons, as in the schedule editor. The same
  warning names the commands that have a name but no text; a row with neither is left out.
- **Schedules** (`Schedules.swift`) are listed in the sidebar: for each its name (the first line of its instruction), times, project, its bot if it has one, a switch, and what goes on,
  the next run or what is in the way, with a button that helps. Below, once it has run, a line says how the last run went, in the words of the history,
  and when, with the times that passed because of it; it opens the history. A run that waits for the project's folder names the session that goes on
  there, in two lines at most; the history has a button that opens it.
  A run has the same dot, colors and words as a session, in that line and in the history, a sheet of its own from
  the row's menu, where the line below has what
  the word leaves out, the time it was for if it began late, and how many times passed because of it. Schedules in a bot's menu
  lists only those of that bot, with a button that shows all. A click on a row opens the editor, a sheet, and so do the plus
  and New Schedule… in the File menu. The host says what a new one begins with and which actions can be used. It stays when the sidebar goes back to the sessions. The history opens them, and has Run Now, the editor and the deletion of sessions.
- **The schedule editor** (`ScheduleEditor.swift`) needs no bot. In a new schedule, choosing one fills in the agent and model that it has, unless the user changed them. The files of one that comes with the repository can be looked at
  and agreed to in a sheet above the editor, which keeps what was typed. It can always save; what is missing or wrong is said below the group that it is about, and goes
  with the next change. Runs repeat on days, chosen with a round button each, at an interval of hours and minutes, whose
  menus offer only what is allowed, or not at all. One without a time to come is off, says so in its row and in the
  editor, and its switch cannot be used until it gets another time. An agent that something is in the way of cannot be chosen, and
  the menu says why below its name, as in the message field; one that was chosen before stays, with the reason in its row. Agents that cannot work as a bot are off only while a bot is chosen. If something was changed, Cancel and Esc ask once whether that is to go,
  and Return keeps it.
- **Steps to GitHub** (`Publish.swift`) stand in the top bar before the changes button and keep their width; title and
  path give way. First the pull request as a button with a mark and its number, which opens and closes its panel: red
  triangle (conflicts), red cross (checks failed), gray clock (running), blue pause (canceled or waiting for a person),
  green check mark (passed), merged, closed, in the colors of `StatusColor`. Its title
  and state are the tooltip. Then one button that goes as far as it can at once: Commit, Push & Create PR; Commit &
  Push while a pull request is open or on the default branch; Commit when a push would not go through; then Push & Create PR,
  Push, Resolve Conflicts, Fix Checks, Update Branch or Create Pull Request. The number of commits stands in Push, that of files in the
  tooltip. In a narrow bar (`roomyBar`) it is a symbol, with its name in the tooltip. The menu beside it always has Commit,
  Push and Create Pull Request, each alone, with the reason under one that cannot be taken; also what solves conflicts and
  checks, if there are any. With nothing to do there is neither. What the menu has is in the Session menu too, without keys,
  since it makes work public. The host sends the button, the menu and the reasons (`StepItem`).
- **The pull request's panel** (`Pull.swift`) shares the column at the right with the changes and the errands. In the View
  menu it has no key. Its bar has Open in Browser and a cross. Below, as in T3 Code: title, author and branches; whether it
  can be merged, with a dot and a word, and under it what GitHub waits for; Resolve Conflicts or Update Branch if that is needed; what merges it; reviewers;
  description; checks, the worst first, with those that passed folded into one line; commits, folded; then threads and
  comments in one list, the latest first. What is resolved, outdated or hidden is one line that opens. A check or a comment opens in the browser with the button at its end. When GitHub does not answer, what was read before
  stays under a line that says so.
- A push to the default branch, with or without a commit, is asked about every time, with the branch and the remote. Return
  is Cancel.
  Under the title a line says how many commits came since the user looked last. Other open pull requests from the same
  branch stand before the reviewers, each with a button that makes it the branch's own, off with the reason in its tooltip
  during a watch. A failed check that ran in GitHub Actions has a button that shows the end of its log under it, in a card
  with a height of its own that begins at its end; one at a time. Before that button a round arrow runs the check again, with all
  that failed in the same workflow, which its tooltip counts. There is no question before it. It is off while GitHub is at something,
  while the workflow runs and without permission, with the reason in the tooltip. A line under the check says how it went: that it
  runs again, or why not.
  Merge… is the panel's primary button and is there only while it can be merged. Beside it a menu has the methods that the
  repository allows, or the only one stands as text. The dialog comes every time: what is merged and how, then a line for each
  thing to know before. Return is Cancel. A draft has Mark as Ready instead, without a question; with a queue there is Merge
  in Browser. Under the buttons a line says what is being done, and then, with an orange triangle, if nothing was done or the
  result is not known. If it was done, a green mark and "Merged" stand there until GitHub was read again, without the buttons.
  Write a Comment stands under the heading of the comments, Reply and Resolve (or Unresolve) at the end of each thread. The
  first two open a field in their place, with Close and, as its primary button, Post on GitHub…, which shows the text once more in a dialog
  every time. Esc closes it too (see "Completions"). What was written stays, the button then says Continue Writing, and it goes only once GitHub has it.
  A line under the field says how it went. Where nothing can be written a line says why instead, with Open in Browser for a pull request
  that ended and for a thread that was not read because there are too many; what the user wrote there stays to be copied or deleted. A thread that the user writes in is never
  folded, and stays open after that until they fold it.
  A button with a quotation mark adds a thread or a comment to the message as a quote: at the end of a thread, or in the line of the comment's author.
- When GitHub cannot be asked, a button with an orange triangle and "GitHub" stands where the pull request would. It opens a
  popover that says why, with the commands to copy as in the settings (`SetupGuide`), and Check Again.
- While the agent works, a commit, a push with it and a pull request put what they ask into the queue, and are off while
  that is there. Fix Checks, Resolve Conflicts and Update Branch are off. If there is nothing left to do once the agent is done, or another
  branch is checked out, a line in the conversation says that it was left out. What they ask appears as the user's message. A push that fails shows an
  alert with the end of Git's own words.
- **Watch** (`Watch.swift`): an eye after those steps while there is a pull request to watch; filled while it is watched,
  with a warning triangle when something could not be solved, and what goes on in its tooltip. It opens a popover with the
  switch, what the watch does or waits for and when it last looked, with Resume or Try Again beside it, why pushing
  automatically failed, the switch for that, what was not solved, and the comments that are only shown, each with a button that opens it in the browser. Both switches and
  both buttons are in the Session menu too, without keys. In the sidebar, "To push" means that fixes wait to be pushed, "Not fixed" that something was not
  solved, "Paused" that the watch is because the session started over, "PR ended" that the pull request is merged or closed.
- **Completions** (`Completions.swift`): a `FloatingList` over the composer while a file (`@`) or a command (`/` at the start) is typed. The
  field of a comment has the same list and keys, without commands; it opens over or under the field, where there is more room. ↑ ↓
  move, Return and Tab take, Esc closes it until something else is typed; Return sends when the command is written out.
  While it is closed, Tab goes to the next part. Shift-Tab always goes to the one before, and Option-Tab types a tab.
  No key acts and nothing is offered while an input method is composing. Without a list, Esc closes the field of a comment or
  of a reply on GitHub (`MessageInput.onCancel`), but not with another key and not when it is held down.
- **Attachments**: the paperclip, "Attach Files…" in the Session menu, paste, or a drop anywhere on the chat, which gets
  an accent border meanwhile. They stand over the text as chips with a thumbnail or a document symbol, 10 at most.
  A press on a chip shows the file, before and after it was sent; the button that removes it is beside that, not in it. In
  the conversation the arrow keys go to the chips of a message before the message. A pasted image that is still on its way
  is a chip with a spinner, whose button stops it. A message that waits for one is a row over the chips ("Sending
  attachments") after half a second, and its × puts it back into the field. What did not come is a note there until it is closed,
  comes after all, or the next message goes. On a screen of another machine, neither chips nor files in a reply can be pressed.
- **The model does not answer** and the agent asks it again later: below the working row is one line with the time and the
  agent's reason. It is not a row of the conversation: it changes with each try and goes away with the answer.
- **The folder is not free**, as files are taken back there for another session, or Git still does so from before Redshift was
  ended: the working row says that the turn waits for Git, in the second case with its process ID. It goes on by itself, takes more messages and can be stopped.
- **Stop**: once it is pressed, the working row and the sidebar's dot say "Stopping", and the button and ⌘. are off. If the
  agent does not answer within 10 s, a line over the composer says what a forced stop cuts off and has "Force Stop"; the
  button, the menu item and ⌘. mean that too then. Nothing asks again.
- **Queue** (`Queue.swift`): while the agent works, ⌘Return or the menu beside the send button sends the message when it
  is done. What waits stands over the text, one line each with Send Now, Edit (back into the field) and Remove; it
  scrolls after four. ⌥↑ before all of the text edits the last one; elsewhere it goes to the start of the paragraph, as
  on any Mac. Send Now is dimmed while the agent would not hear the message at once.
  ⇧⌘Return sends the first one now, also in the Session menu, but not while the agent waits for an answer: that could deny it. On hold, it says so and has a Resume button, also in the Session menu. While a usage limit is not over,
  the button is "Resume After Reset", the menu item is "Resume Queue After Reset", and then the list says that it is sent
  after the reset.
- **Starting over** (`Rewind.swift`): a message the user can start over from has an arrow back beside it, always visible.
  It puts the message and its attachments into the composer, with a panel over them; what was being written there comes
  back afterwards. The panel has the choice between files and conversation (only where files can go back), the files
  that change with a sign and a word for each and how many are removed, how many stay because Git ignored them then, what becomes of the commits, what does not go back, and Cancel. Esc in the
  field does the same, unless the list of completions is open or an input method composes; what was changed in the text
  then goes after the message that comes back. Sending
  does it. While the agent works, sending stops it first and then shows the files; if something changed since they
  were shown, they are shown again with a warning. The queue and the comments are hidden meanwhile.
- "Started over from here" stands in the conversation where that was done, with "Undo…" on the last one, also in the
  Session menu. The undo has the same panel with an Undo button in place of the text.
- If starting over was not finished, a card over the composer says so, and the sidebar says "Unfinished",
  also at the top under what needs the user. The card has "Undo…" and "Leave as It Is"; nothing can
  be sent until then.
- A session of an agent that this version does not know has a line with an orange warning triangle over the composer.
  It shows the name it was saved with, has no menus for the approval mode and the model, and cannot send.
- "Next → ⌘J" over the composer appears while other sessions need attention.
- One line over the composer says that the session is archived or snoozed, with a button that ends it, or that its pull
  request is merged, with Archive and a cross that keeps it in the list for good, or it asks whether to
  watch an open pull request, with Watch and a cross that declines for good. A second line with the branch symbol says that the session's old worktree was deleted
  and comes back with a message, why one was kept, or that its branch has changed since. No button is needed for any of them.

## 4. Changes (`Changes.swift`)

- A panel on the glass like the chat's. Its top bar has the scope as a menu (uncommitted, since the base branch, last
  turn), the lines added and removed, and a close button.
- With nothing uncommitted it says "No changes". If the branch has changes in its commits, Show Branch Changes stands under
  that and switches to them. The host says so, and which scope that is (`ChangesSnapshot.elsewhere`).
- Files one under another in one list. A header stays at the top while its file scrolls; a click folds it. Only this
  header has a line under it, to set it apart from the code that scrolls below. It has no background: rows are cut off
  where it is (`.cutOff(under:)`), as a second translucent layer would be denser than the panel. Names, also in the
  tooltip, over a comment and for VoiceOver, have hidden characters, line ends and tabs as codes (`⟨U+202E⟩`): draw `name`, never `path`.
- Lines wrap; old and new numbers, a sign, and a fill of the success or danger color at 14%. The sign tells them apart
  without color.
- **Comments**: a plus appears on the line under the pointer; ⇧-click on another line makes it a range. The field and
  the finished comment stand under the last line. Return saves. One whose lines are not shown stands at the top of its
  file, and one whose file is not among the changes above all files. One field is open at a time. Cancel, Esc and beginning
  elsewhere close it, and its text stays: under its last line, or in the card of the saved comment that it changes, which
  stays as it was, it shows by its first line with Continue Writing and Delete Text. The plus, Return and the pencil go on with it too.
  If its lines are others by now, or gone, the field says so under the line numbers: "The code here is different now".
- **Keyboard**: the files and lines are one stop for Tab. ↑ ↓ go through them, ⌥↑ ⌥↓ from file to file, ← folds (from a line it
  goes to the file first), → unfolds, Return or Space comments on the line or folds the file. Home, End, Page Up and Page
  Down scroll. Esc, saving or Delete Text goes back to the line. When the line goes away, the nearest one of its file takes its place.
  VoiceOver hears each line on the way and still finds every line as an element of its own.
- Every state without files says why: no changes, no repository, no base branch, or the error.

## 5. Terminal (`Terminal.swift`, `Output.swift`)

- A panel with a row of tabs, one for each command that ran in the session and one for each shell, in the order they were
  opened in; running a command again keeps its place. A tab has the state as a symbol (a spinner while it runs; green done, red failed or not to be stopped), the name up to 180pt, and a button that
  closes it. The tab of a shell has the terminal symbol and the name of the program in front, or else of the shell. At the
  right end are the button for another shell and the one that hides the terminal.
- **New Terminal** (＋, the Run menu, the empty panel) opens a shell in the session's folder, shows it and has the user type
  there. Users only read "terminal", never "shell". Where no command can run, ＋ is off and its tooltip says why.
- When a shell ends, its tab goes. If it did not start, or failed at once, the tab stays with a line above that says why.
  While it is being ended, and if it cannot be, its tab has the marks and words of a command's.
- Closing a terminal in which a program runs asks first and names it, and so does archiving the session. Deleting names it
  among what is stopped. Where only the prompt waits, nothing is asked.
- Who typed in a shell goes on in the next one if the tab shown then is a shell too. Else the keyboard goes to the output of
  the command, or to nothing in the empty panel; never to the message, which Return would send, nor to a button or the
  tabs. A new shell does not take the keyboard if the user has put it elsewhere meanwhile.
- Running a command opens the terminal at its tab. Each session has tabs of its own and comes back to the one last chosen.
- Tabs that do not fit are scrolled to, the chosen one always into view, and a menu with all of them appears.
- Closing a tab removes its output. While its command runs, a question comes first; the tab then goes once the command has
  ended, and stays if it cannot be stopped, which the user is told. The tab after it shows next, or else the one before. If the
  command ends while the question is open, agreeing closes the tab and Cancel leaves it. A cleanup cannot be closed while
  its session is being deleted.
- **Keyboard**: the tabs are one stop for Tab. ← → Home End choose one, Delete closes it. For VoiceOver each tab is a button with its
  state as the value, and closing is an action of it.
- Under the tabs one row for the chosen one: state with exit code and time, the command itself, a button for each address
  on this Mac, Run Again and Stop. In a narrow window the command goes below, then the buttons too.
- The text is plain, monospaced and can be selected. It stays at its end until the user scrolls up; a round button goes
  back. It says when the start was left out.
- While a command runs, and after it failed, a button puts the end of the output into the composer, as a quotation
  after what is written there. It never sends.
- **A shell** (`Shell.swift`, `ShellLook.swift`, `ShellWord.swift`) is drawn in cells: the font of code in the chat, 8pt from
  the edges, in the colors of the window, on the panel itself unless a program chooses a background. Characters of two cells lie in the
  middle of them, one that is too wide is made smaller, and blocks (U+2580–259F)
  and the separators of prompts (U+E0B0–E0D7) are shapes without gaps; the thin ones up to U+E0B7 have the width of an underline.
  Other symbols with the numbers of Nerd Fonts are from `Symbols.ttf`: as high as the text and up to two cells wide if the next cell is blank
  with the same background, else one cell wide and in its middle. Symbols side by side and those in the last column have one cell.
- Text of a program that could not be read on what is behind it gets lighter or darker, just enough and without a setting; its hue stays.
- A shell stays at its end until the user scrolls up, with the same button back. New lines do not move what the user looks at. If
  another window made it wider than this one, it is scrolled sideways.
- Keys go to the program while a shell has the focus, and typing brings the end back. ⌥ types characters, or is the Meta key
  if the user turned that on in the settings; ⌥← and ⌥→ go by words, ⌘← and ⌘→ to the ends of the line, and ⌘⌫ deletes to its start. ⌘. is ⌃C there; "Stop" in the menu always stops the
  agent. ⇧ with Page Up, Page Down, Home and End scrolls, unless the program has the whole screen. Other keys with ⌘ are the app's.
- A word that an input method makes lies in the cells from the cursor on, over what is there, with a line below: a thick one for the
  part that is being chosen (`ShellWord.swift`). It goes on in the next row, and moves up if it would end below the last. All keys
  are the input method's until the word is entered, and only then does the program get it. ⌘., another session and
  losing the focus drop it.
- The mouse is for a program that asks for it, but with ⇧ or ⌘, and while the history is seen, for the user. The wheel scrolls the
  history, and is the arrows for a program that has the whole screen without asking for the mouse.
- Where the mouse is the user's, dragging selects, a double click whole words and a triple one lines, and past the edge it goes on
  scrolling. The selection has the colors of selected text, and goes when a program writes over it. Selecting alone does not copy: ⌘C does,
  and ⌘A selects the history too. "Add to Chat", in the Edit menu and in the one of a right click, puts it into the composer as a
  quotation after what is written there, with characters that do not show made visible, and has the user write there. It never sends.
- Pages (`http`, `https`) in the text, and what a program gives a link to, open with ⌘ and a click. With ⌘ held over one it is underlined, and
  the real address is on glass at the lower left, whatever the text there says. Other addresses are only text.
- Only text is pasted (⌘V). Lines that the program would run at once are asked about first, and Return stands for Cancel there.
- What did not arrive is told in one line on glass over the end of the shell, which VoiceOver reads out: no sound, no dialog. It goes
  when something arrives again, or with ×. The host words what it dropped (`Loss::text`).
- The cursor is as the program wants it, but never blinks; without the focus it is an outline. For VoiceOver a shell is a text area
  with the lines that can be seen, and new lines are read out once programs are quiet.
- Without a run it says what will show here, also after the last tab was closed.

## 6. Settings (`Settings.swift`, `Agents.swift`, `Machines.swift`)

- A window of its own (⌘,), 560pt wide and high at first, with one page of `FormSection`s: the agents, what
  new sessions begin with, whether they use Workers and the model of those, whether sessions resume after a usage limit, whether new watches push by themselves, which notifications come, whether ⌥ is the Meta key in shells, whether the Mac stays awake while agents work, whether old worktrees are deleted, and in debug builds the other machines and whether those can connect. Every change applies at once.
- **New sessions**: the agent, the approval mode, and for each agent its model and, once it is known, how much that can think.
  An agent that needs setup is off in the menu, with its state under the name. If the default agent comes to need it, it stays chosen, and a note with a warning symbol under the row says what it lacks.
  Choosing full access asks first (`AnswerablePicker`, for every picker whose choice may not come about); while it is chosen, a note with a warning symbol says what that means. A chosen model that
  the agent does not offer now stays chosen, and the text of its row says that sessions begin with the default.
- **Notifications** (`Notifications.swift`): a switch for each of three kinds and one for the sound, which is disabled without any
  kind. If macOS lets none through, a line with a warning symbol above them says so and opens the settings of macOS.
- **An agent**, and the GitHub CLI under Pull Requests (`ProgramRow`), has a symbol and a word for its state (never the color alone), its version, and a button that checks
  again. What helps folds out under it: a command for each step with a button that copies it, and a link to the agent's documentation.
  The app never runs these commands. "Could not be checked" has only the link, since it is not known that something is missing.
- **Text size** (`TextSizeRow`): a menu of sizes each for the conversation and for code, with the standard one marked. The
  first goes for the rows of the conversation and of errands, for the message field and for the description and comments of a
  pull request, the second for code in them, the changes, the logs of checks and the terminal. What shows is drawn anew at once, and what the user reads stays about where it is. The sidebar, bars, buttons,
  notes over the message field, settings and dialogs keep their sizes. The app keeps both by itself (`UserDefaults`), like the widths of the panels:
  they are for this screen, whichever Mac the sessions are on.
- **Machines** (`Machines.swift`): a row for each with its name, its address, a symbol and words for its state, and what the user can do. The one button that
  helps is in the row; the menu beside it has Rename, Reconnect Now (off when that would do nothing) and Remove, which asks first. If the list cannot be read, that is said in its place, and nothing can be added.
  - **Adding** is a sheet: the address, then the fingerprint to compare. Return connects, but never agrees to a fingerprint, as the user may press it once more; Esc cancels.
  - **A fingerprint that changed** is never replaced from the row: a sheet shows the last one and the one of now, which can be selected and copied. Return and Esc cancel.
    If the last one is in a file of the user's, which Redshift does not change, the sheet has the command for Terminal instead.
- **Connections to This Mac** (`SharingRow`): the fingerprint of this Mac while it is on. A switch, and under its text a note while something is in the way, with a symbol and words: getting
  ready, to be allowed in System Settings (with a button that opens them), not turned on or off, or not started at login. VoiceOver says each change.
