//! Display a civil validity report using installed Windows zone rules.
//! The projection is transient. Saving it would tie the evidence to this
//! machine's zone database and the current daylight saving preferences.
use anyhow::Result;
use serde::Serialize;
use twin_compare::civil::Report;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Projection {
    pub zone_id: String,
    pub from: LocalInstant,
    pub until: LocalInstant,
    /// Same order as the report's decisions, including duplicate queries.
    pub at: Vec<LocalInstant>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LocalInstant {
    pub unix_ms: i64,
    pub local: String,
    pub offset_minutes: i32,
}

/// Supply a Windows time zone key, or None to use the current system zone.
/// An unknown key is an error. No machine settings are changed.
#[cfg(windows)]
pub fn project(report: &Report, zone_id: Option<&str>) -> Result<Projection> {
    native::project(report, zone_id)
}

#[cfg(not(windows))]
pub fn project(_: &Report, _: Option<&str>) -> Result<Projection> {
    anyhow::bail!("Windows time zone projection requires Windows")
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod native {
    use super::{LocalInstant, Projection, Report, Result};
    use anyhow::{Context, bail, ensure};
    use std::io;
    use twin_compare::civil::{Instant, MAX_AT};
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME, SYSTEMTIME},
        System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, FileTimeToSystemTime,
            GetDynamicTimeZoneInformation, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
            TIME_ZONE_ID_INVALID,
        },
    };

    fn key(zone: &DYNAMIC_TIME_ZONE_INFORMATION) -> Result<String> {
        let name = &zone.TimeZoneKeyName;
        let end = name
            .iter()
            .position(|&unit| unit == 0)
            .context("unterminated Windows zone key")?;
        ensure!(end > 0, "Windows time zone has no key name");
        String::from_utf16(&name[..end]).context("invalid Windows zone key")
    }

    fn resolve(requested: Option<&str>) -> Result<(String, DYNAMIC_TIME_ZONE_INFORMATION)> {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let Some(requested) = requested else {
            // SAFETY: zone is an initialized writable structure for this synchronous call.
            if unsafe { GetDynamicTimeZoneInformation(&mut zone) } == TIME_ZONE_ID_INVALID {
                return Err(io::Error::last_os_error()).context("read current Windows time zone");
            }
            return Ok((key(&zone)?, zone));
        };
        ensure!(
            !requested.is_empty()
                && requested.encode_utf16().count() < zone.TimeZoneKeyName.len()
                && !requested.chars().any(char::is_control),
            "invalid Windows time zone key"
        );
        for index in 0..=u32::MAX {
            // SAFETY: each call fills the same live, writable output structure.
            match unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } {
                ERROR_SUCCESS => {
                    let id = key(&zone)?;
                    if requested.eq_ignore_ascii_case(&id) {
                        return Ok((id, zone));
                    }
                }
                ERROR_NO_MORE_ITEMS => break,
                code => {
                    return Err(io::Error::from_raw_os_error(code as i32))
                        .context("enumerate Windows time zones");
                }
            }
        }
        bail!("unknown Windows time zone key")
    }

    fn stamp(time: &SYSTEMTIME) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}",
            time.wYear,
            time.wMonth,
            time.wDay,
            time.wHour,
            time.wMinute,
            time.wSecond,
            time.wMilliseconds
        )
    }

    fn local(instant: &Instant, zone: &DYNAMIC_TIME_ZONE_INFORMATION) -> Result<LocalInstant> {
        // Windows counts 100-nanosecond units from 1601-01-01, not Unix milliseconds.
        const UNIX_EPOCH_MS: i64 = 11_644_473_600_000;
        const TICKS_PER_MINUTE: i128 = 60 * 10_000_000;
        let ticks = instant
            .unix_ms
            .checked_add(UNIX_EPOCH_MS)
            .and_then(|ms| u64::try_from(ms).ok())
            .and_then(|ms| ms.checked_mul(10_000))
            .context("instant outside Windows FILETIME range")?;
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        // SAFETY: the live input and writable output have the Windows ABI and do not overlap.
        if unsafe { FileTimeToSystemTime(&file, &mut utc) } == 0 {
            return Err(io::Error::last_os_error()).context("convert UTC milliseconds");
        }
        ensure!(
            utc.wYear <= 9999 && format!("{}Z", stamp(&utc)) == instant.utc,
            "inconsistent UTC instant"
        );

        let mut wall = SYSTEMTIME::default();
        // SAFETY: the OS-provided zone and UTC input remain live and separate from wall.
        if unsafe { SystemTimeToTzSpecificLocalTimeEx(zone, &utc, &mut wall) } == 0 {
            return Err(io::Error::last_os_error()).context("apply Windows time zone rules");
        }
        ensure!(
            (1601..=9999).contains(&wall.wYear),
            "local year outside 1601..=9999"
        );
        // Encode the displayed fields on a linear scale to measure the *actual*
        // offset, including changes of date. Resolving the wall time back into
        // the zone would lose which occurrence of a repeated hour was used.
        let mut wall_file = FILETIME::default();
        // SAFETY: the initialized SYSTEMTIME and writable FILETIME do not overlap.
        if unsafe { SystemTimeToFileTime(&wall, &mut wall_file) } == 0 {
            return Err(io::Error::last_os_error()).context("measure local time offset");
        }
        let wall_ticks =
            (u64::from(wall_file.dwHighDateTime) << 32) | u64::from(wall_file.dwLowDateTime);
        let delta = i128::from(wall_ticks) - i128::from(ticks);
        ensure!(
            delta % TICKS_PER_MINUTE == 0,
            "non-minute Windows time offset"
        );
        let offset_minutes = i32::try_from(delta / TICKS_PER_MINUTE)?;
        let sign = if offset_minutes < 0 { '-' } else { '+' };
        let magnitude = offset_minutes.unsigned_abs();
        let local = format!(
            "{}{sign}{:02}:{:02}",
            stamp(&wall),
            magnitude / 60,
            magnitude % 60
        );
        Ok(LocalInstant {
            unix_ms: instant.unix_ms,
            local,
            offset_minutes,
        })
    }

    pub(super) fn project(report: &Report, requested: Option<&str>) -> Result<Projection> {
        ensure!(
            (1..=MAX_AT).contains(&report.decisions.len()),
            "invalid query count"
        );
        let (zone_id, zone) = resolve(requested)?;
        Ok(Projection {
            zone_id,
            from: local(&report.from, &zone)?,
            until: local(&report.until, &zone)?,
            at: report
                .decisions
                .iter()
                .map(|decision| local(&decision.at, &zone))
                .collect::<Result<_>>()?,
        })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use twin_compare::civil::{Input, evaluate, example};

    #[test]
    fn fold_uses_both_real_offsets_and_reopens_under_different_zone_rules() -> Result<()> {
        let input = example("fold-offset")?;
        let report = evaluate(&input)?;
        let eastern = project(&report, Some("Eastern Standard Time"))?;
        assert_eq!(eastern.from.local, "2026-11-01T01:15:00.000-04:00");
        assert_eq!(eastern.until.local, "2026-11-01T01:15:00.000-05:00");
        assert_eq!(eastern.from.offset_minutes, -240);
        assert_eq!(eastern.until.offset_minutes, -300);
        assert_eq!(eastern.until.unix_ms - eastern.from.unix_ms, 3_600_000);
        assert_eq!(eastern.at[0].local, "2026-11-01T01:14:59.000-04:00");
        assert_eq!(eastern.at[1], eastern.from);
        assert_eq!(eastern.at[2].local, "2026-11-01T01:14:59.000-05:00");
        assert_eq!(eastern.at[3], eastern.until);

        let saved = serde_json::to_vec(&input)?;
        let reopened: Input = serde_json::from_slice(&saved)?;
        let replay = evaluate(&reopened)?;
        let pacific = project(&replay, Some("Pacific Standard Time"))?;
        assert_eq!(pacific.from.local, "2026-10-31T22:15:00.000-07:00");
        assert_eq!(pacific.until.local, "2026-10-31T23:15:00.000-07:00");
        assert_eq!(pacific.from.unix_ms, eastern.from.unix_ms);
        assert_eq!(pacific.until.unix_ms, eastern.until.unix_ms);
        assert_eq!(replay, report);
        assert_eq!(evaluate(&example("fold-utc")?)?, report);
        assert_eq!(
            report.decisions.iter().map(|d| d.valid).collect::<Vec<_>>(),
            [false, true, true, false]
        );
        Ok(())
    }

    #[test]
    fn system_default_and_numeric_offsets_preserve_milliseconds() -> Result<()> {
        let report = evaluate(&example("millisecond")?)?;
        let local = project(&report, None)?;
        assert!(!local.zone_id.is_empty());
        assert_eq!(local.from.unix_ms, report.from.unix_ms);
        assert_eq!(local.at[1], local.from);
        assert_eq!(local.at[2], local.until);
        let utc = project(&report, Some("UTC"))?;
        assert_eq!(utc.from.local, "2026-11-01T05:15:00.001+00:00");
        let nepal = project(&report, Some("Nepal Standard Time"))?;
        assert_eq!(nepal.from.local, "2026-11-01T11:00:00.001+05:45");
        assert_eq!(nepal.until.local, "2026-11-01T11:00:00.002+05:45");
        assert_eq!(nepal.from.offset_minutes, 345);
        Ok(())
    }

    #[test]
    fn unknown_keys_and_inconsistent_instants_do_not_fall_back() -> Result<()> {
        let mut report = evaluate(&example("fold-utc")?)?;
        for invalid in ["", "UTC\0", "UTC ", "No Such Zone"] {
            assert!(project(&report, Some(invalid)).is_err());
        }
        report.from.unix_ms += 1;
        assert!(project(&report, Some("UTC")).is_err());
        report.from.unix_ms = i64::MAX;
        assert!(project(&report, Some("UTC")).is_err());
        Ok(())
    }
}

#[cfg(all(test, not(windows)))]
#[test]
fn no_fabricated_windows_rules_on_other_hosts() -> Result<()> {
    use twin_compare::civil::{evaluate, example};
    let report = evaluate(&example("fold-offset")?)?;
    assert!(project(&report, Some("UTC")).is_err());
    assert!(project(&report, None).is_err());
    Ok(())
}
