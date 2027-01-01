# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

publish-commit = Commit
publish-commit-help =
    { $count ->
        [one] Ask the agent to commit the changes in { $count } file
       *[other] Ask the agent to commit the changes in { $count } files
    }
publish-push = Push
publish-push-count = Push { $count }
publish-pushing = Pushing…
publish-push-help =
    { $count ->
        [one] Push { $count } commit
       *[other] Push { $count } commits
    }
publish-push-failed = The branch could not be pushed
publish-push-unclear = The branch “{ $branch }” follows “{ $upstream }” at “{ $remote }”, so it is not clear where to push it. Ask the agent to push it to the right place.
publish-create = Create Pull Request
publish-create-help = Ask the agent to commit, push and create a pull request
publish-commit-push = Commit & Push
publish-commit-push-help = Ask the agent to commit the changes and push
publish-commit-create = Commit, Push & Create PR
publish-push-create = Push & Create PR
publish-push-create-help = Ask the agent to push the commits and create a pull request
publish-main-title = Push to the default branch “{ $branch }”?
publish-main-push =
    { $count ->
        [one] { $count } commit goes to “{ $branch }” at “{ $remote }”, without a pull request.
       *[other] { $count } commits go to “{ $branch }” at “{ $remote }”, without a pull request.
    }
publish-main-commit = The agent commits the changes and pushes them to “{ $branch }” at “{ $remote }”, without a pull request.
publish-no-changes = Nothing to commit
publish-nowhere = No remote to push to
publish-no-access = You can’t push to this pull request
publish-nothing-to-push = Nothing to push
publish-no-commits = No commits for a pull request
publish-main-branch = Not from the default branch
publish-has-pull = Already has a pull request
publish-unknown = GitHub has not answered yet
publish-working = The agent is working
publish-unheard = The agent cannot be asked now
publish-fix = Fix Checks
publish-fix-help = Ask the agent to fix the checks that failed and commit. You push the fix.
publish-conflicts = Resolve Conflicts
publish-conflicts-help = Ask the agent to merge the base branch, resolve the conflicts and commit. You push the result.
publish-update = Update Branch
publish-update-help = Ask the agent to merge the base branch and commit. You push the result.
publish-open = Open Pull Request
publish-more = More ways to publish
publish-draft = Draft
publish-merged = Merged
publish-closed = Closed
publish-checks-pending = Checks are running
publish-checks-passed = Checks passed
publish-checks-failed = Checks failed
publish-checks-held = Checks were canceled or wait for a person
publish-has-conflicts = Has conflicts
publish-queued = Waits in the queue already
publish-not-asked-done = What was waiting to be asked was left out: there was nothing left to do
publish-not-asked-branch = What was waiting to be asked was left out: another branch is checked out
publish-ask-commit = Commit the changes of this work, and leave out what does not belong to it. Do not push.
publish-ask-pull = Commit what is not committed yet, push this branch and create a pull request. Follow the repository’s template and conventions.
publish-ask-pull-from = Commit what is not committed yet, push this branch and create a pull request. Follow the repository’s template and conventions. The branch began from { $base }.
publish-ask-push = Commit the changes of this work, and leave out what does not belong to it. Then push the branch “{ $branch }”. Do not create a pull request.
publish-ask-pull-closes = {" "}Write “Closes #{ $number }” in its description, as the work is for that issue.
publish-ask-push-set = Commit the changes of this work, and leave out what does not belong to it. Then push the current branch with `git -c push.default=upstream push`, exactly so and with no other destination. If that fails, try nothing else and say so. Do not create a pull request.
publish-ask-pull-only = Push this branch and create a pull request. Do not commit anything more. Follow the repository’s template and conventions.
publish-ask-pull-only-from = Push this branch and create a pull request. Do not commit anything more. Follow the repository’s template and conventions. The branch began from { $base }.
publish-ask-fix =
    These checks of pull request #{ $number } failed. Find out why, fix it and commit. Do not push; the user does that.

    { $checks }
publish-ask-conflicts = Pull request #{ $number } has conflicts with { $base }. Merge the latest { $base }, resolve the conflicts and commit. Do not push; the user does that.
publish-ask-update = Pull request #{ $number } is behind { $base }. Merge the latest { $base } and commit. Do not push; the user does that.
