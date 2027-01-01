# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

merge-title = Merge #{ $number } into { $base }?
merge-changed = The pull request changed. Check it again.
merge-merge =
    { $count ->
        [one] This adds { $count } commit to { $base } with a merge commit. Redshift can’t undo it.
       *[other] This adds { $count } commits to { $base } with a merge commit. Redshift can’t undo it.
    }
merge-squash =
    { $count ->
        [one] This adds { $count } commit to { $base } as a new one. Redshift can’t undo it.
       *[other] This combines { $count } commits into one on { $base }. Redshift can’t undo it.
    }
merge-rebase =
    { $count ->
        [one] This replays { $count } commit on top of { $base }. Redshift can’t undo it.
       *[other] This replays { $count } commits on top of { $base }. Redshift can’t undo it.
    }
merge-confirm-merge = Merge
merge-confirm-squash = Squash and Merge
merge-confirm-rebase = Rebase and Merge
merge-no-checks = There are no checks.
merge-failed = Failed checks (not required): { $names }
merge-held = Checks that were canceled or wait for someone (not required): { $names }
merge-running = Checks still running (not required): { $names }
merge-more-checks = GitHub has more checks than are listed here.
merge-more-threads = Older review comments may be unresolved too.
merge-unpushed =
    { $count ->
        [one] { $count } unpushed commit is not included.
       *[other] { $count } unpushed commits are not included.
    }
merge-uncommitted = Uncommitted changes are not included.
merge-working = The agent is still working.
merge-closes = This closes { $issues }.
merge-deletes = GitHub is set to delete its branch “{ $branch }”.
