# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

update-title = Update when the work is done?
update-agents =
    { $count ->
        [one] An agent is working.
       *[other] { $count } agents are working.
    }
update-runs =
    { $count ->
        [one] A command is running.
       *[other] { $count } commands are running.
    }
update-quits = To update, Redshift has to quit, which stops that work.
update-later = Update When Done
update-now = Update Now
update-stays-title = Some commands are stopped for the update
update-stays =
    These commands do not end by themselves and are stopped for the update:
    { $names }
