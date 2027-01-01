// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! From the first version of the saved schedules to the second. Goes before the release.

use serde_json::{Value, json};

use crate::trigger::{HOUR, MINUTE};

/// `data` is what the file has beside its version. What is not known stays as it is, and with it a
/// time that makes no sense, which never comes.
pub fn carry_over(data: &mut Value, offset_at: impl Fn(i64) -> i64) {
    let Some(all) = data.get_mut("all").and_then(Value::as_array_mut) else {
        return;
    };
    for schedule in all {
        let Some(schedule) = schedule.as_object_mut() else {
            continue;
        };
        schedule.insert("place".into(), "worktree".into());
        let through = schedule.get("checkedThrough").and_then(Value::as_i64);
        let mut start = through.unwrap_or_default();
        if let Some(trigger) = schedule.get_mut("trigger") {
            if let Some(minute) = minute_of(trigger) {
                start -= (start + offset_at(start) - minute * MINUTE).rem_euclid(HOUR);
            }
            if let Some(new) = renewed(trigger) {
                *trigger = new;
            }
        }
        schedule.insert("start".into(), start.into());
        if let Some(runs) = schedule.get_mut("runs").and_then(Value::as_array_mut) {
            *runs = with_what_they_kept(std::mem::take(runs));
        }
    }
}

/// `runs` begin with the newest. A time that passed was one of them; it goes to the run before it.
fn with_what_they_kept(runs: Vec<Value>) -> Vec<Value> {
    let mut skipped: Vec<(Value, u64)> = Vec::new();
    let mut left = Vec::new();
    for mut run in runs {
        let state = &run["state"];
        // Only a run that still went on was a reason at first.
        let why = if *state == "skipped" {
            Some(json!("running"))
        } else {
            state.pointer("/skipped/why").cloned()
        };
        if let Some(why) = why {
            let times = run["times"].as_u64().unwrap_or(1);
            if let Some((_, all)) = skipped.iter_mut().find(|(other, _)| *other == why) {
                *all += times;
            } else {
                skipped.insert(0, (why, times));
            }
            continue;
        }
        let kept = std::mem::take(&mut skipped).into_iter();
        let kept: Vec<_> = kept
            .map(|(why, times)| json!({"why": why, "times": times}))
            .collect();
        if let Some(run) = run.as_object_mut() {
            run.remove("times");
            if !kept.is_empty() {
                run.insert("skipped".into(), kept.into());
            }
        }
        left.push(run);
    }
    left
}

fn minute_of(trigger: &Value) -> Option<i64> {
    let is_hourly = trigger.get("type")? == "hourly";
    let minute = trigger.get("minute")?.as_i64()?;
    (is_hourly && (0..60).contains(&minute)).then_some(minute)
}

fn renewed(trigger: &Value) -> Option<Value> {
    if minute_of(trigger).is_some() {
        return Some(json!({"type": "every", "minutes": 60}));
    }
    let days = match trigger.get("type")?.as_str()? {
        "daily" => json!([0, 1, 2, 3, 4, 5, 6]),
        "weekdays" => json!([0, 1, 2, 3, 4]),
        "weekly" => json!([trigger.get("day")?]),
        _ => return None,
    };
    Some(json!({"type": "days", "days": days, "at": trigger.get("at")?}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{Run, RunState, Schedules, Skipped, Why};
    use crate::trigger::{DAY, Trigger};

    /// Monday, 2027-03-01 00:00 UTC.
    const MONDAY: i64 = 20_878 * DAY;

    fn india(_: i64) -> i64 {
        5 * HOUR + 30 * MINUTE
    }

    fn saved(trigger: &Value, now: i64) -> Value {
        json!({"zone": "Asia/Kolkata", "all": [{
            "id": "s", "bot": {"type": "project", "folder": "review"}, "project": "p",
            "instruction": "Look", "trigger": trigger, "agent": "claude-code", "model": "m",
            "effort": null, "mode": "auto", "on": true, "checkedThrough": now, "owed": true,
            "failures": 2, "told": true, "runs": [],
        }]})
    }

    #[test]
    fn the_times_stay_the_same() {
        // 07:11 UTC is 12:41 there.
        let now = MONDAY + 7 * HOUR + 11 * MINUTE;
        let nine = MONDAY + 3 * HOUR + 30 * MINUTE;
        for (old, first, second) in [
            (json!({"type": "hourly", "minute": 0}), 19, 79),
            (json!({"type": "hourly", "minute": 41}), 60, 120),
            (json!({"type": "hourly", "minute": 42}), 1, 61),
        ] {
            let mut data = saved(&old, now);
            carry_over(&mut data, india);
            let read: Schedules = serde_json::from_value(data).unwrap();
            let next = |from| read.all[0].next(from, india);
            assert_eq!(next(now), Some(now + first * MINUTE), "{old}");
            let after = next(now + first * MINUTE);
            assert_eq!(after, Some(now + second * MINUTE), "{old}");
        }
        for (old, first, second) in [
            (json!({"type": "daily", "at": 540}), 1, 2),
            (json!({"type": "weekdays", "at": 540}), 1, 2),
            (json!({"type": "weekly", "day": 4, "at": 540}), 4, 11),
        ] {
            let mut data = saved(&old, now);
            carry_over(&mut data, india);
            let read: Schedules = serde_json::from_value(data).unwrap();
            let next = |from| read.all[0].next(from, india);
            assert_eq!(next(now), Some(nine + first * DAY), "{old}");
            let after = next(nine + first * DAY);
            assert_eq!(after, Some(nine + second * DAY), "{old}");
        }
    }

    #[test]
    fn everything_else_stays() {
        let before = saved(&json!({"type": "daily", "at": 540}), MONDAY);
        let mut data = before.clone();
        carry_over(&mut data, india);
        let mut expected = before;
        let schedule = &mut expected["all"][0];
        schedule["trigger"] = json!({"type": "days", "days": [0, 1, 2, 3, 4, 5, 6], "at": 540});
        schedule["place"] = "worktree".into();
        schedule["start"] = MONDAY.into();
        assert_eq!(data, expected);
        let read: Schedules = serde_json::from_value(data).unwrap();
        let mut looked = read.clone();
        assert!(
            !looked.all[0].look(MONDAY + MINUTE, india),
            "nothing comes twice"
        );
        assert_eq!(looked, read);
    }

    #[test]
    fn a_time_without_sense_or_of_a_later_version_does_not_begin_to_come() {
        for trigger in [
            json!({"type": "hourly", "minute": 60}),
            json!({"type": "hourly"}),
            json!({"type": "daily", "at": 1440}),
            json!({"type": "weekly", "day": 7, "at": 0}),
            json!({"type": "weekly", "at": 0}),
            json!({"type": "moon", "phase": 3}),
        ] {
            let mut data = saved(&trigger, MONDAY);
            carry_over(&mut data, india);
            let new = data["all"][0]["trigger"].clone();
            let read: Trigger = serde_json::from_value(new).unwrap();
            assert_eq!(read.next(MONDAY, MONDAY, india), None, "{trigger}");
        }
        for mut data in [json!({}), json!(null), json!({"all": [1]})] {
            let before = data.clone();
            carry_over(&mut data, india);
            assert_eq!(data, before);
        }
    }

    #[test]
    fn a_time_that_was_skipped_goes_to_the_run_before_it() {
        let run =
            |state: Value| json!({"at": 1, "cause": {"type": "time"}, "state": state, "times": 2});
        let skipped = |why: &str| run(json!({"skipped": {"why": why}}));
        let mut data = saved(&json!({"type": "daily", "at": 0}), MONDAY);
        data["all"][0]["runs"] = json!([
            run("running".into()),
            skipped("inUse"),
            run("skipped".into()),
            skipped("waiting"),
            skipped("running"),
            run("done".into()),
            run("of later".into()),
            skipped("waiting"),
        ]);
        carry_over(&mut data, india);
        let runs = data["all"][0]["runs"].as_array().unwrap();
        assert_eq!((runs.len(), &runs[2]["state"]), (3, &json!("of later")));
        let read = |run: &Value| serde_json::from_value::<Run>(run.clone()).unwrap();
        assert_eq!(
            (read(&runs[0]).state, read(&runs[0]).skipped),
            (RunState::Running, vec![])
        );
        let done = read(&runs[1]);
        let kept = [(Why::Waiting, 2), (Why::Running, 4), (Why::InUse, 2)];
        assert_eq!(done.state, RunState::Done);
        assert_eq!(
            done.skipped,
            kept.map(|(why, times)| Skipped { why, times })
        );
    }
}
