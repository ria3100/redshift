# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

pull-title = Pull Request
pull-close = Close Pull Request
pull-toggle = Show or hide the pull request
pull-browser = Open in Browser
pull-none = No pull request
pull-none-help = The pull request of this branch shows here
pull-loading = Reading the pull request…
pull-old = This is what was read before
pull-by = { $author } · { $base } ← { $head }
pull-ghost = Deleted account
pull-ready = Ready to merge
pull-checking = GitHub is checking
pull-unclear = Can’t tell whether it can be merged
pull-rests = GitHub’s limit is near
pull-rests-help = It is asked again within 15 minutes
pull-blocked = GitHub’s rules don’t allow merging yet
pull-behind = The branch is behind its base
pull-failed = Failed: { $names }
pull-held = Canceled or waiting for someone: { $names }
pull-running = Running: { $names }
pull-missing = Not started yet: { $names }
pull-changes-requested = Changes requested by { $names }
pull-lacks-approval = Needs an approving review
pull-no-permission = You don’t have permission to merge
pull-queue = Merging goes through a queue on GitHub
pull-auto = Auto-merge is on
pull-reviewers = Reviewers
pull-approved = Approved
pull-requested = Changes requested
pull-description = Description
pull-no-description = No description
pull-checks = Checks
pull-no-checks = No checks reported
pull-all-passed = All checks passed
pull-required = Required
pull-check-open = Open { $name } in the browser
pull-comments = Comments
pull-no-comments = No comments yet
pull-resolved = Resolved
pull-outdated = Outdated
pull-hidden = Hidden on GitHub
pull-edited = Edited
pull-comment-open = Open the comment by { $author } in the browser
pull-more = There is more on GitHub
pull-had-hidden = Parts that GitHub doesn’t show were left out
pull-passed =
    { $count ->
        [one] { $count } check passed
       *[other] { $count } checks passed
    }
pull-unread-failures =
    { $count ->
        [one] { $count } more failed check on GitHub
       *[other] { $count } more failed checks on GitHub
    }
pull-unresolved =
    { $count ->
        [one] { $count } unresolved review comment
       *[other] { $count } unresolved review comments
    }
pull-commits =
    { $count ->
        [one] { $count } commit
       *[other] { $count } commits
    }
pull-merge = Merge…
pull-method = How to merge
pull-method-merge = Merge Commit
pull-method-squash = Squash
pull-method-rebase = Rebase
pull-merge-browser = Merge in Browser
pull-end-draft = Mark as Ready
pull-end-draft-help = Tells reviewers on GitHub that it can be reviewed
pull-work-looking = Checking the pull request…
pull-work-merging = Merging…
pull-work-ending-draft = Marking as ready…
pull-work-changed = The pull request changed, so nothing was done. Check it again.
pull-work-unclear = The result is unknown. Check it on GitHub.
pull-work-merged = Merged
pull-work-draft-ended = Marked as ready
pull-not-merged = It wasn’t merged
pull-still-draft = It is still a draft
pull-others = Other open pull requests of this branch
pull-into = Into { $base } · { $repository }
pull-choose = Show This One
pull-choose-help = The panel, the button at the top and the comparison with the base go by it from now on
pull-choose-watched = Stop watching the pull request first
pull-log-show = Show the log of { $name }
pull-log-hide = Hide the log of { $name }
pull-log-of = Log of { $name }
pull-log-reading = Reading the log…
pull-log-empty = The log is empty
pull-log-cut = This is a part of the log. All of it is on GitHub.
pull-rerun = Run { $name } again
pull-rerun-all =
    { $count ->
        [one] Run the failed check of this workflow again
       *[other] Run the { $count } failed checks of this workflow again
    }
pull-rerun-starting = Asking GitHub to run it again…
pull-rerun-started = Running again
pull-not-rerun = It wasn’t run again
pull-rerun-running = This workflow is still running. Its checks can run again once it ends.
pull-rerun-too-old = GitHub runs checks again only within 30 days of their first run
pull-news-unclear = The commits changed since you last looked
pull-news =
    { $count ->
        [one] { $count } new commit since you last looked
       *[other] { $count } new commits since you last looked
    }
pull-post-comment-title = Comment on pull request #{ $number }?
pull-post-reply-title = Reply to the thread on { $place }?
pull-post-public = This is posted on GitHub under your name.
pull-post-comment = Comment
pull-post-reply = Reply
pull-comment = Write a Comment
pull-comment-field = Write a comment
pull-reply = Reply
pull-reply-field = Write a reply
pull-write-on = Continue Writing
pull-write-close = Close
pull-post = Post on GitHub…
pull-posting = Posting on GitHub…
pull-not-posted = It wasn’t posted
pull-post-refused = Nothing was written to GitHub
pull-in-review = It was added to the review that you have begun on GitHub. Others see it once you submit that.
pull-resolve = Resolve
pull-resolving = Resolving…
pull-unresolve = Unresolve
pull-reopening = Unresolving…
pull-not-settled = The thread wasn’t changed
pull-ended = Redshift can’t write to a pull request that was merged or closed
pull-thread-gone = The thread wasn’t found
pull-thread-unread = This thread isn’t shown here. Check it in the browser.
pull-locked = The conversation is locked on GitHub
pull-post-no-permission = You don’t have permission to do this
pull-left = Not posted
pull-left-delete = Delete Text
pull-quote = Add to Message
