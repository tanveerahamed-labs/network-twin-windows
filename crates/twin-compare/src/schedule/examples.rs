use super::*;
use anyhow::bail;

pub const CASES: &[&str] = &[
    "approval-blocked",
    "independent",
    "at-release",
    "before-release",
    "retry-replay",
    "retry-clean",
];

// 1970-01-01 at 10:00 UTC. A minute is exactly 60,000 clock ticks.
const TEN: u64 = 36_000_000;
const MINUTE: u64 = 60_000;

pub fn example(name: &str) -> Result<Input> {
    let job = |task: &str, attempt: u32, minute: u64, duration: u64| Job {
        target: Attempt {
            task: task.into(),
            attempt,
        },
        requested_ms: TEN + minute * MINUTE,
        duration_ms: duration * MINUTE,
        requires_approval: false,
        depends_on: vec![],
        receipt: format!("receipt-{task}-{attempt}"),
        outcome: Outcome::Success,
    };
    let mut redeliveries = Vec::new();
    let jobs = match name {
        "approval-blocked" | "independent" => {
            let mut a = job("A", 1, 0, 1);
            a.requires_approval = true;
            let mut b = job("B", 1, 0, 1);
            if name == "approval-blocked" {
                b.depends_on.push("A".into());
            }
            vec![a, b, job("C", 1, 0, 1)]
        }
        "at-release" | "before-release" => {
            let mut b = job("B", 1, 10, 1);
            if name == "before-release" {
                b.requested_ms -= 1;
            }
            vec![job("A", 1, 0, 10), b]
        }
        "retry-replay" | "retry-clean" => {
            let mut first = job("A", 1, 0, 2);
            first.outcome = Outcome::Failure;
            if name == "retry-replay" {
                redeliveries.push(Delivery {
                    at_ms: TEN + 4 * MINUTE,
                    target: first.target.clone(),
                    receipt: first.receipt.clone(),
                    outcome: first.outcome,
                });
            }
            vec![first, job("A", 2, 3, 5), job("B", 1, 5, 1)]
        }
        _ => bail!("unknown schedule example"),
    };
    Ok(Input {
        capacity: 1,
        jobs,
        approvals: Vec::new(),
        redeliveries,
    })
}
