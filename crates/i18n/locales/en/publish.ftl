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
publish-fix = Fix Checks
publish-fix-help = Ask the agent to fix the checks that failed and commit. You push the fix.
publish-conflicts = Resolve Conflicts
publish-conflicts-help = Ask the agent to merge the base branch, resolve the conflicts and commit. You push the result.
publish-open = Open Pull Request
publish-more = More ways to publish
publish-draft = Draft
publish-merged = Merged
publish-closed = Closed
publish-checks-pending = Checks are running
publish-checks-passed = Checks passed
publish-checks-failed = Checks failed
publish-checks-held = Checks were cancelled or wait for a person
publish-has-conflicts = Has conflicts
publish-ask-commit = Commit the changes of this work, and leave out what does not belong to it. Do not push.
publish-ask-pull = Commit what is not committed yet, push this branch and create a pull request. Follow the repository’s template and conventions.
publish-ask-pull-from = Commit what is not committed yet, push this branch and create a pull request. Follow the repository’s template and conventions. The branch began from { $base }.
publish-ask-fix =
    These checks of pull request #{ $number } failed. Find out why, fix it and commit. Do not push; the user does that.

    { $checks }
publish-ask-conflicts = Pull request #{ $number } has conflicts with { $base }. Merge the latest { $base }, resolve the conflicts and commit. Do not push; the user does that.
