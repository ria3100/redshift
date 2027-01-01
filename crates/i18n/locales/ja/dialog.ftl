# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

dialog-cancel = キャンセル
dialog-delete-button = 削除
dialog-discard-title = 入力した内容を捨てますか？
dialog-discard-keep = 編集を続ける
dialog-discard-button = 捨てる
dialog-discard-quit = 入力した内容は、まだ保存していません。捨てると Redshift を終了します。
dialog-discard-stopped = Redshift は停止しています。入力した内容は、まだ保存していません。編集を続けると、Redshift をもう一度始めます。
dialog-add-project-button = プロジェクトを追加
dialog-add-project-message = エージェントが作業するフォルダを選択
dialog-remove-project-title = 「{ $name }」を Redshift から取り除きますか？
dialog-remove-project-message = { $count } 件のセッションが Redshift から削除されます。フォルダ自体は変更されません。
dialog-remove-project-button = 取り除く
dialog-delete-session-title = 「{ $title }」を削除しますか？
dialog-delete-session-message = 会話が Redshift から削除されます。エージェントがファイルに加えた変更は残ります。
dialog-delete-sessions-title = { $count } 件のセッションを削除しますか？
dialog-delete-sessions-message = 会話が Redshift から削除されます。エージェントがプロジェクトのフォルダに加えた変更は残ります。
dialog-delete-bot-title = Bot のフォルダ「{ $folder }」をゴミ箱に入れますか？
dialog-delete-bot-message = Bot の記憶も一緒にゴミ箱に入ります。この Bot のセッションは残り、以後は指示なしで続きます。
dialog-delete-project-bot-message = この Bot のセッションは指示とスキルを保ったまま続きます。コミットはしません。
dialog-quit-title = 作業が終わったら終了しますか？
dialog-quit-title-now = 作業を中断して終了しますか？
dialog-quit-agents = エージェント { $count } 件が作業中です。
dialog-quit-waiting = そのうち { $count } 件は確認待ちです。
dialog-quit-runs = 実行中のコマンド: { $names }
dialog-quit-others = 削除などの処理が続いています。
dialog-quit-stays = 終了時に停止するコマンド: { $names }
dialog-quit-shells = ターミナルで動いているプログラムを終了します: { $names }
dialog-quit-shells-title = ターミナルでプログラムが動いています。終了しますか？
dialog-quit-shells-message = 保存していない内容は失われる可能性があります。
dialog-quit-booked = 利用上限のリセット待ちが { $count } 件あります。次に開いたときに、再開するか確認します。
dialog-quit-message = 今すぐ終了すると、作業は中断されます。会話は残ります。
dialog-quit-message-unsaved = 今すぐ終了すると、作業は中断され、保存できていない変更は失われます。
dialog-quit-unsaved-title = 保存できていない変更があります。終了しますか？
dialog-quit-unsaved-message = 終了すると、保存できていない変更は失われます。
dialog-quit-when-done = 作業が終わったら終了
dialog-quit-now = 今すぐ終了
dialog-quit-button = 終了
dialog-part-title = Redshift が応答していません
dialog-part-message = 今終了すると、書きかけの文や送ったばかりのメッセージが失われる可能性があります。
dialog-part-wait = 待つ
dialog-delete-worktree-message = 会話と、このセッションの worktree が削除されます。
dialog-delete-worktree-files = コミットしていない { $count } ファイルの変更は失われます。
dialog-delete-worktree-commits = コミットはブランチ「{ $branch }」に残ります。
dialog-delete-worktree-loose = どのブランチにもない { $count } 件のコミットは失われます。
dialog-worktree-kept-title = worktree は削除されませんでした
dialog-worktree-kept-message =
    { $folder }

    { $reason }
dialog-delete-bot-button = ゴミ箱に入れる
dialog-delete-project-bot-memory = この Bot のセッションは指示とスキルを保ったまま続きます。コミットはしません。Bot の記憶は { $folder } に残り、同じ名前のフォルダの Bot を作るとまた使われます。
dialog-no-folder-title = フォルダが見つかりません
dialog-no-folder-message = { $path } は移動または削除されています。
dialog-moved-choose = フォルダを選び直す…
dialog-moved-message = 「{ $name }」のフォルダの今の場所を選択
dialog-moved-button = このフォルダを使う
dialog-moved-refused = プロジェクトのフォルダは変わっていません
dialog-moved-is-there = { $folder } が見つかったため、選び直す必要はありません。
dialog-moved-busy = このプロジェクトのエージェントかコマンドが動いています。終わるのを待つか停止してから、選び直してください。
dialog-moved-other = { $folder } は、このプロジェクトのリポジトリではありません。最初のコミットもリモートも一致しません。
dialog-moved-taken = { $folder } は、すでにプロジェクト「{ $name }」のフォルダです。
dialog-moved-worktree = { $folder } はセッションの worktree の中にあります。プロジェクト自体のフォルダを選んでください。
dialog-moved-unsure-title = 「{ $name }」でこのフォルダを使いますか？
dialog-moved-unsure-message =
    { $folder }

    比べるための情報がないため、同じプロジェクトかどうかを確かめられません。
dialog-moved-cut-title = このフォルダを使いますか？
dialog-moved-cut-message =
    { $folder }

    次のセッションの worktree は、このフォルダのリポジトリにはありません。このフォルダを使うと、リポジトリとのつながりが切れたままになります。ファイルは残ります。

    { $names }
dialog-moved-more = ほか { $count } 件
dialog-moved-left-title = 新しいフォルダに引き継げなかったものがあります
dialog-moved-left-worktrees =
    次のセッションの worktree は、新しいフォルダのリポジトリにつなげませんでした。ファイルは残っています。

    { $names }
dialog-moved-left-memory = プロジェクトの Bot の記憶は移せなかったため、{ $folder } に残っています。
dialog-default-full-title = 新しいセッションをフルアクセスで始めますか？
dialog-default-full-message = エージェントは、確認なしでコマンドを実行し、ファイルを変更、削除します。これから始めるすべてのセッションに適用されます。
dialog-default-full-confirm = フルアクセスで始める
