//! Operation-scoped journal and downstream evidence. A transaction ID is
//! unique within an operation and its idempotency scope. Partition names
//! identify the sources that must be closed, not separate effects.
use super::*;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TimeRange {
    pub from: u32,
    pub through: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartitionCoverage {
    pub partition: String,
    pub gaps: Vec<TimeRange>,
    pub witnesses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub required: TimeRange,
    pub partitions: Vec<PartitionCoverage>,
    pub finding: Claim,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Transaction {
    pub transaction: String,
    pub reports: Vec<String>,
    pub attempts: Vec<AttemptKey>,
    pub partitions: Vec<String>,
    pub time: Option<TimeRange>,
    pub timeliness: Claim,
    pub identity: Claim,
    pub producer: Option<Identity>,
    pub producer_evidence: Claim,
    /// Compatible reports of a single transaction count once. If disputed,
    /// count only repetitions of exactly the same effect fields and clock
    /// bounds. Reporting attempts, partitions and observers are provenance.
    pub duplicate_reports: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub event: String,
    pub transaction: String,
    pub time: TimeRange,
    pub link: Claim,
    pub timeliness: Claim,
}

fn timing(time: Option<TimeRange>, deadline: Option<u32>, proof: &[&Event]) -> Claim {
    match (time, deadline) {
        (_, None) => claim(
            Hold,
            "No deadline was declared for this stage",
            proof,
            "Obtain the owner-defined stage deadline",
        ),
        (None, _) => claim(
            Hold,
            "Inconsistent event times",
            proof,
            "Reconcile the original event times",
        ),
        (Some(t), Some(end)) if t.through <= end => {
            claim(Clear, "Observed by the deadline", proof, "")
        }
        (Some(t), Some(end)) if t.from > end => claim(
            Block,
            "Observed after the deadline",
            proof,
            "Investigate the late event",
        ),
        _ => claim(
            Hold,
            "Event time overlaps the deadline",
            proof,
            "Narrow the event time interval",
        ),
    }
}

pub(super) fn transaction(
    r: &Request,
    id: &str,
    reports: &[&Event],
    all: &[&Event],
) -> Transaction {
    let mut identities = BTreeSet::new();
    let mut partitions = BTreeSet::new();
    let mut producers = BTreeSet::new();
    let mut observations = BTreeSet::new();
    let mut attempts = BTreeSet::new();
    let mut sources = Vec::new();
    for &event in reports {
        if let Fact::Commit {
            key,
            principal,
            account,
            target,
            partition,
            producer,
            ..
        } = &event.fact
        {
            identities.insert((principal, account, target));
            observations.insert((principal, account, target, producer, event.at, event.latest));
            attempts.insert(key.clone());
            partitions.insert(partition.clone());
            if let Some(value) = producer {
                sources.push(event);
                producers.insert(value.clone());
            }
        }
    }
    let intended = identities.contains(&(&r.principal, &r.account, &r.target));
    let identity = if identities.len() != 1 && intended {
        claim(
            Hold,
            "Reports disagree on the transaction identity",
            reports,
            "Reconcile the journal principal, account and target",
        )
    } else if intended {
        claim(
            Clear,
            "Transaction matches the required principal, account and target",
            reports,
            "",
        )
    } else {
        claim(
            Block,
            "Transaction violates the required principal, account or target",
            reports,
            "Investigate the misdirected transaction",
        )
    };
    let (producer, producer_evidence) = match producers.len() {
        0 => (
            None,
            claim(
                Hold,
                "Journal has no effect producer",
                reports,
                "Obtain the producer incarnation from the transaction authority",
            ),
        ),
        1 => (
            producers.first().cloned(),
            claim(
                Clear,
                "Effect producer witnessed in the journal",
                &sources,
                "",
            ),
        ),
        _ => (
            None,
            claim(
                Hold,
                "Conflicting transaction producers",
                &sources,
                "Reconcile the reported producer incarnations",
            ),
        ),
    };
    let time = intersection(reports).map(|(from, through)| TimeRange { from, through });
    // An independent journal entry proves an operation effect. Its claimed
    // attempt cannot have caused it before the frontend accepted that attempt.
    // No additional acceptance or dispatch event is required when absent.
    // Even if the transaction clocks disagree, every supporting report
    // must admit an instant at or after the attempt's earliest acceptance.
    // Do not use the latest outlier to rescue an impossible attempt link.
    let upper = reports.iter().map(|event| event.latest).min().unwrap();
    attempts.retain(|key| {
        let accepted: Vec<_> = all
            .iter()
            .copied()
            .filter(|e| matches!(&e.fact, Fact::Accepted { key: k, .. } if k == key))
            .collect();
        if accepted.is_empty() {
            r.attempts
                .iter()
                .any(|a| a.id == key.attempt && a.start <= upper)
        } else {
            intersection(&accepted).is_some_and(|(at, _)| at <= upper)
        }
    });
    let duplicate_reports = if time.is_some() && identities.len() == 1 && producers.len() <= 1 {
        reports.len() - 1
    } else {
        reports.len() - observations.len()
    };
    Transaction {
        transaction: id.to_owned(),
        reports: sorted(reports.iter().map(|e| e.id.clone())),
        attempts: attempts.into_iter().collect(),
        partitions: partitions.into_iter().collect(),
        time,
        timeliness: timing(time, Some(r.deadline), reports),
        identity,
        producer,
        producer_evidence,
        duplicate_reports,
    }
}

// An existential question is settled by any supported matching transaction.
// A wrong or disputed transaction never excludes a different valid commit.
// Proving absence requires coverage of the particular interval being asked.
pub(super) fn matching(
    r: &Request,
    transactions: &[Transaction],
    groups: &BTreeMap<&str, Vec<&Event>>,
    coverage: &Claim,
    evidence: &[&Event],
    by_deadline: bool,
) -> Claim {
    let mut support = Vec::new();
    let mut disputed = Vec::new();
    for tx in transactions {
        if tx.identity.verdict == Block {
            continue;
        }
        let reports = &groups[tx.transaction.as_str()];
        if by_deadline
            && (tx.timeliness.verdict == Block || reports.iter().all(|e| e.at > r.deadline))
        {
            continue;
        }
        if tx.identity.verdict == Clear && (!by_deadline || tx.timeliness.verdict == Clear) {
            support.extend_from_slice(reports);
        } else {
            disputed.extend_from_slice(reports);
        }
    }
    if !support.is_empty() {
        return claim(
            Clear,
            if by_deadline {
                "At least one matching transaction committed by the deadline"
            } else {
                "At least one transaction matches the required principal, account and target"
            },
            &support,
            "",
        );
    }
    if !disputed.is_empty() {
        return claim(
            Hold,
            if by_deadline {
                "A possible matching transaction has unresolved identity or deadline evidence"
            } else {
                "A possible matching transaction has conflicting identity evidence"
            },
            &disputed,
            "Reconcile the original transaction reports",
        );
    }
    if coverage.verdict == Clear {
        claim(
            Block,
            if by_deadline {
                "Closed journal excludes a matching commit by the deadline"
            } else {
                "Closed journal excludes a matching commit through reconciliation"
            },
            evidence,
            "Investigate the missing matching commit",
        )
    } else {
        claim(
            Hold,
            if by_deadline {
                "Open deadline coverage cannot exclude a timely matching commit"
            } else {
                "Open journal coverage cannot exclude another matching commit"
            },
            evidence,
            "Obtain a matching receipt or close the missing journal intervals",
        )
    }
}

#[derive(Clone, Copy)]
pub(super) enum Ledger {
    Journal,
    Downstream,
}

// Merge closed intervals at their native one-second precision. A single
// omitted tick or partition remains visible even if a different one is full.
pub(super) fn coverage(
    input: &Input,
    r: &Request,
    all: &[&Event],
    horizon: u32,
    ledger: Ledger,
) -> Coverage {
    let start = r.attempts.iter().map(|a| a.start).min().unwrap();
    let mut seals = Vec::new();
    let mut partitions = Vec::new();
    let names = match ledger {
        Ledger::Journal => sorted(input.profile.journal_partitions.iter()),
        Ledger::Downstream => vec![&input.profile.queue],
    };
    for name in names {
        let mut intervals = Vec::new();
        let mut witnesses = Vec::new();
        for &e in all {
            if e.fact.operation() != Some((&r.operation, &r.idempotency_scope)) {
                continue;
            }
            let (principal, account, target, part, from, through) = match (ledger, &e.fact) {
                (
                    Ledger::Journal,
                    Fact::Seal {
                        principal,
                        account,
                        target,
                        partition,
                        from,
                        through,
                        ..
                    },
                ) => (principal, account, target, partition, *from, *through),
                (
                    Ledger::Downstream,
                    Fact::FulfillmentSeal {
                        principal,
                        account,
                        target,
                        queue,
                        from,
                        through,
                        ..
                    },
                ) => (principal, account, target, queue, *from, *through),
                _ => continue,
            };
            if principal == &r.principal
                && account == &r.account
                && target == &r.target
                && part == name
                && from <= horizon
                && through >= start
            {
                intervals.push((from, through.min(horizon)));
                witnesses.push(e.id.clone());
                seals.push(e);
            }
        }
        intervals.sort_unstable();
        let mut gaps = Vec::new();
        let mut needed = start;
        for (from, through) in intervals {
            if from > needed {
                gaps.push(TimeRange {
                    from: needed,
                    through: from - 1,
                });
            }
            needed = needed.max(through + 1);
        }
        if needed <= horizon {
            gaps.push(TimeRange {
                from: needed,
                through: horizon,
            });
        }
        witnesses.sort();
        partitions.push(PartitionCoverage {
            partition: name.clone(),
            gaps,
            witnesses,
        });
    }
    let closed = input.cutoff > horizon && partitions.iter().all(|p| p.gaps.is_empty());
    let finding = match (ledger, closed) {
        (Ledger::Journal, true) => claim(
            Clear,
            "All journal partitions cover the required interval",
            &seals,
            "",
        ),
        (Ledger::Downstream, true) => claim(
            Clear,
            "Downstream ledger covers the fulfillment interval",
            &seals,
            "",
        ),
        (_, false) if input.cutoff <= horizon => claim(
            Hold,
            "Knowledge cutoff has not passed the required horizon",
            &seals,
            "Re-evaluate after the inclusive coverage horizon",
        ),
        (Ledger::Journal, false) => claim(
            Hold,
            "Journal coverage is open",
            &seals,
            "Obtain authoritative seals for each missing partition interval",
        ),
        (Ledger::Downstream, false) => claim(
            Hold,
            "Downstream ledger coverage is open",
            &seals,
            "Obtain authoritative queue coverage through the fulfillment deadline",
        ),
    };
    Coverage {
        required: TimeRange {
            from: start,
            through: horizon,
        },
        partitions,
        finding,
    }
}

pub(super) struct Downstream {
    pub(super) deliveries: Vec<Delivery>,
    pub(super) observed: Claim,
    pub(super) coverage: Option<Coverage>,
    pub(super) fulfillment: Claim,
}

pub(super) fn downstream(
    input: &Input,
    r: &Request,
    all: &[&Event],
    transactions: &[Transaction],
) -> Downstream {
    let coverage = r
        .fulfillment_deadline
        .map(|end| coverage(input, r, all, end, Ledger::Downstream));
    let mut deliveries = Vec::new();
    let mut observed_proof = Vec::new();
    let mut timely = Vec::new();
    let mut unresolved = Vec::new();
    let mut late = Vec::new();
    let mut uncertain = false;
    let start = r.attempts.iter().map(|a| a.start).min().unwrap();
    for &e in all {
        let Fact::Fulfilled {
            operation,
            idempotency_scope,
            principal,
            account,
            queue,
            transaction,
        } = &e.fact
        else {
            continue;
        };
        if operation != &r.operation
            || idempotency_scope != &r.idempotency_scope
            || principal != &r.principal
            || account != &r.account
            || queue != &input.profile.queue
            || e.latest < start
        {
            continue;
        }
        let tx = transactions.iter().find(|t| t.transaction == *transaction);
        let mut evidence = vec![e];
        if let Some(t) = tx {
            evidence.extend(
                all.iter()
                    .copied()
                    .filter(|event| t.reports.contains(&event.id)),
            );
        }
        let time = TimeRange {
            from: e.at,
            through: e.latest,
        };
        let timeliness = timing(Some(time), r.fulfillment_deadline, &[e]);
        let link = if tx.is_some_and(|t| {
            t.identity.verdict == Clear && t.time.is_some_and(|commit| commit.from <= time.through)
        }) {
            observed_proof.extend_from_slice(&evidence);
            if timeliness.verdict == Clear {
                timely.extend_from_slice(&evidence);
            } else if timeliness.verdict == Block {
                late.extend_from_slice(&evidence);
            } else {
                uncertain = true;
            }
            claim(
                Clear,
                "Queue receipt linked to the intended transaction",
                &evidence,
                "",
            )
        } else {
            // A known-impossible causal order cannot be a possible success
            // inside an otherwise closed fulfillment interval.
            let possible = tx.and_then(|t| t.time).is_none_or(|commit| {
                commit.from <= e.latest
                    && r.fulfillment_deadline.is_none_or(|end| commit.from <= end)
            });
            uncertain |= possible && timeliness.verdict != Block;
            unresolved.extend_from_slice(&evidence);
            claim(
                Hold,
                "Queue receipt lacks a compatible authorized transaction",
                &evidence,
                "Reconcile the transaction identity and delivery times",
            )
        };
        deliveries.push(Delivery {
            event: e.id.clone(),
            transaction: transaction.clone(),
            time,
            link,
            timeliness,
        });
    }
    deliveries.sort_by(|a, b| a.event.cmp(&b.event));
    let observed = if !observed_proof.is_empty() {
        claim(
            Clear,
            "Queue receipt linked to the intended transaction",
            &observed_proof,
            "",
        )
    } else if !unresolved.is_empty() {
        claim(
            Hold,
            "Queue receipt lacks a compatible authorized transaction",
            &unresolved,
            "Reconcile the transaction identity and delivery times",
        )
    } else {
        claim(
            Hold,
            "Downstream fulfillment unobserved",
            &[],
            "Obtain a queue receipt for the intended transaction",
        )
    };
    let fulfillment = if let Some(c) = &coverage {
        let mut proof = observed_proof.clone();
        proof.extend(unresolved);
        proof.extend(
            all.iter()
                .copied()
                .filter(|e| c.finding.witnesses.contains(&e.id)),
        );
        if !timely.is_empty() {
            claim(
                Clear,
                "Linked downstream completion by the fulfillment deadline",
                &timely,
                "",
            )
        } else if uncertain {
            claim(
                Hold,
                "Downstream linkage or deadline remains unresolved",
                &proof,
                "Reconcile transaction linkage and completion time",
            )
        } else if c.finding.verdict == Clear {
            claim(
                Block,
                "Closed downstream ledger lacks timely fulfillment",
                &proof,
                "Investigate the missed downstream deadline",
            )
        } else if !late.is_empty() {
            claim(
                Hold,
                "Observed late completion does not exclude a timely completion in an open ledger",
                &proof,
                "Close the downstream ledger through the deadline",
            )
        } else {
            claim(
                Hold,
                "No linked completion in an open downstream ledger",
                &proof,
                "Obtain a completion or close the downstream ledger through the deadline",
            )
        }
    } else {
        // Legacy inputs asked only for observed completion, with no time test.
        observed.clone()
    };
    Downstream {
        deliveries,
        observed,
        coverage,
        fulfillment,
    }
}
