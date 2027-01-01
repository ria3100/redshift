# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

terminal-name = Terminal
terminal-toggle = Show or Hide Terminal
terminal-hide = Hide Terminal
terminal-tabs-help = Left and Right choose a tab, Delete closes it.
terminal-tabs-all = All Tabs
terminal-new = New Terminal
terminal-not-far = Terminals of another machine cannot be used yet
terminal-not-started = The terminal could not be started: { $reason }
terminal-ended = Ended with exit code { $code }
terminal-ended-by-signal = Ended by signal { $signal }
terminal-tab-close = Close “{ $name }”
terminal-close-title = Close the terminal with “{ $names }” running?
terminal-close-message =
    { $count ->
        [one] This program will be ended.
       *[other] These programs will be ended.
    }
terminal-close-unsure-title = Close the terminal?
terminal-close-unsure-message = It could not be checked what runs there. Whatever does will be ended.
terminal-close-button = Close
terminal-quote = Add to Chat
terminal-find-field = Search terminal
terminal-paste-title =
    { $count ->
        [one] Paste { $count } line?
       *[other] Paste { $count } lines?
    }
terminal-paste-message = They may run at once.
terminal-paste = Paste
terminal-lost-not-read = The program is not reading input, so this did not arrive
terminal-lost-too-long = Too much to paste. The limit is 16 MB.
terminal-lost-asking = Too much input came during the question about the paste, so this did not arrive
terminal-lost-changed = The program’s screen changed during the question, so nothing was pasted
terminal-lost-connection = Not connected, so this did not arrive
terminal-lost-close = Close
