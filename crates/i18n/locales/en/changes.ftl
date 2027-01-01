# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

changes-toggle = Show or hide changes
changes-close = Close changes
changes-scope = What to compare
changes-uncommitted = Uncommitted changes
changes-branch = Whole branch
changes-since = Since { $branch }
changes-last-turn = Last turn
changes-turn = Earlier turn
changes-of-turn = Show what this turn changed
changes-files =
    { $count ->
        [one] { $count } file changed
       *[other] { $count } files changed
    }
changes-lines = { $added } lines added, { $removed } removed
changes-none = No changes
changes-show-branch = Show Branch Changes
changes-no-repository-title = Not a Git repository
changes-no-repository-message = Changes are shown for projects in a Git repository.
changes-no-base-title = Nothing to compare with
changes-no-base-message = The project is on its main branch.
changes-failed = The changes could not be read
changes-added = New
changes-deleted = Deleted
changes-renamed = Renamed
changes-binary = Binary file
changes-cut = The rest of this file is not shown.
changes-list = Changed lines
changes-list-hint = Move with the arrow keys and press Return to comment on a line
changes-comment = Comment
changes-comment-help = Comment on this line. Shift-click another line to include it.
changes-comment-placeholder = What should change here?
changes-comment-add = Add Comment
changes-comment-edit = Edit comment
changes-comment-delete = Delete comment
changes-comment-left = Unfinished comment
changes-comment-edit-left = Unfinished edit
changes-comment-outdated = The code here is different now
changes-comments =
    { $count ->
        [one] { $count } comment
       *[other] { $count } comments
    }
changes-comments-remove = Delete all comments
changes-line = Line { $line }
changes-line-range = Lines { $first }–{ $last }
