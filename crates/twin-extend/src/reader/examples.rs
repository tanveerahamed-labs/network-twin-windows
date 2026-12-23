use super::{Grant, Input, Profile, Receipt, Source, digest};
use anyhow::{Result, bail};

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "prism-counters",
        "Read adjacent wide counters in two native forms",
    ),
    ("ribbon-table", "Trace a lane table to its text cells"),
    ("ribbon-empty", "Verify a complete empty file"),
    ("prism-cut", "Keep the intact lane before a torn record"),
    (
        "prism-embedded",
        "Withhold embedded text in a structured report",
    ),
    (
        "ribbon-conflict",
        "Compare conflicting rows for the same lane",
    ),
    ("ribbon-target", "Catch a different training target"),
    (
        "prism-version",
        "Review identical bytes with an unsupported release",
    ),
    (
        "ribbon-expired",
        "Review the same file after its grant expires",
    ),
];

const RIBBON: &str = "RIBBON 3 bay7 north c2 cut8\nLANE ja4 open 9007199254740993\nSEAL 1\n";
const PRISM: &str = concat!(
    "{\"schema\":\"prism-5\",\"target\":\"bay7\",\"context\":\"north\",\"scope\":\"c2\",\"revision\":\"cut8\"}\n",
    "{\"lane\":\"ja4\",\"gate\":\"on\",\"octets\":\"9007199254740993\"}\n",
    "{\"lane\":\"jt5\",\"octets\":9007199254740992,\"gate\":\"off\"}\n",
    "{\"end\":2}\n",
);

fn source(profile: Profile, release: &str) -> Source {
    let (vendor, family, method, interpretation, operation) = match profile {
        Profile::Ribbon => ("Lumen", "Ribbon", "text-file", "r1", "lane-list"),
        Profile::Prism => ("Umber", "Prism", "jsonl-file", "p1", "lane-cards"),
    };
    Source {
        vendor: Some(vendor.into()),
        family: Some(family.into()),
        release: Some(release.into()),
        role: Some("lane-table".into()),
        method: Some(method.into()),
        encoding: Some("utf8".into()),
        interpretation: Some(interpretation.into()),
        features: Some(vec!["lanes".into(), "wide".into()]),
        deviations: Some(vec![]),
        operation: Some(operation.into()),
        argument: Some("all".into()),
        privilege: Some("reader".into()),
        target: Some("bay7".into()),
        observer: Some("learner".into()),
        context: Some("north".into()),
        scope: Some("c2".into()),
        revision: Some("cut8".into()),
    }
}

pub fn example(slug: &str) -> Result<Input> {
    let (profile, release, payload) = match slug {
        "prism-counters" => (Profile::Prism, "5.0", PRISM),
        "prism-version" => (Profile::Prism, "5.1", PRISM),
        "ribbon-table" | "ribbon-expired" | "ribbon-target" => (Profile::Ribbon, "3.2", RIBBON),
        "ribbon-empty" => (
            Profile::Ribbon,
            "3.2",
            "RIBBON 3 bay7 north c2 cut8\nSEAL 0\n",
        ),
        "prism-cut" => (
            Profile::Prism,
            "5.0",
            concat!(
                "{\"schema\":\"prism-5\",\"target\":\"bay7\",\"context\":\"north\",\"scope\":\"c2\",\"revision\":\"cut8\"}\n",
                "{\"lane\":\"ja4\",\"gate\":\"on\",\"octets\":\"9007199254740993\"}\n",
                "{\"lane\":\"jt5\",\"gate\":\"off\",\"octets\":"
            ),
        ),
        "prism-embedded" => (
            Profile::Prism,
            "5.0",
            concat!(
                "{\"schema\":\"prism-5\",\"target\":\"bay7\",\"context\":\"north\",\"scope\":\"c2\",\"revision\":\"cut8\"}\n",
                "{\"output\":\"LANE ja4 open 1\"}\n",
                "{\"end\":1}\n"
            ),
        ),
        "ribbon-conflict" => (
            Profile::Ribbon,
            "3.2",
            concat!(
                "RIBBON 3 bay7 north c2 cut8\n",
                "LANE ja4 open 42\nLANE jt5 shut 3\nLANE ja4 shut 42\nSEAL 3\n"
            ),
        ),
        _ => bail!("Unknown reader example"),
    };
    let actual = source(profile, release);
    let mut allowed = actual.clone();
    if slug == "ribbon-target" {
        allowed.target = Some("bay8".into());
    }
    let outcome = if slug == "prism-cut" {
        "partial"
    } else {
        "finished"
    };
    Ok(Input {
        review_tick: Some(if slug == "ribbon-expired" { 30 } else { 28 }),
        grant: Some(Grant {
            from: Some(10),
            until: Some(30),
            source: Some(allowed),
        }),
        receipt: Some(Receipt {
            tick: Some(20),
            outcome: Some(outcome.into()),
            length: Some(u32::try_from(payload.len())?),
            sha256: Some(digest(payload)),
            source: Some(actual),
        }),
        payload: payload.into(),
    })
}
