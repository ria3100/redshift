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
publish-fix = チェックを修正
publish-fix-help = 失敗したチェックの修正とコミットをエージェントに依頼。プッシュは自分で行う。
publish-conflicts = 競合を解消
publish-conflicts-help = ベースブランチの取り込み、競合の解消、コミットをエージェントに依頼。プッシュは自分で行う。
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
publish-ask-commit = この作業の変更をコミットしてください。関係のない変更は含めないでください。プッシュは不要です。
publish-ask-pull = 未コミットの変更があればコミットし、このブランチをプッシュして PR を作成してください。リポジトリの PR テンプレートと規約に従ってください。
publish-ask-pull-from = 未コミットの変更があればコミットし、このブランチをプッシュして PR を作成してください。リポジトリの PR テンプレートと規約に従ってください。ブランチは { $base } から分岐しています。
publish-ask-fix =
    PR #{ $number } の次のチェックが失敗しています。原因を調べて修正し、コミットしてください。プッシュはユーザーが行うので、しないでください。

    { $checks }
publish-ask-conflicts = PR #{ $number } が { $base } と競合しています。最新の { $base } を取り込んで競合を解消し、コミットしてください。プッシュはユーザーが行うので、しないでください。
