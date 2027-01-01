# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

rewind-begin = Start over from here
rewind-title = Start over from this message
rewind-undo-title = Undo starting over
rewind-scope = What goes back
rewind-with-files = Conversation and files
rewind-talk-only = Conversation only
rewind-cancel = Cancel
rewind-send = Go back and send
rewind-undo = Undo
rewind-undo-begin = Undo…
rewind-undo-menu = Undo Starting Over…
rewind-leave-menu = Cancel Starting Over
rewind-undo-leave-menu = Cancel Undoing
rewind-redone = Started over from here
rewind-looking = Looking at what changes…
rewind-stops-first = Sending stops the agent first and then shows which files change.
rewind-undo-stops-first = Undo stops the agent first and then shows which files change.
rewind-runs = Going back…
rewind-files =
    { $count ->
        [0] No files change
        [one] { $count } file changes
       *[other] { $count } files change
    }
rewind-files-removed =
    { $count ->
        [one] { $count } file changes, { $removed } of them removed
       *[other] { $count } files change, { $removed } of them removed
    }
rewind-kept =
    { $count ->
        [one] { $count } file that Git ignored then stays as it is.
       *[other] { $count } files that Git ignored then stay as they are.
    }
rewind-files-more = and { $count } more
rewind-file-back = Comes back
rewind-file-gone = Is removed
rewind-file-changed = Is changed
rewind-commits-back =
    { $count ->
        [0] The branch goes back too.
        [one] { $count } commit goes from the branch too.
       *[other] { $count } commits go from the branch too.
    }
rewind-commits-pushed = Commits were pushed, so they stay. The difference becomes uncommitted changes.
rewind-commits-unknown = Whether the commits were pushed is not known, so they stay. The difference becomes uncommitted changes.
rewind-limits = Your own edits since then go back too. What was done outside the folder, files that Git ignores and a bot’s memory stay as they are.
rewind-undo-limits = What changed after starting over goes back too. What was done outside the folder, files that Git ignores and a bot’s memory stay as they are.
rewind-limits-talk = Files, commits and what was done elsewhere stay as they are.
rewind-folder-only = This session works in the project’s folder or its files were not recorded, so only the conversation goes back.
rewind-look-first = The agent has stopped. Look at the files, then go on.
rewind-differs = Something changed in the meantime. Look at the files again, then go on.
rewind-not-stopped = The agent has not ended, so nothing was changed.
rewind-still-writes = Git is still writing files from the last time. Try again once it is done.
rewind-no-lock = Whether Git still writes files from the last time could not be told, so nothing was changed. { $reason }
rewind-no-cut = The conversation cannot be cut there, so nothing was changed. { $reason }
rewind-not-saved = What there is could not be saved, so nothing was changed. { $reason }
rewind-put-back = The files could not be taken back, and all is as it was. { $reason }
rewind-stuck = The files could neither be taken back nor put back. { $reason }
rewind-look-failed = The files cannot be compared. { $reason }
rewind-no-git = Git was not found.
rewind-shared = Files cannot go back: another session works in this folder.
rewind-leftover = Files cannot go back: an agent or a command of the last launch may still run here.
rewind-pushing = Files cannot go back while commits are being pushed.
rewind-ongoing = Files cannot go back: a merge, a rebase or the like is not finished.
rewind-unrecorded = Files cannot go back: what is in the folder now cannot be recorded.
rewind-other-branch = Files cannot go back: the message was sent on the branch “{ $branch }”.
rewind-had-no-branch = Files cannot go back: no branch was checked out when the message was sent.
rewind-sparse = Files cannot go back: the folder has only a part of the repository.
rewind-submodule = Files cannot go back: the submodule or repository “{ $path }” has changed.
rewind-in-the-way = Files cannot go back: “{ $path }”, which Git ignores, would be overwritten.
rewind-unfinished = Starting over was not finished. Files may be in between.
rewind-unfinished-kept = Starting over was not finished. Files may be in between. How they were is kept in Git under { $name }.
rewind-unreadable = What is kept to undo starting over cannot be read. It may not have been finished, and files may be in between. If they were saved, they are in Git under { $name }.
rewind-status-unfinished = Starting over was not finished
rewind-unfinished-undo = Undo…
rewind-unfinished-keep = Leave as It Is
rewind-operation-not-stopped = A command that runs in this folder could not be stopped, so nothing was changed.
rewind-stops-operations = Stops these commands first: { $names }
