# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

host-reconnecting = Reconnecting… You can keep writing.
host-silent = Waiting for a response… You can keep writing.
host-unsaved-full = Changes can’t be saved. Check the free space on your disk.
host-unsaved = Changes can’t be saved. Trying again.
host-refused-unknown = The Redshift that runs the sessions is too old for this. Update it, then try again.
host-refused-busy = That can’t be done right now. Try again in a moment.
host-refused-elsewhere = That can only be done on the machine that runs the session.
host-refused-not-shown = That request was not on the screen yet. Look at it, then answer again.
host-refused-no-file = There is no such file, or it can’t be shown.
host-refused-outside = Only files in the folder of the session can be shown.
host-refused-too-large = That is too large to send.
host-refused-not-connected = That cannot be done while there is no connection with the machine.
host-refused-only-there = The page can only be opened on that machine.
host-silent-title = Redshift is not responding
host-silent-message = The part of Redshift that runs the agents does not answer. It may recover if you wait. Stopping it interrupts agents at work and running commands. The conversations are kept, but the last part may be lost.
host-silent-shared = Connections from other machines are lost too.
host-silent-wait = Wait
host-silent-restart = Stop and Restart
host-silent-restart-ask = Stop and Restart…
host-stuck-message = The part of Redshift that does not respond could not be ended. End “redshift” (PID { $pid }) in Activity Monitor, then try again. If that does not work, restart your Mac.
host-missing-title = Redshift can’t start
host-missing-message = The part of Redshift that runs the agents does not start or ends right away. The conversations are kept.
host-stranger-message = Something other than Redshift answers in its place. Quit it, then try again.
host-other-stuck-message = The other Redshift could not be ended. End “redshift” (PID { $pid }) in Activity Monitor, then try again. If that does not work, restart your Mac.
host-other-title = Another Redshift is still running
host-other-message =
    It has the same data and runs the agents, so this one cannot. It may be another version of Redshift.

    { $program }
host-other-end = End It and Continue…
host-other-end-title = End the other Redshift?
host-other-end-button = End
host-other-idle = No agent works there. The conversations are kept.
host-other-working =
    { $count ->
        [one] An agent is working there and is stopped.
       *[other] { $count } agents are working there and are stopped.
    } Commands that run end too. The conversations are kept.
host-other-running =
    { $count ->
        [one] An agent runs there and may be working. It is stopped.
       *[other] { $count } agents run there and may be working. They are stopped.
    } Commands that run end too. The conversations are kept.
host-retry = Try Again
host-older-title = Another Redshift is open
host-older-message = It is an older version that uses the same data. Quit it, or conversations may be lost.
host-command-usage =
    Usage: redshift host <command>

      status [--json]  Whether Redshift is running, and what works in it
      stop [--now]     Stops Redshift with all that runs in it. While something is at work, only with --now
host-command-usage-start =
    {"  "}start            Allows connections from other machines, and starts Redshift. Ends with 1 also if
    {"  "}                 it was turned on, but has to be allowed in System Settings or did not start
host-command-refused = Redshift did not answer. It does not listen to what runs in one of its sessions.
host-status-none = Redshift is not running.
host-status-running = Redshift is running (version { $version }).
host-status-other = Another Redshift is running: { $program }
host-status-screens = Connected screens: { $count }
host-status-working = Agents at work: { $count }
host-status-runs = Commands running: { $count }
host-status-shells = Terminals with running programs: { $count } ({ $names })
host-status-agents = Agents running, at work or not: { $count }
host-status-shared = Allow connections from other machines: on
host-status-not-shared = Allow connections from other machines: off
host-status-rests = It was stopped. It starts at the next login, when you open the app, or with: { $program } host start
host-status-stop = To stop it, quit Redshift or run: { $program } host stop
host-status-stop-shared = To stop it, choose Quit and Stop All Work… in the menu or run: { $program } host stop
host-start-done = Connections from other machines are now allowed. Redshift keeps running on this Mac after you quit it.
host-start-undo = To undo this, turn it off in Redshift's settings. To stop it only for now, run: { $program } host stop
host-start-approval = Until then it does not start by itself.
host-start-failed = Could not be turned on. The setting is still off.
host-start-none = Redshift did not start. Open the app.
host-stop-done = Redshift has stopped.
host-stop-working =
    { $count ->
        [one] An agent is working.
       *[other] { $count } agents are working.
    } Nothing was stopped. To stop anyway, add --now.
host-stop-running =
    { $count ->
        [one] An agent runs and may be working.
       *[other] { $count } agents run and may be working.
    } Nothing was stopped. To stop anyway, add --now.
host-stop-runs =
    { $count ->
        [one] A command is running.
       *[other] { $count } commands are running.
    } Nothing was stopped. To stop anyway, add --now.
host-stop-shells =
    { $count ->
        [one] Programs are running in { $count } terminal ({ $names }).
       *[other] Programs are running in { $count } terminals ({ $names }).
    } Nothing was stopped. To stop anyway, add --now.
host-stop-others = Something else, such as a deletion, is not finished. Nothing was stopped. To stop anyway, add --now.
host-stop-slow = Redshift is still ending its work.
host-question-unknown-title = This Version of Redshift Cannot Show a Question
host-question-unknown-message = It was canceled. Update Redshift on this Mac, then try again.
