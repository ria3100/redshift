# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

agent-not-found = 「{ $program }」が見つかりません。{ $agent } をインストールしてから、もう一度送信してください。
agent-unknown = このバージョンの Redshift は、エージェント「{ $agent }」に対応していません。セッションは残りますが、続けることはできません。
agent-no-bots = { $agent } は Bot として動かせません。
agent-no-folder = プロジェクトのフォルダがありません: { $folder }
agent-no-worktree = worktree を作成できませんでした。{ $reason }
agent-setup-failed =
    プロジェクトの準備コマンドが失敗しました。もう一度送信すると、このまま続けます。

    { $reason }
agent-too-old = { $agent } { $found } は古いため使えません。{ $needed } 以降に更新してから、もう一度送信してください。
agent-of-unknown-version = { $agent } のバージョンが分かりません。{ $needed } 以降に更新してから、もう一度送信してください。
agent-signed-out = { $agent } にログインしていません。ターミナルで「{ $program }」を実行してログインしてから、もう一度送信してください。
agent-no-answer = { $agent } から応答がないため、停止しました。もう一度送信すると続けられます。
agent-edited-bot = { $agent } が Bot のファイルを確認なしで変更したため、停止しました: { $path }。続ける前に、このファイルを確認してください。
agent-auto-with-bot = Bot のファイルがこのセッションのフォルダ内にあるため、権限が「自動」だと { $agent } が変更できてしまいます。別の権限を選んでから、もう一度送信してください。
