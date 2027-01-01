# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

host-reconnecting = つなぎ直しています。入力は続けられます
host-silent = 応答を待っています。入力は続けられます
host-unsaved-full = 変更を保存できません。ディスクの空きを確認してください
host-unsaved = 変更を保存できません。再試行しています
host-refused-unknown = セッションを実行している Redshift が古いため、この操作はできません。更新してから、やり直してください。
host-refused-busy = 今はこの操作ができません。少し待ってから、やり直してください。
host-refused-elsewhere = この操作は、セッションを実行しているマシンでだけできます
host-refused-not-shown = まだ画面に表示されていない確認でした。内容を見てから、もう一度答えてください。
host-refused-no-file = ファイルがないか、表示できないものです
host-refused-outside = 表示できるのは、セッションのフォルダにあるファイルだけです
host-refused-too-large = 大きすぎるため、送信できません
host-refused-not-connected = マシンとつながっていないため、この操作はできません
host-refused-only-there = このページは、そのマシンでだけ開けます
host-silent-title = Redshift が応答していません
host-silent-message = エージェントを動かす部分から応答がありません。待つと元に戻ることがあります。停止すると、作業中のエージェントと実行中のコマンドが中断されます。会話は残りますが、最後の部分が失われることがあります。
host-silent-shared = ほかのマシンからの接続も切れます。
host-silent-wait = 待つ
host-silent-restart = 停止して再起動
host-silent-restart-ask = 停止して再起動…
host-stuck-message = 応答しなくなった部分を終了できませんでした。アクティビティモニタで「redshift」（PID { $pid }）を終了してから、もう一度お試しください。終了できないときは、Mac を再起動してください。
host-missing-title = Redshift の動作を開始できません
host-missing-message = エージェントを動かす部分が起動しないか、すぐに終了しています。会話は残っています。
host-stranger-message = Redshift の代わりに別のものが応答しています。それを終了してから、もう一度お試しください。
host-other-stuck-message = もう一方の Redshift を終了できませんでした。アクティビティモニタで「redshift」（PID { $pid }）を終了してから、もう一度お試しください。終了できないときは、Mac を再起動してください。
host-other-title = 別の Redshift がまだ動いています
host-other-message =
    その Redshift が同じデータを使ってエージェントを動かしているため、こちらでは開始できません。バージョンの違う Redshift が残っている可能性があります。

    { $program }
host-other-end = 終了させて続ける…
host-other-end-title = もう一方の Redshift を終了させますか？
host-other-end-button = 終了させる
host-other-idle = 作業中のエージェントはありません。会話は残ります。
host-other-working = { $count } 件のエージェントが作業中で、中断されます。実行中のコマンドも終了します。会話は残ります。
host-other-running = { $count } 件のエージェントが起動していて、作業中の可能性があります。中断され、実行中のコマンドも終了します。会話は残ります。
host-retry = もう一度試す
host-older-title = 別の Redshift が動いています
host-older-message = 同じデータを使う古いバージョンです。会話が失われないよう、そちらを終了してください。
host-command-usage =
    使い方: redshift host <コマンド>

      status [--json]  Redshift が動いているかと、作業の状況を表示します
      stop [--now]     Redshift を、実行中のものも含めて停止します。作業中のものがあるときは --now が必要です
host-command-usage-start =
    {"  "}start            ほかのマシンからの接続を許可し、Redshift を起動します。オンになっても、
    {"  "}                 システム設定での許可が必要なときや、起動しなかったときは 1 で終わります
host-command-refused = Redshift から応答がありません。Redshift のセッションの中で実行したコマンドには応答しません。
host-status-none = Redshift は動いていません。
host-status-running = Redshift は動いています（バージョン { $version }）。
host-status-other = 別の Redshift が動いています: { $program }
host-status-screens = つながっている画面: { $count }
host-status-working = 作業中のエージェント: { $count }
host-status-runs = 実行中のコマンド: { $count }
host-status-shells = プログラムが動いているターミナル: { $count }（{ $names }）
host-status-agents = 起動しているエージェント（作業中とは限りません）: { $count }
host-status-shared = ほかのマシンからの接続を許可: オン
host-status-not-shared = ほかのマシンからの接続を許可: オフ
host-status-rests = 停止済みです。次のログイン、アプリを開いたとき、または次の実行で起動します: { $program } host start
host-status-stop = 停止するには、Redshift を終了するか、次を実行してください: { $program } host stop
host-status-stop-shared = 停止するには、メニューの「作業も停止して終了…」を選ぶか、次を実行してください: { $program } host stop
host-start-done = ほかのマシンからの接続を許可しました。Redshift を終了しても、この Mac で動き続けます。
host-start-undo = やめるには、Redshift の設定でオフにしてください。今だけ停止するには、次を実行してください: { $program } host stop
host-start-approval = それまでは自動で起動しません。
host-start-failed = オンにできませんでした。設定はオフのままです。
host-start-none = Redshift が起動しませんでした。アプリを開いてください。
host-stop-done = Redshift を停止しました。
host-stop-working = { $count } 件のエージェントが作業中のため、何も停止していません。それでも停止するには --now を付けてください。
host-stop-running = { $count } 件のエージェントが起動していて、作業中の可能性があるため、何も停止していません。それでも停止するには --now を付けてください。
host-stop-runs = { $count } 件のコマンドが実行中のため、何も停止していません。それでも停止するには --now を付けてください。
host-stop-shells = { $count } 個のターミナルでプログラム（{ $names }）が動いているため、何も停止していません。それでも停止するには --now を付けてください。
host-stop-others = 削除などの処理が続いているため、何も停止していません。それでも停止するには --now を付けてください。
host-stop-slow = Redshift はまだ作業を終えている途中です。
host-question-unknown-title = このバージョンの Redshift では表示できない質問があります
host-question-unknown-message = 質問はキャンセルしました。この Mac の Redshift を更新してから、やり直してください。
