# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

agent-not-found = “{ $program }” was not found. Install { $agent }, then send the message again.
agent-unknown = This version of Redshift does not know the agent “{ $agent }”. The session is kept, but cannot go on.
agent-no-bots = { $agent } cannot work as a bot.
agent-no-folder = The project’s folder does not exist: { $folder }
agent-no-worktree = The worktree could not be made. { $reason }
agent-setup-failed =
    The project’s setup command failed. Send a message to go on anyway.

    { $reason }
agent-too-old = { $agent } { $found } is too old. Update it to { $needed } or later, then send the message again.
agent-of-unknown-version = { $agent } does not tell its version. Update it to { $needed } or later, then send the message again.
agent-signed-out = You are not signed in to { $agent }. Run “{ $program }” in Terminal and sign in, then send the message again.
agent-no-answer = { $agent } did not answer, so it was stopped. Send the message again to go on.
agent-edited-bot = { $agent } was stopped because it changed a file of your bots without asking: { $path }. Check that file before you go on.
agent-auto-with-bot = With automatic permissions, { $agent } could change the bot’s own files, because they are in this session’s folder. Choose other permissions, then send the message again.
