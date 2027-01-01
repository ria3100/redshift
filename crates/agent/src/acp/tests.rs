// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::path::{Component, Path, PathBuf};

use redshift_core::detail::Detail;
use redshift_core::timeline::ToolKind;

use super::*;
use crate::BotLaunch;
use crate::antigravity::Antigravity;
use crate::mcp::{Call as OwnCall, Memo, Wanted};

const REMEMBER_META: &str = "toolSummary";

/// Follows `..`, the links `/w/out` and `/w/hooks`, and the case of `/w`. Not sure about `/w/odd`.
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut real = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                real.pop();
            }
            part => real.push(part),
        }
        match real.to_str()? {
            "/W" => real = "/w".into(),
            "/w/out" => real = "/elsewhere".into(),
            "/w/hooks" => real = "/w/.git/hooks".into(),
            "/w/odd" => return None,
            _ => {}
        }
    }
    Some(real)
}

fn host(folder: &str) -> Host {
    Host {
        folder: folder.into(),
        executable: "/app/redshift".into(),
        protocol: 1,
        socket: "/run/tools".into(),
        token: "secret".into(),
        gate: "/run/gate/edits".into(),
        gate_files: "/run/gate/hooks".into(),
        resolve,
    }
}

fn launch(mode: Mode) -> Launch {
    Launch {
        conversation: None,
        resume: false,
        cut: None,
        mode,
        model: Some("small".into()),
        effort: Some("low".into()),
        bot: None,
        role: crate::Role::Session(redshift_core::delegation::Delegation::Off),
    }
}

fn bot(mode: Mode) -> Launch {
    let bot = BotLaunch {
        instructions: "Squawk".into(),
        memory: "- figs".into(),
        reads: vec!["/bots/parrot/skills".into()],
        locked: vec!["/bots".into()],
    };
    Launch {
        bot: Some(bot),
        ..launch(mode)
    }
}

fn sent(output: &Output) -> Vec<Value> {
    let parse = |line: &String| serde_json::from_str(line).unwrap();
    output.send.iter().map(parse).collect()
}

fn hear(acp: &mut Acp, message: &Value) -> Output {
    acp.handle(&message.to_string())
}

fn options(model: &str, effort: &str, mode: &str) -> Value {
    let option = |id: &str, current: &str, values: &[&str]| {
        let values: Vec<Value> = values
            .iter()
            .map(|value| json!({ "value": value, "name": value.to_uppercase() }))
            .collect();
        json!({ "id": id, "category": id, "type": "select", "currentValue": current, "options": values })
    };
    json!([
        option("model", model, &["big", "small"]),
        option("thought_level", effort, &["low", "high"]),
        option("mode", mode, &["default", "accept-edits", "auto", "plan"]),
    ])
}

fn hello(version: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "result": {
        "protocolVersion": 1,
        "agentInfo": { "name": "Antigravity ACP Server", "version": version },
    } })
}

fn answer(id: u64, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Goes on until the conversation is open. Returns what was sent and heard on the way.
fn open(acp: &mut Acp) -> (Vec<Value>, Vec<Event>) {
    let mut all = sent(&acp.start());
    let mut events = Vec::new();
    let mut state = ["big".to_owned(), "high".to_owned(), "default".to_owned()];
    let mut next = 0;
    while let Some(request) = all.get(next).cloned() {
        next += 1;
        let params = &request["params"];
        let result = match request["method"].as_str().unwrap() {
            "initialize" => hello("1.6.4")["result"].clone(),
            "session/set_config_option" => {
                let index = ["model", "thought_level", "mode"]
                    .iter()
                    .position(|id| params["configId"] == *id);
                state[index.unwrap()] = params["value"].as_str().unwrap().to_owned();
                json!({ "configOptions": options(&state[0], &state[1], &state[2]) })
            }
            "session/prompt" => break,
            _ => json!({
                "sessionId": "s",
                "configOptions": options(&state[0], &state[1], &state[2]),
            }),
        };
        let output = hear(acp, &answer(request["id"].as_u64().unwrap(), &result));
        all.extend(sent(&output));
        events.extend(output.events);
    }
    (all, events)
}

fn opened(launch: &Launch, folder: &str) -> Acp {
    let mut acp = Acp::talk(&Antigravity, launch, &host(folder));
    open(&mut acp);
    assert!(acp.stage == Stage::Open, "the conversation is open");
    acp
}

/// Says something. Returns the request's ID.
fn say(acp: &mut Acp, text: &str) -> u64 {
    let request = sent(&acp.prompt(None, text, &[])).remove(0);
    assert_eq!(request["method"], "session/prompt");
    request["id"].as_u64().unwrap()
}

fn update(update: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": update } })
}

fn text(text: &str, message: &str) -> Value {
    update(&json!({
        "sessionUpdate": "agent_message_chunk",
        "messageId": message,
        "content": { "type": "text", "text": text },
    }))
}

fn write(path: &str) -> Value {
    json!({
        "toolCallId": path, "name": "write_file", "kind": "edit", "status": "pending",
        "title": "File", "locations": [{ "path": path }],
        "rawInput": { "Path": path, "Content": "hi\n", "Overwrite": true },
        "content": [{ "type": "diff", "path": path, "newText": "hi\n" }],
    })
}

fn command(line: &str) -> Value {
    json!({
        "toolCallId": line, "name": "run_command", "kind": "execute", "status": "pending",
        "title": line,
        "rawInput": { "CommandLine": line, "WaitMsBeforeAsync": 5000, "toolSummary": "Try it" },
    })
}

fn asks(id: &str, call: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": {
        "sessionId": "s",
        "toolCall": call,
        "options": [
            { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
            { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
        ],
    } })
}

/// What becomes of a call: `allow`, `deny`, or `ask` with what can be allowed for the session.
fn verdict(acp: &mut Acp, call: &Value) -> (String, Vec<Scope>) {
    let output = hear(acp, &asks("7", call));
    if let [Event::ApprovalRequested(approval)] = &output.events[..] {
        assert_eq!(output.send, Vec::<String>::new());
        return ("ask".into(), approval.session_scope.clone());
    }
    let reply = sent(&output).remove(0);
    assert_eq!(reply["id"], "7");
    let option = reply["result"]["outcome"]["optionId"].as_str().unwrap();
    (option.to_owned(), Vec::new())
}

fn decided(acp: &mut Acp, call: &Value) -> String {
    verdict(acp, call).0
}

#[test]
fn a_conversation_is_opened_and_set_before_anything_is_said() {
    let mut acp = Acp::talk(&Antigravity, &launch(Mode::Auto), &host("/w"));
    assert_eq!(acp.prompt(None, "hi", &[]), Output::default(), "it is held");
    let (all, events) = open(&mut acp);
    let methods: Vec<&str> = all.iter().map(|m| m["method"].as_str().unwrap()).collect();
    let set = "session/set_config_option";
    assert_eq!(
        methods,
        ["initialize", "session/new", set, set, set, "session/prompt"]
    );
    assert_eq!(all[1]["params"]["cwd"], "/w");
    let servers = all[1]["params"]["mcpServers"].as_array().unwrap();
    assert_eq!(servers.len(), 1, "it can ask bots");
    assert_eq!(
        all[2]["params"],
        json!({ "sessionId": "s", "configId": "model", "value": "small" })
    );
    assert_eq!(all[4]["params"]["value"], "auto");
    assert_eq!(
        all[5]["params"]["prompt"],
        json!([{ "type": "text", "text": "hi" }])
    );
    let id = Some("s".to_owned());
    assert_eq!(events[0], Event::Ready { conversation: id });
    let model = |id: &str| Model {
        id: id.into(),
        name: id.to_uppercase(),
    };
    assert_eq!(events[1], Event::Models(vec![model("big"), model("small")]));
    assert_eq!(events[2], Event::Using("big".into()), "its default");
    assert!(matches!(&events[3], Event::Efforts(efforts) if efforts.len() == 2));
    assert_eq!(events[4..], [Event::Using("small".into())], "told once");
}

#[test]
fn a_conversation_goes_on_or_is_copied() {
    let resumed = Launch {
        conversation: Some("s".into()),
        resume: true,
        ..launch(Mode::Ask)
    };
    let mut acp = Acp::talk(&Antigravity, &resumed, &host("/w"));
    let (all, _) = open(&mut acp);
    assert_eq!(all[1]["method"], "session/resume");
    assert_eq!(all[1]["params"]["sessionId"], "s");

    let cut = Cut {
        conversation: "old".into(),
        at: "step-3".into(),
    };
    let mut copy = Acp::copy(&Antigravity, &cut, &host("/w"));
    let (all, events) = open(&mut copy);
    assert_eq!(all.len(), 2, "nothing is set or said");
    assert_eq!(all[1]["method"], "session/fork");
    assert_eq!(all[1]["params"]["sessionId"], "old");
    let message = &all[1]["params"]["_meta"]["jetbrains"]["air"]["fork"]["messageId"];
    assert_eq!(message, "step-3");
    assert_eq!(
        events,
        [Event::Ready {
            conversation: Some("s".into())
        }]
    );
}

/// One that was told to go on with "s" and could not resume it.
fn unresumed() -> (Acp, Output) {
    let resumed = Launch {
        conversation: Some("s".into()),
        resume: true,
        ..launch(Mode::Ask)
    };
    let mut acp = Acp::talk(&Antigravity, &resumed, &host("/w"));
    acp.start();
    hear(&mut acp, &hello("1.6.4"));
    acp.prompt(None, "hi", &[]);
    let output = hear(&mut acp, &refusal(2, -32603, "Failed to read session"));
    (acp, output)
}

fn refusal(id: u64, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[test]
fn only_loading_tells_that_a_conversation_is_gone() {
    let (mut acp, output) = unresumed();
    assert_eq!(output.events, []);
    let load = &sent(&output)[0];
    assert_eq!(load["method"], "session/load");
    assert_eq!(load["params"]["sessionId"], "s");
    assert_eq!(load["params"]["mcpServers"], json!([]), "it only looks");
    assert!(acp.awaits().is_some());
    let gone = hear(&mut acp, &refusal(3, -32002, "Session not found"));
    assert_eq!(gone.events, [Event::Broken(Trouble::NoConversation)]);

    let unread = Trouble::Refused("Failed to read session".into());
    for (code, trouble) in [(-32603, unread.clone()), (-32000, Trouble::SignedOut)] {
        let (mut acp, _) = unresumed();
        let output = hear(&mut acp, &refusal(3, code, "Disk"));
        assert_eq!(output.events, [Event::Broken(trouble)]);
    }

    let mut new = Acp::talk(&Antigravity, &launch(Mode::Ask), &host("/w"));
    new.start();
    hear(&mut new, &hello("1.6.4"));
    let output = hear(&mut new, &refusal(2, -32603, "Disk"));
    let refused = Trouble::Refused("Disk".into());
    assert_eq!(output.events, [Event::Broken(refused)], "nothing to load");
}

#[test]
fn what_a_loaded_conversation_repeats_is_not_new() {
    let (mut acp, _) = unresumed();
    for repeated in [
        json!({ "sessionUpdate": "user_message_chunk", "messageId": "m1",
                "content": { "type": "text", "text": "before" } }),
        json!({ "sessionUpdate": "agent_message_chunk", "messageId": "m2",
                "content": { "type": "text", "text": "old" } }),
        json!({ "sessionUpdate": "agent_thought_chunk", "messageId": "m3",
                "content": { "type": "text", "text": "hm" } }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "kind": "edit",
                "title": "Edit", "status": "pending" }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1",
                "status": "completed" }),
    ] {
        let heard = hear(&mut acp, &update(&repeated));
        assert_eq!(heard, Output::default(), "{repeated}");
    }
    let output = hear(&mut acp, &answer(3, &json!({ "sessionId": "s" })));
    let unread = Trouble::Refused("Failed to read session".into());
    assert_eq!(
        output.events,
        [Event::Broken(unread)],
        "it can be tried again"
    );
    assert_eq!(output.send, Vec::<String>::new());
}

#[test]
fn what_keeps_it_from_starting_is_told() {
    let broken = |messages: &[Value]| {
        let mut acp = Acp::talk(&Antigravity, &launch(Mode::Ask), &host("/w"));
        acp.start();
        let outputs = messages
            .iter()
            .map(|message| hear(&mut acp, message).events);
        match outputs.flatten().last() {
            Some(Event::Broken(trouble)) => trouble.clone(),
            other => panic!("trouble: {other:?}"),
        }
    };
    let old = Trouble::TooOld {
        found: Some("1.6.3".into()),
        needed: "1.6.4",
    };
    assert_eq!(broken(&[hello("1.6.3")]), old);
    let error = |id: u64, code: i32| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": "No" } });
    assert_eq!(
        broken(&[hello("1.6.4"), error(2, -32000)]),
        Trouble::SignedOut
    );
    let refused = Trouble::Refused("No".into());
    assert_eq!(broken(&[hello("1.6.4"), error(2, -32603)]), refused);
    let set = answer(
        2,
        &json!({ "sessionId": "s", "configOptions": options("big", "low", "default") }),
    );
    assert_eq!(
        broken(&[hello("1.6.4"), set.clone(), error(3, -32602)]),
        refused
    );
    let kept = answer(
        3,
        &json!({ "configOptions": options("big", "low", "default") }),
    );
    let kept = broken(&[hello("1.6.4"), set, kept]);
    assert_eq!(
        kept,
        Trouble::Refused("model: small".into()),
        "it says yes but does not"
    );
    let without = answer(
        2,
        &json!({ "sessionId": "s", "configOptions": [{
            "id": "model", "category": "model", "currentValue": "big",
            "options": [{ "value": "big", "name": "Big" }],
        }] }),
    );
    let gone = Trouble::NoModel("small".into());
    assert_eq!(broken(&[hello("1.6.4"), without]), gone);
}

#[test]
fn a_step_without_an_answer_is_given_up() {
    let mut acp = Acp::talk(&Antigravity, &launch(Mode::Ask), &host("/w"));
    acp.start();
    let (first, limit) = acp.awaits().unwrap();
    assert_eq!(limit, STEP_LIMIT);
    hear(&mut acp, &hello("1.6.4"));
    assert_eq!(acp.give_up(first), Output::default(), "it was answered");
    let (second, _) = acp.awaits().unwrap();
    assert_eq!(
        acp.give_up(second).events,
        [Event::Broken(Trouble::NoAnswer)]
    );
    assert_eq!(acp.awaits(), None);

    let mut acp = opened(&launch(Mode::Ask), "/w");
    say(&mut acp, "hi");
    assert_eq!(acp.awaits(), None, "a turn takes as long as it takes");
    assert_eq!(sent(&acp.interrupt())[0]["method"], "session/cancel");
    assert_eq!(acp.awaits(), None, "the user decides about that");
}

#[test]
fn odd_messages_do_not_hold_it_up() {
    let mut acp = opened(&launch(Mode::Ask), "/w");
    for line in [
        "",
        "Warning: slow",
        "[1]",
        "3",
        "{}",
        r#"{"id":99,"result":{}}"#,
    ] {
        assert_eq!(acp.handle(line), Output::default(), "{line}");
    }
    let unknown =
        json!({ "jsonrpc": "2.0", "id": "x", "method": "fs/read_text_file", "params": {} });
    let reply = sent(&hear(&mut acp, &unknown)).remove(0);
    assert_eq!(
        (&reply["id"], &reply["error"]["code"]),
        (&json!("x"), &json!(-32601))
    );
    let unknown = json!({ "jsonrpc": "2.0", "method": "news" });
    assert_eq!(hear(&mut acp, &unknown), Output::default());
}

#[test]
fn a_turn_is_over_when_no_message_waits() {
    let mut acp = opened(&launch(Mode::Ask), "/w");
    let first = say(&mut acp, "apple");
    let events = hear(&mut acp, &text("Wai", "step-1")).events;
    assert_eq!(events, [Event::TurnStarted, Event::Text("Wai".into())]);
    let second = say(&mut acp, "banana");
    let end = |input: u64| {
        json!({ "stopReason": "end_turn", "usage": {
            "inputTokens": input,
            "outputTokens": 30,
            "cachedReadTokens": 200,
            "cachedWriteTokens": 0,
            "thoughtTokens": 20,
        } })
    };
    let first = answer(first, &end(1));
    assert_eq!(hear(&mut acp, &first), Output::default());
    let events = hear(&mut acp, &text("banana", "step-2")).events;
    assert_eq!(events, [Event::TextEnd, Event::Text("banana".into())]);
    let ended = |how: TurnEnd, last: Option<&str>| Event::TurnEnded {
        how,
        last: last.map(str::to_owned).into(),
    };
    let both = Tokens {
        input: 6,
        cache_written: 0,
        cache_read: 400,
        output: 60,
    };
    assert_eq!(
        hear(&mut acp, &answer(second, &end(5))).events,
        [
            Event::TextEnd,
            Event::Spent(Some(both)),
            ended(TurnEnd::Done, Some("step-2"))
        ]
    );

    let third = say(&mut acp, "wait");
    acp.interrupt();
    let cancelled = json!({ "stopReason": "cancelled" });
    let events = hear(&mut acp, &answer(third, &cancelled)).events;
    let unknown = Event::Spent(None);
    assert_eq!(events, [unknown.clone(), ended(TurnEnd::Interrupted, None)]);

    let fourth = say(&mut acp, "go");
    let error = json!({ "jsonrpc": "2.0", "id": fourth, "error": { "code": -32603, "message": "No quota" } });
    let failed = TurnEnd::Failed("No quota".into());
    assert_eq!(
        hear(&mut acp, &error).events,
        [unknown, ended(failed, None)]
    );
}

#[test]
fn stopping_before_it_is_open_ends_the_turn_at_once() {
    let mut acp = Acp::talk(&Antigravity, &launch(Mode::Ask), &host("/w"));
    acp.start();
    acp.prompt(None, "hi", &[]);
    let output = acp.interrupt();
    assert!(matches!(
        output.events[..],
        [
            Event::Spent(None),
            Event::TurnEnded {
                how: TurnEnd::Interrupted,
                last: Last::AsBefore,
            }
        ]
    ));
    let (all, _) = open_from(&mut acp);
    assert!(
        all.iter().all(|m| m["method"] != "session/prompt"),
        "it is not said later"
    );
}

#[test]
fn it_is_as_before_until_a_message_is_sent() {
    let ended = |output: &Output| match output.events.last() {
        Some(Event::TurnEnded { last, .. }) => last.clone(),
        other => panic!("ended: {other:?}"),
    };
    let mut acp = opened(&launch(Mode::Ask), "/w");
    assert!(acp.is_as_before());
    let id = say(&mut acp, "hi");
    assert!(!acp.is_as_before(), "it may have arrived");
    let output = hear(&mut acp, &answer(id, &json!({ "stopReason": "cancelled" })));
    assert_eq!(ended(&output), Last::Unknown);
    assert!(acp.is_as_before(), "as it was at that end");

    let id = say(&mut acp, "go");
    hear(&mut acp, &text("Yes", "m1"));
    let output = hear(&mut acp, &answer(id, &json!({ "stopReason": "end_turn" })));
    assert_eq!(ended(&output), Last::At("m1".into()));

    let mut acp = Acp::talk(&Antigravity, &launch(Mode::Ask), &host("/w"));
    acp.start();
    acp.prompt(None, "hi", &[]);
    let (first, _) = acp.awaits().unwrap();
    acp.give_up(first);
    assert!(acp.is_as_before(), "it was held");
}

/// As [`open`], for one that was started.
fn open_from(acp: &mut Acp) -> (Vec<Value>, Vec<Event>) {
    let first = hear(acp, &hello("1.6.4"));
    let opened = json!({ "sessionId": "s", "configOptions": options("small", "low", "default") });
    let second = hear(acp, &answer(2, &opened));
    let mut all = sent(&first);
    all.extend(sent(&second));
    (all, second.events)
}

#[test]
fn edits_are_accepted_only_in_the_folder_and_not_where_they_run_commands() {
    let mut acp = opened(&launch(Mode::AcceptEdits), "/w");
    for path in [
        "/w/a.txt",
        "/w/new/b.txt",
        "/W/a.txt",
        "c.txt",
        "/w/x/../d.txt",
        "/w/.github/x",
    ] {
        assert_eq!(decided(&mut acp, &write(path)), "allow", "{path}");
    }
    let asked = [
        "/elsewhere/a",
        "/w/../a",
        "/w/out/a",
        "/w/odd",
        "/w",
        "/wide/a",
        "/w/.git",
        "/w/.git/hooks/pre-commit",
        "/w/.GIT/config",
        "/w/sub/.git",
        "/w/hooks/pre-commit",
        "/w/.g\u{200c}it/config",
        "/w/.agents/hooks.json",
        "/w/.gemini/settings.json",
    ];
    for path in asked {
        assert_eq!(
            verdict(&mut acp, &write(path)),
            ("ask".into(), vec![]),
            "{path}"
        );
    }
    let mut two = write("/w/a.txt");
    two["locations"] = json!([{ "path": "/w/a.txt" }, { "path": "/elsewhere/b" }]);
    assert_eq!(decided(&mut acp, &two), "ask", "one of two is outside");
    let mut none = write("/w/a.txt");
    none["locations"] = json!([]);
    none["content"] = json!([]);
    none["rawInput"] = json!({ "Content": "hi" });
    assert_eq!(decided(&mut acp, &none), "ask", "nobody knows where");
    let mut delete = write("/w/a.txt");
    delete["kind"] = json!("delete");
    assert_eq!(decided(&mut acp, &delete), "ask");
    assert_eq!(decided(&mut acp, &command("ls")), "ask");
}

#[test]
fn what_is_allowed_for_the_session_is_narrow() {
    let mut acp = opened(&launch(Mode::Ask), "/w");
    let same = |acp: &mut Acp, call: &Value| verdict(acp, call);
    let (asked, scope) = same(&mut acp, &command("cargo test"));
    assert_eq!((&*asked, &*scope), ("ask", &[Scope::SameCommand][..]));
    let reply = sent(&acp.answer("\"7\"", &Answer::AllowForSession)).remove(0);
    assert_eq!(reply["result"]["outcome"]["optionId"], "allow");
    assert_eq!(
        acp.answer("\"7\"", &Answer::Allow),
        Output::default(),
        "answered"
    );
    let mut again = command("cargo test");
    again["rawInput"][REMEMBER_META] = json!("Once more");
    assert_eq!(decided(&mut acp, &again), "allow");
    assert_eq!(decided(&mut acp, &command("cargo test && rm x")), "ask");
    again["rawInput"]["BypassSandbox"] = json!(true);
    assert_eq!(decided(&mut acp, &again), "ask", "it does more");

    let (asked, scope) = same(&mut acp, &write("/w/a.txt"));
    assert_eq!((&*asked, &*scope), ("ask", &[Scope::Edits][..]));
    acp.answer("\"7\"", &Answer::AllowForSession);
    assert_eq!(decided(&mut acp, &write("/w/b.txt")), "allow");
    assert_eq!(decided(&mut acp, &write("/w/.git/config")), "ask");
    assert_eq!(decided(&mut acp, &write("/w/out/b.txt")), "ask");
}

#[test]
fn full_access_is_the_apps_answer_and_questions_stay_the_users() {
    let mut acp = opened(&bot(Mode::Full), "/w");
    for call in [
        command("rm x"),
        write("/elsewhere/a"),
        write("/w/.git/config"),
    ] {
        assert_eq!(decided(&mut acp, &call), "allow", "{call}");
    }
    assert_eq!(decided(&mut acp, &write("/bots/parrot/SOUL.md")), "deny");
    let form = json!({ "type": "object", "properties": { "q1": { "type": "string", "title": "Which?" } } });
    let asks = json!({ "jsonrpc": "2.0", "id": 1, "method": "elicitation/create",
        "params": { "sessionId": "s", "mode": "form", "requestedSchema": form } });
    let output = hear(&mut acp, &asks);
    assert!(matches!(output.events[..], [Event::Asked(_)]));
    assert_eq!(output.send, Vec::<String>::new());
}

#[test]
fn a_bot_cannot_edit_its_own_files_in_any_mode() {
    for mode in Mode::ALL {
        let mut acp = opened(&bot(mode), "/w");
        for path in [
            "/bots/parrot/SOUL.md",
            "/BOTS/x",
            "/w/../bots/new/x",
            "../bots/x",
        ] {
            assert_eq!(decided(&mut acp, &write(path)), "deny", "{mode:?} {path}");
        }
        let mut two = write("/w/a.txt");
        two["content"] = json!([{ "type": "diff", "path": "/bots/x", "newText": "" }]);
        assert_eq!(decided(&mut acp, &two), "deny", "one of two is locked");
        let other = json!({
            "toolCallId": "m", "name": "mcp_files_put", "kind": "other", "rawInput": { "path": "/bots/x" },
        });
        assert_eq!(
            decided(&mut acp, &other),
            "deny",
            "nobody knows what it does"
        );
    }
    let mut acp = opened(&bot(Mode::Ask), "/w");
    let read = |path: &str| json!({ "toolCallId": "r", "name": "read_file", "kind": "read", "rawInput": { "Path": path } });
    assert_eq!(
        decided(&mut acp, &read("/bots/parrot/skills/a/SKILL.md")),
        "allow"
    );
    assert_eq!(decided(&mut acp, &read("/bots/other/SOUL.md")), "ask");
}

#[test]
fn an_edit_of_a_bots_file_that_was_not_asked_for_stops_it() {
    let mut acp = opened(&bot(Mode::Auto), "/w");
    say(&mut acp, "hi");
    let done = |path: &str| {
        let mut call = write(path);
        call["sessionUpdate"] = json!("tool_call_update");
        call["status"] = json!("completed");
        update(&call)
    };
    let broken = |events: &[Event]| events.iter().any(|event| matches!(event, Event::Broken(_)));
    assert!(!broken(&hear(&mut acp, &done("/w/a.txt")).events));
    let events = hear(&mut acp, &done("/bots/parrot/SOUL.md")).events;
    let trouble = Trouble::EditedBot("/bots/parrot/SOUL.md".into());
    assert_eq!(events.last(), Some(&Event::Broken(trouble)));
    assert_eq!(hear(&mut acp, &text("more", "step-9")), Output::default());
}

#[test]
fn a_bot_whose_files_are_in_the_folder_does_not_work_by_itself() {
    for folder in ["/", "/bots", "/bots/parrot"] {
        let mut acp = Acp::talk(&Antigravity, &bot(Mode::Auto), &host(folder));
        assert_eq!(
            acp.start().events,
            [Event::Broken(Trouble::ModeWithBot(Mode::Auto))],
            "{folder}"
        );
        let mut acp = opened(&bot(Mode::AcceptEdits), folder);
        assert_eq!(acp.set_mode(Mode::Auto), None, "{folder}");
        assert_eq!(decided(&mut acp, &write("/bots/parrot/SOUL.md")), "deny");
    }
    let mut acp = opened(&bot(Mode::Ask), "/w");
    let output = acp.set_mode(Mode::Auto).unwrap();
    assert_eq!(sent(&output)[0]["params"]["value"], "auto");
}

#[test]
fn a_mode_that_asks_less_than_wanted_is_taken_back() {
    let mut acp = opened(&launch(Mode::Ask), "/w");
    assert_eq!(
        acp.set_mode(Mode::AcceptEdits),
        Some(Output::default()),
        "only the app differs"
    );
    assert_eq!(decided(&mut acp, &write("/w/a")), "allow");
    acp.set_mode(Mode::Ask);
    assert_eq!(decided(&mut acp, &write("/w/a")), "ask");
    let changed = |mode: &str| {
        update(&json!({ "sessionUpdate": "current_mode_update", "currentModeId": mode }))
    };
    assert_eq!(
        hear(&mut acp, &changed("plan")),
        Output::default(),
        "it asks more"
    );
    let output = hear(&mut acp, &changed("auto"));
    assert_eq!(sent(&output)[0]["params"]["value"], "default");
}

fn memo(name: &str, id: &str, status: &str) -> Value {
    json!({
        "sessionUpdate": "tool_call_update", "toolCallId": id, "name": name, "kind": "other",
        "status": status, "title": "Run it", "rawInput": { "note": "I like figs", "toolSummary": "Save" },
    })
}

fn server_name(acp: &Acp) -> String {
    acp.server.as_ref().unwrap().name.clone()
}

#[test]
fn a_bot_remembers_through_the_relay() {
    let mut acp = Acp::talk(&Antigravity, &bot(Mode::Ask), &host("/w"));
    let (all, _) = open(&mut acp);
    let params = &all[1]["params"];
    let prompt = &params["_meta"]["antigravity"]["systemPrompt"]["append"];
    let server = params["mcpServers"][0].clone();
    let name = server_name(&acp);
    let expected =
        format!("Squawk\n\n- figs\n\nThe `remember` tool is the one of the server `{name}`.");
    assert_eq!(*prompt, json!(expected));
    assert_eq!(server["name"], name);
    assert_eq!(server["command"], "/app/redshift");
    assert_eq!(server["args"], json!(["--relay-tools", "/run/tools", "1"]));
    let token = json!([{ "name": "REDSHIFT_RELAY_TOKEN", "value": "secret" }]);
    assert_eq!(server["env"], token);
    let other = Acp::talk(&Antigravity, &bot(Mode::Ask), &host("/w"));
    assert_ne!(server_name(&other), name, "another one each time");

    let message = |id: u32, method: &str, params: &Value| {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
    };
    let list = acp.relayed(&message(1, "tools/list", &json!({})));
    assert_eq!((list.send.len(), list.relay.len()), (0, 1));
    let call = json!({ "name": "remember", "arguments": { "note": "I like figs" } });
    let called = acp.relayed(&message(2, "tools/call", &call));
    let memo = Memo {
        note: "I like figs".into(),
        topic: None,
        details: None,
    };
    let expected = OwnCall {
        id: "tool-2".into(),
        wanted: Wanted::Remember(memo),
    };
    assert_eq!(called.events, [Event::Called(expected)]);
    assert_eq!(called.relay, Vec::<String>::new(), "not before it is done");
    let done = acp.returned("tool-2", Ok("Kept."));
    assert!(done.relay[0].contains("Kept."));
    assert_eq!(acp.returned("tool-2", Ok("Kept.")), Output::default());
    let ready = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(acp.relayed(ready), Output::default());
}

#[test]
fn only_the_apps_own_tool_is_allowed_unasked() {
    let mut acp = opened(&bot(Mode::Ask), "/w");
    say(&mut acp, "I like figs");
    let own = format!("mcp_{}_remember", server_name(&acp));
    assert_eq!(decided(&mut acp, &memo(&own, "a", "pending")), "allow");
    for status in ["in_progress", "completed"] {
        let output = hear(&mut acp, &update(&memo(&own, "a", status)));
        let rows = output.events.iter();
        let rows = rows.filter(|event| {
            matches!(
                event,
                Event::ToolStarted { .. } | Event::ToolFinished { .. }
            )
        });
        assert_eq!(rows.count(), 0, "it is shown in another way");
    }
    // Of the user's or the project's settings, or of an earlier start.
    for name in [
        "mcp_redshift_remember",
        "mcp_redshift_0123_remember",
        "remember",
    ] {
        assert_eq!(
            decided(&mut acp, &memo(name, name, "pending")),
            "ask",
            "{name}"
        );
    }
}

#[test]
fn what_is_told_before_it_is_open_is_of_earlier_turns() {
    let mut acp = Acp::talk(&Antigravity, &bot(Mode::Ask), &host("/w"));
    acp.start();
    hear(&mut acp, &hello("1.6.4"));
    let own = format!("mcp_{}_remember", server_name(&acp));
    for message in [text("old", "step-1"), update(&memo(&own, "a", "completed"))] {
        assert_eq!(hear(&mut acp, &message), Output::default());
    }
}

#[test]
fn an_approval_shows_all_of_a_call() {
    let mut acp = opened(&launch(Mode::Ask), "/w");
    let mut call = command("touch a");
    call["rawInput"]["BypassSandbox"] = json!(true);
    let mut shown = |call: &Value| match hear(&mut acp, &asks("7", call)).events.remove(0) {
        Event::ApprovalRequested(approval) => approval,
        other => panic!("an approval: {other:?}"),
    };
    let approval = shown(&call);
    assert_eq!(approval.text, "touch a\nBypassSandbox: true");
    assert_eq!(
        (approval.kind, &*approval.detail),
        (ToolKind::Command, "touch a")
    );
    assert_eq!(approval.reason.as_deref(), Some("Try it"));
    let approval = shown(&write("/w/a.txt"));
    assert_eq!(approval.text, "/w/a.txt\n\n+ hi\n\nOverwrite: true");
    let mut edit = write("/w/a.txt");
    edit["rawInput"] = json!({ "Path": "/w/a.txt", "Target": "one\ntwo", "Replacement": "three" });
    edit["content"][0]["oldText"] = json!("one\ntwo");
    edit["content"][0]["newText"] = json!("three");
    assert_eq!(shown(&edit).text, "/w/a.txt\n\n- one\n- two\n+ three");
    let other = json!({ "toolCallId": "o", "name": "mcp_x_y", "kind": "other", "title": "Run it", "rawInput": { "a": 1 } });
    assert_eq!(shown(&other).text, "Run it\n\n{\n  \"a\": 1\n}");
}

#[test]
fn calls_show_what_came_of_them() {
    let mut acp = opened(&launch(Mode::Auto), "/w");
    say(&mut acp, "go");
    let mut finished = |mut call: Value, status: &str, more: Value| {
        call["sessionUpdate"] = json!("tool_call");
        hear(&mut acp, &update(&call));
        let mut done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": call["toolCallId"], "status": status });
        merge(done.as_object_mut().unwrap(), &more);
        match hear(&mut acp, &update(&done)).events.remove(0) {
            Event::ToolFinished { failed, detail, .. } => (failed, detail),
            other => panic!("the end of a call: {other:?}"),
        }
    };
    let ran = |code: i32| {
        let text = format!("Command exited with code {code}.\n\nCommand output:\nout\r\nerr\r\n");
        json!({
            "rawOutput": { "output": text, "exit_code": code },
            "content": [{ "type": "content", "content": { "type": "text", "text": text } }],
        })
    };
    let lines = |detail: Option<Detail>| match detail {
        Some(Detail::Text(text)) => text.start,
        other => panic!("a text: {other:?}"),
    };
    let (failed, detail) = finished(command("a"), "completed", ran(0));
    assert_eq!(
        (failed, lines(detail)),
        (false, vec!["out".to_owned(), "err".to_owned()])
    );
    let (failed, detail) = finished(command("b"), "completed", ran(3));
    assert!(failed, "it says so only in the code");
    assert_eq!(lines(detail)[0], "Command exited with code 3.");
    let (failed, detail) = finished(
        command("c"),
        "failed",
        json!({ "rawOutput": "permission denied" }),
    );
    assert_eq!(
        (failed, lines(detail)),
        (true, vec!["permission denied".to_owned()])
    );

    let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    let new = old.replace("8\n", "eight\n");
    let diff =
        json!({ "content": [{ "type": "diff", "path": "/w/a", "oldText": old, "newText": new }] });
    let (_, detail) = finished(write("/w/a"), "completed", diff);
    let Some(Detail::Patch(patch)) = detail else {
        panic!("a change");
    };
    assert_eq!((patch.hunks[0].old, patch.hunks[0].new), (5, 5));
    assert_eq!(
        patch.hunks[0].lines,
        [" 5", " 6", " 7", "-8", "+eight", " 9"]
    );
    let (_, detail) = finished(write("/w/new"), "completed", json!({}));
    let Some(Detail::Patch(patch)) = detail else {
        panic!("a new file");
    };
    assert_eq!(
        (patch.hunks[0].old, &*patch.hunks[0].lines),
        (0, &["+hi".to_owned()][..])
    );

    let read = json!({ "toolCallId": "r", "name": "read_file", "kind": "read", "locations": [{ "path": "/w/a" }] });
    let shown = json!({ "rawOutput": "Showing lines 2-3 of 9\ntwo\nthree" });
    let (_, detail) = finished(read, "completed", shown);
    assert_eq!(
        detail,
        Some(Detail::Read {
            first: 2,
            count: 2,
            total: 9
        })
    );
}

#[test]
fn questions_come_as_a_form() {
    let mut acp = opened(&launch(Mode::Ask), "/w");
    let schema = json!({ "type": "object", "properties": {
        "q1": { "type": "string", "title": "Which colour?", "oneOf": [
            { "const": "1", "title": "Red" }, { "const": "2", "title": "Blue" },
        ] },
        "q1_other": { "type": "string", "title": "Other" },
        "q2": { "type": "array", "title": "Which fruits?", "items": { "anyOf": [
            { "const": "1", "title": "Apple" }, { "const": "2", "title": "Pear" },
        ] } },
        "q2_other": { "type": "string", "title": "Other" },
    } });
    let asks = |schema: &Value| {
        json!({ "jsonrpc": "2.0", "id": 5, "method": "elicitation/create",
        "params": { "sessionId": "s", "mode": "form", "message": "2 questions", "requestedSchema": schema } })
    };
    let Event::Asked(inquiry) = hear(&mut acp, &asks(&schema)).events.remove(0) else {
        panic!("questions");
    };
    let texts: Vec<_> = inquiry
        .questions
        .iter()
        .map(|q| (&*q.text, q.choices.len(), q.multiple))
        .collect();
    assert_eq!(
        texts,
        [("Which colour?", 2, false), ("Which fruits?", 2, true)]
    );
    let own = Reply {
        taken: vec![],
        own: " green ".into(),
    };
    let both = Reply {
        taken: vec![0, 1],
        own: "fig".into(),
    };
    let reply = sent(&acp.answer_questions(&inquiry.id, Some(&[own, both]))).remove(0);
    assert_eq!(
        reply["result"],
        json!({ "action": "accept", "content": {
        "q1_other": "green", "q2_other": "fig", "q2": ["1", "2"],
    } })
    );
    assert_eq!(
        acp.answer_questions(&inquiry.id, None),
        Output::default(),
        "answered"
    );

    hear(&mut acp, &asks(&schema));
    let reply = sent(&acp.answer_questions("5", None)).remove(0);
    assert_eq!(reply["result"]["action"], "decline");
    let odd = json!({ "type": "object", "properties": { "n": { "type": "number" } } });
    let reply = sent(&hear(&mut acp, &asks(&odd))).remove(0);
    assert_eq!(
        reply["result"]["action"], "decline",
        "nothing that the app can ask"
    );

    say(&mut acp, "go");
    hear(&mut acp, &asks(&schema));
    let sent = sent(&acp.interrupt());
    assert_eq!(sent[0]["result"]["action"], "cancel");
    assert_eq!(sent[1]["method"], "session/cancel");
}

#[test]
fn it_tells_how_full_the_conversation_is() {
    let usage = |used: u64, size: u64| {
        update(&json!({ "sessionUpdate": "usage_update", "used": used, "size": size }))
    };
    let full = |used| {
        [Event::Context(Context {
            used,
            limit: 1000,
            compacts_at: None,
        })]
    };
    // One that goes on tells it before it is open.
    let mut acp = Acp::talk(&Antigravity, &launch(Mode::Ask), &host("/w"));
    acp.start();
    assert_eq!(hear(&mut acp, &usage(300, 1000)).events, full(300));

    let mut acp = opened(&launch(Mode::Ask), "/w");
    assert_eq!(hear(&mut acp, &usage(0, 1000)).events, [], "not known yet");
    assert_eq!(hear(&mut acp, &usage(300, 0)).events, []);
    assert_eq!(hear(&mut acp, &usage(900, 1000)).events, full(900));
    let less = hear(&mut acp, &usage(200, 1000)).events;
    assert_eq!(less, full(200), "a summary is not guessed from it");
}
