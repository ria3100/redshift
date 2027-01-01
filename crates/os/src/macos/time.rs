// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Time zones.

use objc2::rc::Retained;
use objc2_foundation::{NSDate, NSString, NSTimeZone};

#[expect(
    clippy::cast_precision_loss,
    reason = "seconds since 1970 are far below 2^52"
)]
fn date(seconds: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(seconds as f64)
}

/// Seconds that local time is ahead of UTC at a time.
pub fn time_offset(at: i64) -> i64 {
    let offset = NSTimeZone::localTimeZone().secondsFromGMTForDate(&date(at));
    i64::try_from(offset).unwrap_or_default()
}

/// As [`time_offset`], in the time zone with this name; as here if macOS does not know it.
pub fn time_offset_in(zone: &str, at: i64) -> i64 {
    let Some(zone) = NSTimeZone::timeZoneWithName(&NSString::from_str(zone)) else {
        return time_offset(at);
    };
    i64::try_from(zone.secondsFromGMTForDate(&date(at))).unwrap_or_default()
}

/// The name of the time zone that the Mac is in now.
pub fn time_zone() -> String {
    // Without this, a change while the app runs is not seen.
    NSTimeZone::resetSystemTimeZone();
    NSTimeZone::localTimeZone().name().to_string()
}
