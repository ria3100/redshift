# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

chat-no-projects-title = プロジェクトなし
chat-no-projects-message = フォルダを追加して、エージェントに作業を頼みます。
chat-no-session-title = セッション未選択
chat-no-session-message = サイドバーでセッションを選ぶか、新しく始めます。
chat-empty-title = { $project } で何をしますか？
chat-empty-bot-title = { $project } で{ $bot }に何を頼みますか？
chat-placeholder = 質問や作業の内容
chat-placeholder-working = 追加の指示（{ $key } で後から送信）
chat-placeholder-approval = 拒否して別の指示（{ $key } で後から送信）
chat-placeholder-question = 自分の言葉で答える（{ $key } で後から送信）
chat-send = 送信
chat-stop = 停止
chat-force-stop = 強制停止
chat-stopping = 停止処理中
chat-stop-late = 強制停止は、コマンドや書き込みも途中で停止します
chat-list = 会話
chat-list-hint = 矢印キーで移動し、return で押す
chat-jump = 最新へ移動
chat-earlier = 以前のメッセージを読み込み中…
chat-next = 次へ
chat-next-tooltip = ほかに { $count } 件のセッションが対応待ち
chat-working = 作業中 { $time }
chat-subagents = サブエージェントの作業を待機中 · { $time }
chat-worked = 作業時間 { $time }
chat-interrupted = エージェントを停止しました
chat-cut-off-quit = Redshift の終了で作業が中断されました
chat-cut-off-crash = Redshift が予期せず終了したため、作業が中断されました
chat-continue = 作業を続ける
chat-continued = 中断した作業の続きを依頼
chat-failed = エージェントがエラーで停止しました
chat-unprepared = 作業を始められませんでした
chat-unreadable = 会話のこの部分を読み込めません
chat-copy = コピー
chat-copy-answer = 返答をコピー
chat-copied = コピーしました
chat-work-commands = コマンド { $count } 件
chat-work-changed = 変更 { $count } ファイル
chat-work-read = 読み取り { $count } ファイル
chat-work-searches = 検索 { $count } 件
chat-work-others = その他 { $count } 件
chat-entry-running = 実行中
chat-entry-done = 完了
chat-entry-failed = 失敗
chat-result-more = さらに { $count } 行を表示
chat-result-less = 折りたたむ
chat-result-omitted = { $count } 行は保存されていません
chat-result-read = { $total } 行中 { $first }–{ $last } 行目
chat-result-empty-file = ファイルは空です
chat-preparing = worktree を準備中 { $time }
chat-remembered = 覚えました
chat-not-remembered = 覚えられませんでした
chat-memory = 記憶を表示

# Over the message field, about approvals that wait
chat-send-denies = 送信すると、許可待ち { $count } 件を拒否します
chat-send-denies-some = 送信すると、許可待ち { $count } 件を拒否します。ほかの { $others } 件は残ります
chat-send-answers = 送信すると、質問への回答として伝えます
chat-send-leaves = 許可待ちが { $count } 件届きました。送信しても、許可待ちは残ります
chat-send-leaves-later = 許可待ちが { $count } 件届きました。送信しても許可待ちは残り、メッセージはこの作業の後に届きます
chat-send-leaves-question = 質問が届きました。送信しても、質問は残ります
chat-send-leaves-question-later = 質問が届きました。送信しても質問は残り、メッセージはこの作業の後に届きます
chat-send-deny = 拒否して送信
chat-waiting = 画面の外に許可待ち { $count } 件
chat-waiting-show = 表示
