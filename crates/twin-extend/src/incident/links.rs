use super::{Assessment, Decision, Input, journey, stream};
use anyhow::{Context, Result};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Totals {
    pub failed: usize,
    pub linked: usize,
    pub readings: BTreeSet<usize>,
    pub alarms: BTreeSet<usize>,
}

// Inclusive seconds. A reading uses the full possible interval. An alarm
// uses only the core that survives both endpoints moving inward.
struct Window {
    index: usize,
    first: u64,
    last: u64,
}

struct Evidence {
    down: Vec<Window>,
    alarms: Vec<Window>,
}

struct Comparison<'a> {
    aligned: Vec<&'a Window>,
    uncertain: Vec<&'a Window>,
}

// Admission belongs to the selected replay. Render its same receipt bound
// independently of the source window used for the comparison.
fn receipt(history: &stream::Input, known: u32, source_error: Option<u32>) -> Result<String> {
    let (_, latest) = history
        .receipt_window(known, source_error)
        .context("Unbounded admitted receipt")?;
    let error = latest
        .checked_sub(u64::from(known))
        .context("Invalid admitted receipt bound")?;
    Ok(if error == 0 {
        format!("known at {known} s.")
    } else {
        format!("receipt {known} ± {error} s (latest {latest} s).")
    })
}

fn reading_lines(
    history: &stream::Input,
    windows: &[&Window],
    pointers: &mut Vec<String>,
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for (position, w) in windows.iter().enumerate() {
        let r = &history.rows[w.index];
        pointers.push(format!("/input/stream/rows/{}", w.index));
        lines.push(format!(
            "Down reading {} · {} in [{}, {}] s inclusive, {}",
            position + 1,
            serde_json::to_string(&r.id)?,
            w.first,
            w.last,
            receipt(history, r.known, r.uncertainty)?
        ));
    }
    Ok(lines)
}

impl Evidence {
    fn admitted(history: &stream::Input) -> Result<Self> {
        // Only the selected replay can identify admitted logical receipts.
        // Never reconstruct them from the ledger, a text label or a raw ID.
        let (rows, alerts) = stream::incident_evidence(history);
        let mut down = Vec::new();
        let mut alarms = Vec::new();
        for index in rows {
            let r = &history.rows[index];
            let error = u64::from(r.uncertainty.context("Unbounded admitted reading")?);
            down.push(Window {
                index,
                first: u64::from(r.event)
                    .checked_sub(error)
                    .context("Invalid admitted reading time")?,
                last: u64::from(r.event) + error,
            });
        }
        for index in alerts {
            let a = &history.alarms[index];
            let error = u64::from(a.uncertainty.context("Unbounded admitted alarm")?);
            alarms.push(Window {
                index,
                first: u64::from(a.start) + error,
                last: u64::from(a.end)
                    .checked_sub(error)
                    .context("Invalid admitted alarm time")?,
            });
        }
        Ok(Self { down, alarms })
    }

    fn align(
        &self,
        input: &Input,
        observation: &journey::Observation,
    ) -> std::result::Result<Comparison<'_>, &'static str> {
        let binding = input.permission()?;
        let Some(scope) = observation.scope.as_ref() else {
            return Err("The client observation has no scope to compare with the binding.");
        };
        if scope.realm != binding.scope.realm {
            return Err("The observation realm differs from the permitted binding.");
        }
        if scope.subject != binding.scope.subject {
            return Err("The client incarnation differs from the permitted binding.");
        }
        if scope.service != binding.scope.service {
            return Err("The service differs from the permitted binding.");
        }
        if scope.vantage != binding.scope.vantage {
            return Err("The observation vantage differs from the permitted binding.");
        }
        if observation.observer.as_ref() != Some(&binding.observer) {
            return Err("The client observation source differs from the permitted observer.");
        }
        if observation.resource.as_ref() != Some(&binding.signal.dependency) {
            return Err("The failed stage has a missing or different dependency.");
        }
        let (Some(start), Some(stop)) = (observation.from_us, observation.until_us) else {
            return Err("The failed stage lacks a complete window.");
        };
        if self.down.is_empty() {
            return Err("No admitted down reading at this event and knowledge cut.");
        }
        let mut aligned = Vec::new();
        let mut uncertain = Vec::new();
        for w in &self.down {
            // A sum of two u32 seconds times 1,000,000 fits in u64. The
            // microsecond upper endpoint is exclusive, even for a point.
            let first = w.first * 1_000_000;
            let last = w.last * 1_000_000;
            if first >= start && last < stop {
                aligned.push(w);
            } else if first < stop && last >= start {
                uncertain.push(w);
            }
        }
        if aligned.is_empty() && uncertain.is_empty() {
            return Err("No admitted down reading overlaps the failed stage window.");
        }
        Ok(Comparison { aligned, uncertain })
    }

    fn describe(
        &self,
        history: &stream::Input,
        aligned: &[&Window],
        pointers: &mut Vec<String>,
        totals: &mut Totals,
    ) -> Result<String> {
        let mut lines = reading_lines(history, aligned, pointers)?;
        totals.readings.extend(aligned.iter().map(|w| w.index));
        // An alarm points only to the readings it wholly covers. Numbering
        // each reading once bounds display size even at maximum fan-out.
        let mut attached = 0;
        let mut per_reading = vec![Vec::new(); aligned.len()];
        for alarm in &self.alarms {
            let a = &history.alarms[alarm.index];
            let id = serde_json::to_string(&a.id)?;
            let mut numbers = Vec::new();
            for (i, w) in aligned.iter().enumerate() {
                if alarm.first <= w.first && w.last <= alarm.last {
                    numbers.push((i + 1).to_string());
                    per_reading[i].push(id.clone());
                }
            }
            if numbers.is_empty() {
                continue;
            }
            attached += 1;
            totals.alarms.insert(alarm.index);
            pointers.push(format!("/input/stream/alarms/{}", alarm.index));
            lines.push(format!(
                "External alarm {} · {} The guaranteed [{}, {}] s window covers reading numbers {}.",
                id,
                receipt(history, a.known, a.uncertainty)?,
                alarm.first,
                alarm.last,
                numbers.join(", ")
            ));
        }
        if attached == 0 {
            lines.push("No admitted alarm covers a whole linked reading.".into());
        } else if aligned.len() > 1 {
            // A small group can be read in both directions. Bound the
            // redundant index after JSON escaping. In dense groups the
            // numbered reverse map below always remains authoritative.
            let extra: Vec<_> = per_reading
                .into_iter()
                .map(|ids| {
                    if ids.is_empty() {
                        " No covering alarm.".to_owned()
                    } else {
                        format!(" Covering alarms {}.", ids.join(", "))
                    }
                })
                .collect();
            if serde_json::to_vec(&extra)?.len() <= 2048 {
                for (line, suffix) in lines.iter_mut().zip(extra) {
                    line.push_str(&suffix);
                }
            } else {
                lines.push("Dense alarm set. Use the reading numbers above for the exact assignment of every alarm.".into());
            }
        }
        lines.push(
            "Compare each reading separately. Different windows do not establish a shared event. Cause unknown."
                .into(),
        );
        Ok(lines.join("\n"))
    }
}

fn describe_permission(input: &Input, report: &mut Assessment) -> Result<()> {
    let (decision, detail) = match input.permission() {
        Ok(b) => (
            Decision::Clear,
            format!(
                "The file permits comparison for {} in realm {} on {} at {}. Client source {} maps to signal observer {} for dependency {}. The full signal key must match. Each failed stage needs its own matching resource and time. The stream cut applies only to signal history. Client attempts have no knowledge timestamp.",
                b.scope.subject,
                b.scope.realm,
                b.scope.service,
                b.scope.vantage,
                b.observer,
                serde_json::to_string(&b.signal.observer)?,
                serde_json::to_string(&b.signal.dependency)?
            ),
        ),
        Err(reason) => (
            Decision::Hold,
            format!(
                "{reason} Keep client results and signal history separate. A timespan or a shared label alone cannot authorize a link."
            ),
        ),
    };
    report.finding(
        "incident.binding",
        decision,
        "Which observations may be compared?",
        detail,
        input.context(),
    );
    Ok(())
}

pub(super) fn review(
    input: &Input,
    client: &Assessment,
    report: &mut Assessment,
) -> Result<Totals> {
    describe_permission(input, report)?;
    let evidence = Evidence::admitted(&input.stream)?;
    // The journey's stable row finding carries its complete admission and
    // stage semantics. A failed synthetic or a raw unqualified "fail" is
    // never a client failure. IDs are unique within each validated array.
    let blocked = client
        .findings
        .iter()
        .filter(|f| f.decision == Decision::Block)
        .filter_map(|f| f.id.strip_prefix("journey-observation-"))
        .collect::<BTreeSet<_>>();
    let mut observations = input
        .journey
        .observations
        .iter()
        .enumerate()
        .filter(|(_, o)| blocked.contains(o.id.as_str()))
        .collect::<Vec<_>>();
    observations.sort_unstable_by_key(|(_, o)| (&o.attempt, o.from_us, &o.id));
    let mut totals = Totals::default();
    for (index, row) in observations {
        let Some(attempt) = input
            .journey
            .attempts
            .iter()
            .position(|a| a.id == row.attempt && a.kind == journey::Kind::Client)
        else {
            continue;
        };
        totals.failed += 1;
        let mut pointers = vec![
            format!("/input/journey/attempts/{attempt}"),
            format!("/input/journey/observations/{index}"),
        ];
        pointers.extend(input.context());
        if input.stream.receipt_error_seconds.is_some() {
            pointers.push("/input/stream/receipt_error_seconds".into());
        }
        let reason = match evidence.align(input, row) {
            Ok(Comparison { aligned, uncertain }) => {
                // A proven reading never settles the timing of a different
                // reading. Keep the two witness sets and their counts apart.
                if !uncertain.is_empty() {
                    let mut uncertain_refs = pointers.clone();
                    let lines = reading_lines(&input.stream, &uncertain, &mut uncertain_refs)?;
                    report.finding(
                        format!("incident.uncertain.{}", row.id),
                        Decision::Hold,
                        format!("{} · {} · possible overlap", row.attempt, row.id),
                        format!(
                            "Clock uncertainty crosses the failed stage boundary [{}, {}) µs. These down readings may fall outside this stage and are excluded from its links.\n{}",
                            row.from_us.context("Missing compared start")?,
                            row.until_us.context("Missing compared end")?,
                            lines.join("\n")
                        ),
                        uncertain_refs,
                    );
                }
                if !aligned.is_empty() {
                    totals.linked += 1;
                    let lines =
                        evidence.describe(&input.stream, &aligned, &mut pointers, &mut totals)?;
                    report.finding(
                        format!("incident.group.{}", row.id),
                        Decision::Block,
                        format!("{} · {} · failed client stage and signal", row.attempt, row.id),
                        format!(
                            "The client failure window [{}, {}) µs contains the full timing range of each listed reading.\n{lines}",
                            row.from_us.context("Missing linked start")?,
                            row.until_us.context("Missing linked end")?
                        ),
                        pointers,
                    );
                    continue;
                }
                "Clock uncertainty crosses the failed stage boundary. Overlap is unproven."
            }
            Err(reason) => reason,
        };
        pointers.push("/input/stream/rows".into());
        report.finding(
            format!("incident.separate.{}", row.id),
            Decision::Hold,
            format!("{} · {} · link unproven", row.attempt, row.id),
            format!(
                "{reason} The direct client failure stands independently. A gap or external alarm cannot supply a down reading."
            ),
            pointers,
        );
    }
    Ok(totals)
}
