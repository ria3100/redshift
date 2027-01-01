// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The messages here were written by hand after the types of Codex 0.180.0, not recorded from it:
//! `codex-rs/app-server-protocol/schema/json/codex_app_server_protocol.schemas.json` of the tag
//! `rust-v0.180.0`. The name of the type is beside each.

use std::path::{Path, PathBuf};
use std::time::Duration;

use redshift_core::delegation::{Delegation, UNAVAILABLE};
use redshift_core::detail::{Detail, Excerpt};
use redshift_core::spent::Tokens;
use redshift_core::timeline::{NoWorkers, ToolKind};

use super::*;
use crate::health::tests::program;
use crate::{
    Answer, Answered, Approval, BotLaunch, Connection, Context, Effort, Image, Last, Onward,
    Output, Reply, Role, Scope, TurnEnd,
};

fn host() -> Host {
    Host {
        folder: "/w".into(),
        executable: "/app/redshift".into(),
        protocol: 1,
        socket: "/run/tools".into(),
        token: "secret".into(),
        gate: "/run/gate/edits".into(),
        gate_files: "/run/gate/hooks".into(),
        resolve: |path: &Path| (path != Path::new("/w/odd")).then(|| PathBuf::from(path)),
    }
}

fn launch(mode: Mode) -> Launch {
    Launch {
        conversation: None,
        resume: false,
        cut: None,
        mode,
        model: Some("gpt-6.1-sol".into()),
        effort: Some("low".into()),
        bot: None,
        role: Role::Session(Delegation::Off),
    }
}

fn sent(output: &Output) -> Vec<Value> {
    let parse = |line: &String| serde_json::from_str(line).unwrap();
    output.send.iter().map(parse).collect()
}

fn hear(talk: &mut Talk, message: &Value) -> Output {
    talk.handle(&message.to_string())
}

/// `InitializeResponse`
fn hello(version: &str) -> Value {
    json!({
        "userAgent": format!("redshift/{version} (Mac OS 26.1.0; arm64) redshift (redshift; 0.1.0)"),
        "codexHome": "/home/.codex", "platformFamily": "unix", "platformOs": "macos",
    })
}

/// `GetAccountResponse`
fn account(account: &Value) -> Value {
    json!({ "account": account, "requiresOpenaiAuth": true })
}

fn plus() -> Value {
    account(&json!({ "type": "chatgpt", "email": "someone@example.com", "planType": "plus" }))
}

/// `ThreadStartResponse`, `ThreadResumeResponse` and `ThreadForkResponse`, as far as they are read.
fn thread(params: &Value) -> Value {
    json!({
        "thread": { "id": "t" }, "model": "gpt-6.1-sol", "modelProvider": "openai", "cwd": "/w",
        "approvalPolicy": params["approvalPolicy"],
        "approvalsReviewer": params["approvalsReviewer"],
        "sandbox": { "type": match params["sandbox"].as_str() {
            Some("danger-full-access") => "dangerFullAccess",
            _ => "readOnly",
        } },
    })
}

/// Answers each step until the conversation is open. Returns what was sent and heard on the way.
fn open(talk: &mut Talk) -> (Vec<Value>, Vec<Event>) {
    let mut all = sent(&talk.start());
    let mut events = Vec::new();
    let mut next = 0;
    while let Some(request) = all.get(next).cloned() {
        next += 1;
        let result = match request["method"].as_str().unwrap() {
            "initialize" => hello("0.180.0"),
            "account/read" => plus(),
            "hooks/list" => listed(&[own_hook()]),
            "config/read" => json!({ "config": { "developer_instructions": "Be brief.\n" } }),
            "thread/start" | "thread/resume" | "thread/fork" => thread(&request["params"]),
            _ => continue,
        };
        let output = hear(talk, &json!({ "id": request["id"], "result": result }));
        all.extend(sent(&output));
        events.extend(output.events);
    }
    (all, events)
}

fn opened(mode: Mode) -> Talk {
    let mut talk = Talk::new(&launch(mode), &host());
    open(&mut talk);
    talk
}

/// `TurnStartedNotification`
fn begun(turn: &str) -> Value {
    json!({ "method": "turn/started", "params": {
        "threadId": "t", "turn": { "id": turn, "items": [], "status": "inProgress" },
    } })
}

/// `TurnCompletedNotification`
fn over(turn: &str, status: &str, error: &Value) -> Value {
    json!({ "method": "turn/completed", "params": {
        "threadId": "t", "turn": { "id": turn, "items": [], "status": status, "error": error },
    } })
}

/// A conversation with a turn that runs.
fn working(mode: Mode) -> Talk {
    let mut talk = opened(mode);
    let output = talk.prompt(None, "Go", &[]);
    assert_eq!(sent(&output)[0]["method"], "turn/start");
    hear(&mut talk, &begun("u1"));
    talk
}

/// `ItemStartedNotification` and `ItemCompletedNotification`
fn item(when: &str, thread: &str, item: &Value) -> Value {
    json!({ "method": format!("item/{when}"), "params": {
        "threadId": thread, "turnId": "u1", "item": item, "startedAtMs": 1, "completedAtMs": 2,
    } })
}

fn ask(method: &str, params: &Value) -> Value {
    let mut all = json!({ "threadId": "t", "turnId": "u1", "itemId": "i", "startedAtMs": 1 });
    for (key, value) in params.as_object().unwrap() {
        all[key] = value.clone();
    }
    json!({ "id": 70, "method": method, "params": all })
}

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";
const PERMISSIONS: &str = "item/permissions/requestApproval";
const QUESTIONS: &str = "item/tool/requestUserInput";
const SERVER: &str = "mcpServer/elicitation/request";

/// `CommandExecutionRequestApprovalParams`
fn command() -> Value {
    ask(
        COMMAND,
        &json!({
            "command": "/bin/zsh -lc 'git commit'", "cwd": "/w", "reason": "It writes to .git",
            "kind": "command",
        }),
    )
}

fn approval(output: &Output) -> &Approval {
    match &*output.events {
        [Event::ApprovalRequested(approval)] => approval,
        other => panic!("{other:?}"),
    }
}

fn result(output: &Output) -> Value {
    let all = sent(output);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["id"], 70);
    all[0]["result"].clone()
}

fn decision(output: &Output) -> Value {
    result(output)["decision"].clone()
}

fn ended(how: TurnEnd, last: Option<&str>) -> Vec<Event> {
    let last = last.map_or(Last::AsBefore, |turn| Last::At(turn.to_owned()));
    vec![Event::Spent(None), Event::TurnEnded { how, last }]
}

#[test]
fn each_mode_has_its_rules() {
    let full = json!({ "granular": {
        "mcp_elicitations": true, "request_permissions": false, "rules": false,
        "sandbox_approval": false, "skill_approval": false,
    } });
    // What asks less in one of these lets Codex do more without the user.
    for (mode, approval, reviewer, sandbox) in [
        (Mode::Ask, json!("untrusted"), "user", "readOnly"),
        (
            Mode::AcceptEdits,
            json!("on-request"),
            "user",
            "workspaceWrite",
        ),
        (
            Mode::Auto,
            json!("on-request"),
            "auto_review",
            "workspaceWrite",
        ),
        (Mode::Full, full, "user", "dangerFullAccess"),
    ] {
        let mut talk = Talk::new(&launch(mode), &host());
        talk.prompt(None, "Go", &[]);
        let (all, _) = open(&mut talk);
        let params = |method: &str| {
            let request = all.iter().find(|request| request["method"] == method);
            request.unwrap()["params"].clone()
        };
        let start = params("thread/start");
        assert_eq!(start["sandbox"], "read-only", "{mode:?}");
        let turn = params("turn/start");
        assert_eq!(
            turn["sandboxPolicy"],
            json!({ "type": sandbox }),
            "{mode:?}"
        );
        for params in [start, turn] {
            assert_eq!(params["approvalPolicy"], approval, "{mode:?}");
            assert_eq!(params["approvalsReviewer"], reviewer, "{mode:?}");
        }
    }
}

#[test]
fn a_conversation_that_is_not_new_opens_with_the_sandbox_of_its_mode() {
    for mode in Mode::ALL {
        let resumed = Launch {
            conversation: Some("t".into()),
            resume: true,
            ..launch(mode)
        };
        let copied = Launch {
            cut: Some(cut()),
            ..launch(mode)
        };
        let expected = if mode == Mode::Full {
            "danger-full-access"
        } else {
            "read-only"
        };
        for (launch, opens) in [(resumed, "thread/resume"), (copied, "thread/fork")] {
            let (all, _) = open(&mut Talk::new(&launch, &host()));
            let params = method(&all, opens).unwrap();
            assert_eq!(params["sandbox"], expected, "{opens}: {mode:?}");
        }
    }
}

#[test]
fn a_changed_mode_holds_from_the_next_turn_on() {
    let mut talk = working(Mode::Full);
    assert_eq!(talk.set_mode(Mode::Ask), Some(Output::default()));
    hear(&mut talk, &over("u1", "completed", &Value::Null));
    let turn = sent(&talk.prompt(None, "Go", &[])).remove(0);
    assert_eq!(turn["params"]["approvalPolicy"], "untrusted");
    assert_eq!(turn["params"]["sandboxPolicy"]["type"], "readOnly");
}

#[test]
fn the_mode_can_change_while_the_conversation_opens() {
    let mut talk = Talk::new(&launch(Mode::Full), &host());
    talk.start();
    hear(&mut talk, &json!({ "id": 1, "result": hello("0.180.0") }));
    let request = sent(&hear(&mut talk, &json!({ "id": 2, "result": plus() }))).remove(0);
    talk.set_mode(Mode::Ask);
    talk.prompt(None, "Go", &[]);
    let result = thread(&request["params"]);
    let output = hear(&mut talk, &json!({ "id": 3, "result": result }));
    let turn = sent(&output).remove(0);
    assert_eq!(turn["params"]["approvalPolicy"], "untrusted");
    assert_eq!(turn["params"]["sandboxPolicy"]["type"], "readOnly");
}

#[test]
fn a_conversation_opened_with_looser_rules_is_not_used() {
    let refused = |mode: Mode, key: &str, value: &Value| {
        let mut talk = Talk::new(&launch(mode), &host());
        talk.start();
        hear(&mut talk, &json!({ "id": 1, "result": hello("0.180.0") }));
        let request = sent(&hear(&mut talk, &json!({ "id": 2, "result": plus() }))).remove(0);
        let mut result = thread(&request["params"]);
        result[key] = value.clone();
        let output = hear(&mut talk, &json!({ "id": 3, "result": result }));
        matches!(&*output.events, [Event::Broken(Trouble::Refused(_))])
    };
    assert!(refused(Mode::Ask, "approvalPolicy", &json!("on-request")));
    assert!(refused(Mode::Ask, "approvalPolicy", &Value::Null));
    assert!(refused(Mode::Auto, "approvalPolicy", &json!("never")));
    assert!(refused(
        Mode::Ask,
        "approvalsReviewer",
        &json!("auto_review")
    ));
    assert!(refused(
        Mode::Ask,
        "sandbox",
        &json!({ "type": "workspaceWrite" })
    ));
    assert!(refused(Mode::Auto, "sandbox", &json!({ "type": "later" })));
    assert!(
        !refused(Mode::Auto, "approvalsReviewer", &json!("user")),
        "stricter"
    );
    assert!(!refused(Mode::Auto, "approvalPolicy", &json!("untrusted")));
}

#[test]
fn a_new_conversation_is_known_once_it_is_recorded() {
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    let picture = Image {
        kind: "image/png",
        data: "AAAA".into(),
    };
    talk.prompt(Some("Notes"), "Look", &[picture]);
    let (all, events) = open(&mut talk);
    let methods: Vec<_> = all
        .iter()
        .map(|one| one["method"].as_str().unwrap())
        .collect();
    let expected = [
        "initialize",
        "initialized",
        "account/read",
        "thread/start",
        "turn/start",
    ];
    assert_eq!(methods, expected);
    assert_eq!(all[1].get("id"), None, "it is a notification");
    assert_eq!(all[3]["params"]["cwd"], "/w");
    // `TurnStartParams` and `UserInput`
    let turn = &all[4]["params"];
    assert_eq!(
        (&turn["threadId"], &turn["effort"]),
        (&json!("t"), &json!("low"))
    );
    assert_eq!(turn["model"], "gpt-6.1-sol");
    let input = json!([
        { "type": "text", "text": "Notes" },
        { "type": "image", "url": "data:image/png;base64,AAAA" },
        { "type": "text", "text": "Look" },
    ]);
    assert_eq!(turn["input"], input);
    assert_eq!(events, [Event::Using("gpt-6.1-sol".into())]);
    let ready = Event::Ready {
        conversation: Some("t".into()),
    };
    assert_eq!(
        hear(&mut talk, &begun("u1")).events,
        [ready, Event::TurnStarted]
    );
    let answer = json!({ "id": all[4]["id"], "result": { "turn": { "id": "u1" } } });
    assert_eq!(hear(&mut talk, &answer), Output::default(), "told already");
}

#[test]
fn a_conversation_goes_on_after_a_restart() {
    let resumed = Launch {
        conversation: Some("t".into()),
        resume: true,
        ..launch(Mode::Auto)
    };
    let mut talk = Talk::new(&resumed, &host());
    let (all, events) = open(&mut talk);
    // `ThreadResumeParams`
    let request = all.last().unwrap();
    assert_eq!(request["method"], "thread/resume");
    assert_eq!(request["params"]["threadId"], "t");
    assert_eq!(request["params"]["excludeTurns"], true);
    assert!(matches!(&events[0], Event::Ready { conversation: Some(id) } if id == "t"));

    let fails = |message: &str| {
        let mut talk = Talk::new(&resumed, &host());
        talk.start();
        hear(&mut talk, &json!({ "id": 1, "result": hello("0.180.0") }));
        hear(&mut talk, &json!({ "id": 2, "result": plus() }));
        let error = json!({ "code": -32600, "message": message });
        hear(&mut talk, &json!({ "id": 3, "error": error })).events
    };
    let gone = fails("no rollout found for thread id t");
    assert_eq!(gone, [Event::Broken(Trouble::NoConversation)]);
    let other = fails("disk full");
    assert_eq!(other, [Event::Broken(Trouble::Refused("disk full".into()))]);
}

fn cut() -> Cut {
    Cut {
        conversation: "old".into(),
        at: "u7".into(),
    }
}

/// The settings of a conversation that hold nothing but the server of the app's tools, and that
/// Codex says why it ended a turn.
fn only_server(talk: &Talk, params: &Value) -> Value {
    let server = format!("mcp_servers.{}", talk.server().unwrap().name);
    let its = &params["config"][&server];
    assert!(its.is_object());
    json!({ server: its, "auto_review.circuit_break_action": "strict" })
}

#[test]
fn a_conversation_that_starts_over_is_a_copy_up_to_a_turn() {
    let again = Launch {
        cut: Some(cut()),
        ..launch(Mode::Auto)
    };
    let mut talk = Talk::new(&again, &host());
    let (all, events) = open(&mut talk);
    // `ThreadForkParams`
    let request = all.last().unwrap();
    assert_eq!(request["method"], "thread/fork");
    let expected = json!({
        "threadId": "old", "lastTurnId": "u7", "excludeTurns": true, "cwd": "/w",
        "model": "gpt-6.1-sol", "approvalPolicy": "on-request",
        "approvalsReviewer": "auto_review", "sandbox": "read-only",
        "config": only_server(&talk, &request["params"]),
    });
    assert_eq!(request["params"], expected);
    assert_eq!(events, [Event::Using("gpt-6.1-sol".into())]);
    let first = &sent(&talk.prompt(None, "Go", &[]))[0];
    assert_eq!(first["method"], "turn/start");
    assert_eq!(first["params"]["threadId"], "t");
    let ready = Event::Ready {
        conversation: Some("t".into()),
    };
    let begins = hear(&mut talk, &begun("u8")).events;
    assert_eq!(begins, [ready, Event::TurnStarted]);

    // Once it is known the copy itself goes on.
    let resumed = Launch {
        conversation: Some("t".into()),
        resume: true,
        ..again
    };
    let (all, _) = open(&mut Talk::new(&resumed, &host()));
    assert_eq!(all.last().unwrap()["method"], "thread/resume");
}

#[test]
fn a_cut_is_tried_first_and_leaves_nothing() {
    let tried = |answers: &[Value]| {
        let mut talk = Codex.trial(&cut(), &host()).unwrap().connection;
        let mut all = talk.start();
        for (id, answer) in (1..).zip(answers) {
            let mut answer = answer.clone();
            answer["id"] = json!(id);
            let output = talk.handle(&answer.to_string());
            all.events.extend(output.events);
            all.send.extend(output.send);
        }
        let waits = talk.awaits().is_some();
        (Codex.can_cut(&all.events), sent(&all), waits)
    };
    let greeting = json!({ "result": hello("0.180.0") });
    let known = json!({ "result": plus() });
    let copied = json!({ "result": { "thread": { "id": "t", "ephemeral": true } } });
    let (outcome, all, waits) = tried(&[greeting.clone(), known.clone(), copied]);
    assert_eq!(outcome, Ok(None), "the copy is made later");
    assert!(!waits, "so that the program ends");
    let request = all.last().unwrap();
    assert_eq!(request["method"], "thread/fork", "and no turn begins");
    let params = &request["params"];
    assert_eq!(
        (
            &params["ephemeral"],
            &params["excludeTurns"],
            &params["sandbox"]
        ),
        (&json!(true), &json!(true), &json!("read-only"))
    );
    assert_eq!(
        (&params["threadId"], &params["lastTurnId"]),
        (&json!("old"), &json!("u7"))
    );

    let gone = json!({ "error": { "code": -32600, "message": "turn not found" } });
    let refused = Err(Trouble::Refused("turn not found".into()));
    assert_eq!(tried(&[greeting.clone(), known.clone(), gone]).0, refused);
    let (outcome, _, waits) = tried(&[greeting.clone(), known]);
    assert_eq!((outcome, waits), (Err(Trouble::NoAnswer), true));
    let signed_out = json!({ "result": account(&Value::Null) });
    let old = json!({ "result": json!({ "userAgent": "redshift/0.155.9 x" }) });
    assert!(matches!(tried(&[old]).0, Err(Trouble::TooOld { .. })));
    assert_eq!(tried(&[greeting, signed_out]).0, Err(Trouble::SignedOut));
}

#[test]
fn a_turn_that_does_not_begin_leaves_the_conversation_where_it_was() {
    let new = launch(Mode::Ask);
    let resumed = Launch {
        conversation: Some("t".into()),
        resume: true,
        ..new.clone()
    };
    let copied = Launch {
        cut: Some(cut()),
        ..new.clone()
    };
    for (launch, is_ready) in [(new, false), (resumed, true), (copied, false)] {
        let mut talk = Talk::new(&launch, &host());
        let (_, events) = open(&mut talk);
        let ready = |event: &Event| matches!(event, Event::Ready { .. });
        assert_eq!(events.iter().any(ready), is_ready);
        let request = &sent(&talk.prompt(None, "Go", &[]))[0];
        let error = json!({ "code": -32600, "message": "no" });
        let output = hear(&mut talk, &json!({ "id": request["id"], "error": error }));
        let failed = TurnEnd::Failed("no".into());
        assert_eq!(output.events, ended(failed, None));
        // The same process goes on.
        assert_eq!(
            sent(&talk.prompt(None, "Go", &[]))[0]["method"],
            "turn/start"
        );
        let begins = hear(&mut talk, &begun("u1")).events;
        assert_eq!(begins.iter().any(ready), !is_ready);
        let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
        assert_eq!(output.events, ended(TurnEnd::Done, Some("u1")));
    }
}

#[test]
fn what_keeps_it_from_starting_is_told() {
    let after_hello = |result: &Value| {
        let mut talk = Talk::new(&launch(Mode::Ask), &host());
        talk.start();
        hear(&mut talk, &json!({ "id": 1, "result": result }))
    };
    for (result, found) in [
        (hello("0.155.9"), Some("0.155.9")),
        (json!({ "userAgent": "something" }), None),
        (json!({}), None),
    ] {
        let trouble = Trouble::TooOld {
            found: found.map(str::to_owned),
            needed: OLDEST_NAME,
        };
        let output = after_hello(&result);
        assert_eq!(output.events, [Event::Broken(trouble)]);
        assert_eq!(output.send, [""; 0], "nothing more is said to it");
    }
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    talk.start();
    assert_eq!(talk.awaits().map(|(id, _)| id), Some(1));
    hear(&mut talk, &json!({ "id": 1, "result": hello("0.156.0") }));
    let output = hear(
        &mut talk,
        &json!({ "id": 2, "result": account(&Value::Null) }),
    );
    assert_eq!(output.events, [Event::Broken(Trouble::SignedOut)]);
    assert_eq!(talk.prompt(None, "Go", &[]), Output::default());

    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    talk.start();
    assert_eq!(talk.give_up(1).events, [Event::Broken(Trouble::NoAnswer)]);
    assert_eq!(talk.awaits(), None);
}

#[test]
fn text_and_tools_are_told_in_their_order() {
    let mut talk = working(Mode::Ask);
    // `AgentMessageDeltaNotification`
    let delta = |id: &str, thread: &str, text: &str| {
        json!({ "method": "item/agentMessage/delta", "params": {
            "threadId": thread, "turnId": "u1", "itemId": id, "delta": text,
        } })
    };
    let text = |text: &str| Event::Text(text.into());
    assert_eq!(hear(&mut talk, &delta("m", "t", "He")).events, [text("He")]);
    assert_eq!(hear(&mut talk, &delta("m", "other", "no")).events, []);
    // `CommandExecutionThreadItem`
    let mut run = json!({
        "type": "commandExecution", "id": "i", "command": "/bin/zsh -lc 'ls -a'", "cwd": "/w",
        "commandActions": [], "status": "inProgress",
    });
    let started = Event::ToolStarted {
        id: "i".into(),
        name: "Bash".into(),
        kind: ToolKind::Command,
        detail: "ls -a".into(),
    };
    let output = hear(&mut talk, &item("started", "t", &run));
    assert_eq!(output.events, [Event::TextEnd, started]);
    run["status"] = json!("failed");
    run["aggregatedOutput"] = json!("no\n");
    run["exitCode"] = json!(1);
    let output = hear(&mut talk, &item("completed", "t", &run));
    let [
        Event::ToolFinished {
            failed: true,
            detail: Some(Detail::Text(said)),
            ..
        },
    ] = &*output.events
    else {
        panic!("{output:?}");
    };
    assert_eq!(said.start, ["no"]);
    // `AgentMessageThreadItem`, of which nothing arrived in parts.
    let message = json!({ "type": "agentMessage", "id": "n", "text": "Done" });
    let output = hear(&mut talk, &item("completed", "t", &message));
    assert_eq!(output.events, [text("Done"), Event::TextEnd]);
    let thought = json!({ "type": "reasoning", "id": "r", "summary": ["…"] });
    assert_eq!(
        hear(&mut talk, &item("completed", "t", &thought)).events,
        []
    );
    let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
    assert_eq!(output.events, ended(TurnEnd::Done, Some("u1")));
}

#[test]
fn a_tool_is_called_what_other_agents_call_it() {
    let shown = |tool: &Value| {
        let mut talk = working(Mode::Ask);
        let mut events = hear(&mut talk, &item("started", "t", tool)).events;
        match events.pop() {
            Some(Event::ToolStarted {
                name, kind, detail, ..
            }) => Some((name, kind, detail)),
            _ => None,
        }
    };
    let call = |name: &str, kind, detail: &str| Some((name.to_owned(), kind, detail.to_owned()));
    let search = json!({ "type": "webSearch", "id": "i", "query": "q" });
    assert_eq!(shown(&search), call("WebSearch", ToolKind::Search, "q"));
    let image = json!({ "type": "imageView", "id": "i", "path": "/w/a.png" });
    assert_eq!(shown(&image), call("Read", ToolKind::Read, "/w/a.png"));
    let edit = json!({ "type": "fileChange", "id": "i", "changes": [{ "path": "/w/a" }] });
    assert_eq!(shown(&edit), call("Edit", ToolKind::Edit, "/w/a"));
    let server = json!({
        "type": "mcpToolCall", "id": "i", "server": "s", "tool": "t", "arguments": { "a": 1 },
    });
    let expected = call("mcp__s__t", ToolKind::Other, "{\"a\":1}");
    assert_eq!(shown(&server), expected);
    let mut agent = json!({ "type": "collabAgentToolCall", "id": "i", "tool": "wait" });
    assert_eq!(shown(&agent), call("Agent", ToolKind::Other, "wait"));
    agent["prompt"] = json!("Look");
    assert_eq!(shown(&agent), call("Agent", ToolKind::Other, "Look"));
    assert_eq!(shown(&json!({ "type": "later", "id": "i" })), None);
}

/// `FileChangeThreadItem`
fn change(changes: &Value) -> Value {
    json!({ "type": "fileChange", "id": "i", "changes": changes, "status": "inProgress" })
}

fn update(path: &str) -> Value {
    let diff = "@@ -3,2 +3,2 @@ fn main\n a\n-b\n+c\n";
    json!({ "path": path, "kind": { "type": "update", "move_path": null }, "diff": diff })
}

#[test]
fn a_change_of_files_is_told_as_a_patch() {
    let mut talk = working(Mode::Auto);
    let mut all = change(&json!([
        update("/w/a"),
        { "path": "/w/new", "kind": { "type": "add" }, "diff": "x\ny\n" },
        { "path": "/w/old", "kind": { "type": "delete" }, "diff": "z\n" },
    ]));
    all["status"] = json!("completed");
    let output = hear(&mut talk, &item("completed", "t", &all));
    let [
        Event::ToolStarted {
            kind: ToolKind::Edit,
            detail,
            ..
        },
        Event::ToolFinished {
            failed: false,
            detail: Some(Detail::Patch(patch)),
            ..
        },
    ] = &*output.events
    else {
        panic!("{output:?}");
    };
    assert_eq!(detail, "/w/a");
    let hunks: Vec<_> = patch
        .hunks
        .iter()
        .map(|hunk| (hunk.old, hunk.new, &*hunk.lines))
        .collect();
    let lines = |all: &[&str]| -> Vec<String> { all.iter().map(|&line| line.into()).collect() };
    assert_eq!(hunks[0], (3, 3, &*lines(&[" a", "-b", "+c"])));
    assert_eq!(hunks[1], (0, 1, &*lines(&["+x", "+y"])));
    assert_eq!(hunks[2].2, lines(&["-z"]));
    all["status"] = json!("declined");
    let output = hear(&mut talk, &item("completed", "t", &all));
    let [
        Event::ToolFinished {
            failed: true,
            detail: None,
            ..
        },
    ] = &*output.events
    else {
        panic!("{output:?}");
    };
}

#[test]
fn a_command_is_asked_about() {
    for (answer, decided) in [
        (Answer::Allow, "accept"),
        (Answer::AllowForSession, "acceptForSession"),
        (Answer::Deny, "decline"),
    ] {
        let mut talk = working(Mode::Ask);
        let output = hear(&mut talk, &command());
        let asked = approval(&output);
        assert_eq!(
            (asked.kind, &*asked.detail),
            (ToolKind::Command, "git commit")
        );
        assert_eq!(asked.text, "/bin/zsh -lc 'git commit'", "as it runs");
        assert_eq!(asked.reason.as_deref(), Some("It writes to .git"));
        assert_eq!(asked.session_scope, [Scope::SameCommand]);
        assert_eq!(decision(&talk.answer("70", &answer)), decided);
        assert_eq!(talk.answer("70", &answer), Output::default(), "only once");
    }
}

#[test]
fn what_else_a_command_would_get_is_shown() {
    let asked = |params: &Value| {
        let mut request = command();
        for (key, value) in params.as_object().unwrap() {
            request["params"][key] = value.clone();
        }
        approval(&hear(&mut working(Mode::Ask), &request)).clone()
    };
    let more = asked(&json!({
        "cwd": "/elsewhere",
        "additionalPermissions": { "network": { "enabled": true } },
        "later": "something",
    }));
    assert_eq!(
        more.text,
        "/bin/zsh -lc 'git commit'\n\ncwd: \"/elsewhere\"\n\
         additionalPermissions: {\"network\":{\"enabled\":true}}\nlater: \"something\""
    );
    assert_eq!(more.session_scope, []);
    // `NetworkApprovalContext`
    let network = asked(&json!({
        "networkApprovalContext": { "host": "example.com", "protocol": "https" },
    }));
    assert_eq!(
        (network.kind, &*network.detail),
        (ToolKind::Other, "https://example.com")
    );
    assert!(network.text.starts_with("https://example.com\n\n/bin/zsh"));
    assert_eq!(network.session_scope, []);
    let input = asked(&json!({ "kind": "writeStdin" }));
    assert!(input.text.ends_with("\n\nkind: writeStdin"));
    assert_eq!(input.session_scope, []);
    let once = asked(&json!({ "availableDecisions": ["accept", "decline"] }));
    assert_eq!(once.session_scope, []);
}

#[test]
fn a_request_that_cannot_be_shown_for_what_it_is_is_refused() {
    let refused = |request: &Value| {
        let output = hear(&mut working(Mode::Ask), request);
        assert_eq!(output.events, [], "{request}");
        sent(&output).remove(0)
    };
    for params in [
        json!({ "command": "ls", "kind": "later" }),
        json!({ "command": "ls", "kind": 1 }),
        json!({ "command": "ls", "availableDecisions": ["cancel"] }),
        json!({ "command": null }),
        json!({ "command": "ls", "networkApprovalContext": { "host": "example.com" } }),
    ] {
        assert_eq!(
            refused(&ask(COMMAND, &params))["result"]["decision"],
            "decline"
        );
    }
    assert_eq!(
        refused(&ask(FILES, &json!({})))["result"]["decision"],
        "decline",
        "not told which"
    );
    for permissions in [json!({}), Value::Null, json!("all")] {
        let reply = refused(&ask(PERMISSIONS, &json!({ "permissions": permissions })));
        assert_eq!(
            reply["result"],
            json!({ "permissions": {}, "scope": "turn" })
        );
    }
    let form = |schema: &Value| {
        ask(
            SERVER,
            &json!({
                "serverName": "s", "mode": "form", "message": "Name?", "requestedSchema": schema,
            }),
        )
    };
    let strange = json!({ "type": "object", "properties": { "a": { "type": "later" } } });
    for request in [
        form(&strange),
        form(&Value::Null),
        ask(
            SERVER,
            &json!({ "serverName": "s", "mode": "url", "message": "Go", "url": "https://a" }),
        ),
        ask(
            SERVER,
            &json!({ "serverName": "s", "mode": "later", "message": "Go" }),
        ),
    ] {
        assert_eq!(refused(&request)["result"]["action"], "decline");
    }
    for method in [
        "item/tool/call",
        "execCommandApproval",
        "later/requestApproval",
    ] {
        assert_eq!(
            refused(&ask(method, &json!({})))["error"]["code"],
            -32601,
            "{method}"
        );
    }
}

#[test]
fn an_edit_is_asked_about_with_all_that_it_changes() {
    let mut talk = working(Mode::Ask);
    let moved = json!({
        "path": "/w/b", "kind": { "type": "update", "move_path": "/out/b" }, "diff": "@@ -1 +1 @@\n-a\n+b\n",
    });
    hear(
        &mut talk,
        &item("started", "t", &change(&json!([update("/w/a"), moved]))),
    );
    let output = hear(&mut talk, &ask(FILES, &json!({ "reason": null })));
    let asked = approval(&output);
    assert_eq!((asked.kind, &*asked.detail), (ToolKind::Edit, "/w/a"));
    assert_eq!(
        asked.text,
        "/w/a\n\n@@ -3,2 +3,2 @@ fn main\n a\n-b\n+c\n\n/w/b\n-> /out/b\n\n@@ -1 +1 @@\n-a\n+b"
    );
    assert_eq!(asked.session_scope, [], "one goes out of the folder");
    assert_eq!(decision(&talk.answer("70", &Answer::Deny)), "decline");
    // `FileChangePatchUpdatedNotification`
    let updated = json!({ "method": "item/fileChange/patchUpdated", "params": {
        "threadId": "t", "turnId": "u1", "itemId": "i", "changes": [update("/w/other")],
    } });
    hear(&mut talk, &updated);
    let output = hear(&mut talk, &ask(FILES, &json!({})));
    assert_eq!(approval(&output).detail, "/w/other");
}

#[test]
fn edits_in_the_folder_can_be_allowed_for_the_session() {
    let mut talk = working(Mode::Ask);
    let mut asks = |path: &str, params: &Value, answer: Option<&Answer>| {
        hear(
            &mut talk,
            &item("started", "t", &change(&json!([update(path)]))),
        );
        let output = hear(&mut talk, &ask(FILES, params));
        let asked = output.events.len() == 1;
        let output = answer.map_or(output, |answer| talk.answer("70", answer));
        (
            asked,
            sent(&output)
                .first()
                .map(|reply| reply["result"]["decision"].clone()),
        )
    };
    let accepted = Some(json!("accept"));
    let first = asks("/w/a", &json!({}), Some(&Answer::AllowForSession));
    assert_eq!(
        first,
        (true, accepted.clone()),
        "Codex would take more for the same"
    );
    assert_eq!(asks("/w/b", &json!({}), None), (false, accepted));
    for path in [
        "/w/.git/hooks/a",
        "/w/.codex/config.toml",
        "/w/odd",
        "/out/a",
        "relative",
    ] {
        let asked = asks(path, &json!({}), None).0;
        assert_eq!(asked, path != "relative", "{path}");
    }
    assert!(
        asks("/w/a", &json!({ "grantRoot": "/w" }), None).0,
        "it asks for more"
    );
}

#[test]
fn a_subagent_can_ask_too() {
    let mut talk = working(Mode::Ask);
    let output = hear(
        &mut talk,
        &item("started", "child", &change(&json!([update("/w/a")]))),
    );
    assert_eq!(
        output.events,
        [],
        "what it does is not of this conversation"
    );
    let output = hear(&mut talk, &ask(FILES, &json!({ "threadId": "child" })));
    assert_eq!(approval(&output).detail, "/w/a");
}

#[test]
fn permissions_are_given_for_the_turn_only() {
    let mut talk = working(Mode::Ask);
    // `PermissionsRequestApprovalParams`
    let wanted = json!({ "network": { "enabled": true } });
    let request = ask(PERMISSIONS, &json!({ "permissions": wanted, "cwd": "/w" }));
    let output = hear(&mut talk, &request);
    assert!(approval(&output).text.contains("\"enabled\": true"));
    assert_eq!(approval(&output).session_scope, []);
    let given = result(&talk.answer("70", &Answer::Allow));
    assert_eq!(given, json!({ "permissions": wanted, "scope": "turn" }));
    hear(&mut talk, &request);
    let given = result(&talk.answer("70", &Answer::Deny));
    assert_eq!(given, json!({ "permissions": {}, "scope": "turn" }));
}

#[test]
fn questions_are_answered_by_their_ids() {
    // `ToolRequestUserInputParams`
    let question = |id: &str, secret: bool| {
        json!({
            "id": id, "header": "Colour", "question": "Which?", "isOther": true, "isSecret": secret,
            "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "" }],
        })
    };
    let request = |questions: &Value| {
        ask(
            QUESTIONS,
            &json!({ "isBlocking": true, "questions": questions }),
        )
    };
    let mut talk = working(Mode::Ask);
    let both = request(&json!([question("a", false), question("b", false)]));
    let output = hear(&mut talk, &both);
    let [Event::Asked(inquiry)] = &*output.events else {
        panic!("{output:?}");
    };
    assert_eq!(inquiry.questions[0].choices[0].detail, "Warm");
    assert_eq!(
        talk.answer("70", &Answer::Allow),
        Output::default(),
        "that is no answer to it"
    );
    let replies = [
        Reply {
            taken: vec![1],
            own: String::new(),
        },
        Reply {
            taken: Vec::new(),
            own: "Green".into(),
        },
    ];
    let answers = result(&talk.answer_questions("70", Some(&replies)));
    let expected =
        json!({ "answers": { "a": { "answers": ["Blue"] }, "b": { "answers": ["Green"] } } });
    assert_eq!(answers, expected);
    hear(&mut talk, &both);
    assert_eq!(
        result(&talk.answer_questions("70", None)),
        json!({ "answers": {} })
    );
    let secret = request(&json!([question("a", false), question("b", true)]));
    let output = hear(&mut talk, &secret);
    assert_eq!(output.events, [], "it would be shown and kept");
    assert_eq!(result(&output), json!({ "answers": {} }));
}

#[test]
fn a_server_can_ask_for_consent_or_with_a_form() {
    // `McpServerElicitationRequestParams`
    let asks = |properties: &Value| {
        ask(
            SERVER,
            &json!({
                "serverName": "tracker", "mode": "form", "message": "Allow it to close the issue?",
                "requestedSchema": { "type": "object", "properties": properties },
                "_meta": { "tool_params": { "issue": 7 } },
            }),
        )
    };
    let mut talk = working(Mode::Auto);
    let output = hear(&mut talk, &asks(&json!({})));
    let asked = approval(&output);
    assert_eq!(
        (&*asked.tool, &*asked.detail),
        ("tracker", "Allow it to close the issue?")
    );
    assert!(asked.text.contains("\"issue\": 7"));
    let reply = result(&talk.answer("70", &Answer::Allow));
    assert_eq!(reply, json!({ "action": "accept", "content": {} }));
    hear(&mut talk, &asks(&json!({})));
    assert_eq!(
        result(&talk.answer("70", &Answer::Deny)),
        json!({ "action": "decline" })
    );

    let form = asks(&json!({ "name": { "type": "string", "title": "Name" } }));
    assert!(matches!(&*hear(&mut talk, &form).events, [Event::Asked(_)]));
    let reply = Reply {
        taken: Vec::new(),
        own: "Ada".into(),
    };
    let reply = result(&talk.answer_questions("70", Some(&[reply])));
    assert_eq!(
        reply,
        json!({ "action": "accept", "content": { "name": "Ada" } })
    );

    let mut free = working(Mode::Full);
    assert_eq!(
        result(&hear(&mut free, &asks(&json!({}))))["action"],
        "accept"
    );
    assert!(
        matches!(&*hear(&mut free, &form).events, [Event::Asked(_)]),
        "nobody else knows it"
    );
}

#[test]
fn an_approval_that_codex_takes_back_is_withdrawn() {
    let mut talk = working(Mode::Ask);
    hear(&mut talk, &command());
    // `ServerRequestResolvedNotification`
    let resolved = json!({ "method": "serverRequest/resolved", "params": {
        "threadId": "t", "requestId": 70,
    } });
    let withdrawn = Event::Withdrawn { id: "70".into() };
    assert_eq!(hear(&mut talk, &resolved).events, [withdrawn]);
    assert_eq!(hear(&mut talk, &resolved).events, []);
    assert_eq!(talk.answer("70", &Answer::Allow), Output::default());
}

/// `TurnSteerParams`
fn steered(output: &Output) -> (u64, Value) {
    let request = sent(output).remove(0);
    assert_eq!(request["method"], "turn/steer");
    assert_eq!(request["params"]["expectedTurnId"], "u1");
    assert_eq!(
        request["params"].get("approvalPolicy"),
        None,
        "it takes none"
    );
    let id = request["id"].as_u64().unwrap();
    (id, request["params"]["input"][0]["text"].clone())
}

#[test]
fn a_message_goes_into_the_turn_that_runs() {
    let mut talk = opened(Mode::Ask);
    talk.prompt(None, "Go", &[]);
    let early = talk.prompt(None, "And this", &[]);
    assert_eq!(early, Output::default(), "the turn is not known yet");
    let (id, text) = steered(&hear(&mut talk, &begun("u1")));
    assert_eq!(text, "And this");
    let taken = json!({ "id": id, "result": { "turnId": "u1" } });
    assert_eq!(hear(&mut talk, &taken), Output::default());
    // What to do instead reaches Codex before the denial.
    hear(&mut talk, &command());
    assert_eq!(steered(&talk.prompt(None, "Use jj", &[])).1, "Use jj");
    assert_eq!(decision(&talk.answer("70", &Answer::Deny)), "decline");
}

#[test]
fn a_message_that_comes_too_late_for_a_turn_begins_the_next() {
    // `JSONRPCError`
    let late = |id: u64| {
        let error = json!({ "code": -32600, "message": "no active turn to steer" });
        json!({ "id": id, "error": error })
    };
    let mut talk = working(Mode::Ask);
    let (id, _) = steered(&talk.prompt(None, "More", &[]));
    let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
    assert_eq!(output.events, ended(TurnEnd::Done, Some("u1")));
    assert_eq!(talk.onward(), Onward::Turn, "it may come to that");
    let turn = sent(&hear(&mut talk, &late(id))).remove(0);
    assert_eq!(turn["method"], "turn/start");
    assert_eq!(turn["params"]["input"][0]["text"], "More");
    assert_eq!(talk.onward(), Onward::Turn);
    let output = hear(&mut talk, &begun("u2"));
    assert_eq!(output.events, [Event::TurnStarted]);

    // Such as while it sums up the conversation: said again after the turn, not again and again.
    let mut talk = working(Mode::Ask);
    let (id, _) = steered(&talk.prompt(None, "More", &[]));
    assert_eq!(hear(&mut talk, &late(id)), Output::default());
    let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
    assert_eq!(sent(&output)[0]["method"], "turn/start");

    let mut talk = working(Mode::Ask);
    let (id, _) = steered(&talk.prompt(None, "More", &[]));
    hear(&mut talk, &over("u1", "completed", &Value::Null));
    let taken = json!({ "id": id, "result": { "turnId": "u1" } });
    assert_eq!(
        hear(&mut talk, &taken).events,
        [Event::Settled],
        "the turn had it"
    );
    assert_eq!(talk.onward(), Onward::Nothing);
}

#[test]
fn the_user_can_stop_a_turn() {
    let mut talk = working(Mode::Ask);
    hear(&mut talk, &command());
    let (steer, _) = steered(&talk.prompt(None, "More", &[]));
    let all = sent(&talk.interrupt());
    assert_eq!(all[0]["result"]["decision"], "cancel");
    // `TurnInterruptParams`
    assert_eq!(all[1]["method"], "turn/interrupt");
    assert_eq!(all[1]["params"], json!({ "threadId": "t", "turnId": "u1" }));
    assert_eq!(
        decision(&hear(&mut talk, &command())),
        "cancel",
        "it asks no more"
    );
    let error = json!({ "code": -32600, "message": "no active turn to steer" });
    assert_eq!(talk.prompt(None, "Now this", &[]), Output::default());
    let output = hear(&mut talk, &over("u1", "interrupted", &Value::Null));
    assert_eq!(output.events, ended(TurnEnd::Interrupted, Some("u1")));
    assert_eq!(sent(&output)[0]["params"]["input"][0]["text"], "Now this");
    let output = hear(&mut talk, &json!({ "id": steer, "error": error }));
    assert_eq!(
        output,
        Output::default(),
        "what was stopped is not said again"
    );
}

#[test]
fn a_turn_that_only_begins_can_be_stopped() {
    let mut talk = opened(Mode::Ask);
    let begin = sent(&talk.prompt(None, "Go", &[])).remove(0);
    assert_eq!(talk.interrupt(), Output::default(), "it has no ID yet");
    let stops = sent(&hear(&mut talk, &begun("u1")));
    assert_eq!(stops[0]["method"], "turn/interrupt");

    let mut talk = opened(Mode::Ask);
    talk.prompt(None, "Go", &[]);
    talk.interrupt();
    let error = json!({ "code": -32603, "message": "no" });
    let output = hear(&mut talk, &json!({ "id": begin["id"], "error": error }));
    assert_eq!(output.events, ended(TurnEnd::Interrupted, None));

    let mut early = Talk::new(&launch(Mode::Ask), &host());
    early.start();
    early.prompt(None, "Go", &[]);
    assert_eq!(early.interrupt().events, ended(TurnEnd::Interrupted, None));
}

#[test]
fn it_is_as_before_until_a_turn_is_asked_for() {
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    talk.start();
    talk.prompt(None, "Go", &[]);
    talk.give_up(1);
    assert!(talk.is_as_before(), "it was held");

    let mut talk = working(Mode::Ask);
    assert!(!talk.is_as_before());
    let error = json!({ "message": "No", "codexErrorInfo": "unauthorized" });
    hear(&mut talk, &over("u1", "failed", &error));
    assert!(
        !talk.is_as_before(),
        "the message may be in the conversation"
    );

    let mut talk = working(Mode::Ask);
    hear(&mut talk, &over("u1", "completed", &Value::Null));
    assert!(talk.is_as_before());
    talk.prompt(None, "Go on", &[]);
    assert!(!talk.is_as_before(), "it may have arrived");
}

#[test]
fn a_failed_turn_says_why() {
    // `TurnError` and `CodexErrorInfo`
    let ends = |info: &Value| {
        let mut talk = working(Mode::Ask);
        let error = json!({ "message": "It failed", "codexErrorInfo": info });
        hear(&mut talk, &over("u1", "failed", &error)).events
    };
    let failed = ended(TurnEnd::Failed("It failed".into()), Some("u1"));
    assert_eq!(ends(&json!("serverOverloaded")), failed);
    assert_eq!(
        ends(&json!({ "httpConnectionFailed": { "httpStatusCode": 503 } })),
        failed
    );
    assert_eq!(ends(&json!("later")), failed);
    assert_eq!(
        ends(&json!("unauthorized")),
        [Event::Broken(Trouble::SignedOut)]
    );
    let gone = Event::Broken(Trouble::NoModel("gpt-6.1-sol".into()));
    assert_eq!(ends(&json!("modelNotFound")), [gone]);
    let mut talk = working(Mode::Ask);
    let output = hear(&mut talk, &over("u1", "later", &Value::Null));
    assert_eq!(
        output.events,
        ended(TurnEnd::Failed("later".into()), Some("u1"))
    );
}

#[test]
fn what_is_not_known_or_not_readable_changes_nothing() {
    let mut talk = working(Mode::Ask);
    for message in [
        "",
        "warning: something",
        "[]",
        "{}",
        r#"{"id":999,"result":{}}"#,
        r#"{"method":"later/told","params":{"threadId":"t"}}"#,
        r#"{"method":"item/started"}"#,
        r#"{"method":"turn/started","params":{"threadId":"t"}}"#,
        r#"{"method":"turn/completed","params":{"threadId":"t","turn":{"id":"other"}}}"#,
        r#"{"method":"turn/started","params":{"threadId":"other","turn":{"id":"u9"}}}"#,
    ] {
        assert_eq!(talk.handle(message), Output::default(), "{message}");
    }
    assert_eq!(
        steered(&talk.prompt(None, "More", &[])).1,
        "More",
        "the turn still runs"
    );
}

/// Runs the program of the version, and answers a conversation with it like this.
struct Installed {
    version: &'static str,
    account: Value,
    /// Pages of `ModelListResponse`
    models: Vec<Value>,
}

impl Ask for Installed {
    fn run(&mut self, arguments: &[&str], input: &str) -> Option<Answered> {
        program(&[("--version", true, self.version)]).run(arguments, input)
    }

    fn talk(&mut self, start: Start) -> Option<Vec<Event>> {
        assert_eq!(start.arguments, ["app-server"]);
        let mut talk = start.connection;
        let mut all = sent(&talk.start());
        let mut events = Vec::new();
        let mut next = 0;
        while let Some(request) = all.get(next).cloned() {
            next += 1;
            let result = match request["method"].as_str().unwrap() {
                "initialize" => hello("0.180.0"),
                "account/read" => {
                    assert_eq!(request["params"]["refreshToken"], false);
                    self.account.clone()
                }
                "model/list" => self.models.remove(0),
                "initialized" => continue,
                other => panic!("{other}"),
            };
            let answer = json!({ "id": request["id"], "result": result });
            let output = talk.handle(&answer.to_string());
            all.extend(sent(&output));
            events.extend(output.events);
        }
        assert_eq!(talk.awaits(), None, "its input can end");
        Some(events)
    }
}

fn installed() -> Installed {
    // `Model`
    let model = |id: &str, efforts: &[&str], default: bool, hidden: bool| {
        let efforts: Vec<Value> = efforts
            .iter()
            .map(|effort| json!({ "reasoningEffort": effort, "description": "" }))
            .collect();
        json!({
            "id": id, "model": id, "displayName": id.to_uppercase(), "description": "",
            "hidden": hidden, "isDefault": default, "defaultReasoningEffort": "low",
            "supportedReasoningEfforts": efforts,
        })
    };
    Installed {
        version: "codex-cli 0.180.0\n",
        account: plus(),
        models: vec![
            json!({
                "data": [model("a", &["low", "high"], true, false), model("h", &[], false, true)],
                "nextCursor": "2",
            }),
            json!({ "data": [model("b", &["medium"], false, false)], "nextCursor": null }),
        ],
    }
}

#[test]
fn it_tells_whether_it_can_be_used() {
    let standing = |mut installed: Installed| Codex.health(&mut installed).standing;
    let health = Codex.health(&mut installed());
    assert_eq!(health.version.as_deref(), Some("0.180.0"));
    assert_eq!(health.standing, Standing::Usable);
    let signed_out = Installed {
        account: account(&Value::Null),
        ..installed()
    };
    assert_eq!(standing(signed_out), Standing::SignedOut);
    let own_provider = json!({ "account": null, "requiresOpenaiAuth": false });
    let own_provider = Installed {
        account: own_provider,
        ..installed()
    };
    assert_eq!(
        standing(own_provider),
        Standing::Usable,
        "it needs no sign-in"
    );
    let unreadable = Installed {
        account: json!({}),
        ..installed()
    };
    assert_eq!(standing(unreadable), Standing::Unclear);
    let empty = Installed {
        models: vec![json!({})],
        ..installed()
    };
    assert_eq!(standing(empty), Standing::Unclear);
    let old = Installed {
        version: "codex-cli 0.155.0",
        models: Vec::new(),
        ..installed()
    };
    assert_eq!(
        standing(old),
        Standing::TooOld {
            needed: OLDEST_NAME
        }
    );
    let other = Installed {
        version: "something",
        ..installed()
    };
    assert_eq!(standing(other), Standing::Unclear);
    let silent = Codex.health(&mut program(&[("--version", true, "codex-cli 0.180.0")]));
    assert_eq!(silent.standing, Standing::Unclear, "it does not talk");
}

#[test]
fn it_offers_its_models_with_their_efforts() {
    let offers = Codex.offers(&mut installed()).unwrap();
    let models: Vec<_> = offers
        .models
        .iter()
        .map(|model| (&*model.id, &*model.name))
        .collect();
    assert_eq!(models, [("a", "A"), ("b", "B")]);
    let names = |model: Option<&str>| -> Vec<&str> {
        let efforts: &[Effort] = offers.efforts_of(model);
        efforts.iter().map(|effort| &*effort.name).collect()
    };
    assert_eq!(names(Some("a")), ["Low", "High"]);
    assert_eq!(names(Some("b")), ["Medium"]);
    assert_eq!(names(None), ["Low", "High"], "those of the default model");
}

/// `ThreadTokenUsageUpdatedNotification`
fn usage(thread: &str, used: u64, window: &Value) -> Value {
    json!({ "method": "thread/tokenUsage/updated", "params": {
        "threadId": thread, "turnId": "u1", "tokenUsage": {
            "last": { "totalTokens": used }, "total": { "totalTokens": 90_000 },
            "modelContextWindow": window,
        },
    } })
}

fn full(used: u64) -> Event {
    Event::Context(Context {
        used,
        limit: 1000,
        compacts_at: None,
    })
}

#[test]
fn it_tells_how_full_the_conversation_is() {
    let mut talk = working(Mode::Ask);
    let mut told = |message: &Value| hear(&mut talk, message).events;
    assert_eq!(told(&usage("t", 300, &json!(1000))), [full(300)]);
    assert_eq!(told(&usage("t", 300, &Value::Null)), []);
    assert_eq!(told(&usage("other", 300, &json!(1000))), [], "a subagent");
}

#[test]
fn a_summary_is_told_before_what_it_leaves() {
    let mut talk = working(Mode::Ask);
    let mut told = |message: &Value| hear(&mut talk, message).events;
    let window = json!(1000);
    let compaction = |id: &str| json!({ "type": "contextCompaction", "id": id });
    told(&usage("t", 900, &window));
    assert_eq!(told(&item("started", "t", &compaction("c1"))), []);
    assert_eq!(told(&usage("t", 100, &window)), [full(100)]);
    let done = told(&item("completed", "t", &compaction("c1")));
    assert_eq!(done, [Event::Compacted, full(100)]);

    told(&item("started", "t", &compaction("c2")));
    let done = told(&item("completed", "t", &compaction("c2")));
    assert_eq!(done, [Event::Compacted], "what was before does not hold");
    let other = told(&item("completed", "other", &compaction("c3")));
    assert_eq!(other, [], "a subagent");
}

#[test]
fn another_model_holds_for_the_turn() {
    let mut talk = working(Mode::Ask);
    // `ModelReroutedNotification`
    let rerouted = |thread: &str| {
        json!({ "method": "model/rerouted", "params": {
            "threadId": thread, "turnId": "u1", "fromModel": "gpt-6.1-sol", "toModel": "other",
            "reason": "highRiskCyberActivity",
        } })
    };
    assert_eq!(hear(&mut talk, &rerouted("child")).events, []);
    let using = |model: &str| Event::Using(model.into());
    assert_eq!(hear(&mut talk, &rerouted("t")).events, [using("other")]);
    assert_eq!(hear(&mut talk, &rerouted("t")).events, [], "told once");
    let mut expected = vec![using("gpt-6.1-sol")];
    expected.extend(ended(TurnEnd::Done, Some("u1")));
    let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
    assert_eq!(output.events, expected);
}

/// `ThreadTokenUsageUpdatedNotification`: input, what of it came from the cache, and output, of the
/// conversation and of the last answer.
fn counted(thread: &str, total: [u64; 3], last: [u64; 3]) -> Value {
    let count = |[input, cached, output]: [u64; 3]| {
        json!({
            "inputTokens": input, "cachedInputTokens": cached, "outputTokens": output,
            "reasoningOutputTokens": 0, "totalTokens": input + output,
        })
    };
    json!({ "method": "thread/tokenUsage/updated", "params": {
        "threadId": thread, "turnId": "u1",
        "tokenUsage": { "total": count(total), "last": count(last) },
    } })
}

fn spent(output: &Output) -> Option<Tokens> {
    let mut events = output.events.iter();
    events
        .find_map(|event| match event {
            Event::Spent(spent) => Some(*spent),
            _ => None,
        })
        .unwrap()
}

fn tokens(input: u64, cache_read: u64, output: u64) -> Tokens {
    Tokens {
        input,
        cache_written: 0,
        cache_read,
        output,
    }
}

#[test]
fn a_turn_took_what_was_added_to_the_count() {
    let mut talk = working(Mode::Ask);
    hear(&mut talk, &counted("t", [100, 60, 10], [100, 60, 10]));
    // The same again.
    hear(&mut talk, &counted("t", [100, 60, 10], [100, 60, 10]));
    hear(&mut talk, &counted("t", [300, 200, 15], [200, 140, 5]));
    let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
    assert_eq!(spent(&output), Some(tokens(100, 200, 15)));

    let mut next = |turn: &str, told: &[Value]| {
        talk.prompt(None, "More", &[]);
        hear(&mut talk, &begun(turn));
        for message in told {
            hear(&mut talk, message);
        }
        spent(&hear(&mut talk, &over(turn, "completed", &Value::Null)))
    };
    let more = counted("t", [310, 200, 16], [10, 0, 1]);
    assert_eq!(next("u2", &[more]), Some(tokens(10, 0, 1)));
    assert_eq!(next("u3", &[]), None, "nothing was told");
    let less = counted("t", [0, 0, 0], [0, 0, 0]);
    let after = counted("t", [900, 0, 90], [900, 0, 90]);
    assert_eq!(next("u4", &[less, after]), None, "it was set back");
    let own = || counted("t", [910, 0, 91], [10, 0, 1]);
    let subagent = counted("other", [5, 0, 5], [5, 0, 5]);
    assert_eq!(next("u5", &[own(), subagent]), None);
    let agent = json!({ "type": "collabAgentToolCall", "id": "i", "tool": "wait" });
    assert_eq!(next("u6", &[own(), item("started", "t", &agent)]), None);
    // `ItemGuardianApprovalReviewStartedNotification`
    let review = json!({ "method": "item/autoApprovalReview/started", "params": {
        "threadId": "t", "turnId": "u7", "reviewId": "r",
    } });
    assert_eq!(next("u7", &[own(), review]), None);
    let last = counted("t", [920, 0, 92], [10, 0, 1]);
    assert_eq!(
        next("u8", &[last]),
        Some(tokens(10, 0, 1)),
        "and none of it stays"
    );
}

#[test]
fn a_conversation_that_goes_on_is_counted_from_where_it_was() {
    let first = |told: &[Value]| {
        let resumed = Launch {
            conversation: Some("t".into()),
            resume: true,
            ..launch(Mode::Ask)
        };
        let mut talk = Talk::new(&resumed, &host());
        open(&mut talk);
        talk.prompt(None, "Go", &[]);
        hear(&mut talk, &begun("u1"));
        for message in told {
            hear(&mut talk, message);
        }
        spent(&hear(&mut talk, &over("u1", "completed", &Value::Null)))
    };
    let answer = counted("t", [5100, 4060, 510], [100, 60, 10]);
    assert_eq!(
        first(std::slice::from_ref(&answer)),
        Some(tokens(40, 60, 10))
    );
    let summary = counted("t", [5000, 4000, 500], [0, 0, 0]);
    assert_eq!(first(&[summary, answer]), None, "what it took is not known");
}

/// `RateLimitSnapshot`
fn limits(used: i64) -> Value {
    json!({
        "limitId": "codex",
        "primary": { "usedPercent": used, "windowDurationMins": 300, "resetsAt": 500 },
        "secondary": { "usedPercent": 40, "windowDurationMins": 10_080, "resetsAt": 900 },
    })
}

/// `AccountRateLimitsUpdatedNotification`
fn updated(limits: &Value) -> Value {
    json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": limits } })
}

fn used(output: &Output) -> Vec<f64> {
    let usages = output.events.iter().filter_map(|event| match event {
        Event::Usage(usage) => Some(usage.pools[0].windows[0].used),
        _ => None,
    });
    usages.collect()
}

#[test]
fn the_allowance_is_told_when_it_changes() {
    let mut talk = working(Mode::Ask);
    assert_eq!(used(&hear(&mut talk, &updated(&limits(20)))), [0.2]);
    assert_eq!(used(&hear(&mut talk, &updated(&limits(20)))), [0.0; 0]);
    let mut other = limits(90);
    other["limitId"] = json!("codex_other");
    assert_eq!(used(&hear(&mut talk, &updated(&other))), [0.0; 0]);
    assert_eq!(used(&hear(&mut talk, &updated(&limits(21)))), [0.21]);
}

#[test]
fn the_allowance_can_be_asked_without_a_conversation() {
    let asked = |answer: &Value| {
        let mut talk = Talk::allowance();
        talk.start();
        hear(&mut talk, &json!({ "id": 1, "result": hello("0.180.0") }));
        let request = &sent(&hear(&mut talk, &json!({ "id": 2, "result": plus() })))[0];
        assert_eq!(request["method"], "account/rateLimits/read");
        assert_eq!(request["params"], Value::Null);
        let mut answer = answer.clone();
        answer["id"] = request["id"].clone();
        let output = hear(&mut talk, &answer);
        assert!(output.send.is_empty() && talk.awaits().is_none());
        used(&output)
    };
    // `GetAccountRateLimitsResponse`
    assert_eq!(
        asked(&json!({ "result": { "rateLimits": limits(7) } })),
        [0.07]
    );
    let error = json!({ "code": -32600, "message": "chatgpt authentication required" });
    assert_eq!(asked(&json!({ "error": error })), [0.0; 0]);
}

/// `TurnError`
fn at_limit() -> Value {
    let error = json!({ "message": "Used up", "codexErrorInfo": "usageLimitExceeded" });
    over("u1", "failed", &error)
}

fn limited() -> Vec<Event> {
    let how = TurnEnd::Limited {
        resets_at: 500,
        text: "Used up".into(),
    };
    ended(how, Some("u1"))
}

#[test]
fn a_turn_ends_at_a_limit_that_waiting_ends() {
    let mut talk = working(Mode::Ask);
    hear(&mut talk, &updated(&limits(100)));
    assert_eq!(hear(&mut talk, &at_limit()).events, limited());

    // Codex is asked if it did not say when.
    let asks = || {
        let mut talk = working(Mode::Ask);
        let output = hear(&mut talk, &at_limit());
        assert_eq!(output.events, []);
        let request = sent(&output).remove(0);
        assert_eq!(request["method"], "account/rateLimits/read");
        (talk, request["id"].as_u64().unwrap())
    };
    let answer = |id: u64, used| json!({ "id": id, "result": { "rateLimits": limits(used) } });
    let failed = ended(TurnEnd::Failed("Used up".into()), Some("u1"));

    let (mut talk, id) = asks();
    assert_eq!(
        hear(&mut talk, &at_limit()),
        Output::default(),
        "told already"
    );
    assert_eq!(hear(&mut talk, &answer(id, 100)).events[1..], limited());
    let (mut talk, id) = asks();
    assert_eq!(hear(&mut talk, &answer(id, 30)).events[1..], failed);
    let (mut talk, id) = asks();
    let error = json!({ "id": id, "error": { "code": -32600, "message": "no" } });
    assert_eq!(hear(&mut talk, &error).events, failed);
    let (mut talk, id) = asks();
    assert_eq!(talk.awaits(), Some((id, Duration::from_secs(10))));
    assert_eq!(talk.give_up(id).events, failed);
    assert_eq!(talk.awaits(), None);
    let (mut talk, id) = asks();
    talk.interrupt();
    let stopped = ended(TurnEnd::Interrupted, Some("u1"));
    assert_eq!(hear(&mut talk, &answer(id, 100)).events[1..], stopped);

    // Which models another limit is for is not known, so the one for all comes first.
    let other = |used: i64| {
        let mut other = limits(used);
        other["limitId"] = json!("codex_other");
        other["primary"]["resetsAt"] = json!(700);
        updated(&other)
    };
    for used in [30, 100] {
        let mut talk = working(Mode::Ask);
        hear(&mut talk, &updated(&limits(100)));
        hear(&mut talk, &other(used));
        assert_eq!(hear(&mut talk, &at_limit()).events, limited());
    }
    for (all, resets_at) in [(100, 500), (30, 700)] {
        let mut talk = working(Mode::Ask);
        hear(&mut talk, &other(100));
        let id = sent(&hear(&mut talk, &at_limit()))[0]["id"]
            .as_u64()
            .unwrap();
        let how = TurnEnd::Limited {
            resets_at,
            text: "Used up".into(),
        };
        let output = hear(&mut talk, &answer(id, all));
        assert_eq!(output.events[1..], ended(how, Some("u1")));
    }

    // What is said meanwhile comes after it.
    let (mut talk, id) = asks();
    let steer = sent(&talk.prompt(None, "And", &[])).remove(0);
    let error = json!({ "id": steer["id"], "error": { "code": -32600, "message": "no" } });
    assert_eq!(hear(&mut talk, &error), Output::default());
    let output = hear(&mut talk, &answer(id, 100));
    assert_eq!(sent(&output)[0]["method"], "turn/start");
}

#[test]
fn a_branch_is_named_without_tools() {
    const LIST: &str = "--config features.apps=false --config features.connectors=false \
        --config features.plugins=false mcp list --json";
    let naming = |success, said| Codex.naming(&mut program(&[(LIST, success, said)]));
    let servers = r#"[{ "name": "docs", "enabled": true }, { "name": "a.\"b", "enabled": false }]"#;
    let arguments = naming(true, servers).unwrap();
    assert_eq!(arguments[0], "exec");
    let has = |setting: &str| arguments.windows(2).any(|two| two == ["--config", setting]);
    assert!(has(
        r#"mcp_servers={"docs"={enabled=false},"a.\"b"={enabled=false}}"#
    ));
    for setting in [
        "features.plugins=false",
        "features.shell_tool=false",
        "features.hooks=false",
        "approval_policy=\"never\"",
        "notify=[]",
    ] {
        assert!(has(setting), "{setting}");
    }
    assert!(
        arguments
            .windows(2)
            .any(|two| two == ["--sandbox", "read-only"])
    );
    assert!(arguments.iter().any(|argument| argument == "--ephemeral"));
    assert_eq!(arguments.last().unwrap(), NAMING);
    assert!(naming(true, "[]").is_some());
    // Without the list one of them could act.
    assert_eq!(naming(true, "No servers"), None);
    assert_eq!(naming(true, "[{}]"), None);
    assert_eq!(naming(false, "[]"), None);
}

fn as_bot(launch: Launch) -> Launch {
    let bot = BotLaunch {
        instructions: "Squawk".into(),
        memory: "- figs".into(),
        reads: vec!["/bots/a".into()],
        locked: vec!["/bots".into()],
    };
    Launch {
        bot: Some(bot),
        ..launch
    }
}

fn bot(mode: Mode) -> Talk {
    Talk::new(&as_bot(launch(mode)), &host())
}

fn method<'a>(all: &'a [Value], method: &str) -> Option<&'a Value> {
    let found = all.iter().find(|message| message["method"] == method);
    found.map(|message| &message["params"])
}

#[test]
fn a_bot_is_told_what_it_is_after_the_users_own_instructions() {
    let mut talk = bot(Mode::Ask);
    let (all, _) = open(&mut talk);
    let read = method(&all, "config/read").unwrap();
    assert_eq!(*read, json!({ "cwd": "/w", "includeLayers": false }));
    let name = talk.server().unwrap().name.clone();
    let told = format!(
        "Be brief.\n\nSquawk\n\n- figs\n\nThe `remember` tool is the one of the server `{name}`."
    );
    let params = method(&all, "thread/start").unwrap();
    assert_eq!(params["developerInstructions"], told);
    assert!(params.get("ephemeral").is_none());

    let cut = Cut {
        conversation: "old".into(),
        at: "u0".into(),
    };
    let resumed = Launch {
        conversation: Some("t".into()),
        resume: true,
        ..launch(Mode::Ask)
    };
    let copied = Launch {
        cut: Some(cut),
        ..launch(Mode::Ask)
    };
    for (launch, opens) in [(resumed, "thread/resume"), (copied, "thread/fork")] {
        let mut talk = Talk::new(&as_bot(launch), &host());
        let (all, _) = open(&mut talk);
        let params = method(&all, opens).unwrap();
        let told = params["developerInstructions"].as_str().unwrap();
        assert!(told.starts_with("Be brief.\n\nSquawk"), "{opens}");
        assert_eq!(params["config"].as_object().unwrap().len(), 2, "{opens}");
    }

    let mut plain = Talk::new(&launch(Mode::Ask), &host());
    let (all, _) = open(&mut plain);
    assert_eq!(method(&all, "config/read"), None, "the user's hold as ever");
    let params = method(&all, "thread/start").unwrap();
    for key in ["developerInstructions", "ephemeral"] {
        assert!(params.get(key).is_none(), "{key}");
    }
    assert_eq!(params["config"], only_server(&plain, params));
}

#[test]
fn a_bot_does_not_begin_without_the_users_instructions() {
    let mut talk = bot(Mode::Ask);
    talk.start();
    hear(&mut talk, &json!({ "id": 1, "result": hello("0.180.0") }));
    let output = hear(&mut talk, &json!({ "id": 2, "result": plus() }));
    assert_eq!(sent(&output)[0]["method"], "config/read");
    assert_eq!(talk.awaits().map(|(id, _)| id), Some(3));
    let error = json!({ "id": 3, "error": { "code": -32603, "message": "Bad file" } });
    let refused = Trouble::Refused("Bad file".into());
    let output = hear(&mut talk, &error);
    assert_eq!(output.events, [Event::Broken(refused)]);
    assert_eq!(output.send, [""; 0]);
}

#[test]
fn the_apps_tools_come_through_the_relay() {
    let mut talk = bot(Mode::Ask);
    let (all, _) = open(&mut talk);
    let name = talk.server().unwrap().name.clone();
    let config = &method(&all, "thread/start").unwrap()["config"];
    assert_eq!(
        config[format!("mcp_servers.{name}")],
        json!({
            "command": "/app/redshift",
            "args": ["--relay-tools", "/run/tools", "1"],
            "env": { "REDSHIFT_RELAY_TOKEN": "secret" },
            "default_tools_approval_mode": "approve",
            "tool_timeout_sec": 86400,
            "omit_tools_from": ["code_mode", "deferred"],
        })
    );
    talk.prompt(None, "Go", &[]);
    hear(&mut talk, &begun("u1"));
    let call = |server: &str, status: &str| {
        json!({
            "type": "mcpToolCall", "id": "m", "server": server, "tool": "remember",
            "arguments": { "note": "I like figs" }, "status": status,
        })
    };
    let own = item("started", "t", &call(&name, "inProgress"));
    assert_eq!(hear(&mut talk, &own), Output::default());
    let message = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
        "name": "remember", "arguments": { "note": "I like figs" },
    } });
    let called = talk.relayed(&message.to_string());
    assert!(matches!(&called.events[..], [Event::Called(call)] if call.id == "tool-2"));
    let done = talk.returned("tool-2", Ok("Kept."));
    assert_eq!((done.send.len(), done.relay.len()), (0, 1));
    assert!(done.relay[0].contains("Kept."));
    let own = item("completed", "t", &call(&name, "completed"));
    assert_eq!(hear(&mut talk, &own), Output::default());
    let other = item("started", "t", &call("redshift", "inProgress"));
    assert_eq!(hear(&mut talk, &other).events.len(), 1, "one of the user's");
}

#[test]
fn what_nobody_goes_back_to_is_not_recorded() {
    for (role, is_left_out) in [(Role::Errand, true), (Role::Worker, false)] {
        let launch = Launch {
            role,
            ..as_bot(launch(Mode::Ask))
        };
        let (all, _) = open(&mut Talk::new(&launch, &host()));
        let params = method(&all, "thread/start").unwrap();
        assert_eq!(params["ephemeral"] == true, is_left_out, "{role:?}");
    }
}

#[test]
fn a_bot_cannot_change_its_own_files() {
    let change = |path: &str| {
        json!({
            "type": "fileChange", "id": "i", "status": "inProgress",
            "changes": [{ "path": path, "kind": { "type": "update" }, "diff": "-a\n+b\n" }],
        })
    };
    for mode in Mode::ALL {
        let mut talk = bot(mode);
        open(&mut talk);
        talk.prompt(None, "Go", &[]);
        hear(&mut talk, &begun("u1"));
        hear(&mut talk, &item("started", "t", &change("/bots/a/BOT.md")));
        let output = hear(&mut talk, &ask(FILES, &json!({})));
        assert_eq!(decision(&output), "decline", "{mode:?}");
        assert_eq!(output.events, []);

        hear(&mut talk, &item("started", "t", &change("/w/a.rs")));
        for root in ["/bots/a", "/"] {
            let output = hear(&mut talk, &ask(FILES, &json!({ "grantRoot": root })));
            assert_eq!(decision(&output), "decline", "{root}");
        }
        let output = hear(&mut talk, &ask(FILES, &json!({})));
        approval(&output);
    }

    let write = |path: &str| json!({ "write": [path] });
    let entry =
        |path: Value, access: &str| json!({ "entries": [{ "path": path, "access": access }] });
    let path = |path: &str| json!({ "type": "path", "path": path });
    let root = json!({ "type": "special", "value": { "kind": "root" } });
    for (files, is_refused) in [
        (write("/bots/a"), true),
        (write("/"), true),
        (entry(path("/bots"), "write"), true),
        (entry(root.clone(), "write"), true),
        (entry(root, "read"), false),
        (entry(path("/other"), "write"), false),
        (write("/other"), false),
    ] {
        let mut talk = bot(Mode::Ask);
        open(&mut talk);
        talk.prompt(None, "Go", &[]);
        hear(&mut talk, &begun("u1"));
        let request = ask(
            PERMISSIONS,
            &json!({ "permissions": { "fileSystem": files } }),
        );
        let output = hear(&mut talk, &request);
        assert_eq!(output.events.is_empty(), is_refused, "{files}");
    }

    // It did not ask, also a subagent of it.
    for thread in ["t", "child"] {
        let mut talk = bot(Mode::Full);
        open(&mut talk);
        talk.prompt(None, "Go", &[]);
        hear(&mut talk, &begun("u1"));
        let mut done = change("/bots/a/BOT.md");
        done["status"] = json!("declined");
        let output = hear(&mut talk, &item("completed", thread, &done));
        assert!(!matches!(output.events.last(), Some(Event::Broken(_))));
        done["status"] = json!("completed");
        let output = hear(&mut talk, &item("completed", thread, &done));
        let edited = Trouble::EditedBot("/bots/a/BOT.md".into());
        assert_eq!(output.events.last(), Some(&Event::Broken(edited)));
    }
}

#[test]
fn a_bot_whose_files_are_in_the_folder_is_asked_about_all() {
    let within = |mode: Mode| {
        let mut launch = as_bot(launch(mode));
        launch.bot.as_mut().unwrap().locked = vec!["/w/bots".into()];
        Talk::new(&launch, &host())
    };
    for mode in [Mode::AcceptEdits, Mode::Auto] {
        let output = within(mode).start();
        assert_eq!(output.events, [Event::Broken(Trouble::ModeWithBot(mode))]);
        assert_eq!(output.send, [""; 0]);
        let mut talk = within(Mode::Ask);
        open(&mut talk);
        assert_eq!(talk.set_mode(mode), None);
        let turn = sent(&talk.prompt(None, "Go", &[])).remove(0);
        assert_eq!(turn["params"]["approvalPolicy"], "untrusted");
        assert!(bot(mode).start().events.is_empty(), "they are elsewhere");
    }
}

#[test]
fn it_can_be_a_bot_and_gets_the_apps_tools() {
    let abilities = Codex.abilities();
    assert!(abilities.instructions && abilities.tools && abilities.workers);
    for launch in [launch(Mode::Ask), as_bot(launch(Mode::Ask))] {
        assert!(Codex.launch(&launch, &host()).relays);
    }
}

/// `HookMetadata` of the app's own hook.
fn own_hook() -> Value {
    json!({
        "key": "/<session-flags>/config.toml:pre_tool_use:0:0", "eventName": "preToolUse",
        "handlerType": "command", "command": hook::command(&host()), "async": false,
        "matcher": "apply_patch", "timeoutSec": 60, "source": "sessionFlags",
        "sourcePath": "/<session-flags>/config.toml", "displayOrder": 0, "enabled": true,
        "isManaged": false, "currentHash": "sha256:own", "trustStatus": "untrusted",
    })
}

/// `HooksListResponse`
fn listed(hooks: &[Value]) -> Value {
    json!({ "data": [{ "cwd": "/w", "hooks": hooks, "warnings": [], "errors": [] }] })
}

fn delegating(delegation: Delegation) -> Launch {
    Launch {
        role: Role::Session(delegation),
        ..launch(Mode::AcceptEdits)
    }
}

/// Opens it with these answers. Returns what the conversation is opened with, and what was told.
fn begun_with(version: &str, hooks: &Value) -> (Talk, Value, Vec<Event>) {
    let mut talk = Talk::new(&delegating(Delegation::Always), &host());
    let mut all = sent(&talk.start());
    let mut events = Vec::new();
    loop {
        let request = all.last().unwrap().clone();
        let mut answer = match request["method"].as_str().unwrap() {
            "initialize" => json!({ "result": hello(version) }),
            "account/read" => json!({ "result": plus() }),
            "hooks/list" => {
                assert_eq!(request["params"], json!({ "cwds": ["/w"] }));
                assert!(talk.awaits().is_some());
                hooks.clone()
            }
            "config/read" => json!({ "result": { "config": {} } }),
            _ => return (talk, request["params"].clone(), events),
        };
        answer["id"] = request["id"].clone();
        let output = hear(&mut talk, &answer);
        all.extend(sent(&output));
        events.extend(output.events);
    }
}

#[test]
fn codex_asks_the_app_before_edits_where_workers_make_them() {
    let start = |delegation| Codex.launch(&delegating(delegation), &host());
    let plain = start(Delegation::Off);
    assert_eq!(
        (plain.arguments, plain.gate),
        (vec!["app-server".to_owned()], None)
    );
    for delegation in [Delegation::Auto, Delegation::Always] {
        let start = start(delegation);
        assert_eq!(start.gate, Some(hook::gate()));
        assert!(start.relays);
        let [flag, setting, last] = &start.arguments[..] else {
            panic!("{:?}", start.arguments);
        };
        assert_eq!((&**flag, &**last), ("--config", "app-server"));
        let hook = setting.strip_prefix("hooks.PreToolUse=").unwrap();
        assert!(hook.starts_with("[{matcher=\"apply_patch\",hooks=[{type=\"command\",command=\""));
        assert!(hook.ends_with("timeout=60,onFailure=\"block\"}]}]"));
        assert!(hook.contains(&json!(hook::command(&host())).to_string()));
    }
}

#[test]
fn only_the_apps_own_hook_is_trusted() {
    let mut other = own_hook();
    other["command"] = json!("./format");
    other["key"] = json!("other");
    let mut copied = own_hook();
    copied["source"] = json!("project");
    copied["key"] = json!("copied");
    let hooks = json!({ "result": listed(&[other, copied, own_hook()]) });
    let (talk, params, events) = begun_with("0.180.0", &hooks);
    assert_eq!(events, []);
    let key = "/<session-flags>/config.toml:pre_tool_use:0:0";
    assert_eq!(
        params["config"]["hooks.state"],
        json!({ key: { "enabled": true, "trusted_hash": "sha256:own" } })
    );
    assert_eq!(params["config"].as_object().unwrap().len(), 3);
    let told = params["developerInstructions"].as_str().unwrap();
    assert!(told.contains("start_worker") && !told.contains(UNAVAILABLE));
    assert!(
        talk.server()
            .unwrap()
            .tools()
            .any(|tool| tool == "start_worker")
    );
}

#[test]
fn without_a_hook_that_holds_back_edits_there_are_no_workers() {
    let hook = |key: &str, value: Value| {
        let mut hook = own_hook();
        hook[key] = value;
        json!({ "result": listed(&[hook]) })
    };
    let own = json!({ "result": listed(&[own_hook()]) });
    let too_old = NoWorkers::TooOld {
        needed: "0.173.0".into(),
    };
    for (version, hooks, why) in [
        ("0.172.0", own, too_old),
        (
            "0.180.0",
            json!({ "result": listed(&[]) }),
            NoWorkers::NoHook,
        ),
        ("0.180.0", json!({ "result": {} }), NoWorkers::NoHook),
        (
            "0.180.0",
            json!({ "error": { "code": -1, "message": "No" } }),
            NoWorkers::NoHook,
        ),
        ("0.180.0", hook("command", json!("true")), NoWorkers::NoHook),
        ("0.180.0", hook("source", json!("user")), NoWorkers::NoHook),
        ("0.180.0", hook("matcher", Value::Null), NoWorkers::NoHook),
        (
            "0.180.0",
            hook("eventName", json!("postToolUse")),
            NoWorkers::NoHook,
        ),
        ("0.180.0", hook("async", json!(true)), NoWorkers::NoHook),
        (
            "0.180.0",
            hook("currentHash", Value::Null),
            NoWorkers::NoHook,
        ),
    ] {
        let (talk, params, events) = begun_with(version, &hooks);
        assert_eq!(events, [Event::NoWorkers(why)], "{version}: {hooks}");
        assert!(params["config"].get("hooks.state").is_none());
        assert_eq!(params["developerInstructions"], UNAVAILABLE);
        let tools: Vec<_> = talk.server().unwrap().tools().collect();
        assert_eq!(tools, ["ask_bot"]);
    }
}

#[test]
fn an_edit_that_the_hook_lets_through_is_asked_about_as_ever() {
    let launch = Launch {
        mode: Mode::Ask,
        ..delegating(Delegation::Auto)
    };
    let mut talk = Talk::new(&launch, &host());
    let (all, _) = open(&mut talk);
    let params = method(&all, "thread/start").unwrap();
    assert!(params["config"].get("hooks.state").is_some());
    let turn = sent(&talk.prompt(None, "Go", &[])).remove(0);
    for params in [params, &turn["params"]] {
        assert_eq!(params["approvalPolicy"], "untrusted");
        assert_eq!(params["approvalsReviewer"], "user");
    }
    hear(&mut talk, &begun("u1"));
    let edit = change(&json!([update("/w/a")]));
    hear(&mut talk, &item("started", "t", &edit));
    let output = hear(&mut talk, &ask(FILES, &json!({})));
    assert_eq!(approval(&output).detail, "/w/a");
    assert_eq!(output.send, [""; 0], "nothing is answered for the user");
}

#[test]
fn a_session_without_workers_needs_no_hook() {
    let launch = delegating(Delegation::Off);
    let (all, events) = open(&mut Talk::new(&launch, &host()));
    assert_eq!(method(&all, "hooks/list"), None);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::NoWorkers(_)))
    );
}

const LIST: &str = "thread/backgroundTerminals/list";
const TERMINATE: &str = "thread/backgroundTerminals/terminate";

/// A command that runs, or how it ended.
fn shell(id: &str, status: &str) -> Value {
    json!({
        "type": "commandExecution", "id": id, "command": "npm run dev", "cwd": "/w",
        "commandActions": [], "status": status,
    })
}

/// The command begins, or ends, in the turn.
fn of_turn(turn: &str, when: &str, command: &Value) -> Value {
    let mut told = item(when, "t", command);
    told["params"]["turnId"] = json!(turn);
    told
}

/// `ThreadBackgroundTerminalsListResponse`
fn terminals(all: &[(&str, &str)], next: Option<&str>) -> Value {
    let one = |(item, process): &(&str, &str)| json!({ "itemId": item, "processId": process, "command": "npm run dev", "cwd": "/w" });
    json!({ "data": all.iter().map(one).collect::<Vec<_>>(), "nextCursor": next })
}

/// Answers the last request with `method`. Returns what was sent for that.
fn answer(talk: &mut Talk, all: &[Value], method: &str, mut answer: Value) -> Vec<Value> {
    let request = all.iter().rfind(|request| request["method"] == method);
    answer["id"] = request.unwrap()["id"].clone();
    let output = hear(talk, &answer);
    assert_eq!(output.events, [], "{answer}");
    sent(&output)
}

/// The turn is over and left a command running. Returns what was sent then.
fn left_running() -> (Talk, Vec<Value>) {
    let mut talk = working(Mode::Auto);
    hear(&mut talk, &item("started", "t", &shell("c", "inProgress")));
    let output = hear(&mut talk, &over("u1", "completed", &Value::Null));
    let begun = Event::ToolFinished {
        id: "c".into(),
        failed: false,
        detail: None,
    };
    assert_eq!(output.events[0], begun);
    assert!(talk.leaves_work(), "until the answer comes");
    (talk, sent(&output))
}

fn methods(all: &[Value]) -> Vec<&str> {
    all.iter().filter_map(|it| it["method"].as_str()).collect()
}

#[test]
fn a_command_that_is_left_is_asked_about_until_it_is_gone() {
    let (mut talk, all) = left_running();
    assert_eq!(method(&all, LIST).unwrap()["threadId"], "t");
    let runs = || json!({ "result": terminals(&[("c", "7")], None) });
    assert_eq!(answer(&mut talk, &all, LIST, runs()), [Value::Null; 0]);
    assert!(talk.leaves_work());
    assert_eq!(talk.onward(), Onward::Nothing, "it is not waited for");

    let (look, after) = talk.awaits().unwrap();
    assert!(after > Duration::from_secs(10));
    let again = sent(&talk.give_up(look));
    assert_eq!(methods(&again), [LIST]);
    assert_eq!(talk.give_up(look), Output::default(), "once");
    answer(
        &mut talk,
        &again,
        LIST,
        json!({ "result": terminals(&[], None) }),
    );
    assert!(!talk.leaves_work());
    assert_eq!(talk.awaits(), None);
}

#[test]
fn the_end_of_a_command_that_is_left_belongs_to_its_row() {
    let (mut talk, all) = left_running();
    let runs = json!({ "result": terminals(&[("c", "7")], None) });
    answer(&mut talk, &all, LIST, runs);
    let mut done = shell("c", "failed");
    done["aggregatedOutput"] = json!("no port");
    let events = hear(&mut talk, &item("completed", "t", &done)).events;
    let [Event::ToolFinished { id, failed, detail }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((&**id, *failed), ("c", true));
    assert_eq!(*detail, Some(Detail::Text(Excerpt::of("no port"))));
    assert!(!talk.leaves_work());

    // Two turns later too.
    let (mut talk, _) = left_running();
    for turn in ["u2", "u3"] {
        talk.prompt(None, "Go", &[]);
        hear(&mut talk, &begun(turn));
        let events = hear(&mut talk, &over(turn, "completed", &Value::Null)).events;
        assert!(
            !events
                .iter()
                .any(|it| matches!(it, Event::ToolFinished { .. }))
        );
    }
    assert!(talk.leaves_work());
    let events = hear(&mut talk, &item("completed", "t", &done)).events;
    assert!(
        matches!(&events[..], [Event::ToolFinished { .. }]),
        "{events:?}"
    );
}

#[test]
fn a_long_list_is_read_to_its_end() {
    let (mut talk, all) = left_running();
    let first = json!({ "result": terminals(&[("other", "6")], Some("6")) });
    let more = answer(&mut talk, &all, LIST, first);
    assert_eq!(method(&more, LIST).unwrap()["cursor"], "6");
    let last = json!({ "result": terminals(&[("c", "7")], None) });
    answer(&mut talk, &more, LIST, last);
    assert!(talk.leaves_work());
}

#[test]
fn without_a_list_nothing_is_waited_for_and_the_conversation_goes_on() {
    let goes_on = |mut talk: Talk| {
        assert!(!talk.leaves_work());
        assert_eq!(talk.awaits(), None);
        let all = sent(&talk.prompt(None, "Go", &[]));
        assert_eq!(methods(&all), ["turn/start"]);
    };
    for told in [
        json!({ "error": { "code": -32600, "message": "unknown variant" } }),
        json!({ "result": null }),
        json!({ "result": { "data": "none" } }),
        json!({ "result": { "data": [{ "processId": 7 }] } }),
    ] {
        let (mut talk, all) = left_running();
        assert_eq!(answer(&mut talk, &all, LIST, told), [Value::Null; 0]);
        goes_on(talk);
    }
    let (mut talk, _) = left_running();
    let (late, _) = talk.awaits().unwrap();
    assert_eq!(talk.give_up(late), Output::default());
    goes_on(talk);
}

#[test]
fn a_stop_ends_only_the_commands_of_its_turn() {
    for answered in [
        json!({ "result": { "terminated": true } }),
        json!({ "result": { "terminated": false } }),
        json!({ "result": null }),
        json!({ "error": { "code": -32600, "message": "unknown variant" } }),
    ] {
        let (mut talk, all) = left_running();
        let both = || json!({ "result": terminals(&[("c", "7"), ("d", "8")], None) });
        answer(&mut talk, &all, LIST, both());
        talk.prompt(None, "Go", &[]);
        hear(&mut talk, &begun("u2"));
        assert_eq!(talk.awaits(), None, "not within a turn");
        hear(
            &mut talk,
            &of_turn("u2", "started", &shell("d", "inProgress")),
        );
        assert_eq!(methods(&sent(&talk.interrupt())), ["turn/interrupt"]);
        let output = hear(&mut talk, &over("u2", "interrupted", &Value::Null));
        assert_eq!(output.events, ended(TurnEnd::Interrupted, Some("u2")));

        let stops = answer(&mut talk, &sent(&output), LIST, both());
        assert_eq!(methods(&stops), [TERMINATE]);
        let params = method(&stops, TERMINATE).unwrap();
        assert_eq!(*params, json!({ "threadId": "t", "processId": "8" }));
        assert_eq!(
            answer(&mut talk, &stops, TERMINATE, answered),
            [Value::Null; 0]
        );

        let (look, _) = talk.awaits().unwrap();
        let again = sent(&talk.give_up(look));
        let other = json!({ "result": terminals(&[("c", "7")], None) });
        assert_eq!(answer(&mut talk, &again, LIST, other), [Value::Null; 0]);
        assert!(talk.leaves_work(), "the one of the turn before");
    }
}

/// A turn of a subagent.
fn subagent(when: &str, turn: &str) -> Value {
    json!({ "method": format!("turn/{when}"), "params": {
        "threadId": "child", "turn": { "id": turn, "items": [], "status": "inProgress" },
    } })
}

#[test]
fn a_subagent_that_works_on_is_work_that_is_left() {
    let after_turn = || {
        let mut talk = working(Mode::Auto);
        assert_eq!(
            hear(&mut talk, &subagent("started", "s1")),
            Output::default()
        );
        let all = sent(&hear(&mut talk, &over("u1", "completed", &Value::Null)));
        assert!(talk.leaves_work());
        assert_eq!(method(&all, "thread/read").unwrap()["threadId"], "child");
        (talk, all)
    };
    let status = |status: &str| json!({ "result": { "thread": { "status": { "type": status } } } });
    let (mut talk, all) = after_turn();
    answer(&mut talk, &all, "thread/read", status("active"));
    assert!(talk.leaves_work());
    hear(&mut talk, &subagent("completed", "s0"));
    assert!(talk.leaves_work(), "a turn before");
    hear(&mut talk, &subagent("completed", "s1"));
    assert!(!talk.leaves_work());

    for told in [
        status("idle"),
        json!({ "result": {} }),
        json!({ "error": { "code": -32600, "message": "thread not loaded" } }),
    ] {
        let (mut talk, all) = after_turn();
        answer(&mut talk, &all, "thread/read", told);
        assert!(!talk.leaves_work());
        assert_eq!(talk.awaits(), None);
    }
    let (mut talk, _) = after_turn();
    let closed = json!({ "method": "thread/closed", "params": { "threadId": "child" } });
    hear(&mut talk, &closed);
    assert!(!talk.leaves_work());
}

#[test]
fn a_stop_holds_for_the_subagents_of_the_turn() {
    let mut talk = working(Mode::Auto);
    hear(&mut talk, &subagent("started", "s1"));
    hear(
        &mut talk,
        &item("started", "child", &shell("c", "inProgress")),
    );
    talk.interrupt();
    let all = sent(&hear(&mut talk, &over("u1", "interrupted", &Value::Null)));
    let stopped = method(&all, "turn/interrupt").unwrap();
    assert_eq!(*stopped, json!({ "threadId": "child", "turnId": "s1" }));
    assert_eq!(method(&all, LIST).unwrap()["threadId"], "child");
    let runs = json!({ "result": terminals(&[("c", "7")], None) });
    let stops = answer(&mut talk, &all, LIST, runs);
    let params = method(&stops, TERMINATE).unwrap();
    assert_eq!(*params, json!({ "threadId": "child", "processId": "7" }));
}

#[test]
fn a_turn_that_the_reviewer_ends_has_failed() {
    let too_many = || {
        let text = "Rejected too many requests\u{202E}";
        over(
            "u1",
            "interrupted",
            &json!({ "message": text, "codexErrorInfo": "tooManyDenials", "additionalDetails": null }),
        )
    };
    let mut talk = working(Mode::Auto);
    let why = TurnEnd::Failed("Rejected too many requests⟨U+202E⟩".into());
    assert_eq!(hear(&mut talk, &too_many()).events, ended(why, Some("u1")));

    let mut talk = working(Mode::Auto);
    talk.interrupt();
    let events = hear(&mut talk, &too_many()).events;
    assert_eq!(
        events,
        ended(TurnEnd::Interrupted, Some("u1")),
        "the user was first"
    );
}

#[test]
fn a_call_that_the_reviewer_denied_says_why() {
    let reviewed = |status: &str, reason: &str| {
        json!({ "method": "item/autoApprovalReview/completed", "params": {
            "threadId": "t", "turnId": "u1", "reviewId": "r", "targetItemId": "c",
            "startedAtMs": 1, "completedAtMs": 2, "decisionSource": "agent",
            "review": { "status": status, "rationale": reason },
            "action": { "type": "command", "source": "shell", "command": "rm", "cwd": "/w" },
        } })
    };
    for (review, status, expected) in [
        (
            reviewed("denied", " It deletes all. "),
            "declined",
            Some("It deletes all."),
        ),
        (reviewed("denied", " "), "declined", None),
        (reviewed("approved", "Harmless"), "declined", None),
        (reviewed("denied", "Input only"), "failed", None),
    ] {
        let mut talk = working(Mode::Auto);
        hear(&mut talk, &item("started", "t", &shell("c", "inProgress")));
        assert_eq!(hear(&mut talk, &review), Output::default());
        let output = hear(&mut talk, &item("completed", "t", &shell("c", status)));
        let expected = Event::ToolFinished {
            id: "c".into(),
            failed: true,
            detail: expected.map(|reason| Detail::Denied(Excerpt::of(reason))),
        };
        assert_eq!(output.events, [expected]);
    }
}
