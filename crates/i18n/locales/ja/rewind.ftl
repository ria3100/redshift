# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

rewind-begin = ここから書き直す
rewind-title = このメッセージから書き直す
rewind-undo-title = 書き直しを取り消す
rewind-scope = 戻す範囲
rewind-with-files = ファイルも戻す
rewind-talk-only = 会話だけ
rewind-cancel = キャンセル
rewind-send = 戻して送信
rewind-undo = 元に戻す
rewind-undo-begin = 元に戻す…
rewind-undo-menu = 書き直しを取り消す…
rewind-leave-menu = 書き直しをやめる
rewind-undo-leave-menu = 書き直しの取り消しをやめる
rewind-redone = ここから書き直し
rewind-looking = 変わるファイルを確認中…
rewind-stops-first = 送信すると、作業を停止してから、変わるファイルを表示します。
rewind-undo-stops-first = 「元に戻す」を押すと、作業を停止してから、変わるファイルを表示します。
rewind-runs = 戻しています…
rewind-files =
    { $count ->
        [0] 変わるファイルなし
       *[other] 変わるファイル: { $count } 件
    }
rewind-files-removed = 変わるファイル: { $count } 件（うち削除 { $removed } 件）
rewind-kept = 送信時に Git が無視していたファイル { $count } 件は、そのまま残ります。
rewind-files-more = ほか { $count } 件
rewind-file-back = 復活
rewind-file-gone = 削除
rewind-file-changed = 変更
rewind-commits-back =
    { $count ->
        [0] ブランチの位置も戻ります。
       *[other] コミット { $count } 件もブランチから外れます。
    }
rewind-commits-pushed = プッシュ済みのため、コミットは残ります。戻した差分は未コミットの変更になります。
rewind-commits-unknown = プッシュ済みか確認できないため、コミットは残ります。戻した差分は未コミットの変更になります。
rewind-limits = 送信後に自分で編集した分も戻ります。フォルダの外への操作、Git が無視するファイル、Bot の記憶は戻りません。
rewind-undo-limits = 書き直した後の変更も、自分で編集した分を含めて戻ります。フォルダの外への操作、Git が無視するファイル、Bot の記憶は戻りません。
rewind-limits-talk = ファイル、コミット、外部への操作はそのまま残ります。
rewind-folder-only = プロジェクトのフォルダで作業しているか、ファイルの記録がないため、戻るのは会話だけです。
rewind-look-first = 作業を停止しました。変わるファイルを確かめてから、もう一度実行してください。
rewind-differs = 表示した後に状態が変わりました。変わるファイルを確かめ直してから、もう一度実行してください。
rewind-not-stopped = エージェントの終了を確認できないため、何も変更していません。
rewind-still-writes = 前の書き直しがまだファイルを書いています。終わってから、もう一度試してください。
rewind-no-lock = 前の書き直しが終わっているか確かめられないため、何も変更していません。{ $reason }
rewind-no-cut = 会話をこの位置まで戻せないため、何も変更していません。{ $reason }
rewind-not-saved = 今の状態を保存できないため、何も変更していません。{ $reason }
rewind-put-back = ファイルを戻せなかったため、元の状態に復元しました。{ $reason }
rewind-stuck = ファイルを戻せず、元の状態への復元にも失敗しました。{ $reason }
rewind-look-failed = ファイルを比べられません。{ $reason }
rewind-no-git = Git が見つかりません。
rewind-shared = 同じフォルダを使う別のセッションがあるため、ファイルは戻せません。
rewind-leftover = 前回のエージェントかコマンドがまだ動いている可能性があるため、ファイルは戻せません。
rewind-pushing = プッシュ中のため、ファイルは戻せません。
rewind-ongoing = マージやリベースなどの途中のため、ファイルは戻せません。
rewind-unrecorded = 今のフォルダの状態を記録できないため、ファイルは戻せません。
rewind-other-branch = 送信時のブランチ「{ $branch }」と違うため、ファイルは戻せません。
rewind-had-no-branch = 送信時はブランチがチェックアウトされていなかったため、ファイルは戻せません。
rewind-sparse = リポジトリの一部だけのフォルダのため、ファイルは戻せません。
rewind-submodule = サブモジュールまたは別のリポジトリ「{ $path }」が変わっているため、ファイルは戻せません。
rewind-in-the-way = Git が無視する「{ $path }」を上書きすることになるため、ファイルは戻せません。
rewind-unfinished = 書き直しが途中で終了しました。ファイルが途中の状態の可能性があります。
rewind-unfinished-kept = 書き直しが途中で終了しました。ファイルが途中の状態の可能性があります。元の状態は Git の { $name } に保存されています。
rewind-unreadable = 書き直しの記録を読み込めませんでした。途中で終わり、ファイルが途中の状態の可能性があります。保存されていれば、元の状態は Git の { $name } にあります。
rewind-status-unfinished = 書き直しが途中で終了
rewind-unfinished-undo = 元に戻す…
rewind-unfinished-keep = このまま使う
rewind-operation-not-stopped = このフォルダで動いているコマンドを停止できないため、何も変更していません。
rewind-stops-operations = 先に停止するコマンド: { $names }
