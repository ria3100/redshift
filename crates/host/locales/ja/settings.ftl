# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

settings-title = 設定
settings-agents = エージェント
settings-new-sessions = 新しいセッション
settings-default-agent = デフォルトのエージェント
settings-default-agent-detail = 新しいセッションはこのエージェントで始まります。最初のメッセージを送るまで変更できます。
settings-default-mode = 権限
settings-default-mode-detail = 新しいセッションの初期値です。セッションごとに変更できます。
settings-default-mode-full = 新しいセッションは、確認なしでコマンドの実行とファイルの変更を行います。予定と Worker では使いません。
settings-default-model = モデル（{ $agent }）
settings-default-model-detail = 新しいセッションの初期値です。「デフォルト」ではエージェントに任せます。
settings-default-model-gone = 今は選べないため、新しいセッションは「デフォルト」で始まります。
settings-default-effort = 考える深さ（{ $agent }）
settings-default-effort-detail = 深くするほど時間がかかり、利用上限に早く達することがあります。
settings-watch = プルリクエスト
settings-auto-push = 修正を自動でプッシュ
settings-auto-push-detail = これから始める見守りで、エージェントがコミットした修正を確認なしで GitHub に送ります。見守りごとに変更できます。
settings-limit = 利用上限
settings-auto-resume = 上限のリセット後に自動で再開する
settings-auto-resume-detail = これから上限に達したセッションの続きを、リセット後に始めます。Mac がスリープしておらず、Redshift が開いている必要があります。
settings-sleep = スリープ
settings-keeps-awake = エージェントの作業中は Mac をスリープさせない
settings-keeps-awake-detail = 自然に終わるコマンドの実行中も含みます。エージェントが返事を待っているだけのときは含みません。ディスプレイは消えます。ふたを閉じたときやバッテリー残量が少ないときは、作業中でもスリープします。
settings-worktrees = Worktree
settings-clears-worktrees = 古い worktree を自動で削除
settings-clears-worktrees-detail = 片付けてから 14 日後（予定のセッションで変更がなければ 1 日後）に、Git が無視するファイルごと削除します。会話とコミットは残り、続きを送ると作り直します。コミットしていない変更があるものは削除しません。
settings-delegation = Worker への分担
settings-delegation-detail = 新しいセッションの初期値です。Worker は、同じフォルダで変更を行う別のエージェントです。セッションのエージェントは Coordinator として計画と確認をします。予定のセッションでは使いません。
settings-worker-model = Worker のモデル（{ $agent }）
settings-worker-model-detail = これから始める Worker に使います。
settings-worker-model-same = セッションと同じ
settings-machines = ほかのマシン
settings-sharing = ほかのマシンからの接続を許可
settings-sharing-detail = この Mac にログインしている間、Redshift を終了しても作業を続けます。作業も止めるには、メニューの「作業も止めて終了…」を選びます。この Mac がスリープしている間は接続できません。この Mac に SSH で接続できる人は、エージェントからの許可の求めにも答えられます。
settings-sharing-preparing = 準備しています。1 分ほどかかることがあります。
settings-sharing-ready = 準備ができました。
settings-sharing-approval = システム設定のログイン項目で Redshift を許可してください。
settings-sharing-open = 開く
settings-sharing-failed = オンにできませんでした。
settings-sharing-kept = オフにできませんでした。
settings-sharing-missing = ログイン時に自動で起動できません。Redshift を開き直すと、もう一度試します。
