# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

dialog-cancel = Cancel
dialog-delete-button = Delete
dialog-discard-title = Discard what you entered?
dialog-discard-keep = Keep Editing
dialog-discard-button = Discard
dialog-discard-quit = What you entered in an open sheet or dialog is not saved yet. Redshift quits if you discard it.
dialog-discard-stopped = Redshift was stopped, and what you entered is not saved yet. If you keep editing, it starts again.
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
dialog-delete-sessions-title =
    { $count ->
        [one] Delete 1 session?
       *[other] Delete { $count } sessions?
    }
dialog-delete-sessions-message = The conversations are deleted from Redshift. Changes the agents made in a project’s folder stay.
dialog-delete-bot-title = Move the bot’s folder “{ $folder }” to the Trash?
dialog-delete-bot-message = What the bot remembers goes with it. Its sessions stay and go on without its instructions.
dialog-delete-project-bot-message = The bot’s sessions keep its instructions and skills. Nothing is committed.
dialog-quit-title = Quit when the work is done?
dialog-quit-title-now = Stop the work and quit?
dialog-quit-agents =
    { $count ->
        [one] An agent is working.
       *[other] { $count } agents are working.
    }
dialog-quit-waiting =
    { $count ->
        [one] One is waiting for you.
       *[other] { $count } are waiting for you.
    }
dialog-quit-runs = Running commands: { $names }
dialog-quit-others = Something else, such as a deletion, is not finished.
dialog-quit-stays = Commands that stop when you quit: { $names }
dialog-quit-shells = Programs running in the terminal will be ended: { $names }
dialog-quit-shells-title = Programs are running in the terminal. Quit?
dialog-quit-shells-message = Anything you have not saved there may be lost.
dialog-quit-booked =
    { $count ->
        [one] One session is waiting for its usage limit to reset. You are asked about it the next time Redshift opens.
       *[other] { $count } sessions are waiting for their usage limits to reset. You are asked about them the next time Redshift opens.
    }
dialog-quit-message = If you quit now, the work is stopped. The conversations are kept.
dialog-quit-message-unsaved = If you quit now, the work is stopped, and the changes that can’t be saved are lost.
dialog-quit-unsaved-title = Some changes can’t be saved. Quit anyway?
dialog-quit-unsaved-message = If you quit, the changes that can’t be saved are lost.
dialog-quit-when-done = Quit When Done
dialog-quit-now = Quit Now
dialog-quit-button = Quit
dialog-part-title = Redshift is not responding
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
dialog-moved-choose = Choose Folder Again…
dialog-moved-message = Choose where the folder of “{ $name }” is now.
dialog-moved-button = Use This Folder
dialog-moved-refused = The project’s folder was not changed
dialog-moved-is-there = { $folder } is there again, so there is nothing to change.
dialog-moved-busy = An agent or a command of this project is still running. Stop it or wait until it ends, then choose the folder again.
dialog-moved-other = { $folder } is not the repository of this project. Neither its first commit nor its remotes are the same.
dialog-moved-taken = { $folder } is already the folder of the project “{ $name }”.
dialog-moved-worktree = { $folder } belongs to the worktree of a session. Choose the folder of the project itself.
dialog-moved-unsure-title = Use this folder for “{ $name }”?
dialog-moved-unsure-message =
    { $folder }

    Redshift has nothing to compare it with, so it can’t tell whether this is the same project.
dialog-moved-cut-title = Use this folder?
dialog-moved-cut-message =
    { $folder }

    The repository in this folder does not have the worktrees of these sessions. If you use it, they stay disconnected from their repository. Their files are kept:

    { $names }
dialog-moved-more = and { $count } more
dialog-moved-left-title = Not everything found the new folder
dialog-moved-left-worktrees =
    The worktrees of these sessions could not be connected to the repository in the new folder. Their files are still there:

    { $names }
dialog-moved-left-memory = What the project’s bots remember stays in { $folder }, as it could not be moved.
dialog-default-full-title = Begin new sessions with full access?
dialog-default-full-message = Agents will run commands and change or delete files without asking you. This applies to every session you begin from now on.
dialog-default-full-confirm = Use Full Access
