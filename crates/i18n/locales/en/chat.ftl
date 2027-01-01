# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

chat-no-projects-title = No projects yet
chat-no-projects-message = Add a folder, then give an agent something to do in it.
chat-no-session-title = No session selected
chat-no-session-message = Choose a session in the sidebar, or start a new one.
chat-empty-title = What should be done in { $project }?
chat-empty-bot-title = What should “{ $bot }” do in { $project }?
chat-placeholder = Ask for anything
chat-placeholder-working = Add to the work ({ $key }: when done)
chat-placeholder-approval = Deny and say what to do ({ $key }: when done)
chat-placeholder-question = Answer in your own words ({ $key }: when done)
chat-placeholder-answers = Press { $key } to answer
chat-send = Send
chat-stop = Stop
chat-force-stop = Force Stop
chat-stopping = Stopping
chat-stop-late = Force Stop also cuts off commands and writing
chat-list = Conversation
chat-list-hint = Move with the arrow keys and press Return to use what is there
chat-jump = Scroll to the latest
chat-earlier = Loading earlier messages…
chat-next = Next
chat-next-tooltip =
    { $count ->
        [one] { $count } other session needs your attention
       *[other] { $count } other sessions need your attention
    }
chat-working = Working for { $time }
chat-retries = Tries again { $time }
chat-subagents = Waiting for subagents for { $time }
chat-worked = Worked for { $time }
chat-interrupted = You stopped the agent
chat-cut-off-quit = The work was cut off when Redshift quit
chat-cut-off-crash = The work was cut off because Redshift ended unexpectedly
chat-continue = Continue Work
chat-continued = Continued after being cut off
chat-failed = The agent stopped with an error
chat-unprepared = The work could not begin
chat-unreadable = This part of the conversation cannot be read
chat-copy = Copy
chat-copy-answer = Copy answer
chat-copied = Copied
chat-work-commands =
    { $count ->
        [one] { $count } command
       *[other] { $count } commands
    }
chat-work-changed =
    { $count ->
        [one] { $count } file changed
       *[other] { $count } files changed
    }
chat-work-read =
    { $count ->
        [one] { $count } file read
       *[other] { $count } files read
    }
chat-work-searches =
    { $count ->
        [one] { $count } search
       *[other] { $count } searches
    }
chat-work-others =
    { $count ->
        [one] { $count } other action
       *[other] { $count } other actions
    }
chat-entry-running = Running
chat-entry-done = Done
chat-entry-failed = Failed
chat-entry-denied = Not allowed by the automatic review: { $reason }
chat-result-more =
    { $count ->
        [one] Show { $count } more line
       *[other] Show { $count } more lines
    }
chat-result-less = Show less
chat-result-omitted =
    { $count ->
        [one] { $count } line was not kept
       *[other] { $count } lines were not kept
    }
chat-result-read = Lines { $first }–{ $last } of { $total }
chat-result-empty-file = The file is empty
chat-preparing = Preparing the worktree, { $time }
chat-written = Waiting for Git to finish writing files here · { $time }
chat-written-by = Waiting for Git (process { $process }) to finish writing files here · { $time }
chat-remembered = Remembered
chat-not-remembered = Could not be remembered
chat-memory = Show Memory

# Over the message field, about approvals that wait
chat-send-denies =
    { $count ->
        [one] Sending denies { $count } pending approval
       *[other] Sending denies { $count } pending approvals
    }
chat-send-denies-some =
    { $count ->
        [one] Sending denies { $count } pending approval. Still waiting after that: { $others }
       *[other] Sending denies { $count } pending approvals. Still waiting after that: { $others }
    }
chat-send-answers = Sending answers the question in your own words
chat-send-leaves =
    { $count ->
        [one] { $count } approval arrived. Sending leaves it waiting
       *[other] { $count } approvals arrived. Sending leaves them waiting
    }
chat-send-leaves-later =
    { $count ->
        [one] { $count } approval arrived. Sending leaves it waiting, and your message arrives after this work
       *[other] { $count } approvals arrived. Sending leaves them waiting, and your message arrives after this work
    }
chat-send-leaves-question = A question arrived. Sending leaves it waiting
chat-send-leaves-question-later = A question arrived. Sending leaves it waiting, and your message arrives after this work
chat-send-deny = Deny and Send
chat-waiting =
    { $count ->
        [one] { $count } pending approval out of view
       *[other] { $count } pending approvals out of view
    }
chat-waiting-show = Show
