//! Times as the person who runs a command reads them: in the time zone of their machine, to the
//! minute, with its offset. What Steprail stores and what other people read on an issue keep UTC.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// `what` as a person reads it, its times in `zone`.
pub(crate) struct InZone<'a, T> {
    pub(crate) what: &'a T,
    pub(crate) zone: &'a TimeZone,
}

/// `at` in `zone`, to the minute, with the zone's offset, such as `2026-12-05 08:58 +09:00`.
pub(crate) fn time(at: Timestamp, zone: &TimeZone) -> String {
    at.to_zoned_datetime(zone.clone())
        .strftime("%Y-%m-%d %H:%M %:z")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_shown_to_the_minute_with_the_zone_s_offset() {
        let at: Timestamp = "2026-12-04T23:58:51.985348Z".parse().unwrap();
        assert_eq!(
            time(at, &TimeZone::fixed(jiff::tz::offset(9))),
            "2026-12-05 08:58 +09:00"
        );
        assert_eq!(time(at, &TimeZone::UTC), "2026-12-04 23:58 +00:00");
    }
}
