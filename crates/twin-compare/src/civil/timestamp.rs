//! ASCII, Gregorian calendar, exact Unix milliseconds, no leap seconds.
//! Both the source year and normalized UTC year must fit 1601..=9999.
use super::Instant;
use anyhow::{Result, ensure};

const DAY_MS: i64 = 86_400_000;

fn number(text: &str) -> Result<i64> {
    ensure!(
        text.bytes().all(|b| b.is_ascii_digit()),
        "expected ASCII digits"
    );
    Ok(text.parse()?)
}

fn offset_minutes(zone: &str) -> Result<i64> {
    if zone == "Z" {
        return Ok(0);
    }
    ensure!(
        matches!(zone.as_bytes(), [b'+' | b'-', _, _, b':', _, _]),
        "supply Z or an explicit +HH:MM or -HH:MM offset"
    );
    let hours = number(&zone[1..3])?;
    let minutes = number(&zone[4..])?;
    let total = hours * 60 + minutes;
    ensure!(
        minutes < 60 && total <= 14 * 60,
        "offset exceeds the supported range"
    );
    ensure!(
        zone != "-00:00",
        "unknown offset -00:00 cannot identify an instant"
    );
    Ok(if zone.starts_with('-') { -total } else { total })
}

fn month_lengths(year: i64) -> [i64; 12] {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ]
}

fn days_before_year(year: i64) -> i64 {
    let previous = year - 1;
    365 * previous + previous / 4 - previous / 100 + previous / 400
}

pub(super) fn parse(stamp: &str) -> Result<Instant> {
    // Check the byte length and ASCII before slicing any field.
    ensure!(
        (19..=29).contains(&stamp.len()) && stamp.is_ascii(),
        "expected ASCII YYYY-MM-DDTHH:MM:SS[.sss] with Z or explicit offset"
    );
    let (clock, suffix) = stamp.split_at(19);
    let bytes = clock.as_bytes();
    ensure!(
        bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[10] == b'T'
            && bytes[13] == b':'
            && bytes[16] == b':',
        "expected YYYY-MM-DDTHH:MM:SS"
    );
    let year = number(&clock[..4])?;
    let month = number(&clock[5..7])? as usize;
    let day = number(&clock[8..10])?;
    let hour = number(&clock[11..13])?;
    let minute = number(&clock[14..16])?;
    let second = number(&clock[17..19])?;
    let months = month_lengths(year);
    ensure!((1601..=9999).contains(&year), "year outside 1601..=9999");
    ensure!(
        (1..=12).contains(&month) && (1..=months[month - 1]).contains(&day),
        "invalid calendar date"
    );
    ensure!(
        hour < 24 && minute < 60 && second < 60,
        "invalid time of day"
    );

    let (millis, zone) = if let Some(fraction) = suffix.strip_prefix('.') {
        let len = fraction.bytes().take_while(u8::is_ascii_digit).count();
        ensure!((1..=3).contains(&len), "use 1 to 3 fractional digits");
        (
            number(&fraction[..len])? * [100, 10, 1][len - 1],
            &fraction[len..],
        )
    } else {
        (0, suffix)
    };
    let time = ((hour * 60 + minute - offset_minutes(zone)?) * 60 + second) * 1000 + millis;
    let date = days_before_year(year) + months[..month - 1].iter().sum::<i64>() + day - 1;
    // A positive offset near midnight can move UTC into the previous day.
    // Euclidean division keeps the sub-day part nonnegative before 1970 too.
    let utc_day = date + time.div_euclid(DAY_MS);
    let utc_time = time.rem_euclid(DAY_MS);
    let unix_ms = (utc_day - days_before_year(1970)) * DAY_MS + utc_time;
    let utc_year = if utc_day < days_before_year(year) {
        year - 1
    } else if utc_day >= days_before_year(year + 1) {
        year + 1
    } else {
        year
    };
    ensure!(
        (1601..=9999).contains(&utc_year),
        "UTC year outside 1601..=9999"
    );
    let mut day = utc_day - days_before_year(utc_year);
    let months = month_lengths(utc_year);
    let mut month = 1;
    while day >= months[month - 1] {
        day -= months[month - 1];
        month += 1;
    }
    let utc = format!(
        "{utc_year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        day + 1,
        utc_time / 3_600_000,
        utc_time / 60_000 % 60,
        utc_time / 1000 % 60,
        utc_time % 1000,
    );
    Ok(Instant { utc, unix_ms })
}
