// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Types passed between Rust and the Swift UI, as JSON. Each type is declared once here; the
//! `contract!` macro also produces its Swift `Codable` declaration, which a test writes to
//! `swift/UI/Generated/Contract.swift`.

#[cfg(test)]
use std::fmt::Write as _;

/// The Swift spelling of a contract field's type.
#[cfg(test)]
pub(crate) trait SwiftType {
    fn swift() -> String;
}

macro_rules! swift_primitive {
    ($($rust:ty => $swift:literal),* $(,)?) => {
        $(#[cfg(test)]
        impl SwiftType for $rust {
            fn swift() -> String { $swift.to_owned() }
        })*
    };
}

swift_primitive!(String => "String", bool => "Bool", u32 => "UInt32", u64 => "UInt64", i64 => "Int64", f64 => "Double");

#[cfg(test)]
impl<T: SwiftType> SwiftType for Vec<T> {
    fn swift() -> String {
        format!("[{}]", T::swift())
    }
}

#[cfg(test)]
impl<T: SwiftType> SwiftType for Option<T> {
    fn swift() -> String {
        format!("{}?", T::swift())
    }
}

/// `snake_case` or `PascalCase` to `lowerCamelCase`, as serde's `camelCase` spells it.
#[cfg(test)]
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for (index, c) in name.chars().enumerate() {
        if c == '_' {
            upper = true;
        } else if index == 0 {
            out.extend(c.to_lowercase());
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
fn swift_struct(name: &str, fields: &[(&str, String)]) -> String {
    let mut out = format!("nonisolated public struct {name}: Codable, Hashable, Sendable {{\n");
    for (field, ty) in fields {
        let _ = writeln!(out, "    public var {}: {ty}", camel(field));
    }
    let parameters: Vec<String> = fields
        .iter()
        .map(|(field, ty)| format!("{}: {ty}", camel(field)))
        .collect();
    let _ = writeln!(out, "\n    public init({}) {{", parameters.join(", "));
    for (field, _) in fields {
        let field = camel(field);
        let _ = writeln!(out, "        self.{field} = {field}");
    }
    out += "    }\n}\n";
    out
}

/// A Swift enum with associated values, coded like serde's internally tagged enum
/// (`{"type": "variantName", "field": …}`).
#[cfg(test)]
fn swift_enum(name: &str, variants: &[(&str, Vec<(&str, String)>)]) -> String {
    let mut out = format!("nonisolated public enum {name}: Codable, Hashable, Sendable {{\n");
    for (variant, fields) in variants {
        let case = camel(variant);
        if fields.is_empty() {
            let _ = writeln!(out, "    case {case}");
        } else {
            let fields: Vec<String> = fields
                .iter()
                .map(|(field, ty)| format!("{}: {ty}", camel(field)))
                .collect();
            let _ = writeln!(out, "    case {case}({})", fields.join(", "));
        }
    }
    let mut keys: Vec<String> = variants
        .iter()
        .flat_map(|(_, fields)| fields.iter().map(|(field, _)| camel(field)))
        .collect();
    keys.sort();
    keys.dedup();
    keys.insert(0, "type".to_owned());
    let _ = writeln!(
        out,
        "\n    private enum CodingKeys: String, CodingKey {{\n        case {}\n    }}",
        keys.join(", ")
    );

    out += "\n    public init(from decoder: any Decoder) throws {\n";
    out += "        let container = try decoder.container(keyedBy: CodingKeys.self)\n";
    out += "        switch try container.decode(String.self, forKey: .type) {\n";
    for (variant, fields) in variants {
        let case = camel(variant);
        let _ = writeln!(out, "        case \"{case}\":");
        if fields.is_empty() {
            let _ = writeln!(out, "            self = .{case}");
        } else {
            let values: Vec<String> = fields
                .iter()
                .map(|(field, ty)| {
                    let key = camel(field);
                    match ty.strip_suffix('?') {
                        Some(inner) => format!(
                            "{key}: try container.decodeIfPresent({inner}.self, forKey: .{key})"
                        ),
                        None => format!("{key}: try container.decode({ty}.self, forKey: .{key})"),
                    }
                })
                .collect();
            let _ = writeln!(out, "            self = .{case}({})", values.join(", "));
        }
    }
    out += "        case let other:\n";
    out += "            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: \"unknown \\(other)\")\n";
    out += "        }\n    }\n";

    out += "\n    public func encode(to encoder: any Encoder) throws {\n";
    out += "        var container = encoder.container(keyedBy: CodingKeys.self)\n";
    out += "        switch self {\n";
    for (variant, fields) in variants {
        let case = camel(variant);
        if fields.is_empty() {
            let _ = writeln!(out, "        case .{case}:");
        } else {
            let bindings: Vec<String> = fields.iter().map(|(field, _)| camel(field)).collect();
            let _ = writeln!(out, "        case let .{case}({}):", bindings.join(", "));
        }
        let _ = writeln!(
            out,
            "            try container.encode(\"{case}\", forKey: .type)"
        );
        for (field, ty) in fields {
            let key = camel(field);
            let method = if ty.ends_with('?') {
                "encodeIfPresent"
            } else {
                "encode"
            };
            let _ = writeln!(
                out,
                "            try container.{method}({key}, forKey: .{key})"
            );
        }
    }
    out += "        }\n    }\n}\n";
    out
}

macro_rules! contract {
    (
        structs { $( $(#[$smeta:meta])* struct $name:ident { $( $(#[$fmeta:meta])* $field:ident : $ty:ty ),* $(,)? } )* }
        enums { $( $(#[$emeta:meta])* enum $ename:ident { $( $(#[$vmeta:meta])* $variant:ident $( { $( $vfield:ident : $vty:ty ),* $(,)? } )? ),* $(,)? } )* }
    ) => {
        $(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            $(#[$smeta])*
            pub(crate) struct $name { $( $(#[$fmeta])* pub(crate) $field: $ty, )* }

            #[cfg(test)]
            impl SwiftType for $name {
                fn swift() -> String { stringify!($name).to_owned() }
            }
        )*
        $(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
            $(#[$emeta])*
            pub(crate) enum $ename { $( $(#[$vmeta])* $variant $( { $( $vfield: $vty ),* } )?, )* }

            #[cfg(test)]
            impl SwiftType for $ename {
                fn swift() -> String { stringify!($ename).to_owned() }
            }
        )*

        /// The Swift declarations of every contract type.
        #[cfg(test)]
        pub(crate) fn swift_source() -> String {
            let mut out = String::from(concat!(
                "// This Source Code Form is subject to the terms of the Mozilla Public\n",
                "// License, v. 2.0. If a copy of the MPL was not distributed with this\n",
                "// file, You can obtain one at https://mozilla.org/MPL/2.0/.\n\n",
                "// Generated from src/swift_ui/contract.rs by `cargo test`; do not edit.\n\n",
                "import Foundation\n",
            ));
            $(
                out += "\n";
                out += &swift_struct(stringify!($name), &[ $( (stringify!($field), <$ty as SwiftType>::swift()) ),* ]);
            )*
            $(
                out += "\n";
                out += &swift_enum(stringify!($ename), &[ $( (stringify!($variant), vec![ $( $( (stringify!($vfield), <$vty as SwiftType>::swift()) ),* )? ]) ),* ]);
            )*
            out
        }
    };
}

contract! {
    structs {
    /// `symbol` is an SF Symbol.
    struct BotItem {
        id: String,
        name: String,
        instructions: String,
        symbol: String,
        tint: BotTint,
    }

    struct TaskItem {
        id: String,
        /// Empty until the first message.
        title: String,
        status: TaskStatus,
        /// What the agent asks to do, while it waits.
        waiting_for: Option<String>,
        branch: Option<String>,
        /// Seconds since 1970.
        updated_at: f64,
        agent: String,
        bot: Option<BotItem>,
    }

    struct ProjectItem {
        id: String,
        name: String,
        monogram: String,
        /// Abbreviated with a tilde.
        path: String,
        expanded: bool,
        tasks: Vec<TaskItem>,
    }

    struct SidebarSnapshot {
        bots: Vec<BotItem>,
        projects: Vec<ProjectItem>,
        selected: Option<String>,
    }

    struct ModelItem {
        id: String,
        name: String,
    }

    struct TaskHeader {
        id: String,
        title: String,
        project: String,
        monogram: String,
        path: String,
        branch: Option<String>,
        agent: String,
        bot: Option<BotItem>,
        mode: AgentMode,
        /// `None` is the agent's default.
        model: Option<String>,
        models: Vec<ModelItem>,
    }

    struct WorkEntry {
        id: String,
        kind: WorkKind,
        name: String,
        detail: String,
        status: WorkStatus,
    }

    struct ApprovalItem {
        id: String,
        tool: String,
        kind: WorkKind,
        reason: Option<String>,
        /// All of what is approved.
        text: String,
        /// What "for this session" allows; empty when that is not offered.
        session_scope: Vec<String>,
    }

    /// The chat of the selected task. The first `keep` rows are those the screen already has for
    /// this task; `rows` follow them.
    struct ChatSnapshot {
        has_projects: bool,
        task: Option<TaskHeader>,
        keep: u32,
        rows: Vec<ChatRow>,
        approvals: Vec<ApprovalItem>,
        /// Seconds since 1970, while the agent works.
        working_since: Option<f64>,
        /// Other tasks that need the user.
        others_waiting: u32,
        sidebar_shown: bool,
    }
    }
    enums {
    enum BotTint { Green, Orange, Yellow, Blue, Purple }

    enum TaskStatus { NeedsApproval, Working, Failed, Done, Idle }

    enum AgentMode { Ask, AcceptEdits, Auto, Full }

    enum WorkKind { Command, Edit, Read, Search, Other }

    enum WorkStatus { Running, Done, Failed }

    enum ChatRow {
        User { id: u32, text: String },
        Assistant { id: u32, text: String, streaming: bool },
        Work { id: u32, summary: String, entries: Vec<WorkEntry> },
        Interrupted { id: u32 },
        Failed { id: u32, text: String },
        TurnEnd { id: u32, seconds: u32 },
    }

    enum Decision { Allow, AllowForSession, Deny }

    /// What a screen asks Rust to do. It names what it acts on, which may be gone by then.
    enum Action {
        AddProject,
        RemoveProject { project: String },
        RevealProject { project: String },
        SetExpanded { project: String, on: bool },
        SelectTask { task: String },
        /// In the current project without `project`.
        NewTask { project: Option<String>, bot: Option<String> },
        DeleteTask { task: String },
        /// A new bot without `id`.
        SaveBot { id: Option<String>, name: String, instructions: String, symbol: String, tint: BotTint },
        DeleteBot { bot: String },
        /// While an approval waits, denies it with the text.
        Send { task: String, text: String },
        Stop { task: String },
        Decide { task: String, approval: String, decision: Decision },
        SetModel { task: String, model: Option<String> },
        SetMode { task: String, mode: AgentMode },
        NextWaiting,
        ToggleSidebar,
    }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_matches_serde() {
        assert_eq!(camel("updated_at"), "updatedAt");
        assert_eq!(camel("AddProject"), "addProject");
        assert_eq!(camel("on"), "on");
    }

    #[test]
    fn actions_are_tagged_like_the_swift_coder() {
        let action = Action::NewTask {
            project: None,
            bot: Some("b".into()),
        };
        let json = serde_json::to_string(&action).unwrap();
        assert_eq!(json, r#"{"type":"newTask","project":null,"bot":"b"}"#);
        let parsed: Action = serde_json::from_str(r#"{"type":"newTask","bot":"b"}"#).unwrap();
        assert_eq!(parsed, action, "Swift leaves out what is nil");
    }

    /// Writes the Swift declarations; the next build compiles them.
    #[test]
    fn export_swift_contract() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("swift/UI/Generated/Contract.swift");
        let source = swift_source();
        if std::fs::read_to_string(&path).ok().as_deref() != Some(source.as_str()) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, source).unwrap();
        }
    }
}
