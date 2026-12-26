// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Generated from src/swift_ui/contract.rs by `cargo test`; do not edit.

import Foundation

nonisolated public struct BotItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var instructions: String
    public var symbol: String
    public var tint: BotTint

    public init(id: String, name: String, instructions: String, symbol: String, tint: BotTint) {
        self.id = id
        self.name = name
        self.instructions = instructions
        self.symbol = symbol
        self.tint = tint
    }
}

nonisolated public struct TaskItem: Codable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var status: TaskStatus
    public var waitingFor: String?
    public var branch: String?
    public var updatedAt: Double
    public var agent: String
    public var bot: BotItem?

    public init(id: String, title: String, status: TaskStatus, waitingFor: String?, branch: String?, updatedAt: Double, agent: String, bot: BotItem?) {
        self.id = id
        self.title = title
        self.status = status
        self.waitingFor = waitingFor
        self.branch = branch
        self.updatedAt = updatedAt
        self.agent = agent
        self.bot = bot
    }
}

nonisolated public struct ProjectItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var monogram: String
    public var path: String
    public var expanded: Bool
    public var tasks: [TaskItem]

    public init(id: String, name: String, monogram: String, path: String, expanded: Bool, tasks: [TaskItem]) {
        self.id = id
        self.name = name
        self.monogram = monogram
        self.path = path
        self.expanded = expanded
        self.tasks = tasks
    }
}

nonisolated public struct SidebarSnapshot: Codable, Hashable, Sendable {
    public var bots: [BotItem]
    public var projects: [ProjectItem]
    public var selected: String?

    public init(bots: [BotItem], projects: [ProjectItem], selected: String?) {
        self.bots = bots
        self.projects = projects
        self.selected = selected
    }
}

nonisolated public struct ModelItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

nonisolated public struct TaskHeader: Codable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var project: String
    public var monogram: String
    public var path: String
    public var branch: String?
    public var agent: String
    public var bot: BotItem?
    public var mode: AgentMode
    public var model: String?
    public var models: [ModelItem]

    public init(id: String, title: String, project: String, monogram: String, path: String, branch: String?, agent: String, bot: BotItem?, mode: AgentMode, model: String?, models: [ModelItem]) {
        self.id = id
        self.title = title
        self.project = project
        self.monogram = monogram
        self.path = path
        self.branch = branch
        self.agent = agent
        self.bot = bot
        self.mode = mode
        self.model = model
        self.models = models
    }
}

nonisolated public struct WorkEntry: Codable, Hashable, Sendable {
    public var id: String
    public var kind: WorkKind
    public var name: String
    public var detail: String
    public var status: WorkStatus

    public init(id: String, kind: WorkKind, name: String, detail: String, status: WorkStatus) {
        self.id = id
        self.kind = kind
        self.name = name
        self.detail = detail
        self.status = status
    }
}

nonisolated public struct ApprovalItem: Codable, Hashable, Sendable {
    public var id: String
    public var tool: String
    public var kind: WorkKind
    public var reason: String?
    public var text: String
    public var sessionScope: [String]

    public init(id: String, tool: String, kind: WorkKind, reason: String?, text: String, sessionScope: [String]) {
        self.id = id
        self.tool = tool
        self.kind = kind
        self.reason = reason
        self.text = text
        self.sessionScope = sessionScope
    }
}

nonisolated public struct ChatSnapshot: Codable, Hashable, Sendable {
    public var hasProjects: Bool
    public var task: TaskHeader?
    public var keep: UInt32
    public var rows: [ChatRow]
    public var approvals: [ApprovalItem]
    public var workingSince: Double?
    public var othersWaiting: UInt32
    public var sidebarShown: Bool

    public init(hasProjects: Bool, task: TaskHeader?, keep: UInt32, rows: [ChatRow], approvals: [ApprovalItem], workingSince: Double?, othersWaiting: UInt32, sidebarShown: Bool) {
        self.hasProjects = hasProjects
        self.task = task
        self.keep = keep
        self.rows = rows
        self.approvals = approvals
        self.workingSince = workingSince
        self.othersWaiting = othersWaiting
        self.sidebarShown = sidebarShown
    }
}

nonisolated public enum BotTint: Codable, Hashable, Sendable {
    case green
    case orange
    case yellow
    case blue
    case purple

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "green":
            self = .green
        case "orange":
            self = .orange
        case "yellow":
            self = .yellow
        case "blue":
            self = .blue
        case "purple":
            self = .purple
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .green:
            try container.encode("green", forKey: .type)
        case .orange:
            try container.encode("orange", forKey: .type)
        case .yellow:
            try container.encode("yellow", forKey: .type)
        case .blue:
            try container.encode("blue", forKey: .type)
        case .purple:
            try container.encode("purple", forKey: .type)
        }
    }
}

nonisolated public enum TaskStatus: Codable, Hashable, Sendable {
    case needsApproval
    case working
    case failed
    case done
    case idle

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "needsApproval":
            self = .needsApproval
        case "working":
            self = .working
        case "failed":
            self = .failed
        case "done":
            self = .done
        case "idle":
            self = .idle
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .needsApproval:
            try container.encode("needsApproval", forKey: .type)
        case .working:
            try container.encode("working", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .idle:
            try container.encode("idle", forKey: .type)
        }
    }
}

nonisolated public enum AgentMode: Codable, Hashable, Sendable {
    case ask
    case acceptEdits
    case auto
    case full

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "ask":
            self = .ask
        case "acceptEdits":
            self = .acceptEdits
        case "auto":
            self = .auto
        case "full":
            self = .full
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .ask:
            try container.encode("ask", forKey: .type)
        case .acceptEdits:
            try container.encode("acceptEdits", forKey: .type)
        case .auto:
            try container.encode("auto", forKey: .type)
        case .full:
            try container.encode("full", forKey: .type)
        }
    }
}

nonisolated public enum WorkKind: Codable, Hashable, Sendable {
    case command
    case edit
    case read
    case search
    case other

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "command":
            self = .command
        case "edit":
            self = .edit
        case "read":
            self = .read
        case "search":
            self = .search
        case "other":
            self = .other
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .command:
            try container.encode("command", forKey: .type)
        case .edit:
            try container.encode("edit", forKey: .type)
        case .read:
            try container.encode("read", forKey: .type)
        case .search:
            try container.encode("search", forKey: .type)
        case .other:
            try container.encode("other", forKey: .type)
        }
    }
}

nonisolated public enum WorkStatus: Codable, Hashable, Sendable {
    case running
    case done
    case failed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "running":
            self = .running
        case "done":
            self = .done
        case "failed":
            self = .failed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .running:
            try container.encode("running", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        }
    }
}

nonisolated public enum ChatRow: Codable, Hashable, Sendable {
    case user(id: UInt32, text: String)
    case assistant(id: UInt32, text: String, streaming: Bool)
    case work(id: UInt32, summary: String, entries: [WorkEntry])
    case interrupted(id: UInt32)
    case failed(id: UInt32, text: String)
    case turnEnd(id: UInt32, seconds: UInt32)

    private enum CodingKeys: String, CodingKey {
        case type, entries, id, seconds, streaming, summary, text
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "user":
            self = .user(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text))
        case "assistant":
            self = .assistant(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text), streaming: try container.decode(Bool.self, forKey: .streaming))
        case "work":
            self = .work(id: try container.decode(UInt32.self, forKey: .id), summary: try container.decode(String.self, forKey: .summary), entries: try container.decode([WorkEntry].self, forKey: .entries))
        case "interrupted":
            self = .interrupted(id: try container.decode(UInt32.self, forKey: .id))
        case "failed":
            self = .failed(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text))
        case "turnEnd":
            self = .turnEnd(id: try container.decode(UInt32.self, forKey: .id), seconds: try container.decode(UInt32.self, forKey: .seconds))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .user(id, text):
            try container.encode("user", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
        case let .assistant(id, text, streaming):
            try container.encode("assistant", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            try container.encode(streaming, forKey: .streaming)
        case let .work(id, summary, entries):
            try container.encode("work", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(summary, forKey: .summary)
            try container.encode(entries, forKey: .entries)
        case let .interrupted(id):
            try container.encode("interrupted", forKey: .type)
            try container.encode(id, forKey: .id)
        case let .failed(id, text):
            try container.encode("failed", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
        case let .turnEnd(id, seconds):
            try container.encode("turnEnd", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(seconds, forKey: .seconds)
        }
    }
}

nonisolated public enum Decision: Codable, Hashable, Sendable {
    case allow
    case allowForSession
    case deny

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "allow":
            self = .allow
        case "allowForSession":
            self = .allowForSession
        case "deny":
            self = .deny
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .allow:
            try container.encode("allow", forKey: .type)
        case .allowForSession:
            try container.encode("allowForSession", forKey: .type)
        case .deny:
            try container.encode("deny", forKey: .type)
        }
    }
}

nonisolated public enum Action: Codable, Hashable, Sendable {
    case addProject
    case removeProject(project: String)
    case revealProject(project: String)
    case setExpanded(project: String, on: Bool)
    case selectTask(task: String)
    case newTask(project: String?, bot: String?)
    case deleteTask(task: String)
    case saveBot(id: String?, name: String, instructions: String, symbol: String, tint: BotTint)
    case deleteBot(bot: String)
    case send(task: String, text: String)
    case stop(task: String)
    case decide(task: String, approval: String, decision: Decision)
    case setModel(task: String, model: String?)
    case setMode(task: String, mode: AgentMode)
    case nextWaiting
    case toggleSidebar

    private enum CodingKeys: String, CodingKey {
        case type, approval, bot, decision, id, instructions, mode, model, name, on, project, symbol, task, text, tint
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "addProject":
            self = .addProject
        case "removeProject":
            self = .removeProject(project: try container.decode(String.self, forKey: .project))
        case "revealProject":
            self = .revealProject(project: try container.decode(String.self, forKey: .project))
        case "setExpanded":
            self = .setExpanded(project: try container.decode(String.self, forKey: .project), on: try container.decode(Bool.self, forKey: .on))
        case "selectTask":
            self = .selectTask(task: try container.decode(String.self, forKey: .task))
        case "newTask":
            self = .newTask(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decodeIfPresent(String.self, forKey: .bot))
        case "deleteTask":
            self = .deleteTask(task: try container.decode(String.self, forKey: .task))
        case "saveBot":
            self = .saveBot(id: try container.decodeIfPresent(String.self, forKey: .id), name: try container.decode(String.self, forKey: .name), instructions: try container.decode(String.self, forKey: .instructions), symbol: try container.decode(String.self, forKey: .symbol), tint: try container.decode(BotTint.self, forKey: .tint))
        case "deleteBot":
            self = .deleteBot(bot: try container.decode(String.self, forKey: .bot))
        case "send":
            self = .send(task: try container.decode(String.self, forKey: .task), text: try container.decode(String.self, forKey: .text))
        case "stop":
            self = .stop(task: try container.decode(String.self, forKey: .task))
        case "decide":
            self = .decide(task: try container.decode(String.self, forKey: .task), approval: try container.decode(String.self, forKey: .approval), decision: try container.decode(Decision.self, forKey: .decision))
        case "setModel":
            self = .setModel(task: try container.decode(String.self, forKey: .task), model: try container.decodeIfPresent(String.self, forKey: .model))
        case "setMode":
            self = .setMode(task: try container.decode(String.self, forKey: .task), mode: try container.decode(AgentMode.self, forKey: .mode))
        case "nextWaiting":
            self = .nextWaiting
        case "toggleSidebar":
            self = .toggleSidebar
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .addProject:
            try container.encode("addProject", forKey: .type)
        case let .removeProject(project):
            try container.encode("removeProject", forKey: .type)
            try container.encode(project, forKey: .project)
        case let .revealProject(project):
            try container.encode("revealProject", forKey: .type)
            try container.encode(project, forKey: .project)
        case let .setExpanded(project, on):
            try container.encode("setExpanded", forKey: .type)
            try container.encode(project, forKey: .project)
            try container.encode(on, forKey: .on)
        case let .selectTask(task):
            try container.encode("selectTask", forKey: .type)
            try container.encode(task, forKey: .task)
        case let .newTask(project, bot):
            try container.encode("newTask", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encodeIfPresent(bot, forKey: .bot)
        case let .deleteTask(task):
            try container.encode("deleteTask", forKey: .type)
            try container.encode(task, forKey: .task)
        case let .saveBot(id, name, instructions, symbol, tint):
            try container.encode("saveBot", forKey: .type)
            try container.encodeIfPresent(id, forKey: .id)
            try container.encode(name, forKey: .name)
            try container.encode(instructions, forKey: .instructions)
            try container.encode(symbol, forKey: .symbol)
            try container.encode(tint, forKey: .tint)
        case let .deleteBot(bot):
            try container.encode("deleteBot", forKey: .type)
            try container.encode(bot, forKey: .bot)
        case let .send(task, text):
            try container.encode("send", forKey: .type)
            try container.encode(task, forKey: .task)
            try container.encode(text, forKey: .text)
        case let .stop(task):
            try container.encode("stop", forKey: .type)
            try container.encode(task, forKey: .task)
        case let .decide(task, approval, decision):
            try container.encode("decide", forKey: .type)
            try container.encode(task, forKey: .task)
            try container.encode(approval, forKey: .approval)
            try container.encode(decision, forKey: .decision)
        case let .setModel(task, model):
            try container.encode("setModel", forKey: .type)
            try container.encode(task, forKey: .task)
            try container.encodeIfPresent(model, forKey: .model)
        case let .setMode(task, mode):
            try container.encode("setMode", forKey: .type)
            try container.encode(task, forKey: .task)
            try container.encode(mode, forKey: .mode)
        case .nextWaiting:
            try container.encode("nextWaiting", forKey: .type)
        case .toggleSidebar:
            try container.encode("toggleSidebar", forKey: .type)
        }
    }
}
