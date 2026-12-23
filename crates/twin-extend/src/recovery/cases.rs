use super::{Answer, Attempt, Bucket, Claim, Comparison, Input, Outcome, Result, Time, end_ms};

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "late-recovery",
        "Route back at 3 seconds, effects recover at 12",
    ),
    (
        "deadline-recovery",
        "Recovery exactly at the 10-second deadline",
    ),
    (
        "missing-nine",
        "Missing ninth bucket leaves the deadline open",
    ),
    (
        "clock-boundary",
        "An effect interval straddles the deadline",
    ),
    (
        "later-knowledge",
        "A timely effect reported after the cutoff",
    ),
    ("reused-effect", "Two transactions share one effect"),
    ("load-gap", "The offered load differs from the schedule"),
    (
        "late-effect",
        "One terminal effect arrives a millisecond late",
    ),
    (
        "different-population",
        "Two model opinions cover different populations",
    ),
    (
        "model-disagreement",
        "Comparable models disagree beside timely effects",
    ),
];

fn exact(ms: u32) -> Time {
    Time {
        earliest_ms: ms,
        latest_ms: ms,
        known_ms: ms,
    }
}

fn opinions(slug: &str) -> Option<Comparison> {
    if !matches!(
        slug,
        "late-recovery" | "different-population" | "model-disagreement"
    ) {
        return None;
    }
    let reference = Claim {
        tool: Some("synthetic-path-model".into()),
        version: Some("1.0".into()),
        input_id: Some("trial-blue".into()),
        scope: Some("blue".into()),
        population: Some("all-blue-clients".into()),
        ingress: Some("west".into()),
        boundary: Some("west-to-east".into()),
        terminal: Some("edge".into()),
        mode: Some("modeled".into()),
        assumptions: Some("fixed-selection".into()),
        exclusions: Some("application-effects".into()),
        predicate: Some("route-present".into()),
        branch: Some("primary".into()),
        quantifier: Some("all".into()),
        at_ms: Some(3000),
        witness: Some("reference-branch".into()),
        answer: Some(Answer::Yes),
    };
    let mut external = reference.clone();
    external.witness = Some("independent-branch".into());
    if slug == "different-population" {
        external.population = Some("one-blue-client".into());
    }
    if slug == "model-disagreement" {
        external.answer = Some(Answer::No);
    }
    Some(Comparison {
        reference: Some(reference),
        external: Some(external),
    })
}

pub fn example(slug: &str) -> Result<Input> {
    anyhow::ensure!(
        EXAMPLES.iter().any(|(name, _)| *name == slug),
        "Unknown recovery example"
    );
    let last_failure = if slug == "late-recovery" { 9 } else { 7 };
    let mut buckets = Vec::new();
    for second in 1u8..=12 {
        if second == 9 && slug == "missing-nine" {
            continue;
        }
        let end = end_ms(second);
        let mut attempts = Vec::new();
        for slot in 1u8..=10 {
            let id = u32::from(second - 1) * 10 + u32::from(slot);
            let failed = second <= last_failure && slot == 1;
            let mut time = exact(end);
            if second == 10 && slot == 1 {
                match slug {
                    "clock-boundary" => {
                        time = Time {
                            earliest_ms: end - 1,
                            latest_ms: end + 1,
                            known_ms: end + 2,
                        };
                    }
                    "later-knowledge" => time.known_ms = 13001,
                    "late-effect" => time = exact(end + 1),
                    _ => {}
                }
            }
            let shared = slug == "reused-effect" && second == 9 && slot == 2;
            attempts.push(Attempt {
                slot,
                attempt_id: id,
                effect_id: (!failed).then_some(if shared { id - 1 } else { id }),
                outcome: if failed {
                    Outcome::Failed
                } else {
                    Outcome::Correct
                },
                time: Some(time),
            });
        }
        let offered = if second == 9 && slug == "load-gap" {
            9
        } else {
            10
        };
        buckets.push(Bucket {
            second,
            complete: Some(true),
            offered: Some(offered),
            known_ms: Some(end),
            attempts,
        });
    }
    Ok(Input {
        seconds: 12,
        load: 10,
        deadline_ms: 10000,
        as_of_ms: 13000,
        route: Some(exact(3000)),
        buckets,
        comparison: opinions(slug),
    })
}
