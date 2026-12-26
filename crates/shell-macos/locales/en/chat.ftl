# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

chat-no-projects-title = No projects yet
chat-no-projects-message = Add a folder, then give an agent something to do in it.
chat-no-task-title = No task selected
chat-no-task-message = Choose a task in the sidebar, or start a new one.
chat-empty-title = What should be done in { $project }?
chat-empty-bot-title = What should { $bot } do in { $project }?
chat-placeholder = Ask for anything
chat-placeholder-working = Add to what the agent is doing
chat-placeholder-approval = Write to deny and say what to do instead
chat-send = Send
chat-stop = Stop
chat-jump = Scroll to the latest
chat-next = Next
chat-next-tooltip =
    { $count ->
        [one] { $count } other task is waiting for you
       *[other] { $count } other tasks are waiting for you
    }
chat-working = Working for { $time }
chat-worked = Worked for { $time }
chat-interrupted = You stopped the agent.
chat-failed = The agent stopped with an error
chat-copy = Copy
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
