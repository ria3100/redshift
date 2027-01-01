// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads what agents say about the user's allowance. Fields that are missing or odd are left out:
//! neither format is documented in full.

use redshift_core::usage::{Pool, Span, Usage, Window};
use serde_json::Value;

/// The ID of Codex's allowance for all models.
const CODEX: &str = "codex";

/// `rate_limit_info` of Claude Code. `None` if it names no windows, as without a subscription.
pub(crate) fn claude(info: &Value) -> Option<Usage> {
    let windows: Vec<Window> = [("five_hour", Span::FiveHours), ("seven_day", Span::Week)]
        .into_iter()
        .filter_map(|(key, span)| {
            let window = &info["unifiedWindows"][key];
            Some(Window {
                span,
                used: part(&window["utilization"])?,
                resets_at: Some(window["resetsAt"].as_i64()?),
            })
        })
        .collect();
    (!windows.is_empty()).then(|| Usage {
        pools: vec![Pool {
            models: None,
            windows,
        }],
    })
}

/// When the limit that Claude Code told is over. `None` if requests are not refused, if waiting does
/// not help, or if it did not say when.
pub(crate) fn claude_reset(info: &Value) -> Option<i64> {
    // Paid usage has limits of its own, which are not over at that time.
    let paid = info["rateLimitType"] == "overage"
        || info["errorCode"].is_string()
        || matches!(
            info["overageStatus"].as_str(),
            Some("allowed" | "allowed_warning")
        );
    if info["status"] != "rejected" || paid {
        return None;
    }
    info["resetsAt"].as_i64()
}

/// The part `go` of OpenCode's `UsageLimits.Info`. Empty without a subscription.
pub(crate) fn opencode_go(go: &Value) -> Vec<Window> {
    let windows = [
        ("rolling", Span::FiveHours),
        ("weekly", Span::Week),
        ("monthly", Span::Month),
    ];
    let windows = windows.into_iter().filter_map(|(key, span)| {
        let meter = &go[key];
        let used = part(&meter["percent"])? / 100.0;
        Some(Window {
            span,
            used: if meter["limited"] == true {
                used.max(1.0)
            } else {
                used
            },
            resets_at: meter["resetsAt"].as_i64().map(|at| at / 1000),
        })
    });
    windows.collect()
}

/// When all of its limits that are reached are over. `None` if none is.
pub(crate) fn opencode_go_reset(go: &Value) -> Option<i64> {
    let meters = go.as_object()?.values();
    let reached = meters.filter(|meter| meter["limited"] == true);
    let resets = reached.filter_map(|meter| meter["resetsAt"].as_i64());
    resets.max().map(|at| at / 1000)
}

/// `RateLimitSnapshot` of Codex. `None` if it is about an allowance for some models only, or names no
/// window of a known length.
pub(crate) fn codex(limits: &Value) -> Option<Usage> {
    if !is_codex_main(limits) {
        return None;
    }
    let windows = codex_windows(limits).filter_map(|window| {
        let minutes = window["windowDurationMins"].as_u64()?;
        // Codex too takes a length that is nearly the same for it.
        let is_about = |length: u64| minutes.abs_diff(length) * 20 <= length;
        let span = if is_about(5 * 60) {
            Span::FiveHours
        } else if is_about(7 * 24 * 60) {
            Span::Week
        } else {
            return None;
        };
        Some(Window {
            span,
            used: part(&window["usedPercent"])? / 100.0,
            resets_at: window["resetsAt"].as_i64(),
        })
    });
    let windows: Vec<Window> = windows.collect();
    (!windows.is_empty()).then(|| Usage {
        pools: vec![Pool {
            models: None,
            windows,
        }],
    })
}

/// Whether it is about the allowance for all models. An ID that is not told is that one.
pub(crate) fn is_codex_main(limits: &Value) -> bool {
    limits["limitId"].as_str().is_none_or(|id| id == CODEX)
}

/// The allowance for all models in `GetAccountRateLimitsResponse`.
pub(crate) fn codex_main(told: &Value) -> &Value {
    let main = &told["rateLimitsByLimitId"][CODEX];
    if main.is_object() {
        main
    } else {
        &told["rateLimits"]
    }
}

/// When all that is used up is there again. `None` if nothing is, if waiting does not help, or if it
/// did not say when.
pub(crate) fn codex_reset(limits: &Value) -> Option<i64> {
    // The others are about credits and what an organization lets its members spend.
    let reached = limits["rateLimitReachedType"].as_str();
    if reached.is_some_and(|reached| reached != "rate_limit_reached")
        || limits["spendControlReached"] == true
    {
        return None;
    }
    let used_up = codex_windows(limits)
        .filter(|window| part(&window["usedPercent"]).is_some_and(|used| used >= 100.0));
    let resets: Option<Vec<i64>> = used_up.map(|window| window["resetsAt"].as_i64()).collect();
    resets?.into_iter().max()
}

fn codex_windows(limits: &Value) -> impl Iterator<Item = &Value> {
    ["primary", "secondary"].into_iter().map(|key| &limits[key])
}

/// What `agy usage --json` prints. Only the allowances are read; the rest can be about the account.
pub(crate) fn antigravity(said: &str) -> Option<Usage> {
    let said: Value = serde_json::from_str(said).ok()?;
    let groups = said["command"]["data"]["groups"].as_array()?;
    let pools: Vec<Pool> = groups.iter().filter_map(group).collect();
    (!pools.is_empty()).then_some(Usage { pools })
}

fn group(group: &Value) -> Option<Pool> {
    let (_, names) = group["description"].as_str()?.split_once(": ")?;
    let windows: Vec<Window> = group["buckets"]
        .as_array()?
        .iter()
        .filter_map(|bucket| {
            Some(Window {
                span: match bucket["window"].as_str()? {
                    "5h" => Span::FiveHours,
                    "weekly" => Span::Week,
                    _ => return None,
                },
                used: 1.0 - part(&bucket["remaining_fraction"])?.min(1.0),
                resets_at: bucket["reset_time"].as_str().and_then(seconds),
            })
        })
        .collect();
    (!windows.is_empty()).then(|| Pool {
        models: Some(
            names
                .split(", ")
                .map(|name| name.trim().to_owned())
                .collect(),
        ),
        windows,
    })
}

fn part(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .filter(|part| part.is_finite() && *part >= 0.0)
}

/// Seconds since 1970 of a time like `2027-01-02T22:14:27Z`.
fn seconds(time: &str) -> Option<i64> {
    let (date, clock) = time.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, by: char| -> Option<[i64; 3]> {
        let parts: Option<Vec<i64>> = text
            .split(by)
            .map(|part| part.split('.').next()?.parse().ok())
            .collect();
        parts?.try_into().ok()
    };
    let [year, month, day] = numbers(date, '-')?;
    let [hour, minute, second] = numbers(clock, ':')?;
    let fits = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..=60).contains(&second);
    if !fits {
        return None;
    }
    // Years that begin in March, so that a leap day is the last one.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    // Days from March of year 0 to 1970.
    Some((days - 719_468) * 86_400 + hour * 3600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn times_are_read() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2000-02-29T12:00:00Z"), Some(951_825_600));
        assert_eq!(seconds("2027-01-02T22:14:27Z"), Some(1_798_928_067));
        assert_eq!(seconds("2027-01-02T22:14:27.5Z"), Some(1_798_928_067));
        for odd in [
            "",
            "soon",
            "2027-13-02T22:14:27Z",
            "2027-01-02T22:14:27+09:00",
            "2027-01-02",
        ] {
            assert_eq!(seconds(odd), None, "{odd}");
        }
    }

    #[test]
    fn windows_of_claude_are_read_as_far_as_they_are_there() {
        let mut info = json!({ "status": "allowed", "unifiedWindows": {
            "five_hour": { "utilization": 0.14, "resetsAt": 100, "status": "allowed" },
            "seven_day": { "utilization": 1.02, "resetsAt": 200 },
            "seven_day_overage_included": { "utilization": 0.5, "resetsAt": 200 },
        } });
        let windows = claude(&info).unwrap().pools.remove(0).windows;
        let read: Vec<_> = windows
            .iter()
            .map(|w| (w.span, w.used, w.resets_at))
            .collect();
        assert_eq!(
            read,
            [
                (Span::FiveHours, 0.14, Some(100)),
                (Span::Week, 1.02, Some(200))
            ]
        );
        info["unifiedWindows"]["five_hour"]["utilization"] = json!("much");
        assert_eq!(claude(&info).unwrap().pools[0].windows.len(), 1);
        assert_eq!(claude(&json!({ "status": "allowed" })), None);
    }

    #[test]
    fn a_limit_is_one_that_waiting_ends() {
        let reset = |more: Value| {
            let mut info = json!({
                "status": "rejected", "resetsAt": 100, "rateLimitType": "five_hour",
                "overageStatus": "rejected", "isUsingOverage": false,
            });
            for (key, value) in more.as_object().unwrap() {
                info[key] = value.clone();
            }
            claude_reset(&info)
        };
        assert_eq!(reset(json!({})), Some(100));
        assert_eq!(
            reset(json!({ "rateLimitType": "seven_day_opus" })),
            Some(100)
        );
        assert_eq!(reset(json!({ "status": "allowed_warning" })), None);
        assert_eq!(
            reset(json!({ "overageStatus": "allowed", "isUsingOverage": true })),
            None
        );
        assert_eq!(reset(json!({ "rateLimitType": "overage" })), None);
        assert_eq!(reset(json!({ "errorCode": "credits_required" })), None);
        assert_eq!(reset(json!({ "resetsAt": null })), None);
    }

    #[test]
    fn windows_of_codex_are_read_by_their_length() {
        let window = |used: i64, minutes: i64| json!({ "usedPercent": used, "windowDurationMins": minutes, "resetsAt": 100 });
        let read = |limits: Value| {
            let windows = codex(&limits).map(|mut usage| usage.pools.remove(0).windows);
            let windows = windows.into_iter().flatten();
            windows.map(|w| (w.span, w.used)).collect::<Vec<_>>()
        };
        let both = json!({ "limitId": "codex", "primary": window(25, 299), "secondary": window(110, 10_080) });
        assert_eq!(read(both), [(Span::FiveHours, 0.25), (Span::Week, 1.1)]);
        let week = json!({ "primary": window(5, 10_080), "secondary": null });
        assert_eq!(read(week), [(Span::Week, 0.05)], "their places say nothing");
        assert_eq!(read(json!({ "primary": window(5, 43_200) })), [], "a month");
        assert_eq!(read(json!({ "primary": { "usedPercent": 5 } })), []);
        let some = json!({ "limitId": "codex_other", "primary": window(5, 300) });
        assert_eq!(read(some), [], "for some models");
        assert_eq!(codex(&Value::Null), None);

        let one = json!({ "rateLimits": 1, "rateLimitsByLimitId": null });
        assert_eq!(codex_main(&one), 1);
        let more = json!({ "rateLimits": 1, "rateLimitsByLimitId": { "codex": { "a": 2 } } });
        assert_eq!(codex_main(&more), &json!({ "a": 2 }));
    }

    #[test]
    fn a_limit_of_codex_is_over_when_all_windows_are() {
        let window = |used: i64, reset: Value| json!({ "usedPercent": used, "resetsAt": reset });
        let reset = |primary: Value, secondary: Value| {
            codex_reset(&json!({ "primary": primary, "secondary": secondary }))
        };
        let open = window(99, json!(300));
        assert_eq!(reset(window(100, json!(100)), open.clone()), Some(100));
        let both = reset(window(100, json!(100)), window(100, json!(200)));
        assert_eq!(both, Some(200));
        assert_eq!(
            reset(window(100, json!(100)), window(100, Value::Null)),
            None
        );
        assert_eq!(reset(open, Value::Null), None);
        for (key, value, expected) in [
            (
                "rateLimitReachedType",
                json!("rate_limit_reached"),
                Some(100),
            ),
            (
                "rateLimitReachedType",
                json!("workspace_member_credits_depleted"),
                None,
            ),
            ("spendControlReached", json!(true), None),
        ] {
            let mut limits = json!({ "primary": window(100, json!(100)) });
            limits[key] = value;
            assert_eq!(codex_reset(&limits), expected, "{key}");
        }
    }

    #[test]
    fn what_antigravity_has_left_is_turned_into_what_is_used() {
        let said = json!({ "account": "someone", "command": { "data": { "groups": [
            { "name": "One", "description": "Models within this group: Gemini A, Gemini B (Fast)", "buckets": [
                { "window": "weekly", "remaining_fraction": 0.75, "reset_time": "1970-01-01T00:01:00Z" },
                { "window": "5h", "remaining_fraction": 1 },
                { "window": "monthly", "remaining_fraction": 1 },
            ] },
            { "name": "Two", "buckets": [{ "window": "5h", "remaining_fraction": 1 }] },
        ] } } });
        let usage = antigravity(&said.to_string()).unwrap();
        assert_eq!(
            usage.pools.len(),
            1,
            "whose models are not named is left out"
        );
        let pool = usage.of(Some("Gemini B (Fast)")).unwrap();
        let read: Vec<_> = pool.windows.iter().map(|w| (w.used, w.resets_at)).collect();
        assert_eq!(read, [(0.25, Some(60)), (0.0, None)]);
        assert_eq!(antigravity("Error: no network"), None);
        assert_eq!(antigravity("{}"), None);
    }
}
