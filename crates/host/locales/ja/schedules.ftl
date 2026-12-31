# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

schedules-menu-new = 新しい予定…
schedules-title = 予定
schedules-only = { $bot }の予定のみ
schedules-all = すべて表示
schedules-open-trouble = 予定: 実行できないものあり
schedules-of-bot = 予定
schedules-help-label = 予定について
schedules-help = Redshift の起動中、決めた時刻に Bot が作業します。毎回、新しい worktree のセッションで動きます。スリープ中や終了中に過ぎた分は、あとで1回だけ実行します。前の回が続いている間の分は見送り、途中で切れた回はやり直しません。新しい回が始まると、読み終えて変更の残っていない前のセッションは片付け済みへ移ります。
schedules-empty-message = 決めた時刻に Bot が作業します。Redshift がプッシュや PR の作成をすることはありません。
schedules-add = 予定を追加
schedules-new = 新しい予定
schedules-edit = 予定を編集
schedules-edit-named = { $project } の { $bot }の予定を編集
schedules-on-named = { $project } の { $bot }の予定をオン
schedules-bot = Bot
schedules-project = プロジェクト
schedules-no-bots = 使える Bot なし
schedules-instruction = 指示
schedules-instruction-placeholder = 毎回 Bot にしてほしいこと
schedules-when = きっかけ
schedules-hourly = 毎時
schedules-daily = 毎日
schedules-weekdays = 平日
schedules-weekly = 毎週
schedules-minute = 分
schedules-time = 時刻
schedules-day = 曜日
schedules-when-hourly = 毎時 { $minute }分
schedules-when-daily = 毎日 { $time }
schedules-when-weekdays = 平日 { $time }
schedules-when-weekly = 毎週{ $day } { $time }
schedules-next = 次回: { $time }
schedules-owed = 始められるようになりしだい実行
schedules-gone-project = なくなったプロジェクト
schedules-ask-warning = 許可が必要なコマンドがあると、そこで止まって待ちます。
schedules-run-now = 今すぐ実行
schedules-runs = 履歴
schedules-no-runs = まだ実行していません。
schedules-run-open = { $time } のセッションを開く
schedules-by-hand = 手動
schedules-result-running = 実行中
schedules-result-waits = 確認待ち
schedules-result-booked = 利用上限のリセット待ち
schedules-result-done = 完了
schedules-result-failed = 失敗
schedules-result-stopped = 停止
schedules-result-interrupted = Redshift の終了で中断
schedules-result-limited = 利用上限で停止
schedules-result-skipped =
    { $count ->
        [1] 前回が実行中のため見送り
       *[other] 前回が実行中のため { $count } 回見送り
    }
schedules-skipped-waiting =
    { $count ->
        [1] 前回が確認待ちのため見送り
       *[other] 前回が確認待ちのため { $count } 回見送り
    }
schedules-skipped-in-use =
    { $count ->
        [1] 前回のセッションが使用中のため見送り
       *[other] 前回のセッションが使用中のため { $count } 回見送り
    }
schedules-last = 前回: { $result }、{ $time }
schedules-review = ファイルを確認…
schedules-delete = 削除…
schedules-delete-title = この予定を削除しますか？
schedules-delete-message = これまでのセッションと worktree は残ります。
schedules-go-too = 予定 { $count } 件も削除されます。
schedules-agree-message = { $project } の Bot が、決めた時刻にひとりで作業します。エージェントは次のファイルに従います。内容が変わったときは、もう一度確認するまで動きません。
schedules-agree-button = 同意
schedules-session = { $bot }、{ $time }
schedules-row = 予定による依頼
schedules-no-project = プロジェクトが Redshift にありません。
schedules-no-repository = コミットのある Git リポジトリではないため、worktree を作れません。
schedules-no-bot = Bot を使えません: { $reason }
schedules-not-agreed = リポジトリに含まれるこの Bot のファイルに、まだ同意していません。
schedules-bot-changed = 同意した後に、Bot のファイルが変わりました。
schedules-unknown-agent = このバージョンの Redshift は、エージェント「{ $agent }」に対応していません。
schedules-auto-with-bot = Bot のファイルが作業するフォルダの中にあるため、権限が「自動」だと { $agent } が変更できてしまいます。別の権限を選んでください。
schedules-unsaved = 保存できなかったため、実行しませんでした: { $reason }
schedules-gave-up = 3回続けて失敗したため、オフにしました。もう一度試すには、オンにしてください。
schedules-incomplete = Bot、プロジェクト、時刻を選び、指示を入力してください。
schedules-gone = この予定は削除されています。
schedules-changed = この予定は、開いている間に別の画面で変更されました。閉じて開き直すと、今の内容を確認できます。
schedules-notify-blocked = 予定を実行できません
schedules-notify-gave-up = 3回続けて失敗したため、予定をオフにしました
schedules-lost-title = 予定を読み込めませんでした
schedules-lost = ファイルは同じ場所に別の名前で残し、中の予定は実行しません。予定を作り直してください。
schedules-when-unknown = 対応していない種類
schedules-unknown-trigger = このバージョンの Redshift が対応していない種類のきっかけです。予定は残りますが、実行しません。
schedules-no-full = 予定では「フルアクセス」を使えません。別の権限を選んでください。
schedules-too-many = この予定のセッションの worktree が { $count } 個あります。いくつか削除すると、再開します。
schedules-sessions = セッション { $count } 件
schedules-tidy = 変更の残っていないセッションを削除…
schedules-tidy-title = この予定のセッション { $count } 件を削除しますか？
schedules-tidy-message = 会話は、Bot の報告を含めて削除されます。worktree も、Git が無視するファイルを含めて削除されます。コミットはブランチに残ります。まだ見ていないもの、コミットしていない変更やどのブランチにもないコミットがあるもの、利用上限で止まっているもの、使用中のものは残します。
schedules-tidy-none-title = 削除できるセッションはありません
schedules-tidy-none = 残っているのは、まだ見ていないもの、コミットしていない変更やどのブランチにもないコミットがあるもの、利用上限で止まっているもの、使用中のもの、または表示中のものです。
schedules-bot-gone = フォルダがありません。
