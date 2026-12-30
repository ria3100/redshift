# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

rewind-begin = ここからやり直す
rewind-title = このメッセージからやり直す
rewind-undo-title = やり直しを元に戻す
rewind-scope = 戻す範囲
rewind-with-files = ファイルも戻す
rewind-talk-only = 会話だけ
rewind-cancel = やめる
rewind-send = 戻して送信
rewind-undo = 元に戻す
rewind-undo-begin = 元に戻す…
rewind-undo-menu = やり直しを元に戻す…
rewind-redone = ここからやり直し
rewind-looking = 変わるファイルを確認中…
rewind-stops-first = 送信すると、作業を止めてから、変わるファイルを表示する。
rewind-undo-stops-first = 「元に戻す」を押すと、作業を止めてから、変わるファイルを表示する。
rewind-runs = 戻しています…
rewind-files =
    { $count ->
        [0] 変わるファイルなし
       *[other] 変わるファイル: { $count }件
    }
rewind-files-removed = 変わるファイル: { $count }件（うち削除 { $removed }件）
rewind-kept = 送信時に Git が無視していたファイル{ $count }件は、そのまま残る。
rewind-files-more = ほか{ $count }件
rewind-file-back = 復活
rewind-file-gone = 削除
rewind-file-changed = 変更
rewind-commits-back =
    { $count ->
        [0] ブランチの位置も戻る。
       *[other] コミット{ $count }件もブランチから外れる。
    }
rewind-commits-pushed = プッシュ済みのため、コミットは残る。戻した差分は未コミットの変更になる。
rewind-commits-unknown = プッシュ済みか確認できないため、コミットは残る。戻した差分は未コミットの変更になる。
rewind-limits = 送信後に自分で編集した分も戻る。フォルダの外への操作、Git が無視するファイル、Bot の記憶は戻らない。
rewind-undo-limits = やり直した後の変更も、自分で編集した分を含めて戻る。フォルダの外への操作、Git が無視するファイル、Bot の記憶は戻らない。
rewind-limits-talk = ファイル、コミット、外部への操作はそのまま残る。
rewind-folder-only = プロジェクトのフォルダで作業しているか、ファイルの記録がないため、戻るのは会話だけ。
rewind-look-first = 作業を停止済み。変わるファイルを確かめてから、もう一度実行する。
rewind-differs = 表示した後に状態が変化。変わるファイルを確かめ直してから、もう一度実行する。
rewind-not-stopped = エージェントの終了を確認できないため、何も変更していない。
rewind-no-cut = 会話をこの位置まで戻せないため、何も変更していない。{ $reason }
rewind-not-saved = 今の状態を保存できないため、何も変更していない。{ $reason }
rewind-put-back = ファイルを戻せなかったため、元の状態に復元済み。{ $reason }
rewind-stuck = ファイルを戻せず、元の状態への復元にも失敗。{ $reason }
rewind-look-failed = ファイルを比べられない。{ $reason }
rewind-no-git = Git が見つからない。
rewind-shared = 同じフォルダを使う別のセッションがあるため、ファイルは戻せない。
rewind-leftover = 前回のエージェントかコマンドがまだ動いている可能性があるため、ファイルは戻せない。
rewind-pushing = プッシュ中のため、ファイルは戻せない。
rewind-ongoing = マージやリベースなどの途中のため、ファイルは戻せない。
rewind-unrecorded = 今のフォルダの状態を記録できないため、ファイルは戻せない。
rewind-other-branch = 送信時のブランチ「{ $branch }」と違うため、ファイルは戻せない。
rewind-had-no-branch = 送信時はブランチがチェックアウトされていなかったため、ファイルは戻せない。
rewind-sparse = リポジトリの一部だけのフォルダのため、ファイルは戻せない。
rewind-submodule = サブモジュールまたは別のリポジトリ「{ $path }」が変わっているため、ファイルは戻せない。
rewind-in-the-way = Git が無視する「{ $path }」を上書きすることになるため、ファイルは戻せない。
rewind-unfinished = やり直しが途中で終了。ファイルが途中の状態の可能性あり。
rewind-unfinished-kept = やり直しが途中で終了。ファイルが途中の状態の可能性あり。元の状態は Git の { $name } に保存済み。
rewind-unreadable = やり直しの記録の読み込みに失敗。途中で終わり、ファイルが途中の状態の可能性あり。保存されていれば、元の状態は Git の { $name } にある。
rewind-status-unfinished = やり直しが途中で終了
rewind-unfinished-undo = 元に戻す…
rewind-unfinished-keep = このまま使う
rewind-operation-not-stopped = このフォルダで動いているコマンドを停止できないため、何も変更していない。
rewind-stops-operations = 先に停止するコマンド: { $names }
