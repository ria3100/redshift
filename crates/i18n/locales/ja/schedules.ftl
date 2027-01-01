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
schedules-help = Redshift の起動中、決めた時刻にエージェントが作業します。スリープ中や終了中に過ぎた分は、あとで 1 回だけ実行します。前の回が続いている間の分は見送り、途中で切れた回はやり直しません。読み終えて変更の残っていない前のセッションは、次の回が始まると片付け済みへ移ります。
schedules-empty-message = 決めた時刻にエージェントが作業します。Redshift がプッシュや PR の作成をすることはありません。
schedules-add = 予定を追加
schedules-new = 新しい予定
schedules-edit = 予定を編集
schedules-edit-named = 「{ $name }」（{ $project }）を編集
schedules-on-named = 「{ $name }」（{ $project }）をオン
schedules-bot = Bot
schedules-project = プロジェクト
schedules-place = 作業する場所
schedules-place-worktree = 新しい worktree
schedules-place-worktree-note = 毎回、専用のフォルダとブランチを作成
schedules-place-folder = プロジェクトのフォルダ
schedules-place-folder-note = コミットしていないファイルも変更されることがあります
schedules-place-needed = コミットがないため worktree を作れません。プロジェクトのフォルダを選ぶと使えます。
schedules-waits-for-work = 「{ $session }」の作業が終わりしだい実行
schedules-waits-for-answer = 確認待ちの「{ $session }」が終わりしだい実行
schedules-waits-for-commands = 残っているコマンドが終わりしだい実行（「{ $session }」）
schedules-waits-open = セッションを開く
schedules-bot-none = なし
schedules-bot-of-project = リポジトリに含まれる Bot です。ファイルを確認するまで動きません
schedules-instruction = 指示
schedules-instruction-placeholder = 毎回してほしいこと
schedules-when = 繰り返し
schedules-repeat-days = 曜日を選ぶ
schedules-repeat-interval = 一定の間隔
schedules-repeat-once = しない（1 回だけ）
schedules-interval = 間隔
schedules-interval-hours = 時間
schedules-interval-minutes = 分
schedules-interval-note = { $minutes }分以上の間隔を、1分刻みで選べます
schedules-too-often = 間隔は{ $minutes }分以上にしてください。
schedules-too-rare = 間隔は{ $hours }時間以内にしてください。
schedules-date = 日時
schedules-once-note = 成功すると一覧から消えます。セッションは残ります
schedules-once-past = これからの日時を選んでください。
schedules-once-off = 日時を過ぎたためオフ
schedules-days-none = 曜日を1つ以上選んでください。
schedules-time = 時刻
schedules-day = 曜日
schedules-when-daily = 毎日 { $time }
schedules-when-weekdays = 平日 { $time }
schedules-when-days = { $days } { $time }
schedules-when-once = 1 回だけ { $time }
schedules-when-interval =
    { $hours ->
        [0] { $minutes }分ごと
       *[other] { $minutes ->
            [0] { $hours }時間ごと
           *[other] { $hours }時間{ $minutes }分ごと
        }
    }
schedules-next = 次回: { $time }
schedules-owed = 始められるようになりしだい実行
schedules-gone-project = なくなったプロジェクト
schedules-ask-warning = 許可が必要なコマンドがあると、そこで止まって待ちます。
schedules-run-now = 今すぐ実行
schedules-runs = 履歴
schedules-history = 履歴…
schedules-history-edit = 編集…
schedules-history-close = 閉じる
schedules-discard-title = 入力した内容を捨てますか？
schedules-discard-keep = 編集を続ける
schedules-discard-button = 捨てる
schedules-no-runs = まだ実行していません。
schedules-run-open = { $time } のセッションを開く
schedules-by-hand = 手動
schedules-result-booked = 利用上限のリセット待ち
schedules-result-interrupted = Redshift の終了で中断
schedules-result-limited = 利用上限で停止
schedules-run-due = { $time } の分
schedules-skipped =
    { $count ->
        [1] 次の回を見送り（{ $why }）
       *[other] 次の { $count } 回を見送り（{ $why }）
    }
schedules-in-use = 使用中
schedules-last = 前回: { $result }、{ $time }
schedules-review = ファイルを確認…
schedules-delete = 削除…
schedules-delete-title = この予定を削除しますか？
schedules-delete-message = これまでのセッションと worktree は残ります。
schedules-go-too = 予定 { $count } 件も削除されます。
schedules-agree-message = { $project } の Bot が、決めた時刻にひとりで作業します。エージェントは次のファイルに従います。内容が変わったときは、もう一度確認するまで動きません。
schedules-agree-button = 同意
schedules-row = 予定からの依頼
schedules-no-project = プロジェクトが Redshift にありません。
schedules-no-repository = コミットのある Git リポジトリではないため、worktree を作れません。
schedules-no-bot = Bot を使えません: { $reason }
schedules-not-agreed = リポジトリに含まれるこの Bot のファイルに、まだ同意していません。
schedules-bot-changed = 同意した後に、Bot のファイルが変わりました。
schedules-unknown-agent = このバージョンの Redshift は、エージェント「{ $agent }」に対応していません。
schedules-auto-with-bot = Bot のファイルが作業するフォルダの中にあるため、権限が「自動」だと { $agent } が変更できてしまいます。別の権限を選んでください。
schedules-unsaved = 保存できなかったため、実行しませんでした: { $reason }
schedules-gave-up = 続けて失敗したため、オフにしました。もう一度試すには、オンにしてください。
schedules-incomplete = プロジェクトと時刻を選び、指示を入力してください。
schedules-gone = この予定は削除されています。
schedules-changed = この予定は、開いている間にほかの場所で変更されました。閉じて開き直すと、今の内容を確認できます。
schedules-notify-blocked = 予定を実行できません
schedules-notify-gave-up = 続けて失敗したため、予定をオフにしました
schedules-lost-title = 予定を読み込めませんでした
schedules-lost = ファイルは同じ場所に別の名前で残し、中の予定は実行しません。予定を作り直してください。
schedules-when-unknown = 対応していない種類
schedules-unknown-trigger = このバージョンの Redshift が対応していない種類の繰り返しです。予定は残りますが、実行しません。
schedules-no-full = 予定では「フルアクセス」を使えません。別の権限を選んでください。
schedules-too-many = この予定のセッションの worktree が { $count } 個あります。いくつか削除すると、再開します。
schedules-sessions = セッション { $count } 件
schedules-tidy = 変更の残っていないセッションを削除…
schedules-tidy-title = この予定のセッション { $count } 件を削除しますか？
schedules-tidy-message = 会話は、エージェントの報告を含めて削除されます。worktree も、Git が無視するファイルを含めて削除されます。コミットはブランチに残ります。まだ見ていないもの、コミットしていない変更やどのブランチにもないコミットがあるもの、利用上限で止まっているもの、使用中のものは残します。
schedules-tidy-in-folder = 会話だけが、エージェントの報告を含めて削除されます。プロジェクトのフォルダにあるファイルは変わりません。まだ見ていないもの、利用上限で止まっているもの、使用中のものは残します。
schedules-tidy-some-in-folder = プロジェクトのフォルダで作業したセッションは、会話だけが削除されます。フォルダにあるファイルは変わりません。
schedules-tidy-none-title = 削除できるセッションはありません
schedules-tidy-none = 残っているのは、まだ見ていないもの、コミットしていない変更やどのブランチにもないコミットがあるもの、利用上限で止まっているもの、使用中のもの、または表示中のものです。
schedules-bot-gone = フォルダがありません。
