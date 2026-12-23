use super::{Binding, Input};
use crate::{journey, stream};
use anyhow::{Context, Result};

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "shared-window",
        "A failed client, two alarms, a missing sample and later health",
    ),
    ("wrong-scope", "Same time, different permitted vantage"),
    (
        "no-overlap",
        "The failed stage ends just as the signal drops",
    ),
    ("earlier-cut", "The down reading has not arrived yet"),
    ("client-clear", "The signal failed and the clients passed"),
    ("unbound", "No permission to connect the two views"),
];

pub fn example(slug: &str) -> Result<Input> {
    let mut journey = journey::example("earlier-failure")?;
    let mut stream = stream::example("brief-outage")?;

    // Place both synthetic cases on the same declared clock. The morning
    // application window is [10_000_000, 10_180_000) microseconds.
    let clock = |t: u64| 5_800_000 + 3_000 * t;
    for a in &mut journey.attempts {
        a.from_us = clock(a.from_us);
        a.until_us = clock(a.until_us);
    }
    for r in &mut journey.observations {
        r.from_us = r.from_us.map(clock);
        r.until_us = r.until_us.map(clock);
    }
    for p in &mut journey.packets {
        p.at_us = p.at_us.map(clock);
        p.resolution_us = p.resolution_us.map(|width| width * 3_000);
    }
    let failure = journey
        .observations
        .iter_mut()
        .find(|r| r.id == "morning-application")
        .context("Missing client example")?;
    let scope = failure.scope.clone().context("Missing client scope")?;
    failure.resource = Some("orders-api".into());
    stream.signal.identity.clone_from(&scope.subject);
    stream.signal.scope.clone_from(&scope.realm);
    stream.signal.service.clone_from(&scope.service);
    stream.signal.dependency = "orders-api".into();
    stream.signal.path = "/orders/api/status".into();
    for row in &mut stream.rows {
        row.signal.clone_from(&stream.signal);
        if row.id == "outage" {
            // A directly observed update does not fill the missing sample.
            row.kind = stream::Kind::Update;
        }
    }
    for alarm in &mut stream.alarms {
        alarm.signal.clone_from(&stream.signal);
    }
    let mut binding = Binding {
        scope,
        observer: failure
            .observer
            .clone()
            .context("Missing client observer")?,
        signal: stream.signal.clone(),
    };
    match slug {
        "shared-window" | "unbound" => {}
        "wrong-scope" => binding.scope.vantage = "branch-b".into(),
        "no-overlap" => {
            failure.from_us = Some(9_900_000);
            failure.until_us = Some(10_000_000);
        }
        "earlier-cut" => {
            stream.cut = stream.earlier.pop().context("Missing earlier cut")?;
        }
        "client-clear" => failure.outcome = journey::Outcome::Pass,
        _ => anyhow::bail!("Unknown incident example"),
    }
    Ok(Input {
        journey,
        stream,
        binding: (slug != "unbound").then_some(binding),
        shared_clock: Some(true),
    })
}
