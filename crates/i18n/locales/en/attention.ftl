# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

attention-title = Needs Attention
attention-mark-unread = Mark as Unread
attention-archive = Archive Session
attention-archive-stops = Archive and Stop Commands
attention-archive-title =
    { $sessions ->
        [one] Archive the session with “{ $names }” running in the terminal?
       *[other] Archive { $sessions } sessions? “{ $names }” is running in the terminal.
    }
attention-archive-message =
    { $count ->
        [one] This program will be ended.
       *[other] These programs will be ended.
    }
attention-archive-button = Archive
attention-unarchive = Unarchive Session
attention-archived = Archived
attention-archived-note = Archived. A message brings it back.
attention-merged = #{ $number } is merged.
attention-merged-archive = Archive
attention-merged-keep = Keep in the list
attention-keep-menu = Keep in List
attention-snooze = Snooze
attention-snooze-hour = For 1 Hour
attention-snooze-tomorrow = Until Tomorrow at 9:00
attention-snooze-week = Until Monday at 9:00
attention-snooze-choose = Choose Date and Time…
attention-snooze-end = End Snooze
attention-snoozed-until = Snoozed until { $time }
attention-returned = The snooze is over
attention-choose-title = Snooze until when?
attention-choose-button = Snooze
attention-notify-approval = Waiting for your approval
attention-notify-question = Has a question for you
attention-notify-done = Done
attention-notify-failed = Failed
attention-several-title = { $count } notices
attention-several = They came while Redshift was not open

put-away-archived =
    { $count ->
        [one] Archived
       *[other] Archived { $count }
    }
put-away-snoozed =
    { $count ->
        [one] Snoozed
       *[other] Snoozed { $count }
    }
put-away-stopped = Stopped commands and closed terminals do not come back
put-away-kept-archived =
    { $count ->
        [one] 1 could not be archived now
       *[other] { $count } could not be archived now
    }
put-away-kept-snoozed =
    { $count ->
        [one] 1 could not be snoozed now
       *[other] { $count } could not be snoozed now
    }
put-away-undo = Undo
put-away-undone = Brought back { $count }. Left { $left } that had changed.
put-away-undo-archive = Undo Archive
put-away-undo-snooze = Undo Snooze
