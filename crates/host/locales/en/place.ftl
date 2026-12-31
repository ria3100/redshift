# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

place-title = Where to work
place-worktree = New worktree
place-worktree-detail = A folder and branch of its own from { $branch }, without uncommitted changes
place-worktree-latest = A folder and branch of its own from the latest { $branch }, without uncommitted changes
place-folder = Project folder
place-folder-detail = Shared with other sessions; good for small work
place-note-stale = Started from the last known { $branch } because the latest could not be fetched
place-note-here = Started from the current commit on this Mac because the latest main could not be fetched
place-note-left-out =
    { $count ->
        [one] { $count } commit on this Mac’s { $branch } is not in { $base }, so it is not included
       *[other] { $count } commits on this Mac’s { $branch } are not in { $base }, so they are not included
    }
place-note-folder = Started from the current commit because { $branch } does not have this project’s folder
place-note-both = { $first }. { $second }.
place-branch-choose = Choose Starting Branch…
place-branch-from = From { $branch }
place-branch-search = Search branches
place-branch-search-clear = Clear
place-branch-latest = Latest { $branch }
place-branch-current = Current branch
place-branch-remote = Remote
place-branch-chosen = Chosen
place-branch-loading = Loading branches…
place-branch-none = No matching branches
place-branch-cut = Showing the first { $count }; search to narrow them down
place-branch-gone = Could not start: branch { $branch } was not found
place-branch-not-fetched = Could not start: the latest { $branch } could not be fetched
place-branch-no-folder = Could not start: branch { $branch } does not have the project folder
