# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

errand-changed = The files of “{ $bot }” have changed since you agreed to them. Point at it with @ again to look at them.
errand-no-bot = “{ $bot }” does not exist any more.
errand-limit = The usage limit was reached. It resets { $time }.
errand-timed-out = Stopped, as it was not done after { $minutes } minutes.
errand-row = Request to “{ $bot }” · { $state }
errand-stop = Stop “{ $name }”
errand-stop-menu = Stop Bot
errand-remembered =
    { $count ->
        [one] { $count } thing remembered
       *[other] { $count } things remembered
    }
errand-owed = Answer not passed on yet
errand-owed-tooltip = The agent gets it with your next message
errand-show = Show What “{ $bot }” Did
errand-close = Close
errand-choose = Choose Request
errand-show-menu = Show Request
errand-choice = { $bot }, { $time }
errand-state-running = Working for { $time }
errand-state-done = Done in { $time }
errand-state-stopped = Stopped
errand-state-failed = Failed
errand-state-limited = Usage limit reached
errand-state-timed-out = Out of time
errand-state-cut-off = Cut off as Redshift ended
errand-request = Request
errand-given-files =
    { $count ->
        [one] { $count } changed file attached
       *[other] { $count } changed files attached
    }
errand-given-uncommitted = Uncommitted changes
errand-given-branch = Changes of the branch
errand-given-since = Changes since { $base }
errand-given-nothing = No changes attached
errand-given-unknown = The changes could not be read
errand-given-named = Only the name was passed on
errand-given-cut = Lines are left out
errand-origin-own = Your Bot
errand-origin-project = Bot of { $project }
errand-origin-a-project = Project’s Bot
errand-whose-own = yours
errand-name-whose = { $name } ({ $whose })
errand-which-title = Two bots are called “{ $bot }”
errand-which-message = Which one do you mean?
errand-which-none = Send Without a Bot
errand-agree-message = This bot of { $project } can then be asked by the agent in this session. It will follow these files:
errand-agree-again-message = This bot of { $project } has changed since you agreed to it. It will follow these files:
errand-agree-button = Agree and Send
errand-unsaved = The reports could not be saved: { $reason }
