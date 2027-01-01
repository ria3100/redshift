# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

schedules-menu-new = New Schedule…
schedules-title = Schedules
schedules-only = Only those of { $bot }
schedules-all = Show All
schedules-open-trouble = Schedules: one of them cannot run
schedules-of-bot = Schedules
schedules-help-label = About schedules
schedules-help = An agent works at these times while Redshift runs. What passed while the Mac slept or Redshift was closed is done once, later. Times are skipped while the run before still goes on, and a run that was cut off is not repeated. When a new run begins, earlier sessions that you have read and that have no changes left are archived.
schedules-empty-message = An agent can work at a time you choose. Redshift itself neither pushes nor creates pull requests for it.
schedules-add = Add Schedule
schedules-new = New Schedule
schedules-edit = Edit Schedule
schedules-edit-named = Edit “{ $name }” in { $project }
schedules-on-named = “{ $name }” in { $project } is on
schedules-bot = Bot
schedules-project = Project
schedules-place = Where it works
schedules-place-worktree = New worktree
schedules-place-worktree-note = A folder and a branch of its own each time
schedules-place-folder = Project folder
schedules-place-folder-note = It may change files that are not committed
schedules-place-needed = There is no commit, so no worktree can be made. Choose the project folder to use it.
schedules-waits-for-work = Begins when “{ $session }” is done
schedules-waits-for-answer = Waits for your answer in “{ $session }”
schedules-waits-for-commands = Begins when the commands left by “{ $session }” end
schedules-waits-open = Open Session
schedules-bot-none = None
schedules-bot-of-project = This bot comes with the repository. It does not run until you have looked at its files
schedules-instruction = Instruction
schedules-instruction-placeholder = What to do each time
schedules-when = Repeat
schedules-repeat-days = On chosen days
schedules-repeat-interval = At an interval
schedules-repeat-once = Never (once only)
schedules-interval = Interval
schedules-interval-hours = hours
schedules-interval-minutes = minutes
schedules-interval-note = Choose any number of minutes from { $minutes } on
schedules-too-often = Choose an interval of at least { $minutes } minutes.
schedules-too-rare = Choose an interval of at most { $hours } hours.
schedules-date = Date and time
schedules-once-note = It leaves this list once it succeeds. Its session stays
schedules-once-past = Choose a time that is still to come.
schedules-once-off = Off, as its time has passed
schedules-days-none = Choose at least one day.
schedules-time = Time
schedules-day = Day
schedules-when-daily = Every day at { $time }
schedules-when-weekdays = Weekdays at { $time }
schedules-when-days = { $days } at { $time }
schedules-when-once = Once, { $time }
schedules-when-interval =
    { $hours ->
        [0] Every { $minutes } minutes
        [one] { $minutes ->
            [0] Every hour
            [one] Every 1 hour { $minutes } minute
           *[other] Every 1 hour { $minutes } minutes
        }
       *[other] { $minutes ->
            [0] Every { $hours } hours
            [one] Every { $hours } hours { $minutes } minute
           *[other] Every { $hours } hours { $minutes } minutes
        }
    }
schedules-next = Next: { $time }
schedules-owed = Begins as soon as it can
schedules-gone-project = A project that is gone
schedules-ask-warning = It stops at the first command that needs your approval, and waits.
schedules-run-now = Run Now
schedules-runs = History
schedules-history = History…
schedules-history-edit = Edit…
schedules-history-close = Close
schedules-discard-title = Discard what you entered?
schedules-discard-keep = Keep Editing
schedules-discard-button = Discard
schedules-no-runs = It has not run yet.
schedules-run-open = Open the session of { $time }
schedules-by-hand = by hand
schedules-result-booked = Waits for the usage limit to reset
schedules-result-interrupted = Cut off as Redshift ended
schedules-result-limited = Stopped at the usage limit
schedules-run-due = for { $time }
schedules-skipped =
    { $count ->
        [one] The next one was skipped ({ $why })
       *[other] The next { $count } were skipped ({ $why })
    }
schedules-in-use = In use
schedules-last = Last: { $result }, { $time }
schedules-review = Look at the Files…
schedules-delete = Delete…
schedules-delete-title = Delete this schedule?
schedules-delete-message = Its sessions and their worktrees stay.
schedules-go-too =
    { $count ->
        [one] { $count } schedule is deleted too.
       *[other] { $count } schedules are deleted too.
    }
schedules-agree-message = This bot of { $project } is to work by itself. The agent will follow these files. If they change, it waits until you have looked at them again:
schedules-agree-button = Agree
schedules-row = Asked by a schedule
schedules-no-project = The project is no longer in Redshift.
schedules-no-repository = The project has no Git repository with a commit, so no worktree can be made.
schedules-no-bot = The bot cannot be used: { $reason }
schedules-not-agreed = You have not agreed to the files of this bot, which come with the repository.
schedules-bot-changed = The bot’s files have changed since you agreed to them.
schedules-unknown-agent = This version of Redshift does not know the agent “{ $agent }”.
schedules-auto-with-bot = With automatic permissions, { $agent } could change the bot’s own files, because they are in the folder it would work in. Choose other permissions.
schedules-unsaved = It did not begin, because this could not be saved: { $reason }
schedules-gave-up = Turned off as it kept failing. Turn it on to try again.
schedules-incomplete = Choose a project and a time, and write an instruction.
schedules-gone = This schedule was deleted meanwhile.
schedules-changed = This schedule was changed elsewhere meanwhile. Close it and open it again to see it as it is now.
schedules-notify-blocked = The schedule cannot run
schedules-notify-gave-up = The schedule was turned off as it kept failing
schedules-lost-title = The schedules could not be read
schedules-lost = The file was kept under another name beside it, and nothing in it runs. Make the schedules again.
schedules-when-unknown = A kind this version does not know
schedules-unknown-trigger = This version of Redshift does not know when it should run. It is kept, but does not run.
schedules-no-full = A schedule cannot have full access. Choose other permissions.
schedules-too-many = Its sessions have { $count } worktrees. Delete some of them, and it goes on.
schedules-sessions =
    { $count ->
        [one] { $count } session
       *[other] { $count } sessions
    }
schedules-tidy = Delete Sessions without Changes…
schedules-tidy-title =
    { $count ->
        [one] Delete { $count } session of this schedule?
       *[other] Delete { $count } sessions of this schedule?
    }
schedules-tidy-message = Their conversations are deleted, with what the agent reported there. So are their worktrees, with the files that Git ignores. Commits stay on their branches. Sessions stay that you have not looked at, that have changes that are not committed or commits that are on no branch, that stopped at a usage limit, or where something still goes on.
schedules-tidy-in-folder = Only their conversations are deleted, with what the agent reported there. The files in the project folder stay as they are. Sessions stay that you have not looked at, that stopped at a usage limit, or where something still goes on.
schedules-tidy-some-in-folder = Of sessions that worked in the project folder only the conversation is deleted. The files there stay as they are.
schedules-tidy-none-title = No session can be deleted
schedules-tidy-none = Those that are left are ones you have not looked at, have changes that are not committed or commits that are on no branch, stopped at a usage limit, are still in use, or are the one you are looking at.
schedules-bot-gone = Its folder is no longer there.
