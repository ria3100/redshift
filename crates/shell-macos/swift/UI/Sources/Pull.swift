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
    private var replies: [ReplyPlace: String] = [:]
    /// Fields that the user opened or closed. Any other is open if something is written in it.
    private var fields: [ReplyPlace: Bool] = [:]
    /// The field that was opened just now.
    @ObservationIgnored private(set) var begun: ReplyPlace?
    @ObservationIgnored private var editors: [ReplyPlace: MessageEditor] = [:]
    private let rust: RustBridge

    init(_ snapshot: PullSnapshot, rust: RustBridge) {
        self.rust = rust
        self.snapshot = snapshot
    }

    func apply(_ new: PullSnapshot) {
        if new.session != snapshot.session || new.number != snapshot.number {
            // What is being composed belongs to the field that shows until now.
            editors.values.forEach { $0.accept() }
            (opened, method) = ([], nil)
        }
        snapshot = new
    }

    func toggle(_ part: String) { opened.formSymmetricDifference([part]) }

    func place(_ to: PostTo) -> ReplyPlace? {
        guard let session = snapshot.session, let page = snapshot.page else { return nil }
        return ReplyPlace(session: session, pull: page.key, to: to)
    }

    func reply(at place: ReplyPlace) -> String { replies[place] ?? "" }

    func write(_ text: String, at place: ReplyPlace) {
        guard text != reply(at: place) else { return }
        // It stays open once it is empty.
        fields[place] = true
        keepInSight(place)
        replies[place] = text
        rust.send(.write(session: place.session, writing: .reply(pull: place.pull, to: place.to, text: text)))
    }

    func isOpen(_ place: ReplyPlace) -> Bool { fields[place] ?? !reply(at: place).isEmpty }

    func open(_ place: ReplyPlace) {
        begun = place
        fields[place] = true
        keepInSight(place)
    }

    /// A thread that the user writes in does not fold once that is sent or deleted.
    private func keepInSight(_ place: ReplyPlace) {
        guard place.session == snapshot.session, case let .talk(id) = place.to, !opened.contains(id) else { return }
        opened.insert(id)
    }

    /// What is written in it stays.
    func close(_ place: ReplyPlace) {
        editor(at: place).accept()
        fields[place] = false
    }

    /// The field has the keyboard.
    func began() { begun = nil }

    func editor(at place: ReplyPlace) -> MessageEditor {
        if let editor = editors[place] { return editor }
        let editor = MessageEditor()
        editors[place] = editor
        return editor
    }

    /// Threads that something is written for and that are not among `talks`.
    func lost(among talks: [PullTalk]) -> [ReplyPlace] {
        guard let whole = place(.pull) else { return [] }
        let there = Set(talks.map(\.id))
        return replies.compactMap { place, text in
            guard place.session == whole.session, place.pull == whole.pull, !text.isEmpty,
                  case let .talk(id) = place.to, !there.contains(id) else { return nil }
            return place
        }
        .sorted { $0.name < $1.name }
    }

    /// Shows what the host has in the place of what the user was writing. Returns whether that is
    /// possible now.
    func show(_ writing: Writing, in session: String, goesOn: Bool) -> Bool {
        guard case let .reply(pull, to, text) = writing else { return false }
        if snapshot.session == session, MessageEditor.isComposing { return false }
        let place = ReplyPlace(session: session, pull: pull, to: to)
        // It was sent, or emptied on another screen.
        if text.isEmpty { fields[place] = nil }
        if !text.isEmpty || !reply(at: place).isEmpty { keepInSight(place) }
        replies[place] = text
        editors[place]?.show(Draft(text: text), of: place.name, goesOn: goesOn)
        return true
    }
}

/// Where the user says something on GitHub.
struct ReplyPlace: Hashable {
    let session: String
    let pull: String
    let to: PostTo

    var name: String {
        switch to {
        case .pull: "\(session) \(pull)"
        case let .talk(id): "\(session) \(pull) \(id)"
        }
    }
}

struct PullScreen: View {
    let model: PullModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar.needsHost(rust.connection)
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .needsHost(rust.connection)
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
                    PullPageView(page: page, session: session, model: model, connection: rust.connection) { rust.send($0) }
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

private enum WorkSign { case busy, done, warning }

private struct PullPageView: View {
    let page: PullPage
    let session: String
    let model: PullModel
    let connection: Connection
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
            comment
        }
        ForEach(model.lost(among: page.talks), id: \.self) { place in
            VStack(alignment: .leading, spacing: Spacing.standard) {
                // Not all of them were read.
                if page.moreTalks { reason(L10n.pullThreadUnread, opensPage: true) } else { note(PostObstacle.gone.title) }
                left(at: place)
            }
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
        progress(title: work.title, said: work.said, work.isBusy ? .busy : work.isDone ? .done : .warning)
    }

    private func progress(title: String, said: String?, _ sign: WorkSign) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            Group {
                switch sign {
                case .busy: ProgressView().controlSize(.small)
                case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(ColorRole.success)
                case .warning: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(ColorRole.warning)
                }
            }
            .frame(width: Sizing.icon)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(title).textRole(.body)
                if let said { note(said).textSelection(.enabled) }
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
            if let rerunning = page.rerunning, !page.checks.contains(where: { $0.page == rerunning.page }) { progress(rerunning.state) }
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
        .onChange(of: page.rerunning?.state) { _, state in
            if let state { AccessibilityNotification.Announcement(state.title).post() }
        }
    }

    private func progress(_ state: RerunState) -> some View {
        progress(title: state.title, said: state.said, state.sign)
    }

    private func check(_ check: PullCheck) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            line(check)
            if let rerunning = page.rerunning, rerunning.page == check.page { progress(rerunning.state) }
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
            if let rerun = check.rerun, let address = check.page {
                let title = rerun.checks > 1 ? L10n.pullRerunAll(count: Int(rerun.checks)) : L10n.pullRerun(name: check.name)
                IconButton(title, symbol: "arrow.clockwise", tooltip: rerun.obstacle?.title) {
                    send(.rerunCheck(session: session, number: page.number, page: address))
                }
                .disabled(rerun.obstacle != nil || page.isBusy)
            }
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

    /// What the user says about the whole.
    private var comment: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            if let place = model.place(.pull) {
                if let obstacle = page.cannotComment {
                    reason(obstacle.title, opensPage: obstacle == .ended)
                    left(at: place)
                } else if model.isOpen(place) {
                    editor(at: place)
                } else {
                    Button(model.reply(at: place).isEmpty ? L10n.pullComment : L10n.pullWriteOn) { model.open(place) }.buttonStyle(.normal)
                }
            }
            posting(to: .pull)
        }
        .onChange(of: page.posting?.state.title) { _, title in
            if let title { AccessibilityNotification.Announcement(title).post() }
        }
    }

    /// Why nothing can be written.
    private func reason(_ text: String, opensPage: Bool) -> some View {
        HStack(spacing: Spacing.standard) {
            note(text)
            Spacer(minLength: 0)
            if opensPage {
                Button(L10n.pullBrowser) { send(.openPull(session: session)) }.buttonStyle(.normal)
            }
        }
    }

    /// What the user can do about a thread.
    private func answer(_ talk: PullTalk, _ thread: PullThread) -> some View {
        let to = PostTo.talk(id: talk.id)
        return VStack(alignment: .leading, spacing: Spacing.standard) {
            if let place = model.place(to) {
                let isOpen = model.isOpen(place)
                if let obstacle = thread.cannotReply {
                    // That of the whole is said once.
                    if obstacle != page.cannotComment { note(obstacle.title) }
                    left(at: place)
                } else if isOpen {
                    editor(at: place)
                }
                posting(to: to)
                HStack(spacing: Spacing.standard) {
                    if thread.cannotReply == nil, !isOpen {
                        Button(model.reply(at: place).isEmpty ? L10n.pullReply : L10n.pullWriteOn) { model.open(place) }.buttonStyle(.normal)
                    }
                    if thread.cannotSettle == nil {
                        Button(thread.resolved ? L10n.pullUnresolve : L10n.pullResolve) {
                            send(.settleTalk(session: session, number: page.number, talk: talk.id, resolved: !thread.resolved))
                        }
                        .buttonStyle(.normal)
                        .disabled(page.isBusy)
                    }
                    Spacer(minLength: 0)
                    if talk.canQuote { quote(talk.id) }
                }
            }
        }
    }

    private func quote(_ talk: String) -> some View {
        IconButton(L10n.pullQuote, symbol: "text.quote") { send(.quoteTalk(session: session, talk: talk)) }
    }

    private func editor(at place: ReplyPlace) -> some View {
        let isBlank = model.reply(at: place).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let canPost = !isBlank && !page.isBusy && connection.isOpen
        let post = {
            guard canPost else { return }
            send(.postToPull(session: session, number: page.number, to: place.to, text: model.reply(at: place)))
        }
        return VStack(alignment: .leading, spacing: Spacing.standard) {
            MessageInput(
                text: Binding(get: { model.reply(at: place) }, set: { model.write($0, at: place) }),
                label: place.to == .pull ? L10n.pullCommentField : L10n.pullReplyField,
                focus: place.name,
                takesFocus: model.begun == place,
                editor: model.editor(at: place),
                onSubmit: post,
                onCancel: { model.close(place) }
            )
            .onAppear { DispatchQueue.main.async { model.began() } }
            HStack(spacing: Spacing.standard) {
                Spacer(minLength: 0)
                Button(L10n.pullWriteClose) { model.close(place) }.buttonStyle(.normal)
                Button(L10n.pullPost, action: post).buttonStyle(.primary).disabled(!canPost)
            }
            .onCancelKey { model.close(place) }
        }
        .padding(Spacing.medium)
        .surface(.field, in: RoundedRectangle.rounded(Radius.panel))
    }

    /// What the user wrote where nothing can be said any more.
    @ViewBuilder
    private func left(at place: ReplyPlace) -> some View {
        let text = model.reply(at: place)
        if !text.isEmpty {
            VStack(alignment: .leading, spacing: Spacing.standard) {
                note(L10n.pullLeft)
                Text(verbatim: text).textRole(.body).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                Button(L10n.pullLeftDelete) { model.write("", at: place) }.buttonStyle(.normal)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @ViewBuilder
    private func posting(to: PostTo) -> some View {
        if let posting = page.posting, posting.to == to {
            progress(title: posting.state.title, said: posting.state.said, posting.state.sign)
        }
    }

    /// The card keeps its place in the view whatever stands above it, or a field in it would lose the keyboard.
    private func talk(_ talk: PullTalk) -> some View {
        // One that the user writes in stays in sight.
        let isWritten = model.place(.talk(id: talk.id)).map { !model.reply(at: $0).isEmpty } ?? false
        let isOpen = talk.folded == nil || isWritten || model.opened.contains(talk.id)
        return VStack(alignment: .leading, spacing: talk.folded == nil ? Spacing.small : Spacing.standard) {
            if let reason = talk.folded {
                let title = (talk.place ?? name(talk.comments.first?.author ?? "")) + " · " + reason.title
                if isWritten {
                    Text(verbatim: title).textRole(.body).foregroundStyle(ColorRole.secondaryText).lineLimit(1).truncationMode(.middle).help(title)
                } else {
                    foldButton(title, talk.id, isOpen: isOpen)
                }
            } else if let place = talk.place {
                Text(verbatim: place).codeText().lineLimit(1).truncationMode(.head).help(place)
            }
            if isOpen { card(talk) }
        }
        .animation(.fade, value: isOpen)
    }

    private func card(_ talk: PullTalk) -> some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            // What is no thread has one comment.
            ForEach(talk.comments, id: \.id) { comment($0, quotes: talk.thread == nil && talk.canQuote ? talk.id : nil) }
            if talk.more { note(L10n.pullMore) }
            if let thread = talk.thread { answer(talk, thread) }
        }
        .padding(Spacing.medium)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
    }

    private func comment(_ comment: PullComment, quotes talk: String?) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                Text(verbatim: name(comment.author)).textRole(.body, weight: .semibold).lineLimit(1)
                time(comment.written)
                if comment.edited { note(L10n.pullEdited) }
                Spacer(minLength: 0)
                if let talk { quote(talk) }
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
            foldButton(title, part, isOpen: isOpen)
            if isOpen { content() }
        }
        .animation(.fade, value: isOpen)
    }

    private func foldButton(_ title: String, _ part: String, isOpen: Bool) -> some View {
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

extension RerunObstacle {
    fileprivate var title: String {
        switch self {
        case .running: L10n.pullRerunRunning
        case .tooOld: L10n.pullRerunTooOld
        case .noPermission: L10n.pullPostNoPermission
        }
    }
}

extension RerunState {
    fileprivate var sign: WorkSign {
        switch self {
        case .starting: .busy
        case .started: .done
        case .refused, .changed, .unclear, .failed: .warning
        }
    }

    fileprivate var title: String {
        switch self {
        case .starting: L10n.pullRerunStarting
        case .started: L10n.pullRerunStarted
        case .refused, .failed: L10n.pullNotRerun
        case .changed: L10n.pullWorkChanged
        case .unclear: L10n.pullWorkUnclear
        }
    }

    fileprivate var said: String? {
        switch self {
        case let .refused(why): why.title
        case let .failed(trouble): trouble.said ?? trouble.title
        default: nil
        }
    }
}

extension PostObstacle {
    fileprivate var title: String {
        switch self {
        case .ended: L10n.pullEnded
        case .gone: L10n.pullThreadGone
        case .locked: L10n.pullLocked
        case .noPermission: L10n.pullPostNoPermission
        }
    }
}

extension PostState {
    fileprivate var sign: WorkSign {
        switch self {
        case .posting, .resolving, .reopening: .busy
        case .inReview: .done
        case .refused, .unclear, .notPosted, .notSettled: .warning
        }
    }

    fileprivate var title: String {
        switch self {
        case .posting: L10n.pullPosting
        case .resolving: L10n.pullResolving
        case .reopening: L10n.pullReopening
        case .refused: L10n.pullPostRefused
        case .inReview: L10n.pullInReview
        case .unclear: L10n.pullWorkUnclear
        case .notPosted: L10n.pullNotPosted
        case .notSettled: L10n.pullNotSettled
        }
    }

    fileprivate var said: String? {
        switch self {
        case let .refused(why): why.title
        case let .notPosted(trouble), let .notSettled(trouble): trouble.said ?? trouble.title
        default: nil
        }
    }
}

/// Makes the panel with the pull request for view `view` from a JSON `PullSnapshot`; returns a +1
/// retained NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_pull_view")
public func redshiftUIPullView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(PullSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(rust: rust, model: PullModel(snapshot, rust: rust), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(PullSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { PullScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
