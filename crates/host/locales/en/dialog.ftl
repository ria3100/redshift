# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

dialog-cancel = Cancel
dialog-delete-button = Delete
dialog-add-project-button = Add Project
dialog-add-project-message = Choose the folder agents will work in.
dialog-remove-project-title = Remove “{ $name }” from Redshift?
dialog-remove-project-message =
    { $count ->
        [one] Its session is deleted from Redshift. The folder itself is not touched.
       *[other] Its { $count } sessions are deleted from Redshift. The folder itself is not touched.
    }
dialog-remove-project-button = Remove
dialog-delete-session-title = Delete “{ $title }”?
dialog-delete-session-message = The conversation is deleted from Redshift. Changes the agent made to files stay.
dialog-delete-bot-title = Move the bot’s folder “{ $folder }” to the Trash?
dialog-delete-bot-message = What the bot remembers goes with it. Its sessions stay and go on without its instructions.
dialog-delete-project-bot-message = The bot’s sessions keep its instructions and skills. Nothing is committed.
dialog-quit-title =
    { $count ->
        [one] An agent is still working. Quit anyway?
       *[other] { $count } agents are still working. Quit anyway?
    }
dialog-quit-message = Their current work is stopped. The conversations are kept.
dialog-quit-button = Quit
dialog-part-title = Redshift does not answer
dialog-part-message = If you quit now, what you are writing or have just sent may be lost.
dialog-part-wait = Wait
dialog-delete-worktree-message = The conversation and the session’s worktree are deleted.
dialog-delete-worktree-files =
    { $count ->
        [one] { $count } file with changes that are not committed is lost.
       *[other] { $count } files with changes that are not committed are lost.
    }
dialog-delete-worktree-commits = Commits stay on the branch “{ $branch }”.
dialog-delete-worktree-loose =
    { $count ->
        [one] { $count } commit that is on no branch is lost.
       *[other] { $count } commits that are on no branch are lost.
    }
dialog-worktree-kept-title = The worktree was not deleted
dialog-worktree-kept-message =
    { $folder }

    { $reason }
dialog-delete-bot-button = Move to Trash
dialog-delete-project-bot-memory = The bot’s sessions keep its instructions and skills. Nothing is committed. What it remembers stays in { $folder }, and a bot with the same folder name has it again.
dialog-no-folder-title = Folder Not Found
dialog-no-folder-message = { $path } was moved or deleted.
dialog-default-full-title = Begin new sessions with full access?
dialog-default-full-message = Agents will run commands and change or delete files without asking you. This applies to every session you begin from now on.
dialog-default-full-confirm = Use Full Access
