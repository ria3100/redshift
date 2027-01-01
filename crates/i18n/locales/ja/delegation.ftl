# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

delegation-title = 分担
delegation-off = しない
delegation-off-detail = エージェントがすべて自分で行う
delegation-auto = おまかせ
delegation-auto-detail = Worker（同じフォルダで変更を行う別のエージェント）に任せるかを依頼ごとに判断
delegation-always = する
delegation-always-detail = 変更はすべて Worker が行い、エージェントは Coordinator として計画と確認
delegation-named-off = 分担しない
delegation-named-auto = 分担はおまかせ
delegation-named-always = 分担する
delegation-fixed = 作業が終わると変更可能
delegation-row = Worker「{ $worker }」への依頼 · { $state }
delegation-waits = Worker の作業を待機中 · { $time }
delegation-reported = Worker からの報告
delegation-reported-show = 報告の内容を表示
delegation-more = Coordinator からの追加の依頼
delegation-owed = 報告はまだ届いていません
delegation-stop-menu = Worker を停止
delegation-asks = Coordinator と Worker のやり取りが続いています。続けますか？
delegation-continue = 続ける
delegation-end = ここで停止
delegation-continue-menu = Worker とのやり取りを続ける
delegation-working = Worker { $count } 件が作業中
delegation-too-old = { $agent } が古いため Worker を使えず、すべて自分で作業します。Worker を使うには、{ $agent } を { $needed } 以降に更新してから、新しいセッションを始めてください。
delegation-no-hook = { $agent } と Worker が同時に編集しないようにする仕組みが動かないため、Worker を使えません。すべて自分で作業します。{ $agent } の設定で hooks をオフにしている場合は、オンにしてから新しいセッションを始めると使えます。組織の設定で制限されている場合は、管理者にご確認ください。
