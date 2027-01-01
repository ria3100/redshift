# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

attention-title = 対応待ち
attention-mark-unread = 未読に戻す
attention-archive = セッションを片付ける
attention-archive-stops = 片付けてコマンドを停止
attention-archive-title =
    { $sessions ->
        [1] ターミナルで「{ $names }」が動いています。セッションを片付けますか？
       *[other] ターミナルで「{ $names }」が動いています。{ $sessions } 件のセッションを片付けますか？
    }
attention-archive-message =
    { $count ->
        [1] 片付けると、このプログラムは終了します。
       *[other] 片付けると、これらのプログラムは終了します。
    }
attention-archive-button = 片付ける
attention-unarchive = 片付け済みから戻す
attention-archived = 片付け済み
attention-archived-note = 片付け済み。メッセージを送ると元に戻ります
attention-merged = #{ $number } はマージ済み
attention-merged-archive = 片付ける
attention-merged-keep = 一覧に残す
attention-keep-menu = 一覧に残す
attention-snooze = スヌーズ
attention-snooze-hour = 1時間後まで
attention-snooze-tomorrow = 明日の 9:00 まで
attention-snooze-week = 次の月曜の 9:00 まで
attention-snooze-choose = 日時を指定…
attention-snooze-end = スヌーズを解除
attention-snoozed-until = { $time } までスヌーズ
attention-returned = スヌーズ終了
attention-choose-title = いつまでスヌーズしますか？
attention-choose-button = スヌーズ
attention-notify-approval = 許可待ち
attention-notify-question = 質問あり
attention-notify-done = 完了
attention-notify-failed = 失敗
attention-several-title = お知らせ { $count } 件
attention-several = Redshift を開いていない間に届きました

put-away-archived =
    { $count ->
        [1] 片付けました
       *[other] { $count } 件を片付けました
    }
put-away-snoozed =
    { $count ->
        [1] スヌーズしました
       *[other] { $count } 件をスヌーズしました
    }
put-away-stopped = 停止したコマンドと閉じたターミナルは戻りません
put-away-kept-archived = { $count } 件は今は片付けられないため、そのままです
put-away-kept-snoozed = { $count } 件は今はスヌーズできないため、そのままです
put-away-undo = 元に戻す
put-away-undone = { $count } 件を戻しました。{ $left } 件は変わっていたため、そのままです
put-away-undo-archive = 片付けを元に戻す
put-away-undo-snooze = スヌーズを元に戻す
