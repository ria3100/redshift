// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

@Observable
final class ReportModel {
    fileprivate(set) var snapshot: ReportSnapshot

    init(_ snapshot: ReportSnapshot) { self.snapshot = snapshot }
}

/// All that the user can give along with a report of a problem, to look through before they copy it.
struct ReportScreen: View {
    let model: ReportModel
    let rust: RustBridge
    @State private var copied = CopyMark()

    var body: some View {
        let snapshot = model.snapshot
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(L10n.reportMessage)
                .textRole(.body)
                .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                Text(verbatim: snapshot.text)
                    .codeText(.body)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Spacing.medium)
            }
            .frame(maxHeight: .infinity)
            .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
            Toggle(L10n.reportIncludeLog(hours: Int(snapshot.hours)), isOn: hasLog)
                .toggleStyle(.checkbox)
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { rust.send(.closeReport) }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(copied.part == nil ? L10n.chatCopy : L10n.chatCopied) {
                    rust.send(.copyReport(opens: false))
                    copied.show()
                }
                .buttonStyle(.normal)
                Button(L10n.reportOpen) { rust.send(.copyReport(opens: true)) }
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ColorRole.page)
    }

    private var hasLog: Binding<Bool> {
        Binding { model.snapshot.hasLog } set: { rust.send(.includeLog(on: $0)) }
    }
}

/// Makes the content of the window with the report for view `view` from a JSON `ReportSnapshot`;
/// returns a +1 retained NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_report_view")
public func redshiftUIReportView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(ReportSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: ReportModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(ReportSnapshot.self, json, len) else { return false }
        model.snapshot = snapshot
        return true
    }, content: { ReportScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
