# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

operation-run = コマンドを実行
operation-run-named = 「{ $name }」を実行
operation-run-menu = 実行
operation-stop-all = コマンドを停止
operation-stop-named = 「{ $name }」を停止
operation-show-named = 「{ $name }」を実行中。出力を表示
operation-more = ほかのコマンド
operation-all = すべてのコマンド
operation-add = サーバーの起動やテストなどのコマンドを追加
operation-output = コマンドの出力
operation-output-jump = 末尾へ移動
operation-none-title = まだ何も実行していません
operation-none-message = プロジェクトのコマンドの出力をここに表示します。
operation-stop = 停止
operation-again = 再実行
operation-open = { $address } を開く
operation-open-help = ブラウザで開く
operation-quote-button = 入力欄に引用
operation-quote-help = 出力の末尾を入力欄に入れる（送信はしない）
operation-state-runs = 実行中
operation-state-lingers = 終了。起動したプロセスが動作中
operation-state-stops = 停止処理中
operation-state-stuck = 停止できず
operation-state-done = 完了
operation-state-failed = 失敗
operation-state-stopped = 停止
operation-exit = 終了コード { $code }
operation-signal = シグナル { $signal } で終了
operation-not-started = 起動できず: { $reason }
operation-cleanup = 削除前のコマンド
operation-no-worktree = worktree は最初の送信で作られます。コマンドはその後に実行できます
operation-not-prepared = worktree を準備中
operation-not-rewinding = ファイルを戻している途中か、途中で止まっています
operation-not-removing = セッションを削除中
operation-mark-runs = 実行中: { $names }
operation-mark-failed = 失敗: { $names }
operation-mark-removing = 削除中
operation-notify-failed = コマンドが失敗
operation-close-title = 「{ $name }」を実行中です。停止してタブを閉じますか？
operation-close-message = 出力も消えます。
operation-close-button = 停止して閉じる
operation-stuck-title = 「{ $name }」を停止できませんでした
operation-stuck-message = 終了しないプロセスがあります。次の起動時にもう一度確認します。
operation-unclear-title = 前回のコマンドがまだ動いている可能性があります
operation-unclear-message =
    同じプロセスだと確かめられないため、停止していません。

    { $names }
operation-quote = 「{ $name }」が失敗しました（{ $result }）。以下は出力の末尾の引用です。
operation-quote-empty = 「{ $name }」が失敗しました（{ $result }）。出力はありません。
operation-edit = コマンドを編集…
operation-edit-title = { $project } のコマンド
operation-edit-message = セッションのフォルダで、ターミナルと同じ設定を使って実行します。設定はこの Mac にだけ保存します。$REDSHIFT_PROJECT はプロジェクトのフォルダ、$REDSHIFT_PORT はセッションごとのポート番号です。続く 9 個の番号も使えます。
operation-edit-list = 実行ボタン
operation-edit-list-help = 先頭のコマンドは、1 回押すだけで実行できます。
operation-edit-name = 名前
operation-edit-command = コマンド
operation-edit-command-placeholder = npm run dev -- --port $REDSHIFT_PORT
operation-edit-kind = 種類
operation-edit-stays = 動かし続ける
operation-edit-ends = 終わるまで
operation-edit-add = コマンドを追加
operation-edit-up = 上へ移動
operation-edit-down = 下へ移動
operation-edit-remove = 取り除く
operation-edit-setup = 準備
operation-edit-setup-help = 新しい worktree ごとに、エージェントが始める前に実行します。Git に含まれないものの用意に使います。
operation-edit-setup-placeholder = cp "$REDSHIFT_PROJECT/.env" . && npm install
operation-edit-cleanup = 削除前のコマンド
operation-edit-cleanup-help = worktree を削除する直前に実行します。セッションの片付けでは実行しません。
operation-edit-cleanup-placeholder = docker compose down --volumes
operation-unclear-item = { $name }（番号 { $group }）
operation-edit-missing = { $names } のコマンドが入力されていません。入力するか、一覧から取り除いてください。
operation-edit-changed = コマンドは、開いている間にほかの場所で変更されました。閉じて開き直すと、今の内容を確認できます。
