# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

dialog-cancel = キャンセル
dialog-delete-button = 削除
dialog-add-project-button = プロジェクトを追加
dialog-add-project-message = エージェントが作業するフォルダを選択
dialog-remove-project-title = 「{ $name }」を Redshift から取り除きますか？
dialog-remove-project-message = { $count } 件のセッションが Redshift から削除されます。フォルダ自体は変更されません。コミットしていない変更がある worktree は残ります。
dialog-remove-project-button = 取り除く
dialog-delete-session-title = 「{ $title }」を削除しますか？
dialog-delete-session-message = 会話が Redshift から削除されます。エージェントがファイルに加えた変更は残ります。
dialog-delete-bot-title = Bot「{ $name }」を削除しますか？
dialog-delete-bot-message = この Bot のセッションは残り、以後は指示なしで続きます。
dialog-delete-project-bot-title = 「{ $file }」をゴミ箱に入れますか？
dialog-delete-project-bot-message = この Bot のセッションは指示を保ったまま続きます。コミットはしません。
dialog-delete-project-bot-button = ゴミ箱に入れる
dialog-quit-title = { $count } 件のエージェントが作業中です。終了しますか？
dialog-quit-message = 作業は中断されます。会話は残ります。
dialog-quit-button = 終了
dialog-delete-worktree-message = 会話と、このセッションの worktree が削除されます。
dialog-delete-worktree-files = コミットしていない { $count } ファイルの変更は失われます。
dialog-delete-worktree-commits = コミットはブランチ「{ $branch }」に残ります。
dialog-delete-worktree-loose = どのブランチにもない { $count } 件のコミットは失われます。
dialog-worktree-kept-title = worktree は削除されませんでした
dialog-worktree-kept-message =
    { $folder }

    { $reason }
