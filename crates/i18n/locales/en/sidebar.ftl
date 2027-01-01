# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

sidebar-toggle = Show or hide the sidebar
sidebar-add-project = Add project
sidebar-new-session = New session
sidebar-new-session-in = New session in { $project }
sidebar-untitled = New session
sidebar-no-projects = Add a project to begin.
sidebar-list-open = { $count }, expanded
sidebar-list-closed = { $count }, collapsed
sidebar-reveal = Show in Finder
sidebar-copy-folder = Copy Folder Path
sidebar-remove-project = Remove Project…
sidebar-delete-session = Delete Session…
sidebar-arrange = How the sessions are arranged
sidebar-inbox-waits = Inbox: something needs your attention
sidebar-sessions-all = Sessions
sidebar-inactive-all = Inactive sessions
sidebar-back-to-sessions = Back to the sessions
sidebar-project-menu = Actions for { $project }
sidebar-bot-menu = Actions for “{ $name }”
sidebar-new-session-where = New session in…
sidebar-in-worktree = Worktree
# Of a machine when another has the same name.
sidebar-machine-at = { $name } ({ $address })
# The project on that machine, in a list of them.
sidebar-copy-at = { $machine }: { $name }, { $path }
sidebar-this-mac = This Mac
sidebar-pull = Pull request #{ $number }
sidebar-show-pull = Show Pull Request #{ $number }

# Several sessions that the user picked, to do something to all of them.
sidebar-pick = Add to Selection
sidebar-pick-not = Remove from Selection
sidebar-pick-above = Also Select Session Above
sidebar-pick-below = Also Select Session Below
sidebar-picked-leave = Deselect Sessions
sidebar-picked =
    { $count ->
        [one] 1 session selected
       *[other] { $count } sessions selected
    }
sidebar-picked-none = No sessions selected
sidebar-picked-mark-unread = Mark as Unread ({ $count })
sidebar-picked-archive = Archive ({ $count })
sidebar-picked-archive-stops = Archive and Stop Commands ({ $count })
sidebar-picked-unarchive = Unarchive ({ $count })
sidebar-picked-snooze = Snooze ({ $count })
# `time` is one of the times of Snooze, such as “For 1 Hour”.
sidebar-picked-snooze-until = { $time } ({ $count })
sidebar-picked-snooze-end = End Snooze ({ $count })
sidebar-picked-delete = Delete ({ $count })…

## Labels that are in English in every language, unlike what VoiceOver and tooltips say.

sidebar-inbox = Inbox
sidebar-projects = Projects
sidebar-needs-you = Needs You
sidebar-done = Done
sidebar-working = Working
sidebar-sessions = Sessions
sidebar-inactive = Inactive
sidebar-archived = Archived
sidebar-bots = Bots
sidebar-schedules = Schedules
sidebar-back = Back
sidebar-add-project-row = Add Project
sidebar-state-approval = Approval
sidebar-state-question = Question
sidebar-state-waiting = Waiting
sidebar-state-working = Working
sidebar-state-stopping = Stopping
sidebar-state-unfinished = Unfinished
sidebar-state-failed = Failed
sidebar-state-cut-off = Cut off
sidebar-state-stuck = Not fixed
sidebar-state-push = To push
sidebar-state-paused = Paused
sidebar-state-done = Done
sidebar-state-returned = Snooze over
sidebar-state-pull-ended = PR ended
sidebar-state-reset = Until reset
sidebar-state-resume = Resume?
sidebar-now = now
sidebar-minutes = { $count }m
sidebar-hours = { $count }h
sidebar-days = { $count }d
sidebar-sheet-away = Not connected, so nothing can be saved
