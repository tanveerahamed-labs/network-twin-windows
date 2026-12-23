use super::Input;
use crate::{digest, reader};
use anyhow::{Context, Result, bail};

pub const EXAMPLES: &[(&str, &str)] = &[
    ("ribbon-table", "Check the original Ribbon read"),
    ("other-target", "Check the same read against bay8"),
    ("prism-counters", "Check the original Prism read"),
    ("bay8-table", "Check bay8's own table"),
    ("partial", "Keep a partial read separate"),
    ("expired", "Review at the grant deadline"),
    ("unknown-card", "Review without a known card"),
    ("wrong-environment", "Compare a different environment"),
    ("wrong-operation", "Change both operation claims"),
    ("edited-bytes", "Recheck a rehashed file"),
    ("missing-receipt", "Review without a receipt"),
    ("wrong-generation", "Check another work generation"),
];

pub fn example(slug: &str) -> Result<Input> {
    let profile = match slug {
        "prism-counters" => "prism-counters",
        "ribbon-table" | "other-target" | "bay8-table" | "partial" | "expired" | "unknown-card"
        | "wrong-environment" | "wrong-operation" | "edited-bytes" | "missing-receipt"
        | "wrong-generation" => "ribbon-table",
        _ => bail!("Unknown operation example"),
    };
    let mut input = Input {
        card: Some("bay7-read".into()),
        environment: Some("synthetic".into()),
        tenant: Some("training".into()),
        actor: Some("learner".into()),
        work: Some("review-7".into()),
        generation: Some(1),
        grant_id: Some("grant-7".into()),
        purpose: Some("lane-review".into()),
        read: reader::example(profile)?,
    };
    let read = &mut input.read;
    match slug {
        "other-target" => input.card = Some("bay8-read".into()),
        "unknown-card" => input.card = Some("unlisted".into()),
        "wrong-environment" => input.environment = Some("other-lab".into()),
        "wrong-generation" => input.generation = Some(2),
        "expired" => read.review_tick = Some(30),
        "missing-receipt" => read.receipt = None,
        "partial" => {
            let receipt = read.receipt.as_mut().context("Missing example receipt")?;
            receipt.outcome = Some("partial".into());
        }
        "bay8-table" | "wrong-operation" | "edited-bytes" => {
            let grant = read.grant.as_mut().context("Missing example grant")?;
            let receipt = read.receipt.as_mut().context("Missing example receipt")?;
            match slug {
                "bay8-table" => {
                    input.card = Some("bay8-read".into());
                    for src in [&mut grant.source, &mut receipt.source] {
                        let source = src.as_mut().context("Missing example source")?;
                        source.target = Some("bay8".into());
                    }
                    read.payload = read.payload.replace("bay7", "bay8");
                }
                "wrong-operation" => {
                    for src in [&mut grant.source, &mut receipt.source] {
                        let source = src.as_mut().context("Missing example source")?;
                        source.operation = Some("lane-summary".into());
                    }
                }
                _ => read.payload = read.payload.replace("0993", "0994"),
            }
            receipt.length = Some(u32::try_from(read.payload.len())?);
            receipt.sha256 = Some(digest(read.payload.as_bytes()));
        }
        _ => (),
    }
    Ok(input)
}
