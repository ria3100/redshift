# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

delegation-title = Workers
delegation-off = Off
delegation-off-detail = The agent does everything itself
delegation-auto = When useful
delegation-auto-detail = The agent decides for each request whether a Worker, another agent in the same folder, makes the changes
delegation-always = Always
delegation-always-detail = Workers make every change; the agent plans and checks as Coordinator
delegation-named-off = No Workers
delegation-named-auto = Workers when useful
delegation-named-always = Always Workers
delegation-fixed = Can be changed once the work is done
delegation-row = Request to Worker “{ $worker }” · { $state }
delegation-waits = Waiting for the Worker for { $time }
delegation-reported = Report from Workers
delegation-reported-show = Show the report
delegation-more = Further request from the Coordinator
delegation-owed = Report not passed on yet
delegation-stop-menu = Stop Worker
delegation-asks = The Coordinator and its Workers went back and forth many times. Go on?
delegation-continue = Continue
delegation-end = Stop Here
delegation-continue-menu = Continue with Workers
delegation-working = { $count ->
    [one] { $count } Worker working
   *[other] { $count } Workers working
}
delegation-too-old = { $agent } is too old to have Workers and does everything itself. To use Workers, update { $agent } to { $needed } or later, then start a new session.
delegation-no-hook = { $agent } has no Workers and does everything itself, as Redshift cannot keep both from editing at the same time. If hooks are turned off in its settings, turn them on and start a new session. If your organization restricts them, ask your administrator.
