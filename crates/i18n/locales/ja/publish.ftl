# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

publish-commit = コミット
publish-commit-help = { $count } ファイルの変更のコミットをエージェントに依頼
publish-push = プッシュ
publish-push-count = プッシュ { $count }
publish-pushing = プッシュ中…
publish-push-help = { $count } 件のコミットをプッシュ
publish-push-failed = プッシュできませんでした
publish-push-unclear = ブランチ「{ $branch }」は「{ $remote }」の「{ $upstream }」を追跡しているため、プッシュ先を判断できません。プッシュ先を指定してエージェントに依頼してください。
publish-create = PR を作成
publish-create-help = コミット、プッシュ、PR の作成をエージェントに依頼
publish-commit-push = コミットしてプッシュ
publish-commit-push-help = 変更のコミットとプッシュをエージェントに依頼
publish-commit-create = コミットして PR を作成
publish-push-create = プッシュして PR を作成
publish-push-create-help = コミットのプッシュと PR の作成をエージェントに依頼
publish-main-title = 既定のブランチ「{ $branch }」にプッシュしますか？
publish-main-push = { $count } 件のコミットを、PR なしで「{ $remote }」の「{ $branch }」に送ります。
publish-main-commit = エージェントが変更をコミットし、PR なしで「{ $remote }」の「{ $branch }」にプッシュします。
publish-no-changes = コミットする変更なし
publish-nowhere = プッシュ先のリモートなし
publish-no-access = この PR にはプッシュできません
publish-nothing-to-push = プッシュするコミットなし
publish-no-commits = PR にするコミットなし
publish-main-branch = 既定のブランチからは作成不可
publish-has-pull = PR は作成済み
publish-unknown = GitHub からの応答を待機中
publish-working = エージェントが作業中
publish-unheard = 今はエージェントに依頼できません
publish-fix = チェックを修正
publish-fix-help = 失敗したチェックの修正とコミットをエージェントに依頼（プッシュは含まない）
publish-conflicts = 競合を解消
publish-conflicts-help = ベースブランチの取り込み、競合の解消、コミットをエージェントに依頼（プッシュは含まない）
publish-update = ベースを取り込む
publish-update-help = ベースブランチの取り込みとコミットをエージェントに依頼（プッシュは含まない）
publish-open = PR を開く
publish-more = そのほかの操作
publish-draft = 下書き
publish-merged = マージ済み
publish-closed = クローズ済み
publish-checks-pending = チェック実行中
publish-checks-passed = チェック成功
publish-checks-failed = チェック失敗
publish-checks-held = 取り消されたか、人の対応を待っているチェックあり
publish-has-conflicts = 競合あり
publish-queued = すでに順番待ち
publish-not-asked-done = 待っていた依頼は、することがなくなったため取りやめました
publish-not-asked-branch = 待っていた依頼は、ブランチが変わったため取りやめました
publish-ask-commit = この作業の変更をコミットしてください。関係のない変更は含めないでください。プッシュは不要です。
publish-ask-pull = 未コミットの変更があればコミットし、このブランチをプッシュして PR を作成してください。リポジトリの PR テンプレートと規約に従ってください。
publish-ask-pull-from = 未コミットの変更があればコミットし、このブランチをプッシュして PR を作成してください。リポジトリの PR テンプレートと規約に従ってください。ブランチは { $base } から分岐しています。
publish-ask-push = この作業の変更をコミットしてください。関係のない変更は含めないでください。そのあと、ブランチ「{ $branch }」をプッシュしてください。PR の作成は不要です。
publish-ask-pull-closes = PR の説明に「Closes #{ $number }」と書いてください。この作業はその Issue のためのものです。
publish-ask-push-set = この作業の変更をコミットしてください。関係のない変更は含めないでください。そのあと、今のブランチを `git -c push.default=upstream push` でプッシュしてください。ほかの行き先は指定しないでください。失敗したら、別の方法を試さずに伝えてください。PR の作成は不要です。
publish-ask-pull-only = このブランチをプッシュして PR を作成してください。新しいコミットは追加しないでください。リポジトリの PR テンプレートと規約に従ってください。
publish-ask-pull-only-from = このブランチをプッシュして PR を作成してください。新しいコミットは追加しないでください。リポジトリの PR テンプレートと規約に従ってください。ブランチは { $base } から分岐しています。
publish-ask-fix =
    PR #{ $number } の次のチェックが失敗しています。原因を調べて修正し、コミットしてください。プッシュはユーザーが行うので、しないでください。

    { $checks }
publish-ask-conflicts = PR #{ $number } が { $base } と競合しています。最新の { $base } を取り込んで競合を解消し、コミットしてください。プッシュはユーザーが行うので、しないでください。
publish-ask-update = PR #{ $number } に { $base } の最新の変更が入っていません。最新の { $base } を取り込んで、コミットしてください。プッシュはユーザーが行うので、しないでください。
