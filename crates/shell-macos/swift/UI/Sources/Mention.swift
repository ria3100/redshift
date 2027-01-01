// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Bots that the user points at in a message: `@` and the name in the text, and beside it which bot
// that is.

import AppKit
import DesignSystem
import SwiftUI

/// Behind a bot's name. Text views and attributed text need a color of AppKit.
private let markFill = NSColor(name: nil) { Fill.selected.nsColor(for: $0) }

/// A message that is not sent yet.
struct Draft: Equatable {
    var text = ""
    var mentions: [BotMention] = []
}

extension BotMention {
    /// As it stands in the text.
    fileprivate var written: String { bot.written }
}

extension PointedBot {
    fileprivate var written: String { "@" + bot.name }

    /// Whose it is.
    fileprivate var origin: String { ofProject ? L10n.errandOriginAProject : L10n.errandOriginOwn }
}

/// For the tooltip of a message: whose each of its bots is, in the order of the text.
func origins(_ mentions: [BotMention]) -> String {
    mentions.map { $0.written + " · " + $0.bot.origin }.joined(separator: "\n")
}

/// The name of a bot, told apart from another with the same one.
func named(_ name: String, whose origin: String?) -> String {
    origin.map { L10n.errandNameWhose(name: name, whose: $0) } ?? name
}

/// A message with its bots marked.
func marked(_ text: String, _ mentions: [BotMention]) -> AttributedString {
    let units = text as NSString
    var result = AttributedString()
    var end = 0
    for mention in mentions {
        let range = NSRange(location: Int(mention.at), length: mention.written.utf16.count)
        guard range.location >= end, NSMaxRange(range) <= units.length, units.substring(with: range) == mention.written else { continue }
        result += AttributedString(units.substring(with: NSRange(location: end, length: range.location - end)))
        var name = AttributedString(mention.written)
        name.backgroundColor = Color(nsColor: markFill)
        name.accessibilityTextCustom = [mention.bot.origin]
        result += name
        end = NSMaxRange(range)
    }
    return result + AttributedString(units.substring(from: end))
}

/// In a text view, the bot that a piece of its text means. One for each place, so that two beside
/// each other stay two.
private final class BotMark: NSObject {
    let bot: PointedBot

    init(_ bot: PointedBot) { self.bot = bot }
}

extension NSAttributedString.Key {
    private static let ours = NSAttributedString.Key("RedshiftBot")
    fileprivate static var botMark: NSAttributedString.Key { ours }
    /// All that a mark adds to the text.
    fileprivate static var ofMark: [NSAttributedString.Key] { [.botMark, .backgroundColor, .toolTip, .accessibilityCustomText] }
}

extension NSTextView {
    /// The bots marked in the text, each where its whole name still stands.
    var mentions: [BotMention] {
        marks.compactMap { mark, range in
            range.map { BotMention(at: UInt32($0.location), bot: mark.bot) }
        }
    }

    /// Whether the character before `position` belongs to a bot's name.
    func isMarked(before position: Int) -> Bool {
        guard let textStorage, position > 0, position <= textStorage.length else { return false }
        return textStorage.attribute(.botMark, at: position - 1, effectiveRange: nil) != nil
    }

    func mark(_ bot: PointedBot, at location: Int) {
        let range = NSRange(location: location, length: bot.written.utf16.count)
        guard let textStorage, NSMaxRange(range) <= textStorage.length, (string as NSString).substring(with: range) == bot.written else { return }
        textStorage.addAttributes([.botMark: BotMark(bot), .backgroundColor: markFill, .toolTip: bot.origin, .accessibilityCustomText: [bot.origin]], range: range)
    }

    /// Marks these bots and no others.
    func setMarks(_ mentions: [BotMention]) {
        guard let textStorage else { return }
        let whole = NSRange(location: 0, length: textStorage.length)
        textStorage.beginEditing()
        NSAttributedString.Key.ofMark.forEach { textStorage.removeAttribute($0, range: whole) }
        mentions.forEach { mark($0.bot, at: Int($0.at)) }
        textStorage.endEditing()
        NSAttributedString.Key.ofMark.forEach { typingAttributes[$0] = nil }
    }

    /// What is typed at the end of a name is not part of it, and a name that was changed means
    /// nothing any more.
    func trimMarks() {
        guard let textStorage else { return }
        let found = marks
        let whole = NSRange(location: 0, length: textStorage.length)
        textStorage.beginEditing()
        NSAttributedString.Key.ofMark.forEach { textStorage.removeAttribute($0, range: whole) }
        for (mark, range) in found {
            if let range { self.mark(mark.bot, at: range.location) }
        }
        textStorage.endEditing()
        NSAttributedString.Key.ofMark.forEach { typingAttributes[$0] = nil }
    }

    /// Each with where its name stands, if it does.
    private var marks: [(BotMark, NSRange?)] {
        guard let textStorage else { return [] }
        var found: [(BotMark, NSRange?)] = []
        textStorage.enumerateAttribute(.botMark, in: NSRange(location: 0, length: textStorage.length)) { value, range, _ in
            guard let mark = value as? BotMark else { return }
            let name = (mark.bot.written as NSString).length
            let stands = range.length >= name
                && (textStorage.string as NSString).substring(with: NSRange(location: range.location, length: name)) == mark.bot.written
            found.append((mark, stands ? NSRange(location: range.location, length: name) : nil))
        }
        return found
    }
}
