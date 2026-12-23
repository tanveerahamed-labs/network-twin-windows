use super::*;

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "earlier-failure",
        "An application failure, a healthy probe and a later pass",
    ),
    (
        "wired-assignment",
        "Link up with conflicting VLAN assignments",
    ),
    (
        "wireless-retry",
        "A wireless login succeeds after a failed authentication",
    ),
    ("wan-path", "The branch path is missing from this interval"),
    (
        "short-capture",
        "A short capture limits an otherwise complete journey",
    ),
    (
        "sampling-loss",
        "Transport loss and an unmeasured application sample",
    ),
    ("monitor-only", "A successful monitor with no client record"),
    ("wired-pass", "A fully observed wired attempt"),
];

fn run(id: &str, kind: Kind, access: Access, start: u64) -> Attempt {
    let (subject, vantage) = match kind {
        Kind::Client => ("desk-4-v2", "branch-a"),
        Kind::Synthetic => ("check-7-v1", "branch-b"),
    };
    Attempt {
        id: id.to_owned(),
        kind,
        access,
        scope: Scope {
            realm: "practice".into(),
            subject: subject.into(),
            service: "orders-read-v1".into(),
            vantage: vantage.into(),
        },
        from_us: start,
        until_us: start + 1000,
    }
}

fn observed_resource(stage: Stage) -> Option<String> {
    let resource = match stage {
        Stage::Port => "desk-port-2",
        Stage::Authorization => "session-5",
        Stage::Vlan => "segment-17",
        Stage::Policy => "assignment-8",
        Stage::Lease => "lease-36",
        Stage::Gateway => "edge-2",
        Stage::Ap => "hall-8",
        Stage::Association => "assoc-13",
        Stage::Roam => "stable-assoc-13",
        Stage::Authentication => "login-5",
        Stage::Segment => "segment-19",
        Stage::Egress => "edge-5",
        Stage::Path => "route-1",
        _ => return None,
    };
    Some(resource.to_owned())
}

fn add_run(input: &mut Input, a: Attempt, failed: Option<Stage>) {
    for (index, &stage) in a.access.stages().iter().enumerate() {
        let from = a.from_us + index as u64 * 100;
        let outcome = if Some(stage) == failed {
            Outcome::Fail
        } else {
            Outcome::Pass
        };
        let observer = match (a.kind, a.access, stage.needs_resource()) {
            (Kind::Synthetic, _, _) => "branch-probe",
            (Kind::Client, Access::Wired, true) => "access-log",
            (Kind::Client, Access::Wireless, true) => "radio-log",
            (Kind::Client, Access::Wan, true) => "egress-log",
            _ => "client-log",
        };
        input.observations.push(Observation {
            id: format!("{}-{}", a.id, stage.token()),
            attempt: a.id.clone(),
            scope: Some(a.scope.clone()),
            stage,
            outcome,
            observer: Some(observer.into()),
            resource: observed_resource(stage),
            from_us: Some(from),
            until_us: Some(from + 60),
            sent: Some(5),
            lost: Some(0),
        });
        if outcome == Outcome::Fail {
            break;
        }
    }
    input.attempts.push(a);
}

fn descriptor(a: &Attempt) -> Packet {
    Packet {
        id: "note-3".into(),
        attempt: a.id.clone(),
        scope: Some(a.scope.clone()),
        observer: Some("archived-view".into()),
        interface: Some("branch-link-1".into()),
        format: PacketFormat::SyntheticV1,
        offset: Some(1248),
        at_us: Some(a.from_us + 420),
        resolution_us: Some(10),
        filter: Some("orders-only".into()),
        original_bytes: Some(96),
        captured_bytes: Some(96),
        dropped: Some(0),
        truncated: Some(false),
    }
}

pub fn example(slug: &str) -> Result<Input> {
    let mut input = Input {
        attempts: Vec::new(),
        observations: Vec::new(),
        packets: Vec::new(),
    };
    match slug {
        "earlier-failure" => {
            let client = run("morning", Kind::Client, Access::Wan, 1000);
            input.packets.push(descriptor(&client));
            add_run(&mut input, client, Some(Stage::Application));
            add_run(
                &mut input,
                run("monitor", Kind::Synthetic, Access::Wan, 1000),
                None,
            );
            add_run(
                &mut input,
                run("retry", Kind::Client, Access::Wan, 3000),
                None,
            );
        }
        "wired-assignment" | "wired-pass" => {
            add_run(
                &mut input,
                run("desk", Kind::Client, Access::Wired, 1000),
                None,
            );
            if slug == "wired-assignment" {
                let mut second = input
                    .observations
                    .iter()
                    .find(|r| r.stage == Stage::Vlan)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Missing example VLAN"))?;
                second.id = "other-vlan".into();
                second.resource = Some("segment-18".into());
                second.observer = Some("assignment-log".into());
                input.observations.push(second);
                input
                    .observations
                    .retain(|r| r.stage != Stage::Authorization);
            }
        }
        "wireless-retry" => {
            add_run(
                &mut input,
                run("first", Kind::Client, Access::Wireless, 1000),
                Some(Stage::Authentication),
            );
            add_run(
                &mut input,
                run("second", Kind::Client, Access::Wireless, 3000),
                None,
            );
        }
        "wan-path" => {
            add_run(
                &mut input,
                run("branch", Kind::Client, Access::Wan, 1000),
                Some(Stage::Transport),
            );
            for r in &mut input.observations {
                if r.stage == Stage::Path {
                    r.from_us = Some(3000);
                    r.until_us = Some(3060);
                }
            }
        }
        "short-capture" => {
            let a = run("branch", Kind::Client, Access::Wan, 1000);
            let mut note = descriptor(&a);
            note.captured_bytes = Some(32);
            note.truncated = Some(true);
            input.packets.push(note);
            add_run(&mut input, a, None);
        }
        "sampling-loss" => {
            add_run(
                &mut input,
                run("branch", Kind::Client, Access::Wan, 1000),
                None,
            );
            for r in &mut input.observations {
                if r.stage == Stage::Transport {
                    r.lost = Some(2);
                }
                if r.stage == Stage::Application {
                    r.sent = Some(0);
                }
            }
        }
        "monitor-only" => {
            add_run(
                &mut input,
                run("monitor", Kind::Synthetic, Access::Wan, 1000),
                None,
            );
        }
        _ => anyhow::bail!("Unknown journey example"),
    }
    Ok(input)
}
