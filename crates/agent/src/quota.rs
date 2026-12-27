// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads what agents say about the user's allowance. Fields that are missing or odd are left out:
//! neither format is documented in full.

use redshift_core::usage::{Pool, Span, Usage, Window};
use serde_json::Value;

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
