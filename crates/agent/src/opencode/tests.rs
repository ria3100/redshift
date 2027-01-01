// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The messages here were written by hand after the types of OpenCode 2.7.0, not recorded from it:
//! the OpenAPI document of the tag `v2.7.0`. The name of the type is beside each.

use std::path::{Path, PathBuf};

use redshift_core::delegation::{Delegation, REFUSED};
use redshift_core::detail::Detail;
use redshift_core::spent::Tokens;
use redshift_core::timeline::ToolKind;
use redshift_core::usage::Span;
use serde_json::{Value, json};

use super::rules::Fixed;
use super::*;
use crate::health::tests::program;
use crate::{
    Answer, Answered, Approval, BotLaunch, Connection, Context, Edits, Effort, Image, Last, Onward,
    Output, Reply, Retry, Role, Scope, TurnEnd,
};

const OWN: &str = "ses_1";
const CHILD: &str = "ses_2";
const LIMITS: &str = "/api/model?location%5Bdirectory%5D=%2Fw";

fn host() -> Host {
    Host {
        folder: "/w".into(),
        executable: "/app/redshift".into(),
        protocol: 1,
        socket: "/run/tools".into(),
        token: "secret".into(),
        gate: "/run/gate/edits".into(),
        gate_files: "/run/gate/hooks".into(),
        resolve: |path: &Path| Some(PathBuf::from(path)),
    }
}

fn launch(mode: Mode) -> Launch {
    Launch {
        conversation: None,
        resume: false,
        cut: None,
        mode,
        model: Some("acme/big/one".into()),
        effort: Some("high".into()),
        bot: None,
        role: Role::Session(Delegation::Off),
    }
}

fn resumed(mode: Mode) -> Launch {
    Launch {
        conversation: Some(OWN.into()),
        resume: true,
        ..launch(mode)
    }
}

fn sent(output: &Output) -> Vec<Value> {
    let parse = |line: &String| serde_json::from_str(line).unwrap();
    output.send.iter().map(parse).collect()
}

/// What was asked of the server, as `METHOD path`.
fn asked(output: &Output) -> Vec<String> {
    let line = |request: &Value| {
        let part = |key: &str| request[key].as_str().unwrap().to_owned();
        format!("{} {}", part("method"), part("path"))
    };
    sent(output).iter().map(line).collect()
}

fn event(talk: &mut Talk, kind: &str, data: &Value) -> Output {
    let event = json!({ "id": "evt_1", "created": 1, "type": kind, "data": data });
    talk.handle(&json!({ "event": event }).to_string())
}

fn own(talk: &mut Talk, kind: &str, data: &Value) -> Output {
    of(talk, OWN, kind, data)
}

fn of(talk: &mut Talk, session: &str, kind: &str, data: &Value) -> Output {
    let mut data = data.clone();
    data["sessionID"] = json!(session);
    event(talk, &format!("session.{kind}"), &data)
}

fn reply(talk: &mut Talk, request: &Value, status: u64, body: &Value) -> Output {
    let answer = json!({ "id": request["id"], "status": status, "body": body });
    talk.handle(&answer.to_string())
}

/// `SessionNotFoundError` and others
fn error(tag: &str) -> Value {
    json!({ "_tag": tag, "message": "It did not work" })
}

/// `Session.Info`, as far as it is read.
fn session(permissions: &Value) -> Value {
    json!({ "data": {
        "id": OWN, "permissions": permissions,
        "model": { "providerID": "acme", "id": "big/one", "variant": "high" },
    } })
}

/// The permissions of the agent `build`, as in the documentation.
fn build() -> Vec<Value> {
    vec![
        rule("*", "*", "allow"),
        rule("read", "*.env", "ask"),
        rule("read", "*.env.*", "ask"),
        rule("read", "*.env.example", "allow"),
        rule("question", "*", "allow"),
    ]
}

/// Those of `explore`, as far as the tests need them.
fn explore() -> Vec<Value> {
    let mut all = build();
    all.push(rule("*", "*", "deny"));
    all.extend(["shell", "grep", "read"].map(|action| rule(action, "*", "allow")));
    all
}

fn rules(mode: Mode, agent: &[Value]) -> Value {
    rules::rules(mode, agent, &Fixed::default())
}

/// The rules of the user's conversation.
fn given(talk: &Talk, mode: Mode) -> Value {
    with_tools(talk, rules(mode, &build()), "allow")
}

/// Those of a subagent.
fn lent(talk: &Talk, mode: Mode, agent: &[Value]) -> Value {
    with_tools(talk, rules(mode, agent), "deny")
}

fn with_tools(talk: &Talk, mut rules: Value, effect: &str) -> Value {
    let tools = format!("{}_*", talk.server().unwrap().name);
    let all = rules.as_array_mut().unwrap();
    all.push(rule(&tools, "*", effect));
    rules
}

/// Of `Agent.Info`, as far as it is read. The default one comes first.
fn agents() -> Value {
    json!({ "data": [
        { "id": "build", "permissions": build() }, { "id": "explore", "permissions": explore() },
    ] })
}

/// Answers the first steps. Returns what opens the conversation.
fn greeted(talk: &mut Talk) -> Value {
    let info = sent(&talk.start()).remove(0);
    let steps = sent(&reply(talk, &info, 200, &json!({ "version": "2.7.0" })));
    let [tools, list] = &steps[..] else {
        panic!("{steps:?}");
    };
    assert_eq!(tools["method"], "PUT");
    assert_eq!(reply(talk, tools, 204, &Value::Null), Output::default());
    sent(&reply(talk, list, 200, &agents())).remove(0)
}

/// Answers each step until the conversation is open. Returns what was sent and heard on the way.
fn open(talk: &mut Talk) -> (Vec<Value>, Vec<Event>) {
    let mut all = sent(&talk.start());
    let mut events = Vec::new();
    let mut permissions = Value::Null;
    let mut next = 0;
    while let Some(request) = all.get(next).cloned() {
        next += 1;
        if request["body"]["permissions"].is_array() {
            permissions = request["body"]["permissions"].clone();
        }
        let (method, path) = (&request["method"], request["path"].as_str().unwrap());
        let body = match path {
            "/api/info" => json!({ "version": "2.7.0" }),
            _ if path.starts_with("/api/agent?") => agents(),
            _ if path.starts_with("/api/model/default?") => {
                json!({ "data": model("acme", "small", &[]) })
            }
            _ if path.ends_with("/prompt") => continue,
            _ if path.starts_with("/api/model?") => json!({ "data": [] }),
            _ if ["PUT", "PATCH", "DELETE"].contains(&method.as_str().unwrap()) => Value::Null,
            _ if path.ends_with("/model") => Value::Null,
            _ => session(&permissions),
        };
        let output = reply(talk, &request, 200, &body);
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

/// Says something and has the server take it as the message `id`.
fn say(talk: &mut Talk, id: &str) -> Output {
    let output = talk.prompt(None, "Go", &[]);
    let request = &sent(&output)[0];
    assert_eq!(request["path"], "/api/session/ses_1/prompt");
    reply(talk, request, 200, &json!({ "data": { "id": id } }))
}

/// A conversation with a turn that runs.
fn working(mode: Mode) -> Talk {
    let mut talk = opened(mode);
    say(&mut talk, "msg_1");
    let output = own(&mut talk, "execution.started", &json!({}));
    assert_eq!(output.events, [Event::TurnStarted]);
    own(&mut talk, "inbox.delivered", &json!({ "inboxID": "msg_1" }));
    talk
}

fn called(talk: &mut Talk, session: &str, id: &str, name: &str, input: &Value) -> Output {
    of(
        talk,
        session,
        "tool.input.started",
        &json!({ "id": id, "name": name }),
    );
    of(
        talk,
        session,
        "tool.called",
        &json!({ "id": id, "input": input }),
    )
}

/// `Permission.Request`
fn permission(session: &str, action: &str, resources: &[&str], metadata: &Value) -> Value {
    json!({
        "id": "per_1", "sessionID": session, "action": action, "resources": resources,
        "metadata": metadata, "source": { "type": "tool", "messageID": "msg_2", "id": "call_1" },
    })
}

fn approval(output: &Output) -> &Approval {
    match &output.events[..] {
        [Event::ApprovalRequested(approval)] => approval,
        other => panic!("{other:?}"),
    }
}

/// What the only request says, which has to be an answer to the permission.
fn verdict(output: &Output) -> Value {
    let requests = sent(output);
    assert_eq!(requests.len(), 1, "{requests:?}");
    let path = requests[0]["path"].as_str().unwrap();
    assert!(path.ends_with("/permission/per_1/reply"), "{path}");
    requests[0]["body"].clone()
}

fn ended(how: TurnEnd, last: Option<&str>) -> Vec<Event> {
    let last = last.map(str::to_owned).into();
    vec![Event::Spent(None), Event::TurnEnded { how, last }]
}

fn file(name: &str) -> Value {
    let patch = format!("Index: {name}\n===\n--- {name}\n+++ {name}\n@@ -1 +1 @@\n-old\n+new\n");
    json!({ "file": name, "patch": patch, "status": "modified", "additions": 1, "deletions": 1 })
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": resource, "effect": effect })
}

/// What decides about it, as OpenCode's `permission/policy.ts` does.
fn effect<'a>(rules: &'a Value, action: &str, resource: &str) -> &'a str {
    let fits = |text: &str, pattern: &Value| {
        let pattern = pattern.as_str().unwrap();
        match pattern.split('*').collect::<Vec<_>>()[..] {
            [whole] => text == whole,
            [start, end] => {
                text.len() >= start.len() + end.len()
                    && text.starts_with(start)
                    && text.ends_with(end)
            }
            ["", middle, ""] => text.contains(middle),
            [start, middle, ""] => text
                .strip_prefix(start)
                .is_some_and(|rest| rest.contains(middle)),
            _ => panic!("{pattern}"),
        }
    };
    let mut from_last = rules.as_array().unwrap().iter().rev();
    let decides = from_last
        .find(|rule| fits(action, &rule["action"]) && fits(resource, &rule["resource"]))
        .unwrap();
    decides["effect"].as_str().unwrap()
}

#[test]
fn each_mode_has_its_rules() {
    let table = [
        ("read", "a.rs", "allow"),
        ("read", ".env", "ask"),
        ("read", "x/.env.local", "ask"),
        ("read", ".env.example", "allow"),
        ("glob", "*.rs", "allow"),
        ("grep", "x", "allow"),
        ("question", "*", "allow"),
        ("todowrite", "*", "allow"),
        ("skill", "x", "allow"),
        ("subagent", "explore", "allow"),
        ("execute", "*", "allow"),
        ("shell", "ls", "ask"),
        ("edit", "a.rs", "ask"),
        ("external_directory", "/x/*", "ask"),
        ("webfetch", "https://example.com", "ask"),
        ("websearch", "x", "ask"),
        ("docs_search", "*", "ask"),
        ("unknown_plugin_tool", "*", "ask"),
        ("automation_create", "*", "deny"),
    ];
    // Also before the agents are known.
    for agent in [build(), Vec::new()] {
        for (action, resource, expected) in table {
            for mode in [Mode::Ask, Mode::Auto, Mode::AcceptEdits] {
                let rules = rules(mode, &agent);
                assert_eq!(
                    effect(&rules, action, resource),
                    expected,
                    "{action} {mode:?}"
                );
            }
            let expected = if expected == "deny" { "deny" } else { "allow" };
            let rules = rules(Mode::Full, &agent);
            assert_eq!(effect(&rules, action, resource), expected, "{action}");
        }
    }
    assert!(!OpenCode.abilities().modes.contains(&Mode::Auto));
}

#[test]
fn what_the_user_denies_stays_denied() {
    let mut agent = build();
    agent.extend([
        rule("read", "secrets/*", "deny"),
        rule("read", "notes/*", "ask"),
        rule("shell", "*", "deny"),
        rule("shell", "git status*", "allow"),
        rule("docs_*", "*", "allow"),
        rule("edit", "vendor/*", "deny"),
    ]);
    for (action, resource, asking, full) in [
        ("read", "secrets/a", "deny", "deny"),
        ("read", "notes/a", "ask", "allow"),
        ("read", "a.rs", "allow", "allow"),
        ("shell", "git push", "deny", "deny"),
        ("shell", "git status", "ask", "allow"),
        ("docs_search", "*", "ask", "allow"),
        ("edit", "vendor/a", "deny", "deny"),
    ] {
        for mode in [Mode::Ask, Mode::AcceptEdits] {
            assert_eq!(
                effect(&rules(mode, &agent), action, resource),
                asking,
                "{action}"
            );
        }
        assert_eq!(
            effect(&rules(Mode::Full, &agent), action, resource),
            full,
            "{action}"
        );
    }
    let explore = rules(Mode::Full, &explore());
    assert_eq!(effect(&explore, "edit", "a.rs"), "deny");
    assert_eq!(effect(&explore, "read", "a.rs"), "allow");
    let explore = rules(Mode::Ask, &self::explore());
    assert_eq!(effect(&explore, "edit", "a.rs"), "deny");
    assert_eq!(effect(&explore, "shell", "ls"), "ask");
}

#[test]
fn each_conversation_gets_the_rules_of_its_agent() {
    let mut talk = working(Mode::Ask);
    let child =
        json!({ "parentID": OWN, "agent": "explore", "permissions": given(&talk, Mode::Ask) });
    let output = of(&mut talk, CHILD, "created", &child);
    assert_eq!(asked(&output), ["PATCH /api/session/ses_2"]);
    let expected = lent(&talk, Mode::Ask, &explore());
    assert_eq!(sent(&output)[0]["body"]["permissions"], expected);

    // The user changed the settings.
    let output = event(&mut talk, "agent.updated", &json!({}));
    let mut strict = build();
    strict.push(rule("read", "*", "deny"));
    let list = json!({ "data": [
        { "id": "build", "permissions": strict }, { "id": "explore", "permissions": explore() },
    ] });
    let output = reply(&mut talk, &sent(&output)[0], 200, &list);
    assert_eq!(asked(&output), ["PATCH /api/session/ses_1"]);
    assert_eq!(
        sent(&output)[0]["body"]["permissions"],
        with_tools(&talk, rules(Mode::Ask, &strict), "allow")
    );
}

#[test]
fn a_new_conversation_gets_its_rules_and_model() {
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    let (all, events) = open(&mut talk);
    assert_eq!(all.len(), 5);
    assert_eq!(all[0]["path"], "/api/info");
    assert_eq!(all[2]["path"], "/api/agent?location%5Bdirectory%5D=%2Fw");
    assert_eq!(all[3]["path"], "/api/session");
    assert_eq!(
        all[3]["body"],
        json!({
            "location": { "directory": "/w" }, "permissions": given(&talk, Mode::Ask),
            "model": { "providerID": "acme", "id": "big/one", "variant": "high" },
        })
    );
    assert_eq!(all[4]["path"], LIMITS);
    let conversation = Some(OWN.to_owned());
    let using = Event::Using("acme/big/one".into());
    assert_eq!(events, [Event::Ready { conversation }, using]);
    assert!(talk.awaits().is_none());
}

#[test]
fn an_effort_alone_goes_with_the_default_model() {
    let mut launch = launch(Mode::Ask);
    launch.model = None;
    let (all, _) = open(&mut Talk::new(&launch, &host()));
    let default = "/api/model/default?location%5Bdirectory%5D=%2Fw";
    assert_eq!(all[3]["path"], default);
    let model = json!({ "providerID": "acme", "id": "small", "variant": "high" });
    assert_eq!(all[4]["body"]["model"], model);
    launch.effort = None;
    let (all, _) = open(&mut Talk::new(&launch, &host()));
    assert_eq!(all.len(), 5);
    assert!(all[3]["body"]["model"].is_null());
}

#[test]
fn a_conversation_goes_on_with_the_rules_of_now() {
    let mut talk = Talk::new(&resumed(Mode::AcceptEdits), &host());
    let (all, events) = open(&mut talk);
    let steps: Vec<_> = all[3..]
        .iter()
        .map(|sent| (&sent["method"], &sent["path"]))
        .collect();
    assert_eq!(
        json!(steps),
        json!([
            ["PATCH", "/api/session/ses_1"],
            ["POST", "/api/session/ses_1/model"],
            ["GET", "/api/session/ses_1"],
            [
                "DELETE",
                "/api/experimental/session/ses_1/instructions/entries/redshift"
            ],
            [
                "DELETE",
                "/api/experimental/session/ses_1/instructions/entries/redshift-tools"
            ],
            ["GET", LIMITS],
        ])
    );
    assert_eq!(
        all[3]["body"]["permissions"],
        given(&talk, Mode::AcceptEdits)
    );
    assert!(matches!(events[0], Event::Ready { .. }));
}

#[test]
fn a_conversation_with_other_rules_is_not_used() {
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    talk.prompt(None, "Go", &[]);
    let create = greeted(&mut talk);
    let other = session(&given(&talk, Mode::Full));
    let output = reply(&mut talk, &create, 200, &other);
    assert!(matches!(
        output.events[..],
        [Event::Broken(Trouble::Refused(_))]
    ));
    assert_eq!(output.send, [""; 0]);
    assert_eq!(talk.prompt(None, "Go", &[]).send, [""; 0]);
}

#[test]
fn what_keeps_it_from_starting_is_told() {
    let hello = |launch: &Launch, version: &str| {
        let mut talk = Talk::new(launch, &host());
        let info = sent(&talk.start()).remove(0);
        let mut output = reply(&mut talk, &info, 200, &json!({ "version": version }));
        if let Some(list) = sent(&output).last() {
            output = reply(&mut talk, list, 200, &agents());
        }
        (talk, output)
    };
    let (_, output) = hello(&launch(Mode::Ask), "2.6.7");
    let found = Some("2.6.7".to_owned());
    let old = Trouble::TooOld {
        found,
        needed: OLDEST_NAME,
    };
    assert_eq!(output.events, [Event::Broken(old)]);

    let (mut talk, output) = hello(&resumed(Mode::Ask), "2.7.0");
    let gone = reply(
        &mut talk,
        &sent(&output)[0],
        404,
        &error("SessionNotFoundError"),
    );
    assert_eq!(gone.events, [Event::Broken(Trouble::NoConversation)]);

    let (mut talk, output) = hello(&launch(Mode::Ask), "2.7.0");
    let refused = reply(
        &mut talk,
        &sent(&output)[0],
        404,
        &error("LocationNotFoundError"),
    );
    let trouble = Trouble::Refused("It did not work".into());
    assert_eq!(refused.events, [Event::Broken(trouble)]);

    let mut odd = launch(Mode::Ask);
    odd.model = Some("one".into());
    let (_, output) = hello(&odd, "2.7.0");
    assert_eq!(
        output.events,
        [Event::Broken(Trouble::NoModel("one".into()))]
    );

    let (mut talk, _) = hello(&launch(Mode::Ask), "2.7.0");
    let (awaited, _) = talk.awaits().unwrap();
    assert_eq!(talk.give_up(awaited + 1), Output::default());
    assert_eq!(
        talk.give_up(awaited).events,
        [Event::Broken(Trouble::NoAnswer)]
    );
}

#[test]
fn it_is_as_before_until_a_message_is_sent() {
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    talk.start();
    talk.prompt(None, "Go", &[]);
    let (awaited, _) = talk.awaits().unwrap();
    talk.give_up(awaited);
    assert!(talk.is_as_before(), "it was held");

    let mut talk = working(Mode::Ask);
    assert!(!talk.is_as_before());
    say(&mut talk, "msg_9");
    own(&mut talk, "execution.succeeded", &json!({}));
    assert!(!talk.is_as_before(), "the other one is on its way");
    own(&mut talk, "execution.started", &json!({}));
    own(&mut talk, "inbox.delivered", &json!({ "inboxID": "msg_9" }));
    own(&mut talk, "execution.succeeded", &json!({}));
    assert!(talk.is_as_before());
}

#[test]
fn a_changed_mode_holds_at_once_and_for_subagents() {
    let mut talk = working(Mode::Full);
    let child = json!({ "parentID": OWN, "permissions": lent(&talk, Mode::Full, &build()) });
    assert_eq!(of(&mut talk, CHILD, "created", &child).send, [""; 0]);
    let output = talk.set_mode(Mode::Ask).unwrap();
    assert_eq!(
        asked(&output),
        ["PATCH /api/session/ses_1", "PATCH /api/session/ses_2"]
    );
    let requests = sent(&output);
    let told = |index: usize| &requests[index]["body"]["permissions"];
    assert_eq!(*told(0), given(&talk, Mode::Ask));
    assert_eq!(*told(1), lent(&talk, Mode::Ask, &build()));
    let gone = error("SessionNotFoundError");
    assert_eq!(
        reply(&mut talk, &requests[1], 404, &gone),
        Output::default()
    );
    let output = reply(&mut talk, &requests[0], 500, &Value::Null);
    let trouble = Trouble::Refused("HTTP 500".into());
    assert_eq!(output.events, [Event::Broken(trouble)]);
}

#[test]
fn a_subagent_that_keeps_looser_rules_ends_the_conversation() {
    let mut talk = working(Mode::Ask);
    let child = json!({ "parentID": OWN, "permissions": given(&talk, Mode::Full) });
    let output = of(&mut talk, CHILD, "created", &child);
    assert_eq!(asked(&output), ["PATCH /api/session/ses_2"]);
    let output = reply(&mut talk, &sent(&output)[0], 500, &Value::Null);
    assert!(matches!(
        output.events[..],
        [Event::Broken(Trouble::Refused(_))]
    ));
}

#[test]
fn a_changed_mode_is_not_told_to_a_conversation_that_is_over() {
    let mut talk = working(Mode::Ask);
    let output = talk.set_mode(Mode::Full).unwrap();
    let output = reply(&mut talk, &sent(&output)[0], 500, &error("UnknownError"));
    assert!(matches!(output.events[..], [Event::Broken(_)]));
    assert_eq!(talk.set_mode(Mode::Ask), Some(Output::default()));
}

#[test]
fn the_mode_can_change_while_the_conversation_opens() {
    let mut talk = Talk::new(&launch(Mode::Full), &host());
    let create = greeted(&mut talk);
    talk.prompt(None, "Go", &[]);
    assert_eq!(talk.set_mode(Mode::Ask).unwrap().send, [""; 0]);
    let full = session(&given(&talk, Mode::Full));
    let output = reply(&mut talk, &create, 200, &full);
    let steps = [
        "PATCH /api/session/ses_1",
        "POST /api/session/ses_1/prompt",
        &format!("GET {LIMITS}"),
    ];
    assert_eq!(asked(&output), steps, "the stricter rules come first");
    assert_eq!(
        sent(&output)[0]["body"]["permissions"],
        given(&talk, Mode::Ask)
    );
}

#[test]
fn a_message_goes_with_its_material_and_images() {
    let mut talk = opened(Mode::Ask);
    let image = Image {
        kind: "image/png",
        data: "QQ==".into(),
    };
    let output = talk.prompt(Some("About this"), "Go", &[image]);
    assert_eq!(
        sent(&output)[0]["body"],
        json!({
            "text": "About this\n\nGo", "delivery": "steer",
            "files": [{ "uri": "data:image/png;base64,QQ==" }],
        })
    );
}

#[test]
fn text_and_tools_are_told_in_their_order() {
    let mut talk = working(Mode::Full);
    let step = json!({
        "assistantMessageID": "msg_2", "model": { "providerID": "acme", "id": "small" },
    });
    let output = own(&mut talk, "step.started", &step);
    assert_eq!(output.events, [Event::Using("acme/small".into())]);
    let text = |key: &str, text: &str| {
        let mut data = json!({ "assistantMessageID": "msg_2", "ordinal": 0 });
        data[key] = json!(text);
        data
    };
    let output = own(&mut talk, "text.delta", &text("delta", "Hel"));
    assert_eq!(output.events, [Event::Text("Hel".into())]);
    let output = own(&mut talk, "text.ended", &text("text", "Hello"));
    assert_eq!(output.events, [Event::TextEnd]);
    let output = own(&mut talk, "text.ended", &text("text", "Whole"));
    assert_eq!(output.events, [Event::Text("Whole".into()), Event::TextEnd]);

    let output = called(
        &mut talk,
        OWN,
        "call_1",
        "shell",
        &json!({ "command": "ls" }),
    );
    let started = Event::ToolStarted {
        id: "call_1".into(),
        name: "shell".into(),
        kind: ToolKind::Command,
        detail: "ls".into(),
    };
    assert_eq!(output.events, [started]);
    let content = json!([{ "type": "text", "text": "a" }]);
    let done = json!({ "id": "call_1", "content": content, "metadata": { "exit": 2 } });
    let output = own(&mut talk, "tool.success", &done);
    let [
        Event::ToolFinished {
            failed: true,
            detail: Some(Detail::Text(_)),
            ..
        },
    ] = &output.events[..]
    else {
        panic!("{output:?}");
    };

    let tokens = json!({
        "input": 1, "output": 2, "reasoning": 3, "cache": { "read": 4, "write": 5 },
    });
    let ended = json!({ "assistantMessageID": "msg_2", "tokens": tokens });
    own(&mut talk, "step.ended", &ended);
    own(&mut talk, "step.ended", &ended);
    let output = own(&mut talk, "execution.succeeded", &json!({}));
    let spent = Tokens {
        input: 2,
        output: 10,
        cache_read: 8,
        cache_written: 10,
    };
    let last = Last::At("msg_2".into());
    let over = Event::TurnEnded {
        how: TurnEnd::Done,
        last,
    };
    assert_eq!(output.events, [Event::Spent(Some(spent)), over]);
    assert_eq!(talk.onward(), Onward::Nothing);
    let titled = own(&mut talk, "renamed", &json!({ "title": "Listing" }));
    assert_eq!(titled.events, [Event::Titled("Listing".into())]);
}

#[test]
fn a_change_of_files_is_told_as_a_patch() {
    let mut talk = working(Mode::Full);
    let patch = json!({ "patchText": "*** Begin Patch\n*** Update File: a.rs\n" });
    let output = called(&mut talk, OWN, "call_1", "patch", &patch);
    let [
        Event::ToolStarted {
            kind: ToolKind::Edit,
            detail,
            ..
        },
    ] = &output.events[..]
    else {
        panic!("{output:?}");
    };
    assert_eq!(detail, "a.rs");
    let done = json!({ "id": "call_1", "content": [], "metadata": { "files": [file("a.rs")] } });
    let output = own(&mut talk, "tool.success", &done);
    assert!(matches!(
        output.events[..],
        [Event::ToolFinished {
            failed: false,
            detail: Some(Detail::Patch(_)),
            ..
        }]
    ));
    called(&mut talk, OWN, "call_2", "edit", &json!({ "path": "b.rs" }));
    let failed = json!({ "id": "call_2", "error": { "type": "unknown", "message": "No" } });
    let output = own(&mut talk, "tool.failed", &failed);
    assert!(matches!(
        output.events[..],
        [Event::ToolFinished {
            failed: true,
            detail: Some(Detail::Text(_)),
            ..
        }]
    ));
}

#[test]
fn a_command_is_asked_about() {
    let mut talk = working(Mode::Ask);
    let input = json!({ "command": "make && ls", "workdir": "/tmp" });
    called(&mut talk, OWN, "call_1", "shell", &input);
    let asks = permission(OWN, "shell", &["make", "ls"], &json!({}));
    let output = event(&mut talk, "permission.asked", &asks);
    let shown = approval(&output);
    assert_eq!(
        (&*shown.detail, shown.kind),
        ("make && ls", ToolKind::Command)
    );
    assert_eq!(shown.text, "make && ls\n\nworkdir: \"/tmp\"");
    assert_eq!(shown.session_scope, [Scope::SameCommand]);
    let output = talk.answer("per_1", &Answer::AllowForSession);
    let once = json!({ "decision": "once" });
    assert_eq!(verdict(&output), once, "never for the whole project");
    assert_eq!(talk.answer("per_1", &Answer::Deny), Output::default());

    let output = event(&mut talk, "permission.asked", &asks);
    assert_eq!(output.events, []);
    assert_eq!(verdict(&output), once);

    // The same call goes to another folder, which is another question.
    let outside = permission(OWN, "external_directory", &["/tmp/*"], &json!({}));
    let output = event(&mut talk, "permission.asked", &outside);
    let shown = approval(&output);
    assert!(
        shown
            .text
            .starts_with("external_directory: /tmp/*\n\nmake && ls")
    );
    let output = talk.answer("per_1", &Answer::Deny);
    let denied = verdict(&output);
    assert_eq!(denied["decision"], "reject");
    assert!(
        denied["message"].is_string(),
        "without words the turn would stop"
    );
}

#[test]
fn what_has_to_be_asked_each_time_is() {
    let mut talk = working(Mode::Ask);
    called(
        &mut talk,
        OWN,
        "call_1",
        "shell",
        &json!({ "command": "ls" }),
    );
    let metadata = json!({ "required": true, "reason": "Policy" });
    let asks = permission(OWN, "shell", &["ls"], &metadata);
    let output = event(&mut talk, "permission.asked", &asks);
    let shown = approval(&output);
    assert_eq!(shown.reason.as_deref(), Some("Policy"));
    assert_eq!(shown.session_scope, []);
    talk.answer("per_1", &Answer::AllowForSession);
    let output = event(&mut talk, "permission.asked", &asks);
    approval(&output);
}

#[test]
fn a_request_that_cannot_be_shown_for_what_it_is_is_refused() {
    let mut half = file("a.rs");
    half["patch"] = Value::Null;
    let requests = [
        permission(OWN, "shell", &["ls"], &json!({})),
        permission(OWN, "edit", &["a.rs"], &json!({})),
        permission(OWN, "edit", &["a.rs"], &json!({ "files": [half] })),
        permission(OWN, "other", &[], &json!({})),
    ];
    for asks in requests {
        let mut talk = working(Mode::Ask);
        let output = event(&mut talk, "permission.asked", &asks);
        assert_eq!(output.events, [], "{asks}");
        assert_eq!(verdict(&output)["decision"], "reject");
    }
}

#[test]
fn edits_in_the_folder_can_be_allowed_for_the_session() {
    let edit = |path: &str| permission(OWN, "edit", &[path], &json!({ "files": [file(path)] }));
    let mut talk = working(Mode::Ask);
    let output = event(&mut talk, "permission.asked", &edit("a.rs"));
    let shown = approval(&output);
    assert_eq!(shown.text, "a.rs (modified)\n\n@@ -1 +1 @@\n-old\n+new");
    assert_eq!(shown.session_scope, [Scope::Edits]);
    talk.answer("per_1", &Answer::AllowForSession);
    let output = event(&mut talk, "permission.asked", &edit("src/b.rs"));
    assert_eq!(verdict(&output), json!({ "decision": "once" }));
    for path in [
        "/etc/a",
        ".opencode/a.ts",
        "opencode.json",
        ".git/config",
        "box:/w/a.rs",
    ] {
        let output = event(&mut talk, "permission.asked", &edit(path));
        assert_eq!(approval(&output).session_scope, [], "{path}");
        talk.answer("per_1", &Answer::Deny);
    }
    // From here on a relative path may mean another place.
    called(&mut talk, OWN, "call_9", "cd", &json!({ "path": "/x" }));
    let output = event(&mut talk, "permission.asked", &edit("a.rs"));
    assert_eq!(approval(&output).session_scope, []);
}

#[test]
fn accepted_edits_are_those_of_the_folder() {
    let edit = |path: &str| permission(OWN, "edit", &[path], &json!({ "files": [file(path)] }));
    let mut talk = working(Mode::AcceptEdits);
    for path in ["a.rs", "src/b.rs", "/w/c.rs"] {
        let output = event(&mut talk, "permission.asked", &edit(path));
        assert_eq!(output.events, [], "{path}");
        assert_eq!(verdict(&output), json!({ "decision": "once" }));
    }
    for path in [
        "/etc/a",
        ".git/hooks/pre-commit",
        "sub/.GIT/config",
        ".opencode/plugin/a.ts",
        ".claude/skills/a.md",
        "opencode.json",
        "box:/w/a.rs",
    ] {
        let output = event(&mut talk, "permission.asked", &edit(path));
        assert_eq!(approval(&output).session_scope, [], "{path}");
        talk.answer("per_1", &Answer::Deny);
    }
    let required = json!({ "files": [file("a.rs")], "required": true });
    let output = event(
        &mut talk,
        "permission.asked",
        &permission(OWN, "edit", &["a.rs"], &required),
    );
    approval(&output);
    talk.answer("per_1", &Answer::Deny);
    talk.set_mode(Mode::Ask);
    let output = event(&mut talk, "permission.asked", &edit("a.rs"));
    approval(&output);
}

#[test]
fn a_subagent_can_ask_too() {
    let mut talk = working(Mode::Ask);
    let child = json!({ "parentID": OWN, "permissions": given(&talk, Mode::Ask) });
    of(&mut talk, CHILD, "created", &child);
    let output = called(
        &mut talk,
        CHILD,
        "call_1",
        "shell",
        &json!({ "command": "ls" }),
    );
    assert_eq!(output.events, []);
    let asks = permission(CHILD, "shell", &["ls"], &json!({}));
    let output = event(&mut talk, "permission.asked", &asks);
    assert_eq!(approval(&output).detail, "ls");
    let output = talk.answer("per_1", &Answer::Allow);
    assert_eq!(
        asked(&output),
        ["POST /api/session/ses_2/permission/per_1/reply"]
    );
}

#[test]
fn what_is_settled_elsewhere_is_withdrawn() {
    let mut talk = working(Mode::Ask);
    called(
        &mut talk,
        OWN,
        "call_1",
        "shell",
        &json!({ "command": "ls" }),
    );
    let asks = permission(OWN, "shell", &["ls"], &json!({}));
    event(&mut talk, "permission.asked", &asks);
    let replied = json!({ "sessionID": OWN, "requestID": "per_1", "reply": "reject" });
    let output = event(&mut talk, "permission.replied", &replied);
    let withdrawn = Event::Withdrawn { id: "per_1".into() };
    assert_eq!(output.events, std::slice::from_ref(&withdrawn));
    assert_eq!(
        event(&mut talk, "permission.replied", &replied),
        Output::default()
    );
    event(&mut talk, "permission.asked", &asks);
    let output = own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(output.events[0], withdrawn, "nothing waits after the turn");
}

/// `Form.Info` of the tool `question`
fn form(fields: &Value) -> Value {
    json!({ "form": { "id": "frm_1", "sessionID": OWN, "title": "Questions", "fields": fields } })
}

#[test]
fn questions_are_answered_with_their_values() {
    let options = json!([
        { "value": "a", "label": "A", "description": "First" }, { "value": "b", "label": "B" },
    ]);
    let fields = json!([
        { "key": "q0", "type": "string", "title": "Way", "description": "Which way?",
          "options": options, "custom": true },
        { "key": "q1", "type": "multiselect", "title": "Which parts?", "options": options },
    ]);
    let mut talk = working(Mode::Ask);
    let output = event(&mut talk, "form.created", &form(&fields));
    let [Event::Asked(inquiry)] = &output.events[..] else {
        panic!("{output:?}");
    };
    let [way, parts] = &inquiry.questions[..] else {
        panic!("{inquiry:?}");
    };
    assert_eq!(
        (&*way.header, &*way.text, way.multiple),
        ("Way", "Which way?", false)
    );
    assert_eq!(
        (&*way.choices[0].label, &*way.choices[0].detail),
        ("A", "First")
    );
    assert_eq!(
        (&*parts.header, &*parts.text, parts.multiple),
        ("", "Which parts?", true)
    );
    let replies = [
        Reply {
            taken: vec![],
            own: "Mine".into(),
        },
        Reply {
            taken: vec![0, 1],
            own: String::new(),
        },
    ];
    let output = talk.answer_questions("frm_1", Some(&replies));
    assert_eq!(asked(&output), ["POST /api/session/ses_1/form/frm_1/reply"]);
    let request = &sent(&output)[0];
    assert_eq!(
        request["body"],
        json!({ "answer": { "q0": "Mine", "q1": ["a", "b"] } })
    );
    // It would wait for ever.
    let output = reply(&mut talk, request, 400, &error("FormInvalidAnswerError"));
    assert!(asked(&output)[0].starts_with("DELETE /api/session/ses_1/form/frm_1?message=The%20"));
}

#[test]
fn a_form_without_an_answer_does_not_stop_the_turn() {
    let mut talk = working(Mode::Ask);
    let text = json!([{ "key": "q0", "type": "string", "title": "Name?" }]);
    event(&mut talk, "form.created", &form(&text));
    let output = talk.answer_questions("frm_1", None);
    assert!(asked(&output)[0].contains("/form/frm_1?message="));
    let depends = json!([{ "key": "q", "type": "string", "when": [{ "key": "x" }] }]);
    let number = json!([{ "key": "q", "type": "number", "title": "How many?" }]);
    for fields in [depends, number, json!([])] {
        let output = event(&mut talk, "form.created", &form(&fields));
        assert_eq!(output.events, []);
        assert!(asked(&output)[0].contains("/form/frm_1?message="));
    }
}

#[test]
fn a_message_that_comes_too_late_for_a_turn_begins_the_next() {
    let mut talk = working(Mode::Ask);
    say(&mut talk, "msg_5");
    let output = own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(output.events, ended(TurnEnd::Done, None));
    assert_eq!(talk.onward(), Onward::Turn);
    own(&mut talk, "execution.started", &json!({}));
    own(&mut talk, "inbox.delivered", &json!({ "inboxID": "msg_5" }));
    own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(talk.onward(), Onward::Nothing);
}

#[test]
fn a_message_can_be_heard_before_the_server_answers() {
    let mut talk = working(Mode::Ask);
    let request = sent(&talk.prompt(None, "Go", &[])).remove(0);
    own(&mut talk, "inbox.delivered", &json!({ "inboxID": "msg_5" }));
    own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(talk.onward(), Onward::Turn, "it may still begin one");
    let output = reply(
        &mut talk,
        &request,
        200,
        &json!({ "data": { "id": "msg_5" } }),
    );
    assert_eq!(output.events, [Event::Settled]);
    assert_eq!(talk.onward(), Onward::Nothing);
}

#[test]
fn a_message_that_is_not_taken_fails() {
    let failed = || TurnEnd::Failed("It did not work".into());
    let mut talk = opened(Mode::Ask);
    let request = sent(&talk.prompt(None, "Go", &[])).remove(0);
    let output = reply(&mut talk, &request, 400, &error("InvalidRequestError"));
    assert_eq!(output.events, ended(failed(), None));

    let mut talk = working(Mode::Ask);
    let request = sent(&talk.prompt(None, "Go", &[])).remove(0);
    let output = reply(&mut talk, &request, 409, &error("ConflictError"));
    assert_eq!(output, Output::default());
    let output = own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(output.events, ended(failed(), None));

    let request = sent(&talk.prompt(None, "Go", &[])).remove(0);
    let output = reply(&mut talk, &request, 404, &error("SessionNotFoundError"));
    assert_eq!(output.events, [Event::Broken(Trouble::NoConversation)]);
}

#[test]
fn a_failed_turn_says_why() {
    let mut talk = working(Mode::Ask);
    let error = json!({ "error": { "type": "provider.auth", "message": "Sign in" } });
    let output = own(&mut talk, "execution.failed", &error);
    assert_eq!(
        output.events,
        ended(TurnEnd::Failed("Sign in".into()), None)
    );
}

#[test]
fn the_user_can_stop_a_turn() {
    let mut talk = working(Mode::Ask);
    called(
        &mut talk,
        OWN,
        "call_1",
        "shell",
        &json!({ "command": "ls" }),
    );
    let asks = permission(OWN, "shell", &["ls"], &json!({}));
    event(&mut talk, "permission.asked", &asks);
    say(&mut talk, "msg_5");
    let output = talk.interrupt();
    assert_eq!(
        asked(&output),
        [
            "POST /api/session/ses_1/permission/per_1/reply",
            "DELETE /api/session/ses_1/inbox/msg_5",
            "POST /api/session/ses_1/interrupt",
        ]
    );
    assert_eq!(sent(&output)[0]["body"], json!({ "decision": "reject" }));
    let late = event(&mut talk, "permission.asked", &asks);
    assert_eq!(verdict(&late), json!({ "decision": "reject" }));
    assert_eq!(talk.prompt(None, "Then this", &[]).send, [""; 0]);
    let output = own(
        &mut talk,
        "execution.interrupted",
        &json!({ "reason": "user" }),
    );
    assert_eq!(output.events, ended(TurnEnd::Interrupted, None));
    assert_eq!(asked(&output), ["POST /api/session/ses_1/prompt"]);
}

#[test]
fn a_turn_that_only_begins_can_be_stopped() {
    let mut talk = opened(Mode::Ask);
    let request = sent(&talk.prompt(None, "Go", &[])).remove(0);
    assert_eq!(talk.interrupt(), Output::default());
    let output = reply(
        &mut talk,
        &request,
        200,
        &json!({ "data": { "id": "msg_1" } }),
    );
    let steps = asked(&output);
    assert_eq!(
        steps,
        [
            "DELETE /api/session/ses_1/inbox/msg_1",
            "POST /api/session/ses_1/interrupt"
        ]
    );
    let stop = &sent(&output)[1];
    let output = reply(&mut talk, stop, 200, &json!({ "interrupted": false }));
    assert_eq!(output.events, ended(TurnEnd::Interrupted, None));

    // It had begun after all.
    let output = own(&mut talk, "execution.started", &json!({}));
    assert_eq!(output.events, [Event::TurnStarted]);
    assert_eq!(asked(&output), ["POST /api/session/ses_1/interrupt"]);
}

#[test]
fn a_message_that_was_not_sent_is_dropped_by_a_stop() {
    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    talk.prompt(None, "Go", &[]);
    let (how, last) = (TurnEnd::Interrupted, Last::AsBefore);
    let end = [Event::Spent(None), Event::TurnEnded { how, last }];
    assert_eq!(talk.interrupt().events, end);
    let (all, _) = open(&mut talk);
    assert!(
        all.iter()
            .all(|sent| !sent["path"].as_str().unwrap().ends_with("/prompt"))
    );
}

#[test]
fn subagents_work_on_after_the_turn() {
    let mut talk = working(Mode::Ask);
    let child = json!({ "parentID": OWN, "permissions": given(&talk, Mode::Ask) });
    of(&mut talk, CHILD, "created", &child);
    of(&mut talk, CHILD, "execution.started", &json!({}));
    own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(talk.onward(), Onward::Subagents);
    of(&mut talk, CHILD, "execution.succeeded", &json!({}));
    assert_eq!(talk.onward(), Onward::Turn, "its report should begin one");
    let (awaited, _) = talk.awaits().unwrap();
    assert_eq!(talk.give_up(awaited).events, [Event::Settled]);
    assert_eq!(talk.onward(), Onward::Nothing);

    of(&mut talk, CHILD, "execution.started", &json!({}));
    of(&mut talk, CHILD, "execution.succeeded", &json!({}));
    own(&mut talk, "execution.started", &json!({}));
    assert!(talk.awaits().is_none());
}

#[test]
fn a_stop_holds_for_subagents_too() {
    let mut talk = working(Mode::Ask);
    let child = json!({ "parentID": OWN, "permissions": given(&talk, Mode::Ask) });
    of(&mut talk, CHILD, "created", &child);
    of(&mut talk, CHILD, "execution.started", &json!({}));
    let stops = [
        "POST /api/session/ses_2/interrupt",
        "POST /api/session/ses_1/interrupt",
    ];
    assert_eq!(asked(&talk.interrupt()), stops);
    own(&mut talk, "execution.interrupted", &json!({}));
    of(&mut talk, CHILD, "execution.interrupted", &json!({}));
    assert_eq!(talk.onward(), Onward::Nothing);
    let output = own(&mut talk, "execution.started", &json!({}));
    assert_eq!(
        asked(&output),
        stops[1..],
        "its report does not go on with the work"
    );
}

#[test]
fn a_subagent_from_before_gets_the_rules_of_now() {
    let mut talk = opened(Mode::Ask);
    let output = of(&mut talk, CHILD, "execution.started", &json!({}));
    assert_eq!(asked(&output), ["PATCH /api/session/ses_2"]);
}

#[test]
fn what_is_not_known_or_not_readable_changes_nothing() {
    let mut talk = working(Mode::Ask);
    let messages = [
        "",
        "{",
        "[]",
        "{\"id\":99,\"status\":200}",
        "{\"id\":1}",
        "{\"event\":{\"type\":\"server.connected\"}}",
        "{\"event\":{\"type\":\"permission.asked\",\"data\":{}}}",
        "{\"event\":{\"type\":\"form.created\",\"data\":{}}}",
    ];
    for message in messages {
        assert_eq!(talk.handle(message), Output::default(), "{message}");
    }
    assert_eq!(
        own(&mut talk, "something.new", &json!({})),
        Output::default()
    );
}

/// `Model.Info`, as far as it is read.
fn model(provider: &str, id: &str, variants: &[&str]) -> Value {
    let variants: Vec<Value> = variants.iter().map(|id| json!({ "id": id })).collect();
    json!({
        "id": id, "providerID": provider, "name": id.to_uppercase(), "enabled": true,
        "variants": variants,
    })
}

struct Installed {
    version: &'static str,
    models: Vec<Value>,
    /// The models are there only after a while.
    is_slow: bool,
}

impl Ask for Installed {
    fn run(&mut self, arguments: &[&str], input: &str) -> Option<Answered> {
        program(&[("--version", true, self.version)]).run(arguments, input)
    }

    fn talk(&mut self, start: Start) -> Option<Vec<Event>> {
        assert_eq!(start.arguments, ["serve", "--stdio"]);
        let mut talk = start.connection;
        let mut queue = talk.start().send;
        let mut events = Vec::new();
        while let Some(message) = queue.pop() {
            let request: Value = serde_json::from_str(&message).unwrap();
            let body = match request["path"].as_str().unwrap() {
                "/api/info" => json!({ "version": "2.7.0" }),
                "/api/model" if self.is_slow => json!({ "data": [] }),
                "/api/model" => json!({ "data": self.models }),
                "/api/model/default" => json!({ "data": self.models.last() }),
                "/api/provider" => json!({ "data": [{ "id": "acme", "name": "Acme" }] }),
                other => panic!("{other}"),
            };
            let answer = json!({ "id": request["id"], "status": 200, "body": body });
            let output = talk.handle(&answer.to_string());
            queue.extend(output.send);
            events.extend(output.events);
            if std::mem::take(&mut self.is_slow) && request["path"] == "/api/model" {
                assert!(talk.awaits().is_some());
                let updated = json!({ "event": { "type": "model.updated", "data": {} } });
                queue.extend(talk.handle(&updated.to_string()).send);
            }
        }
        Some(events)
    }
}

fn installed() -> Installed {
    let mut off = model("acme", "off", &[]);
    off["enabled"] = json!(false);
    Installed {
        version: "opencode v2.7.0\n",
        models: vec![
            off,
            model("other", "a", &[]),
            model("acme", "b/c", &["low", "high"]),
        ],
        is_slow: false,
    }
}

#[test]
fn it_tells_whether_it_can_be_used() {
    let health = |installed: &mut Installed| {
        let Health { version, standing } = OpenCode.health(installed);
        (version.unwrap_or_default(), standing)
    };
    assert_eq!(health(&mut installed()), ("2.7.0".into(), Standing::Usable));
    let old = Standing::TooOld {
        needed: OLDEST_NAME,
    };
    for (said, version) in [("opencode v2.6.7", "2.6.7"), ("1.3.2", "1.3.2")] {
        let mut installed = Installed {
            version: said,
            ..installed()
        };
        assert_eq!(health(&mut installed), (version.into(), old));
    }
    let mut empty = Installed {
        models: Vec::new(),
        ..installed()
    };
    assert_eq!(health(&mut empty).1, Standing::SignedOut);
    let mut odd = Installed {
        version: "hello",
        ..installed()
    };
    assert_eq!(health(&mut odd).1, Standing::Unclear);
}

#[test]
fn it_offers_its_models_with_their_efforts() {
    for is_slow in [false, true] {
        let offers = OpenCode
            .offers(&mut Installed {
                is_slow,
                ..installed()
            })
            .unwrap();
        let models: Vec<_> = offers
            .models
            .iter()
            .map(|model| (&*model.id, &*model.name))
            .collect();
        assert_eq!(
            models,
            [("other/a", "A (other)"), ("acme/b/c", "B/C (Acme)")]
        );
        let efforts = |model: Option<&str>| -> Vec<Effort> { offers.efforts_of(model).to_vec() };
        let names = |efforts: Vec<Effort>| -> Vec<String> {
            efforts.into_iter().map(|effort| effort.name).collect()
        };
        assert_eq!(names(efforts(Some("acme/b/c"))), ["Low", "High"]);
        assert_eq!(names(efforts(None)), ["Low", "High"], "the default one");
        assert_eq!(efforts(Some("other/a")), []);
    }
}

/// Tells that the models changed and answers what is asked then.
fn limited(talk: &mut Talk, limit: &Value) -> Vec<Event> {
    let output = event(talk, "model.updated", &json!({}));
    assert_eq!(asked(&output), [format!("GET {LIMITS}")]);
    let mut model = model("acme", "big/one", &[]);
    model["limit"] = limit.clone();
    let list = json!({ "data": [model] });
    reply(talk, &sent(&output)[0], 200, &list).events
}

fn step(input: u64) -> Value {
    json!({ "tokens": {
        "input": input, "output": 20, "reasoning": 3, "cache": { "read": 100, "write": 7 },
    } })
}

fn full(used: u64, limit: u64) -> Event {
    Event::Context(Context {
        used,
        limit,
        compacts_at: None,
    })
}

#[test]
fn it_tells_how_full_the_conversation_is() {
    let mut talk = working(Mode::Ask);
    let limit = json!({ "context": 1000, "output": 100 });
    let early = own(&mut talk, "step.ended", &step(70)).events;
    assert_eq!(early, [], "the limit is not known yet");
    assert_eq!(limited(&mut talk, &limit), [full(200, 1000)]);
    assert_eq!(limited(&mut talk, &limit), [], "told once");
    let events = own(&mut talk, "step.ended", &step(170)).events;
    assert_eq!(events, [full(300, 1000)]);
    let nothing = json!({ "tokens": { "input": 0, "output": 0, "reasoning": 0 } });
    assert_eq!(own(&mut talk, "step.failed", &nothing).events, []);
    assert_eq!(of(&mut talk, CHILD, "step.ended", &step(1)).events, []);

    assert_eq!(own(&mut talk, "compaction.failed", &step(1)).events, []);
    assert_eq!(
        of(&mut talk, CHILD, "compaction.ended", &step(1)).events,
        []
    );
    let events = own(&mut talk, "compaction.ended", &step(1)).events;
    assert_eq!(events, [Event::Compacted]);
    assert_eq!(limited(&mut talk, &limit), [], "what was before is gone");
    let events = own(&mut talk, "step.ended", &step(170)).events;
    assert_eq!(events, [full(300, 1000)], "the same as before the summary");
}

#[test]
fn the_smaller_limit_counts() {
    for (limit, expected) in [
        (json!({ "context": 1000, "input": 800 }), Some(800)),
        (json!({ "context": 1000, "input": 2000 }), Some(1000)),
        (json!({ "context": 1000, "input": 0 }), Some(1000)),
        (json!({ "context": 0, "input": 800 }), Some(800)),
        (json!({ "context": 0 }), None),
        (Value::Null, None),
    ] {
        let mut talk = working(Mode::Ask);
        limited(&mut talk, &limit);
        let events = own(&mut talk, "step.ended", &step(70)).events;
        let expected: Vec<_> = expected.map(|limit| full(200, limit)).into_iter().collect();
        assert_eq!(events, expected, "{limit}");
    }
}

#[test]
fn without_the_limits_the_conversation_goes_on() {
    let mut talk = working(Mode::Ask);
    let output = event(&mut talk, "model.updated", &json!({}));
    assert!(talk.awaits().is_none(), "nothing waits for them");
    let output = reply(&mut talk, &sent(&output)[0], 500, &error("UnknownError"));
    assert_eq!(output, Output::default());
    assert_eq!(own(&mut talk, "step.ended", &step(70)).events, []);
    let output = own(&mut talk, "execution.succeeded", &json!({}));
    let [Event::Spent(Some(_)), Event::TurnEnded { how, .. }] = &output.events[..] else {
        panic!("{output:?}");
    };
    assert_eq!(*how, TurnEnd::Done);
}

/// A bot that may read `/bots/a` and must not change `/w/bot`, nor what it is read from.
fn bot() -> BotLaunch {
    BotLaunch {
        instructions: "Review".into(),
        memory: "- a".into(),
        reads: vec!["/bots/a".into()],
        locked: vec!["/w/bot".into(), "/bots/a".into()],
    }
}

fn as_bot(launch: Launch) -> Launch {
    Launch {
        bot: Some(bot()),
        ..launch
    }
}

fn entry(key: &str) -> String {
    format!("/api/experimental/session/ses_1/instructions/entries/{key}")
}

#[test]
fn the_tools_of_the_app_are_there_before_the_conversation() {
    let mut talk = Talk::new(&as_bot(launch(Mode::Ask)), &host());
    let (all, _) = open(&mut talk);
    let name = talk.server().unwrap().name.clone();
    let path = format!("/api/experimental/mcp/{name}?location%5Bdirectory%5D=%2Fw");
    assert_eq!(
        (&all[1]["method"], &all[1]["path"]),
        (&json!("PUT"), &json!(path))
    );
    // `Mcp.LocalConfig`
    let config = json!({
        "type": "local",
        "command": ["/app/redshift", "--relay-tools", "/run/tools", "1"],
        "environment": { "REDSHIFT_RELAY_TOKEN": "secret" },
        "protocol": "legacy", "codemode": false, "timeout": { "execution": 86_400_000 },
    });
    assert_eq!(all[1]["body"], json!({ "config": config }));
    assert!(OpenCode.launch(&launch(Mode::Ask), &host()).relays);
    let errand = Launch {
        role: Role::Errand,
        ..launch(Mode::Ask)
    };
    assert!(!OpenCode.launch(&errand, &host()).relays, "it has none");
    let (all, _) = open(&mut Talk::new(&errand, &host()));
    assert!(all.iter().all(|sent| sent["method"] != "PUT"));

    let mut talk = Talk::new(&launch(Mode::Ask), &host());
    let info = sent(&talk.start()).remove(0);
    let steps = sent(&reply(
        &mut talk,
        &info,
        200,
        &json!({ "version": "2.7.0" }),
    ));
    let output = reply(&mut talk, &steps[0], 400, &error("InvalidRequestError"));
    let trouble = Trouble::Refused("It did not work".into());
    assert_eq!(output.events, [Event::Broken(trouble)]);
}

#[test]
fn only_the_own_conversation_uses_the_tools_of_the_app() {
    let mut talk = working(Mode::Ask);
    let name = talk.server().unwrap().name.clone();
    let tool = format!("{name}_ask_bot");
    assert_eq!(effect(&given(&talk, Mode::Ask), &tool, "*"), "allow");
    let child = json!({ "parentID": OWN, "permissions": given(&talk, Mode::Ask) });
    let output = of(&mut talk, CHILD, "created", &child);
    let lent = &sent(&output)[0]["body"]["permissions"];
    assert_eq!(effect(lent, &tool, "*"), "deny");

    let input = json!({ "bot": "a", "request": "b" });
    let call = json!({
        "jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": { "name": "ask_bot", "arguments": input },
    });
    let output = called(&mut talk, OWN, "call_1", &tool, &input);
    assert_eq!(output.events, [], "the app shows what comes of it");
    let output = talk.relayed(&call.to_string());
    let [Event::Called(call)] = &output.events[..] else {
        panic!("{output:?}");
    };
    let output = talk.returned(&call.id, Ok("Done"));
    assert!(output.relay[0].contains("Done"));
    assert_eq!(output.send, [""; 0]);
    let output = own(&mut talk, "tool.success", &json!({ "id": "call_1" }));
    assert_eq!(output.events, []);
}

#[test]
fn a_bot_is_told_who_it_is_before_the_first_message() {
    let mut talk = Talk::new(&as_bot(launch(Mode::Ask)), &host());
    talk.prompt(None, "Go", &[]);
    let (all, _) = open(&mut talk);
    let steps: Vec<&str> = all[4..]
        .iter()
        .map(|sent| sent["path"].as_str().unwrap())
        .collect();
    let (own, tools) = (entry("redshift"), entry("redshift-tools"));
    assert_eq!(steps, [&*own, &tools, "/api/session/ses_1/prompt", LIMITS]);
    assert_eq!(all[4]["method"], "PUT");
    assert_eq!(all[4]["body"], json!({ "value": "Review\n\n- a" }));
    let introduction = talk.server().unwrap().introduction().unwrap();
    assert_eq!(all[5]["body"], json!({ "value": introduction }));

    let (all, _) = open(&mut Talk::new(&launch(Mode::Ask), &host()));
    let tells = |sent: &Value| sent["path"].as_str().unwrap().contains("/instructions/");
    assert!(!all.iter().any(tells), "there is nothing to tell");

    let mut talk = Talk::new(&as_bot(launch(Mode::Ask)), &host());
    let create = greeted(&mut talk);
    let told = session(&create["body"]["permissions"]);
    let output = reply(&mut talk, &create, 200, &told);
    let output = reply(&mut talk, &sent(&output)[0], 413, &Value::Null);
    let trouble = Trouble::Refused("HTTP 413".into());
    assert_eq!(output.events, [Event::Broken(trouble)]);
}

#[test]
fn a_bot_cannot_change_its_own_files() {
    let edit = |path: &str| permission(OWN, "edit", &[path], &json!({ "files": [file(path)] }));
    for mode in [Mode::Ask, Mode::AcceptEdits, Mode::Full] {
        let mut talk = Talk::new(&as_bot(launch(mode)), &host());
        let (all, _) = open(&mut talk);
        let rules = &all[3]["body"]["permissions"];
        for path in ["/w/bot/SOUL.md", "/bots/a", "/bots/a/x/y.md"] {
            assert_eq!(effect(rules, "edit", path), "deny", "{mode:?} {path}");
        }
        let expected = if mode == Mode::Full { "allow" } else { "ask" };
        assert_eq!(effect(rules, "edit", "a.rs"), expected);
        // The rules go by names, which can lead there in other ways.
        for path in ["bot/SOUL.md", "/W/Bot/a"] {
            let output = event(&mut talk, "permission.asked", &edit(path));
            assert_eq!(output.events, [], "{path}");
            assert_eq!(verdict(&output)["decision"], "reject");
        }
    }
    for session in [OWN, CHILD] {
        let mut talk = Talk::new(&as_bot(launch(Mode::Full)), &host());
        open(&mut talk);
        called(
            &mut talk,
            session,
            "call_1",
            "edit",
            &json!({ "path": "link/a" }),
        );
        let changed = json!({ "id": "call_1", "metadata": { "files": [file("bot/a")] } });
        let output = of(&mut talk, session, "tool.success", &changed);
        let trouble = Trouble::EditedBot("bot/a".into());
        assert_eq!(output.events.last(), Some(&Event::Broken(trouble)));
    }
}

#[test]
fn a_bot_reads_its_own_files_without_asking() {
    let mut talk = Talk::new(&as_bot(launch(Mode::Ask)), &host());
    open(&mut talk);
    let outside = |folder: &str| permission(OWN, "external_directory", &[folder], &json!({}));
    called(
        &mut talk,
        OWN,
        "call_1",
        "read",
        &json!({ "path": "/bots/a/b" }),
    );
    let output = event(&mut talk, "permission.asked", &outside("/bots/a/*"));
    assert_eq!(verdict(&output), json!({ "decision": "once" }));
    let output = event(&mut talk, "permission.asked", &outside("/bots/*"));
    approval(&output);
    talk.answer("per_1", &Answer::Deny);
    called(
        &mut talk,
        OWN,
        "call_1",
        "shell",
        &json!({ "command": "ls" }),
    );
    let output = event(&mut talk, "permission.asked", &outside("/bots/a/*"));
    approval(&output);
}

#[test]
fn edits_are_refused_while_a_worker_makes_them() {
    let edit = permission(OWN, "edit", &["a.rs"], &json!({ "files": [file("a.rs")] }));
    for mode in [Mode::AcceptEdits, Mode::Full] {
        let mut talk = working(mode);
        let child = json!({ "parentID": OWN, "permissions": lent(&talk, mode, &build()) });
        of(&mut talk, CHILD, "created", &child);
        let told = Output {
            send: talk.set_edits(Edits::Refused),
            ..Output::default()
        };
        let own_and_child = ["PATCH /api/session/ses_1", "PATCH /api/session/ses_2"];
        assert_eq!(asked(&told), own_and_child);
        for request in sent(&told) {
            let rules = &request["body"]["permissions"];
            assert_eq!(effect(rules, "edit", "a.rs"), "deny");
            assert_ne!(effect(rules, "shell", "ls"), "deny");
        }
        let output = event(&mut talk, "permission.asked", &edit);
        assert_eq!(verdict(&output)["message"], REFUSED, "it was on its way");
        assert_eq!(talk.set_edits(Edits::Refused), [""; 0]);
        let told = Output {
            send: talk.set_edits(Edits::Allowed),
            ..Output::default()
        };
        let rules = &sent(&told)[0]["body"]["permissions"];
        assert_eq!(*rules, given(&talk, mode));
    }
    // Before the conversation is open.
    let mut talk = Talk::new(&launch(Mode::Full), &host());
    assert_eq!(talk.set_edits(Edits::Refused), [""; 0]);
    let create = greeted(&mut talk);
    let rules = &create["body"]["permissions"];
    assert_eq!(effect(rules, "edit", "a.rs"), "deny");
}

fn cut() -> Cut {
    Cut {
        conversation: "ses_0".into(),
        at: "msg_4".into(),
    }
}

fn copied(mode: Mode) -> Launch {
    Launch {
        cut: Some(cut()),
        ..launch(mode)
    }
}

/// `SessionMessagesResponse`, the last one first.
fn page(ids: &[&str], next: Option<&str>) -> Value {
    let all: Vec<Value> = ids.iter().map(|id| json!({ "id": id })).collect();
    json!({ "data": all, "cursor": { "next": next } })
}

#[test]
fn a_conversation_that_starts_over_is_a_copy_up_to_a_message() {
    let list = "/api/session/ses_0/message?limit=100&";
    for (pages, before) in [
        (vec![page(&["msg_4", "msg_3"], None)], json!({})),
        (
            vec![page(&["msg_6", "msg_5", "msg_4"], Some("c="))],
            json!({ "before": "msg_5" }),
        ),
        (
            vec![
                page(&["msg_6", "msg_5"], Some("c=")),
                page(&["msg_4"], None),
            ],
            json!({ "before": "msg_5" }),
        ),
    ] {
        let mut talk = Talk::new(&copied(Mode::Ask), &host());
        talk.prompt(None, "Go", &[]);
        let mut request = greeted(&mut talk);
        assert_eq!(request["path"], format!("{list}order=desc"));
        for (index, page) in pages.iter().enumerate() {
            if index > 0 {
                assert_eq!(request["path"], format!("{list}cursor=c%3D"));
            }
            request = sent(&reply(&mut talk, &request, 200, page)).remove(0);
        }
        assert_eq!(
            (&request["method"], &request["path"], &request["body"]),
            (&json!("POST"), &json!("/api/session/ses_0/fork"), &before)
        );
        let rules = given(&talk, Mode::Ask);
        let steps = reply(&mut talk, &request, 200, &session(&rules));
        let paths = [
            "PATCH /api/session/ses_1",
            "POST /api/session/ses_1/model",
            "GET /api/session/ses_1",
        ];
        assert_eq!(asked(&steps), paths);
        let output = reply(&mut talk, &sent(&steps)[2], 200, &session(&rules));
        // It has what the other one was told, and this launch has no bot.
        let (own_entry, tools) = (entry("redshift"), entry("redshift-tools"));
        assert_eq!(
            asked(&output)[..2],
            [format!("DELETE {own_entry}"), format!("DELETE {tools}"),]
        );
        let using = Event::Using("acme/big/one".into());
        assert_eq!(output.events, [using], "no turn has begun");
        let output = own(&mut talk, "execution.started", &json!({}));
        let conversation = Some(OWN.to_owned());
        let ready = Event::Ready { conversation };
        assert_eq!(output.events, [ready, Event::TurnStarted]);
    }

    // Once it is known the copy itself goes on.
    let again = Launch {
        cut: Some(cut()),
        ..resumed(Mode::Ask)
    };
    let (all, _) = open(&mut Talk::new(&again, &host()));
    assert_eq!(all[3]["path"], "/api/session/ses_1");
}

#[test]
fn a_copy_that_cannot_be_made_is_told() {
    let heard = |status: u64, body: &Value| {
        let mut talk = Talk::new(&copied(Mode::Ask), &host());
        let request = greeted(&mut talk);
        reply(&mut talk, &request, status, body).events
    };
    let gone = Event::Broken(Trouble::NoConversation);
    assert_eq!(heard(404, &error("SessionNotFoundError")), [gone]);
    for nothing in [page(&["msg_9"], None), page(&[], Some("c"))] {
        let told = heard(200, &nothing);
        assert!(matches!(told[..], [Event::Broken(Trouble::Refused(_))]));
    }
}

#[test]
fn a_cut_is_tried_first_and_leaves_nothing() {
    let tried = |status: u64, body: &Value| {
        let mut talk = OpenCode.trial(&cut(), &host()).unwrap().connection;
        let hello = json!({ "id": 1, "status": 200, "body": { "version": "2.7.0" } });
        talk.start();
        let output = talk.handle(&hello.to_string());
        assert_eq!(asked(&output), ["GET /api/session/ses_0/message/msg_4"]);
        let answer = json!({ "id": 2, "status": status, "body": body });
        let output = talk.handle(&answer.to_string());
        assert_eq!((&output.send[..], talk.awaits()), (&[][..], None));
        OpenCode.can_cut(&output.events)
    };
    let message = json!({ "data": { "id": "msg_4" } });
    assert_eq!(tried(200, &message), Ok(None), "the copy is made later");
    let refused = Err(Trouble::Refused("It did not work".into()));
    assert_eq!(tried(404, &error("MessageNotFoundError")), refused);
    assert_eq!(OpenCode.can_cut(&[]), Err(Trouble::NoAnswer));
}

/// `Job.Info`
fn job(id: &str, session: &str, kind: &str, status: &str) -> Value {
    json!({ "info": {
        "id": id, "sessionID": session, "kind": kind, "status": status,
        "time": { "started": 1 }, "command": "serve", "shellID": "sh_1",
    } })
}

fn job_updated(talk: &mut Talk, job: &Value) -> Vec<String> {
    let output = event(talk, "experimental.job.updated", job);
    assert_eq!(output.events, []);
    asked(&output)
}

#[test]
fn what_it_leaves_in_the_background_is_known() {
    let mut talk = working(Mode::Ask);
    job_updated(&mut talk, &job("job_1", OWN, "shell", "running"));
    job_updated(&mut talk, &job(CHILD, OWN, "subagent", "running"));
    own(&mut talk, "execution.succeeded", &json!({}));
    assert!(talk.leaves_work());
    assert_eq!(talk.onward(), Onward::Nothing, "it is not waited for");
    job_updated(&mut talk, &job("job_1", OWN, "shell", "completed"));
    assert!(!talk.leaves_work(), "subagents are told apart");
}

#[test]
fn a_stop_ends_what_the_turn_began_in_the_background() {
    let cancels = |id: &str| format!("POST /api/experimental/job/{id}/cancel?quiet=true");
    let mut talk = working(Mode::Ask);
    job_updated(&mut talk, &job("job_1", OWN, "shell", "running"));
    own(&mut talk, "execution.succeeded", &json!({}));
    own(&mut talk, "execution.started", &json!({}));
    job_updated(&mut talk, &job("job_2", OWN, "shell", "running"));
    of(&mut talk, CHILD, "execution.started", &json!({}));
    let steps = asked(&talk.interrupt());
    assert!(!steps.contains(&cancels("job_1")), "it is from before");
    assert!(steps.contains(&cancels("job_2")));
    let late = job("job_3", OWN, "shell", "running");
    assert_eq!(job_updated(&mut talk, &late), [cancels("job_3")]);
    assert_eq!(job_updated(&mut talk, &late), [""; 0], "once");
    let before = job("job_1", OWN, "shell", "running");
    assert_eq!(job_updated(&mut talk, &before), [""; 0]);

    // One of a subagent that works on after the turn.
    let mut talk = working(Mode::Ask);
    of(&mut talk, CHILD, "execution.started", &json!({}));
    own(&mut talk, "execution.succeeded", &json!({}));
    job_updated(&mut talk, &job("job_4", CHILD, "shell", "running"));
    assert!(asked(&talk.interrupt()).contains(&cancels("job_4")));
}

#[test]
fn it_tells_that_it_waits_to_ask_the_model_again() {
    let mut talk = working(Mode::Ask);
    let scheduled = |attempt: u32, at: i64| {
        json!({
            "assistantMessageID": "msg_2", "attempt": attempt, "at": at,
            "error": { "type": "provider.rate-limit", "message": "Too many requests" },
        })
    };
    let waits = |at: i64| {
        let reason = "Too many requests".into();
        Event::Retries(Some(Retry { at, reason }))
    };
    let output = own(&mut talk, "retry.scheduled", &scheduled(2, 5_000));
    assert_eq!(output.events, [waits(5)]);
    let output = own(&mut talk, "retry.scheduled", &scheduled(3, 9_000));
    assert_eq!(output.events, [waits(9)]);
    let output = own(&mut talk, "step.started", &json!({}));
    assert_eq!(output.events, [Event::Retries(None)]);
    assert_eq!(own(&mut talk, "step.started", &json!({})).events, []);

    own(&mut talk, "retry.scheduled", &scheduled(2, 5_000));
    let output = own(&mut talk, "execution.interrupted", &json!({}));
    assert_eq!(output.events[0], Event::Retries(None));
    let output = of(&mut talk, CHILD, "retry.scheduled", &scheduled(2, 5_000));
    assert_eq!(output, Output::default());
}

/// `UsageLimits.Meter`
fn meter(percent: f64, limited: bool, resets_at: i64) -> Value {
    json!({ "percent": percent, "limited": limited, "resetsAt": resets_at })
}

/// The answer about the allowance, whose week is used up if `limited`.
fn allowance(limited: bool) -> Value {
    json!({ "data": { "workspace": "org_1", "budgets": [], "go": {
        "rolling": meter(50.0, false, 100_000),
        "weekly": meter(99.5, limited, 200_000),
        "monthly": meter(10.0, false, 300_000),
    } } })
}

const ALLOWANCE: &str = "GET /api/experimental/usage/limits?location%5Bdirectory%5D=%2Fw";

/// A turn with a model of OpenCode Go.
fn working_with_go() -> Talk {
    let mut talk = working(Mode::Ask);
    let step = json!({ "model": { "providerID": "opencode-go", "id": "glm" } });
    own(&mut talk, "step.started", &step);
    talk
}

#[test]
fn it_tells_how_much_of_the_allowance_of_go_is_used() {
    let mut talk = working_with_go();
    let output = event(&mut talk, "model.updated", &json!({}));
    let list = json!({ "data": [model("opencode-go", "glm", &[]), model("acme", "a", &[])] });
    let output = reply(&mut talk, &sent(&output)[0], 200, &list);
    assert_eq!(asked(&output), [ALLOWANCE]);
    let output = reply(&mut talk, &sent(&output)[0], 200, &allowance(true));
    assert_eq!(
        asked(&output),
        ["GET /api/provider?location%5Bdirectory%5D=%2Fw"]
    );
    let names = json!({ "data": [{ "id": "opencode-go", "name": "OpenCode Go" }] });
    let output = reply(&mut talk, &sent(&output)[0], 200, &names);
    let [Event::Usage(usage)] = &output.events[..] else {
        panic!("{output:?}");
    };
    let pool = usage.of(Some("GLM (OpenCode Go)")).unwrap();
    assert_eq!(usage.of(Some("A (acme)")), None);
    let windows: Vec<_> = pool
        .windows
        .iter()
        .map(|window| (window.span, window.used, window.resets_at))
        .collect();
    let expected = [
        (Span::FiveHours, 0.5, Some(100)),
        (Span::Week, 1.0, Some(200)),
        (Span::Month, 0.1, Some(300)),
    ];
    assert_eq!(windows, expected);

    let output = own(&mut talk, "execution.succeeded", &json!({}));
    assert_eq!(asked(&output), [ALLOWANCE], "after each turn");
    let none = json!({ "data": null });
    let output = reply(&mut talk, &sent(&output)[0], 200, &none);
    assert_eq!(output, Output::default());
    let output = own(&mut working(Mode::Ask), "execution.succeeded", &json!({}));
    assert_eq!(output.send, [""; 0], "other models do not take from it");
}

/// `SessionError.Error`
fn refused(kind: &str, wait: Option<u64>) -> Value {
    json!({ "error": { "type": kind, "message": "Limit reached", "retryAfterMs": wait } })
}

#[test]
fn a_usage_limit_ends_the_turn_until_its_reset() {
    let limited = |resets_at: i64| TurnEnd::Limited {
        resets_at,
        text: "Limit reached".into(),
    };
    let failed = || TurnEnd::Failed("Limit reached".into());
    for (error, how) in [
        // The event is from the first millisecond.
        (refused("provider.quota", Some(7_000)), limited(8)),
        (refused("provider.go-limit", Some(7_000)), limited(8)),
        (refused("provider.quota", None), failed()),
        (refused("provider.go-limit", None), failed()),
        (refused("provider.rate-limit", Some(7_000)), failed()),
    ] {
        let output = own(&mut working(Mode::Ask), "execution.failed", &error);
        assert_eq!(output.events, ended(how, None), "{error}");
    }

    // OpenCode Go did not say when, so that is asked.
    let waits = || {
        let mut talk = working_with_go();
        let output = own(
            &mut talk,
            "execution.failed",
            &refused("provider.go-limit", None),
        );
        assert_eq!(
            (&output.events[..], asked(&output)),
            (&[][..], vec![ALLOWANCE.into()])
        );
        (talk, sent(&output).remove(0))
    };
    let (mut talk, request) = waits();
    let output = reply(&mut talk, &request, 200, &allowance(true));
    assert_eq!(output.events, ended(limited(200), None));
    let (mut talk, request) = waits();
    let output = reply(&mut talk, &request, 200, &allowance(false));
    assert_eq!(output.events, ended(failed(), None));
    let (mut talk, request) = waits();
    let output = reply(&mut talk, &request, 503, &error("ServiceUnavailableError"));
    assert_eq!(output.events, ended(failed(), None));
    let (mut talk, _) = waits();
    let (awaited, _) = talk.awaits().unwrap();
    assert_eq!(talk.give_up(awaited).events, ended(failed(), None));
    assert!(talk.awaits().is_none());
    let (mut talk, request) = waits();
    talk.interrupt();
    let output = reply(&mut talk, &request, 200, &allowance(true));
    assert_eq!(output.events, ended(TurnEnd::Interrupted, None));
}
