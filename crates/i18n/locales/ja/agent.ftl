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
agent-signed-out = { $agent } にログインしていません。ターミナルで「{ $command }」を実行してから、もう一度送信してください。
agent-no-answer = { $agent } から応答がないため、停止しました。もう一度送信すると続けられます。
agent-edited-bot = { $agent } が Bot のファイルを確認なしで変更したため、停止しました: { $path }。続ける前に、このファイルを確認してください。
agent-mode-with-bot = Bot のファイルがこのセッションのフォルダ内にあるため、権限が「{ $mode }」だと { $agent } が変更できてしまいます。別の権限を選んでから、もう一度送信してください。
agent-no-model = { $agent } のモデル「{ $model }」は使えなくなっています。別のモデルを選んでから、もう一度送信してください。
agent-title = エージェント
agent-state-unknown = 確認中…
agent-state-usable = 使える
agent-state-missing = 見つかりません
agent-state-too-old = 古い（{ $needed } 以降が必要）
agent-state-signed-out = ログインが必要
agent-state-unclear = 確認できません
agent-state-no-bots = Bot として動かせません
agent-state-named = { $agent }: { $state }
agent-check-again = もう一度調べる
agent-check-again-named = { $agent } をもう一度調べる
agent-settings = エージェントの設定…
agent-setup-show = 使えるようにする手順
agent-setup-show-named = { $agent } を使えるようにする手順
agent-setup-install = インストール
agent-setup-update = 更新
agent-setup-sign-in = ログイン
agent-setup-copy = コマンドをコピー: { $command }
agent-setup-hint = ターミナルで実行します。Redshift に戻ると、もう一度調べます。
agent-setup-unclear = プログラムはありますが、使えるかどうかを確認できませんでした。選んで送信することはできます。
agent-setup-page = { $agent } の公式の手順
