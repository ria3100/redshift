# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

removal-runs = Stopping what runs here and cleaning up
removal-left-title = Nothing was deleted
removal-not-stopped = Something that runs in the session’s folder could not be stopped.
# While several are being deleted.
removal-of-session = “{ $session }”: { $what }
removal-sessions-busy =
    { $count ->
        [one] 1 more session stays, as it cannot be deleted now.
       *[other] { $count } more sessions stay, as they cannot be deleted now.
    }
removal-failed-title = The cleanup command failed
removal-failed-message = { $result }. Delete the worktree anyway?
removal-long-title = The cleanup command is still running
removal-long-message = It can be stopped to delete the worktree now.
removal-wait = Keep Waiting
removal-go-on = Delete Anyway
removal-leave = Do Not Delete
removal-changed-title = The worktree has changed. Delete it?
removal-changed-message = Since you were asked, something in it changed. The conversation and the worktree are deleted.
removal-worktrees-go =
    { $count ->
        [one] { $count } worktree is deleted. Its commits stay on their branch.
       *[other] { $count } worktrees are deleted. Their commits stay on their branches.
    }
removal-worktrees-stay =
    { $count ->
        [one] { $count } worktree stays, as it has changes that are not committed or commits that are on no branch.
       *[other] { $count } worktrees stay, as they have changes that are not committed or commits that are on no branch.
    }
removal-worktrees-unknown =
    { $count ->
        [one] { $count } worktree stays, as it could not be read.
       *[other] { $count } worktrees stay, as they could not be read.
    }
removal-stops-agents =
    { $count ->
        [one] { $count } agent is still working and will be stopped.
       *[other] { $count } agents are still working and will be stopped.
    }
removal-stops-commands =
    { $count ->
        [one] { $count } running command will be stopped.
       *[other] { $count } running commands will be stopped.
    }
removal-stops-programs = Programs running in the terminal will be ended: { $names }
removal-would-lose = It has changes that are not committed, or commits that are on no branch.
removal-checks = Checking worktrees
