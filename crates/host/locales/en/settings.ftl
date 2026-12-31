# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

settings-title = Settings
settings-agents = Agents
settings-new-sessions = New Sessions
settings-default-agent = Default agent
settings-default-agent-detail = New sessions begin with this agent. You can change it until you send the first message.
settings-default-mode = Permissions
settings-default-mode-detail = What new sessions begin with. Each session can be changed on its own.
settings-default-mode-full = New sessions run commands and change files without asking you. Schedules and Workers never do.
settings-default-model = Model ({ $agent })
settings-default-model-detail = What new sessions begin with. With Default, the agent decides.
settings-default-model-gone = Not offered now, so new sessions begin with Default.
settings-default-effort = Thinking ({ $agent })
settings-default-effort-detail = Deeper thinking takes longer and can reach usage limits sooner.
settings-watch = Pull Requests
settings-auto-push = Push fixes automatically
settings-auto-push-detail = For watches you begin from now on: what the agent commits goes to GitHub without asking you. Each watch can be changed on its own.
settings-limit = Usage Limits
settings-auto-resume = Resume automatically after a usage limit
settings-auto-resume-detail = Sessions that reach the limit from now on continue once it resets. The Mac has to be awake and Redshift open.
settings-sleep = Sleep
settings-keeps-awake = Keep this Mac awake while agents work
settings-keeps-awake-detail = Also while commands run that end by themselves, but not while an agent only waits for your answer. The display can turn off. With its lid closed or a low battery the Mac still goes to sleep.
settings-worktrees = Worktrees
settings-clears-worktrees = Delete old worktrees automatically
settings-clears-worktrees-detail = Deletes them 14 days after the session was archived (1 day for a scheduled one without changes), with the files Git ignores. The conversation and commits stay, and a new message makes the worktree again. One with uncommitted changes is kept.
settings-delegation = Leave work to Workers
settings-delegation-detail = What new sessions begin with. A Worker is another agent that makes the changes in the same folder. The session’s agent is its Coordinator: it plans and checks. Scheduled sessions have none.
settings-worker-model = Worker model ({ $agent })
settings-worker-model-detail = For Workers that begin from now on.
settings-worker-model-same = Same as the session
settings-machines = Other Machines
settings-sharing = Allow connections from other machines
settings-sharing-detail = While you are logged in to this Mac, work goes on after you quit Redshift. To stop the work too, choose Quit and Stop All Work… in the menu. Nothing can connect while this Mac sleeps. Anyone who can connect to this Mac over SSH can also answer the agents’ requests for permission.
settings-sharing-preparing = Getting ready. This can take a minute.
settings-sharing-ready = Ready.
settings-sharing-approval = Allow Redshift under Login Items in System Settings.
settings-sharing-open = Open
settings-sharing-failed = Could not be turned on.
settings-sharing-kept = Could not be turned off.
settings-sharing-missing = Redshift cannot start by itself at login. Open it again to retry.
