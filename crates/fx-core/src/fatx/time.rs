//! FATX timestamps are plain FAT date/time words in local time. The 360 counts years from
//! 1980. The original Xbox counts from 2000, going by the docs.

use std::time::SystemTime;

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

use super::Flavor;

/// Public date/time type used by FATX metadata. This is a civil (timezone-free) datetime;
/// conversion to/from an instant always uses the host's local timezone.
pub use jiff::civil::DateTime;

fn base_year(flavor: Flavor) -> i32 {
    match flavor {
        Flavor::Xbox360 => 1980,
        Flavor::Xbox => 2000,
    }
}

/// The date in the high word and the time in the low word.
pub fn encode(local: DateTime, flavor: Flavor) -> u32 {
    let base = base_year(flavor);
    let year = local.year().clamp(base as i16, (base + 127) as i16) as i32;
    let date = (((year - base) as u32) << 9) | ((local.month() as u32) << 5) | local.day() as u32;
    let time = ((local.hour() as u32) << 11) | ((local.minute() as u32) << 5) | (local.second() as u32 / 2);
    (date << 16) | time
}

pub fn decode(raw: u32, flavor: Flavor) -> DateTime {
    let date = raw >> 16;
    let time = raw & 0xFFFF;
    let year = base_year(flavor) + (date >> 9) as i32;
    let month = ((date >> 5) & 0xF).clamp(1, 12);
    let day = (date & 0x1F).clamp(1, days_in_month(year, month));
    let hour = (time >> 11).min(23);
    let minute = ((time >> 5) & 0x3F).min(59);
    let second = ((time & 0x1F) * 2).min(59);

    // The fields above are clamped into a valid FAT date/time range.
    DateTime::constant(
        year as i16,
        month as i8,
        day as i8,
        hour as i8,
        minute as i8,
        second as i8,
        0,
    )
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 400 == 0 || (year % 4 == 0 && year % 100 != 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn now(flavor: Flavor) -> u32 {
    encode(ZonedDateTime::now().datetime(), flavor)
}

/// Convert a FATX local civil time to a UTC timestamp.
///
/// If the local clock reading is repeated (DST fold), the earlier occurrence is selected, as
/// before. If it falls in a skipped interval (DST gap), preserve the historical FATX behavior
/// and interpret the civil fields as UTC rather than silently shifting the clock reading.
pub fn to_timestamp(local: DateTime) -> Timestamp {
    let local_zone = TimeZone::system();
    let ambiguous = local_zone.to_ambiguous_timestamp(local);

    if let Ok(timestamp) = ambiguous.unambiguous() {
        return timestamp;
    }

    if let Ok(timestamp) = ambiguous.earlier()
        && local_zone.to_datetime(timestamp) == local
    {
        return timestamp;
    }

    // A nonexistent local clock time: interpret the fields as UTC (legacy behavior).
    TimeZone::UTC
        .to_ambiguous_timestamp(local)
        .compatible()
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// Convert a UTC timestamp into the host's local civil time.
pub fn from_timestamp(timestamp: Timestamp) -> DateTime {
    TimeZone::system().to_datetime(timestamp)
}

/// Unix seconds for a FATX local civil time, used by filesystem adapters.
pub fn to_unix_seconds(local: DateTime) -> i64 {
    to_timestamp(local).as_second()
}

/// Convert Unix seconds to a FATX local civil time.
pub fn from_unix_seconds(seconds: i64) -> Option<DateTime> {
    Timestamp::from_second(seconds).ok().map(from_timestamp)
}

/// The local time on the drive represented as UTC civil fields.
pub fn to_utc(local: DateTime) -> DateTime {
    TimeZone::UTC.to_datetime(to_timestamp(local))
}

pub fn from_utc(utc: DateTime) -> DateTime {
    TimeZone::UTC
        .to_ambiguous_timestamp(utc)
        .compatible()
        .map(from_timestamp)
        .unwrap_or_default()
}

pub fn to_system_time(local: DateTime) -> SystemTime {
    SystemTime::try_from(to_timestamp(local)).unwrap_or(std::time::UNIX_EPOCH)
}

pub fn from_system_time(stamp: SystemTime) -> DateTime {
    Timestamp::try_from(stamp).map(from_timestamp).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime {
        date(y as i16, mo as i8, d as i8).at(h as i8, mi as i8, s as i8, 0)
    }

    #[test]
    fn a_time_survives_a_round_trip() {
        for flavor in [Flavor::Xbox360, Flavor::Xbox] {
            let t = at(2024, 5, 17, 13, 45, 30);
            assert_eq!(decode(encode(t, flavor), flavor), t);
        }
    }

    #[test]
    fn seconds_are_kept_to_two() {
        let t = at(2024, 5, 17, 13, 45, 31);
        assert_eq!(
            decode(encode(t, Flavor::Xbox360), Flavor::Xbox360),
            at(2024, 5, 17, 13, 45, 30)
        );
    }

    #[test]
    fn the_console_default_clock_date_decodes() {
        // 2005-11-22 12:02:00 as the console writes it
        let raw = (((2005 - 1980) << 9 | 11 << 5 | 22) << 16) | (12 << 11 | 2 << 5);
        assert_eq!(decode(raw, Flavor::Xbox360), at(2005, 11, 22, 12, 2, 0));
    }

    #[test]
    fn the_two_flavors_count_from_different_years() {
        let t = at(2010, 1, 1, 0, 0, 0);
        assert_ne!(encode(t, Flavor::Xbox360), encode(t, Flavor::Xbox));
    }

    #[test]
    fn nonsense_words_still_give_a_date() {
        assert_eq!(decode(0, Flavor::Xbox360), at(1980, 1, 1, 0, 0, 0));
        let wild = decode(0xFFFF_FFFF, Flavor::Xbox360);
        assert_eq!((wild.month(), wild.hour()), (12, 23));
    }

    #[test]
    fn years_before_the_epoch_are_held_at_it() {
        let encoded = encode(at(1970, 6, 1, 0, 0, 0), Flavor::Xbox360);
        assert_eq!(decode(encoded, Flavor::Xbox360).year(), 1980);
    }

    #[test]
    fn local_and_system_time_conversions_round_trip() {
        let local = at(2024, 5, 17, 13, 45, 30);
        assert_eq!(from_system_time(to_system_time(local)), local);
    }
}
