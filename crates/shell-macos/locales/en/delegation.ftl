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
delegation-row = { $worker } · { $state }
delegation-asker = Worker “{ $worker }”
delegation-waits = Waiting for the Worker for { $time }
delegation-reported = Workers reported
delegation-more = More work from the Coordinator
delegation-owed = Report not passed on yet
delegation-stop-worker = Stop “{ $worker }”
delegation-stop-menu = Stop Worker
delegation-asks = The Coordinator and its Workers went back and forth many times. Go on?
delegation-continue = Continue
delegation-end = Stop Here
delegation-continue-menu = Continue with Workers
delegation-working = { $count ->
    [one] { $count } Worker working
   *[other] { $count } Workers working
}
