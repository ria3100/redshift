// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The panel with the pull request of a session. Its texts are by others: no HTML of
// them runs and no picture of them is loaded.

import DesignSystem
import RedshiftUIBridge
import SwiftUI

private let logHeight: CGFloat = 320

@Observable
final class PullModel {
    private(set) var snapshot: PullSnapshot
    /// What the user opened: IDs of comments, or a group.
    private(set) var opened: Set<String> = []
    /// How to merge, if the user chose another way than the first.
    var method: MergeMethod?

    init(_ snapshot: PullSnapshot) { self.snapshot = snapshot }

    func apply(_ new: PullSnapshot) {
        if new.session != snapshot.session || new.number != snapshot.number { (opened, method) = ([], nil) }
        snapshot = new
    }

    func toggle(_ part: String) { opened.formSymmetricDifference([part]) }
}

struct PullScreen: View {
    let model: PullModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar.needsHost()
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .needsHost()
                .panel()
                .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
    }

    private var topBar: some View {
        HStack(spacing: Spacing.standard) {
            Image(systemName: "arrow.triangle.pull")
                .foregroundStyle(ColorRole.secondaryTextOnGlass)
                .materialInk()
                .accessibilityHidden(true)
            Text(model.snapshot.number.map { L10n.pullTitle + " #\($0)" } ?? L10n.pullTitle)
                .textRole(.body, weight: .semibold)
                .monospacedDigit()
                .materialInk()
                .lineLimit(1)
            Spacer(minLength: 0)
            if model.snapshot.number != nil, let session = model.snapshot.session {
                IconButton(L10n.pullBrowser, symbol: "arrow.up.right.square", size: .toolbar) { rust.send(.openPull(session: session)) }
                    .materialInk()
            }
            IconButton(L10n.pullClose, symbol: "xmark", size: .toolbar) { rust.send(.togglePull) }.materialInk()
        }
        .padding(.horizontal, Spacing.standard)
        .topBar()
    }

    @ViewBuilder
    private var content: some View {
        if let page = model.snapshot.page, let session = model.snapshot.session {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: Spacing.section) {
                    if let trouble = model.snapshot.trouble { old(trouble) }
                    PullPageView(page: page, session: session, model: model) { rust.send($0) }
                        .readingSizes(onlyCode: true)
                }
                .padding(Spacing.large)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .id("\(session) \(page.number)")
        } else if let trouble = model.snapshot.trouble {
            centered {
                EmptyState(trouble.title, symbol: "exclamationmark.triangle", message: trouble.said) {
                    if !trouble.steps.isEmpty {
                        SetupGuide(steps: trouble.steps, name: L10n.githubName, page: trouble.page)
                    }
                    checkAgain
                }
            }
        } else if model.snapshot.rests {
            centered { EmptyState(L10n.pullRests, symbol: "pause.circle", message: L10n.pullRestsHelp) {} }
        } else if model.snapshot.loading {
            centered {
                HStack(spacing: Spacing.standard) {
                    ProgressView().controlSize(.small)
                    Text(L10n.pullLoading).textRole(.body).foregroundStyle(ColorRole.secondaryText)
                }
                .accessibilityElement(children: .combine)
            }
        } else {
            centered { EmptyState(L10n.pullNone, symbol: "arrow.triangle.pull", message: L10n.pullNoneHelp) {} }
        }
    }

    private func centered(@ViewBuilder _ content: () -> some View) -> some View {
        content().padding(Spacing.large).frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func old(_ trouble: GithubTrouble) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(ColorRole.warning).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(trouble.title).textRole(.body)
                Text(L10n.pullOld).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
            }
            .help(trouble.said ?? "")
            Spacer(minLength: 0)
            checkAgain
        }
    }

    private var checkAgain: some View {
        Button(L10n.agentCheckAgain) { rust.send(.checkGithub) }.buttonStyle(.normal)
    }
}

private struct PullPageView: View {
    let page: PullPage
    let session: String
    let model: PullModel
    let send: (Action) -> Void

    private static let passedChecks = "passed checks"
    private static let commits = "commits"

    var body: some View {
        heading
        if let news = page.news {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "arrow.down.circle.fill")
                    .stateColor(.waits)
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                Text(news.title).textRole(.body)
            }
        }
        standing
        if !page.others.isEmpty { others }
        if !page.opinions.isEmpty || page.moreOpinions {
            section(L10n.pullReviewers) {
                ForEach(page.opinions.indices, id: \.self) { index in
                    let opinion = page.opinions[index]
                    HStack(spacing: Spacing.standard) {
                        Image(systemName: opinion.approved ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                            .stateColor(opinion.approved ? .done : .failed)
                            .frame(width: Sizing.icon)
                            .accessibilityHidden(true)
                        Text(verbatim: name(opinion.reviewer)).lineLimit(1)
                        Text(opinion.approved ? L10n.pullApproved : L10n.pullRequested).foregroundStyle(ColorRole.secondaryText)
                    }
                    .textRole(.body)
                    .accessibilityElement(children: .combine)
                }
                if page.moreOpinions { note(L10n.pullMore) }
            }
        }
        section(L10n.pullDescription) {
            if page.description.text.isEmpty, !page.description.cut { note(L10n.pullNoDescription) }
            words(page.description)
        }
        checks
        if !page.commits.isEmpty || page.moreCommits { commits }
        section(L10n.pullComments) {
            if page.talks.isEmpty, !page.moreTalks { note(L10n.pullNoComments) }
        }
        ForEach(page.talks, id: \.id) { talk($0) }
        if page.moreTalks { note(L10n.pullMore) }
    }

    private var heading: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            Text(verbatim: page.title)
                .textRole(.heading, weight: .semibold)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            note(L10n.pullBy(author: name(page.author), base: page.base, head: page.head)).textSelection(.enabled)
        }
    }

    private var others: some View {
        section(L10n.pullOthers) {
            ForEach(page.others.indices, id: \.self) { index in
                let other = page.others[index]
                let about = "#\(other.number) " + other.title
                HStack(spacing: Spacing.standard) {
                    VStack(alignment: .leading, spacing: Spacing.tight) {
                        Text(verbatim: about).textRole(.body).lineLimit(1).help(about)
                        note(L10n.pullInto(base: other.base, repository: other.repository)).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    Button(L10n.pullChoose) {
                        send(.choosePull(session: session, repository: other.repository, number: other.number))
                    }
                    .buttonStyle(.normal)
                    .disabled(!page.canChoose)
                    .help(page.canChoose ? L10n.pullChooseHelp : L10n.pullChooseWatched)
                    .accessibilityLabel(L10n.pullChoose + ", " + about)
                }
            }
        }
    }

    private var standing: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            let text = StateText(page.standing.title)
            HStack(spacing: Spacing.standard) {
                StateDot(meaning: page.meaning, text: text).frame(width: Sizing.icon)
                StateWord(meaning: page.meaning, text: text)
            }
            .textRole(.body, weight: .semibold)
            VStack(alignment: .leading, spacing: Spacing.small) {
                ForEach(page.hurdles.indices, id: \.self) { note(page.hurdles[$0].title) }
                ForEach(page.notes.indices, id: \.self) { note(page.notes[$0].title) }
            }
            .padding(.leading, Sizing.icon + Spacing.standard)
            if let resolve = page.resolve {
                Button(resolve.step.title) { send(.takeStep(session: session, step: resolve.step)) }
                    .buttonStyle(.normal)
                    .disabled(resolve.obstacle != nil)
                    .help(resolve.obstacle?.reason ?? (resolve.step == .updateBranch ? L10n.publishUpdateHelp : L10n.publishConflictsHelp))
            }
            if let merging = page.merging { merge(merging) }
            if page.canEndDraft {
                Button(L10n.pullEndDraft) { send(.endDraft(session: session, number: page.number)) }
                    .buttonStyle(.normal)
                    .disabled(isBusy)
                    .help(L10n.pullEndDraftHelp)
            }
            if page.standing == .ready, page.notes.contains(.queue), !page.notes.contains(.noPermission) {
                Button(L10n.pullMergeBrowser) { send(.openPull(session: session)) }.buttonStyle(.normal)
            }
            if let work = page.work { progress(work) }
        }
        .onChange(of: page.work?.title) { _, title in
            if let title { AccessibilityNotification.Announcement(title).post() }
        }
    }

    private var isBusy: Bool { page.work?.isBusy ?? false }

    private func merge(_ merging: PullMerging) -> some View {
        let chosen = model.method.flatMap { merging.methods.contains($0) ? $0 : nil } ?? merging.preferred
        return HStack(spacing: Spacing.standard) {
            Button(L10n.pullMerge) { send(.mergePull(session: session, number: page.number, method: chosen)) }
                .buttonStyle(.primary)
            if merging.methods.count > 1 {
                Menu {
                    Picker(L10n.pullMethod, selection: Binding(get: { chosen }, set: { model.method = $0 })) {
                        ForEach(merging.methods, id: \.self) { Text($0.title).tag($0) }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                } label: {
                    HStack(spacing: Spacing.small) {
                        Text(chosen.title).textRole(.body).lineLimit(1)
                        Image(systemName: "chevron.down").textRole(.caption).accessibilityHidden(true)
                    }
                }
                .menuStyle(.bare(ring: .around))
                .menuIndicator(.hidden)
                .fixedSize()
                .help(L10n.pullMethod)
                .accessibilityLabel(L10n.pullMethod)
                .accessibilityValue(chosen.title)
            } else {
                note(chosen.title)
            }
        }
        .disabled(isBusy)
    }

    private func progress(_ work: PullWork) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            Group {
                if work.isBusy {
                    ProgressView().controlSize(.small)
                } else if work.isDone {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(ColorRole.success)
                } else {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(ColorRole.warning)
                }
            }
            .frame(width: Sizing.icon)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(work.title).textRole(.body)
                if let said = work.said { note(said).textSelection(.enabled) }
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private var checks: some View {
        section(L10n.pullChecks) {
            let passed = page.checks.filter { $0.state == .passed }
            let others = page.checks.filter { $0.state != .passed }
            if page.checks.isEmpty, !page.moreChecks { note(L10n.pullNoChecks) }
            ForEach(others.indices, id: \.self) { check(others[$0]) }
            if page.unreadFailures > 0 { note(L10n.pullUnreadFailures(count: Int(page.unreadFailures))) }
            if !passed.isEmpty {
                let isAll = others.isEmpty && !page.moreChecks
                fold(isAll ? L10n.pullAllPassed : L10n.pullPassed(count: passed.count), Self.passedChecks) {
                    ForEach(passed.indices, id: \.self) { check(passed[$0]) }
                }
            }
            if page.moreChecks { note(L10n.pullMore) }
        }
    }

    private func check(_ check: PullCheck) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            line(check)
            if let log = check.log { self.log(log, of: check) }
        }
    }

    @ViewBuilder
    private func log(_ log: PullLog, of check: PullCheck) -> some View {
        switch log {
        case .reading:
            HStack(spacing: Spacing.standard) {
                ProgressView().controlSize(.small)
                note(L10n.pullLogReading)
            }
            .accessibilityElement(children: .combine)
        case let .read(text, cut):
            if text.isEmpty { note(L10n.pullLogEmpty) } else {
                ScrollView {
                    Text(verbatim: text)
                        .codeText()
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(Spacing.medium)
                }
                .defaultScrollAnchor(.bottom)
                .frame(maxHeight: logHeight)
                .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
                .accessibilityLabel(L10n.pullLogOf(name: check.name))
            }
            if cut { note(L10n.pullLogCut) }
        case let .failed(trouble):
            note([trouble.title, trouble.said].compactMap(\.self).joined(separator: "\n"))
        }
    }

    private func line(_ check: PullCheck) -> some View {
        HStack(spacing: Spacing.standard) {
            Image(systemName: check.state.look?.symbol ?? "circle")
                .stateColor(check.meaning)
                .frame(width: Sizing.icon)
                .help(check.state.look?.label ?? "")
                .accessibilityLabel(check.state.look?.label ?? "")
            Text(verbatim: check.name).textRole(.body).lineLimit(1).truncationMode(.middle).help(check.name)
            if check.required { Badge(L10n.pullRequired) }
            Spacer(minLength: 0)
            if check.hasLog, let address = check.page {
                IconButton(check.log == nil ? L10n.pullLogShow(name: check.name) : L10n.pullLogHide(name: check.name), symbol: "text.alignleft") {
                    send(.toggleCheckLog(session: session, page: address))
                }
            }
            if let address = check.page {
                IconButton(L10n.pullCheckOpen(name: check.name), symbol: "arrow.up.right.square", tooltip: address) {
                    send(.openCheck(session: session, page: address))
                }
            }
        }
    }

    private var commits: some View {
        fold(L10n.pullCommits(count: page.commits.count), Self.commits) {
            ForEach(page.commits, id: \.id) { commit in
                HStack(spacing: Spacing.standard) {
                    Text(verbatim: commit.title).textRole(.body).lineLimit(1).help(commit.title)
                    Spacer(minLength: 0)
                    note(name(commit.author)).lineLimit(1)
                    time(commit.written)
                }
            }
            if page.moreCommits { note(L10n.pullMore) }
        }
    }

    @ViewBuilder
    private func talk(_ talk: PullTalk) -> some View {
        if let reason = talk.folded {
            let about = talk.place ?? name(talk.comments.first?.author ?? "")
            fold(about + " · " + reason.title, talk.id) { card(talk) }
        } else {
            VStack(alignment: .leading, spacing: Spacing.small) {
                if let place = talk.place {
                    Text(verbatim: place).codeText().lineLimit(1).truncationMode(.head).help(place)
                }
                card(talk)
            }
        }
    }

    private func card(_ talk: PullTalk) -> some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            ForEach(talk.comments, id: \.id) { comment($0) }
            if talk.more { note(L10n.pullMore) }
        }
        .padding(Spacing.medium)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
    }

    private func comment(_ comment: PullComment) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                Text(verbatim: name(comment.author)).textRole(.body, weight: .semibold).lineLimit(1)
                time(comment.written)
                if comment.edited { note(L10n.pullEdited) }
                Spacer(minLength: 0)
                if comment.hasPage {
                    IconButton(L10n.pullCommentOpen(author: name(comment.author)), symbol: "arrow.up.right.square") {
                        send(.openPullComment(session: session, comment: comment.id))
                    }
                }
            }
            words(comment.words)
        }
    }

    @ViewBuilder
    private func words(_ words: PullWords) -> some View {
        if !words.text.isEmpty { Markdown(source: words.text).equatable().readingSizes() }
        if words.cut { note(L10n.pullMore) }
        if words.hadHidden { note(L10n.pullHadHidden) }
    }

    @ViewBuilder
    private func time(_ written: Double?) -> some View {
        if let written {
            TimelineView(.everyMinute) { note(age(since: written, now: $0.date)) }.help(shortTime(written))
        }
    }

    /// Empty if the account is gone.
    private func name(_ login: String) -> String { login.isEmpty ? L10n.pullGhost : login }

    private func note(_ text: String) -> some View {
        Text(verbatim: text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func section(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            Text(title).textRole(.body, weight: .semibold).accessibilityAddTraits(.isHeader)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func fold(_ title: String, _ part: String, @ViewBuilder _ content: () -> some View) -> some View {
        let isOpen = model.opened.contains(part)
        return VStack(alignment: .leading, spacing: Spacing.standard) {
            Button { model.toggle(part) } label: {
                HStack(spacing: Spacing.standard) {
                    Text(verbatim: title).lineLimit(1).truncationMode(.middle)
                    Image(systemName: "chevron.right")
                        .font(TextRole.caption.font(.semibold))
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .textRole(.body)
                .foregroundStyle(ColorRole.secondaryText)
                .contentShape(Rectangle())
            }
            .buttonStyle(.bare())
            .help(title)
            if isOpen { content() }
        }
        .animation(.fade, value: isOpen)
    }
}

extension MergeStanding {
    fileprivate var title: String {
        switch self {
        case .merged: L10n.publishMerged
        case .closed: L10n.publishClosed
        case .draft: L10n.publishDraft
        case .ready: L10n.pullReady
        case .blocked: L10n.pullBlocked
        case .behind: L10n.pullBehind
        case .conflicts: L10n.publishHasConflicts
        case .checking: L10n.pullChecking
        case .unclear: L10n.pullUnclear
        }
    }
}

extension MergeHurdle {
    fileprivate var title: String {
        switch self {
        case let .failed(names): L10n.pullFailed(names: names)
        case let .held(names): L10n.pullHeld(names: names)
        case let .running(names): L10n.pullRunning(names: names)
        case let .missing(names): L10n.pullMissing(names: names)
        case let .changesRequested(names): names.isEmpty ? L10n.pullRequested : L10n.pullChangesRequested(names: names)
        case .lacksApproval: L10n.pullLacksApproval
        case let .unresolved(count): L10n.pullUnresolved(count: Int(count))
        }
    }
}

extension MergeNote {
    fileprivate var title: String {
        switch self {
        case .noPermission: L10n.pullNoPermission
        case .queue: L10n.pullQueue
        case .mergesItself: L10n.pullAuto
        }
    }
}

extension MergeMethod {
    fileprivate var title: String {
        switch self {
        case .merge: L10n.pullMethodMerge
        case .squash: L10n.pullMethodSquash
        case .rebase: L10n.pullMethodRebase
        }
    }
}

extension PullWork {
    fileprivate var isBusy: Bool {
        switch self {
        case .looking, .merging, .endingDraft: true
        case .changed, .unclear, .merged, .draftEnded, .notMerged, .stillDraft: false
        }
    }

    fileprivate var isDone: Bool { self == .merged || self == .draftEnded }

    fileprivate var title: String {
        switch self {
        case .looking: L10n.pullWorkLooking
        case .merging: L10n.pullWorkMerging
        case .endingDraft: L10n.pullWorkEndingDraft
        case .changed: L10n.pullWorkChanged
        case .unclear: L10n.pullWorkUnclear
        case .merged: L10n.pullWorkMerged
        case .draftEnded: L10n.pullWorkDraftEnded
        case .notMerged: L10n.pullNotMerged
        case .stillDraft: L10n.pullStillDraft
        }
    }

    fileprivate var said: String? {
        switch self {
        case let .notMerged(trouble), let .stillDraft(trouble): trouble.said ?? trouble.title
        default: nil
        }
    }
}

extension PullNews {
    fileprivate var title: String {
        switch self {
        case let .commits(count): L10n.pullNews(count: Int(count))
        case .unclear: L10n.pullNewsUnclear
        }
    }
}

extension FoldReason {
    fileprivate var title: String {
        switch self {
        case .resolved: L10n.pullResolved
        case .outdated: L10n.pullOutdated
        case .hidden: L10n.pullHidden
        }
    }
}

/// Makes the panel with the pull request for view `view` from a JSON `PullSnapshot`; returns a +1
/// retained NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_pull_view")
public func redshiftUIPullView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(PullSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: PullModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(PullSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { PullScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
