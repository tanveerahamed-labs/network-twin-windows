use super::*;
use timestamp::parse;

#[test]
fn repeated_hour_and_utc_control_agree_at_both_boundaries() -> Result<()> {
    let input = example("fold-offset")?;
    let control = example("fold-utc")?;
    assert_ne!(input.from, control.from);
    let report = evaluate(&input)?;
    assert_eq!(report, evaluate(&control)?);
    assert_eq!(report.from.utc, "2026-11-01T05:15:00.000Z");
    assert_eq!(report.until.utc, "2026-11-01T06:15:00.000Z");
    assert_eq!(report.from.unix_ms, 1_793_510_100_000);
    assert_eq!(report.until.unix_ms, 1_793_513_700_000);
    assert_eq!(report.until.unix_ms - report.from.unix_ms, 3_600_000);
    assert_eq!(
        report
            .decisions
            .iter()
            .map(|d| (d.at.unix_ms, d.valid, d.reason))
            .collect::<Vec<_>>(),
        [
            (1_793_510_099_000, false, Validity::BeforeStart),
            (1_793_510_100_000, true, Validity::WithinInterval),
            (1_793_513_699_000, true, Validity::WithinInterval),
            (1_793_513_700_000, false, Validity::AtOrAfterEnd),
        ]
    );
    Ok(())
}

#[test]
fn exact_milliseconds_query_order_duplicates_and_offset_crossing() -> Result<()> {
    let mut input = example("millisecond")?;
    let report = evaluate(&input)?;
    assert_eq!(report.from.unix_ms, 1_793_510_100_001);
    assert_eq!(report.until.unix_ms - report.from.unix_ms, 1);
    assert_eq!(
        report.decisions.iter().map(|d| d.valid).collect::<Vec<_>>(),
        [false, true, false, false]
    );
    input.from = "2026-11-01T01:59:59.999-04:00".into();
    input.until = "2026-11-01T01:00:00.001-05:00".into();
    input.at = [
        "2026-11-01T06:00:00.001Z",
        "2026-11-01T05:59:59.999Z",
        "2026-11-01T06:00:00.000Z",
        "2026-11-01T01:00:00-05:00",
        "2026-11-01T05:59:59.998Z",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let result = evaluate(&input)?;
    assert_eq!(result.until.unix_ms - result.from.unix_ms, 2);
    assert_eq!(
        result.decisions.iter().map(|d| d.valid).collect::<Vec<_>>(),
        [false, true, true, true, false]
    );
    assert_eq!(result.decisions[2], result.decisions[3]);
    Ok(())
}

#[test]
fn no_bare_time_can_establish_a_result_even_for_a_single_query() -> Result<()> {
    for bare in ["2026-11-01T01:15:00", "2026-11-01T01:15:00.001"] {
        let input = example("fold-offset")?;
        for position in 0..3 {
            let mut invalid = input.clone();
            match position {
                0 => invalid.from = bare.into(),
                1 => invalid.until = bare.into(),
                _ => invalid.at[3] = bare.into(),
            }
            let error = evaluate(&invalid).unwrap_err();
            assert!(format!("{error:#}").contains("explicit"));
        }
    }
    let mut input = example("fold-offset")?;
    input.until = "2026-11-01T05:15:00Z".into();
    assert!(evaluate(&input).is_err());
    input.until = "2026-11-01T05:14:59.999Z".into();
    assert!(evaluate(&input).is_err());
    Ok(())
}

#[test]
fn date_and_clock_validation_never_rounds_or_normalizes_invalid_text() {
    for invalid in [
        "2026-11-01 01:15:00-04:00",
        "2026-11-01T01:15-04:00",
        "2026-11-01T01:15:00-0400",
        "2026-11-01T01:15:00-00:00",
        "2026-11-01T01:15:00-14:01",
        "2026-11-01T01:15:00+05:60",
        "2026-11-01T01:15:00+24:00",
        "2026-11-01T01:15:00+0a:00",
        "2026-11-01T01:15:00z",
        "2026-11-01T01:15:00ZZ",
        "2026-11-01T01:15:00Z ",
        "2026-11-01T01:15:00−04:00",
        "2026-11-01T01:15:0éZ",
        "+026-11-01T01:15:00Z",
        "2026-11-01T01:15:00.1234Z",
        "2026-11-01T01:15:00.Z",
        "2026-11-01T01:15:60Z",
        "2026-11-01T24:00:00Z",
        "2026-11-01T00:60:00Z",
        "2026-02-29T01:15:00Z",
        "1900-02-29T00:00:00Z",
        "2100-02-29T00:00:00Z",
        "2026-04-31T00:00:00Z",
        "2026-00-01T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-01-00T00:00:00Z",
        "1600-12-31T23:59:59Z",
        "1601-01-01T00:00:00+00:01",
        "9999-12-31T23:59:59-00:01",
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn calendar_rollover_fractional_offsets_and_pre_epoch() -> Result<()> {
    for (stamp, ms, canonical) in [
        (
            "1601-01-01T00:00:00Z",
            -11_644_473_600_000,
            "1601-01-01T00:00:00.000Z",
        ),
        (
            "1970-01-01T13:59:59.999+14:00",
            -1,
            "1969-12-31T23:59:59.999Z",
        ),
        ("1969-12-31T10:00:00-14:00", 0, "1970-01-01T00:00:00.000Z"),
        (
            "1970-01-01T05:45:00.1+05:45",
            100,
            "1970-01-01T00:00:00.100Z",
        ),
        (
            "1970-01-01T00:00:00.01+00:00",
            10,
            "1970-01-01T00:00:00.010Z",
        ),
        (
            "2000-02-28T20:30:00-03:30",
            951_782_400_000,
            "2000-02-29T00:00:00.000Z",
        ),
        (
            "2000-03-01T00:15:00+00:30",
            951_867_900_000,
            "2000-02-29T23:45:00.000Z",
        ),
        (
            "9999-12-31T23:59:59.999Z",
            253_402_300_799_999,
            "9999-12-31T23:59:59.999Z",
        ),
    ] {
        let instant = parse(stamp)?;
        assert_eq!(instant.utc, canonical);
        assert_eq!(instant.unix_ms, ms);
        assert_eq!(parse(canonical)?, instant);
    }
    Ok(())
}

#[test]
fn arrays_are_bounded_on_read_and_for_direct_callers() -> Result<()> {
    let mut input = example("fold-utc")?;
    input.at = vec![input.from.clone(); MAX_AT];
    let mut report = evaluate(&input)?;
    assert_eq!(report.decisions.len(), MAX_AT);
    assert_eq!(
        serde_json::from_slice::<Input>(&serde_json::to_vec(&input)?)?,
        input
    );
    assert_eq!(
        serde_json::from_slice::<Report>(&serde_json::to_vec(&report)?)?,
        report
    );
    report.decisions.push(report.decisions[0].clone());
    assert!(serde_json::from_slice::<Report>(&serde_json::to_vec(&report)?).is_err());
    input.at.push(input.from.clone());
    assert!(evaluate(&input).is_err());
    assert!(serde_json::from_slice::<Input>(&serde_json::to_vec(&input)?).is_err());
    input.at.clear();
    assert!(evaluate(&input).is_err());
    assert!(serde_json::from_slice::<Input>(&serde_json::to_vec(&input)?).is_err());
    input.at.push(input.from.clone());
    input.evidence.clear();
    assert!(evaluate(&input).is_err());
    assert!(example("other").is_err());
    Ok(())
}
