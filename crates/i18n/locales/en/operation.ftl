# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

operation-run = Run Command
operation-run-named = Run “{ $name }”
operation-run-menu = Run
operation-stop-all = Stop Commands
operation-stop-named = Stop “{ $name }”
operation-show-named = “{ $name }” is running. Show its output.
operation-more = Other Commands
operation-all = All Commands
operation-add = Add a command, such as one that starts a server or runs the tests
operation-output = Command Output
operation-output-jump = Jump to End
operation-none-title = Nothing has run here
operation-none-message = The output of the project’s commands appears here.
operation-stop = Stop
operation-again = Run Again
operation-open = Open { $address }
operation-open-help = Open in the browser
operation-quote-button = Quote in Message
operation-quote-help = Puts the end of the output into the message without sending it
operation-state-runs = Running
operation-state-lingers = Ended, but what it started still runs
operation-state-stops = Stopping
operation-state-stuck = Could not be stopped
operation-state-done = Done
operation-state-failed = Failed
operation-state-stopped = Stopped
operation-exit = exit code { $code }
operation-signal = ended by signal { $signal }
operation-not-started = did not start: { $reason }
operation-cleanup = Cleanup
operation-no-worktree = The session gets its worktree with the first message. Commands can run after that.
operation-not-prepared = The worktree is still being prepared.
operation-not-rewinding = Files are being taken back, or that was not finished.
operation-not-removing = The session is being deleted.
operation-mark-runs = Running: { $names }
operation-mark-failed = Failed: { $names }
operation-mark-removing = Being deleted
operation-notify-failed = A command failed
operation-close-title = “{ $name }” is running. Stop it and close the tab?
operation-close-message = Its output is removed too.
operation-close-button = Stop and Close
operation-stuck-title = “{ $name }” could not be stopped
operation-stuck-message = Some of its processes do not end. They are looked for again at the next launch.
operation-unclear-title = Commands of the last launch may still run
operation-unclear-message =
    It is not certain that these are the same processes, so they were left alone:

    { $names }
operation-quote = “{ $name }” failed ({ $result }). The end of its output, as a quotation:
operation-quote-empty = “{ $name }” failed ({ $result }) without any output.
operation-edit = Edit Commands…
operation-edit-title = Commands of { $project }
operation-edit-message = They run in the session’s folder with the same settings as your terminal, and are kept on this Mac only. $REDSHIFT_PROJECT is the project’s folder. $REDSHIFT_PORT is a port of the session’s own; it and the nine after it are for the session.
operation-edit-list = Run Button
operation-edit-list-help = The first one runs with one press.
operation-edit-name = Name
operation-edit-command = Command
operation-edit-command-placeholder = npm run dev -- --port $REDSHIFT_PORT
operation-edit-kind = Kind
operation-edit-stays = Keeps running
operation-edit-ends = Runs to its end
operation-edit-add = Add Command
operation-edit-up = Move Up
operation-edit-down = Move Down
operation-edit-remove = Remove
operation-edit-setup = Setup
operation-edit-setup-help = Runs in each new worktree before the agent begins, for what Git does not bring along.
operation-edit-setup-placeholder = cp "$REDSHIFT_PROJECT/.env" . && npm install
operation-edit-cleanup = Cleanup
operation-edit-cleanup-help = Runs in a worktree right before it is deleted. Archiving a session does not run it.
operation-edit-cleanup-placeholder = docker compose down --volumes
operation-unclear-item = { $name } (process group { $group })
operation-edit-missing = No command is entered for { $names }. Enter one, or remove it from the list.
operation-edit-changed = The commands were changed elsewhere meanwhile. Close them and open them again to see them as they are now.
