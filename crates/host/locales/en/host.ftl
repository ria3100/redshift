# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

host-reconnecting = Reconnecting… You can keep writing.
host-unsure = Connection lost while sending. The message may have arrived; check before sending again.
host-unsure-close = Close
host-unsure-comment = The connection was lost while saving. The comment may be there already.
host-missing-title = Redshift cannot do its work
host-missing-message = The part of Redshift that runs the agents does not start or ends right away. The conversations are kept.
host-stranger-message = Something other than Redshift answers in its place. Quit it, then try again.
host-other-title = Another build of Redshift is still running
host-other-message =
    It has the same data and runs the agents, so this one cannot. It may be left from an update.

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
