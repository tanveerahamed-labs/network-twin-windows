use super::*;

const PAGE_SIZE: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    Added,
    Withdrawn,
    Unchanged,
    Changed,
    Gap,
    Heavy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Probe {
    Membership,
    Evidence,
    History,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub root: Root,
    pub partition: Partition,
    pub focus: Focus,
    pub probe: Probe,
    pub continuation: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub root: Root,
    pub root_id: String,
    pub source: Object,
    pub closed: bool,
    pub present: bool,
    pub row: Option<Row>,
    pub evidence: Option<Evidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub subject: u16,
    pub current: Observation,
    pub previous: Option<Observation>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub root: Root,
    pub root_id: String,
    pub partition: Partition,
    pub focus: Focus,
    pub probe: Probe,
    pub total: u16,
    pub results: Vec<Witness>,
    pub continuation: Option<String>,
}

pub fn request(
    root: &str,
    partition: &str,
    focus: &str,
    probe: &str,
    continuation: Option<&str>,
) -> Result<Request> {
    ensure!(continuation.is_none_or(valid_id), "invalid continuation");
    Ok(Request {
        root: match root {
            "old" => Root::Old,
            "new" => Root::New,
            _ => bail!("unknown root"),
        },
        partition: match partition {
            "orders" => Partition::Orders,
            "billing" => Partition::Billing,
            _ => bail!("unknown partition"),
        },
        focus: match focus {
            "added" => Focus::Added,
            "withdrawn" => Focus::Withdrawn,
            "changed" => Focus::Changed,
            "unchanged" => Focus::Unchanged,
            "gap" => Focus::Gap,
            "heavy" => Focus::Heavy,
            _ => bail!("unknown focus"),
        },
        probe: match probe {
            "membership" => Probe::Membership,
            "evidence" => Probe::Evidence,
            "history" => Probe::History,
            _ => bail!("unknown probe"),
        },
        continuation: continuation.map(str::to_owned),
    })
}

/// A private copy pins the accepted views even if the caller edits the input.
#[derive(Clone, Debug)]
pub struct Reader {
    pub(super) old: Option<Snapshot>,
    pub(super) new: Option<Snapshot>,
}

pub fn query(input: &Input, req: &Request) -> Result<Page> {
    open(input)?.query(req)
}

fn observe(snap: &Snapshot, partition: Partition, id: u16, probe: Probe) -> Result<Observation> {
    let part = snap.segment(partition)?;
    let row = part
        .rows
        .binary_search_by_key(&id, |r| r.subject)
        .ok()
        .map(|i| part.rows[i]);
    ensure!(
        row.is_some() || part.closed,
        "absence cannot be established in open scope"
    );
    let evidence = if probe == Probe::Evidence {
        row.as_ref().map(ledger::resolve).transpose()?
    } else {
        None
    };
    Ok(Observation {
        root: snap.root,
        root_id: snap.coverage.root_id.clone(),
        source: part.source.clone(),
        closed: part.closed,
        present: row.is_some(),
        row,
        evidence,
    })
}

// A binding and position check, not authentication. Only actual page boundaries
// of this exact request are acceptable. There is no caller-controlled offset.
fn cursor(snap: &Snapshot, req: &Request, after: u16, offset: usize) -> Result<String> {
    Ok(digest(&serde_json::to_vec(&(
        "twin-scale/review/page/v1",
        req.root,
        &snap.coverage.root_id,
        snap.model,
        req.partition,
        req.focus,
        req.probe,
        PAGE_SIZE,
        after,
        offset,
    ))?))
}

impl Reader {
    pub fn query(&self, req: &Request) -> Result<Page> {
        let snap = match req.root {
            Root::Old => self.old.as_ref(),
            Root::New => self.new.as_ref(),
        }
        .ok_or_else(|| anyhow::anyhow!("requested root withheld by successor checks"))?;
        ensure!(snap.root == req.root, "stale root selection");
        let part = snap.segment(req.partition)?;
        let ids: &[u16] = match req.focus {
            Focus::Added => &[11],
            Focus::Withdrawn => &[12],
            Focus::Unchanged => &[13],
            Focus::Changed => &[14],
            Focus::Gap => &[15],
            Focus::Heavy => &part.heavy,
        };
        let start = if let Some(token) = req.continuation.as_deref() {
            ensure!(valid_id(token), "invalid continuation");
            let mut matched = None;
            for n in (PAGE_SIZE..ids.len()).step_by(PAGE_SIZE) {
                if cursor(snap, req, ids[n - 1], n)? == token {
                    matched = Some(n);
                    break;
                }
            }
            matched.ok_or_else(|| anyhow::anyhow!("continuation does not match this request"))?
        } else {
            0
        };
        let end = ids.len().min(start + PAGE_SIZE);
        let mut results = Vec::new();
        for &subject in &ids[start..end] {
            let current = observe(snap, req.partition, subject, req.probe)?;
            let previous = if req.probe == Probe::History && req.root == Root::New {
                let old = self
                    .old
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("history unavailable"))?;
                ensure!(
                    old.coverage.root_id == snap.parent_id,
                    "history branch mismatch"
                );
                Some(observe(old, req.partition, subject, req.probe)?)
            } else {
                None
            };
            results.push(Witness {
                subject,
                current,
                previous,
            });
        }
        let continuation = if end < ids.len() {
            Some(cursor(snap, req, ids[end - 1], end)?)
        } else {
            None
        };
        Ok(Page {
            root: req.root,
            root_id: snap.coverage.root_id.clone(),
            partition: req.partition,
            focus: req.focus,
            probe: req.probe,
            total: u16::try_from(ids.len())?,
            results,
            continuation,
        })
    }
}

// The independent reader uses an exhaustive scan of literal cards. It verifies
// the policy evidence that goes with each claim without invoking resolve().
fn reference_observation(
    snap: &Snapshot,
    partition: Partition,
    id: u16,
    probe: Probe,
) -> Result<Observation> {
    let part = snap.segment(partition)?;
    let row = part.rows.iter().find(|r| r.subject == id).copied();
    let evidence = row.filter(|_| probe == Probe::Evidence).map(|r| Evidence {
        route: Route {
            id: r.proof.route,
            subject: r.subject,
            policy: r.proof.policy,
            heavy: r.heavy,
        },
        policy: Policy {
            id: r.proof.policy,
            action: match r.claim {
                Claim::RuleAllows => Action::Permit,
                Claim::RuleDenies => Action::Deny,
                Claim::Unknown => Action::OutsideModel,
            },
        },
    });
    Ok(Observation {
        root: snap.root,
        root_id: snap.coverage.root_id.clone(),
        source: part.source.clone(),
        closed: true,
        present: row.is_some(),
        row,
        evidence,
    })
}

pub(super) fn controls(
    reader: &Reader,
    reference: &Snapshot,
    parent: Option<&Snapshot>,
) -> Result<u64> {
    let root = reference.root;
    let mut pages = 0;
    for partition in SERVICES {
        let part = reference.segment(partition)?;
        let bindings: [(Focus, &[u16]); 6] = [
            (Focus::Added, &[11]),
            (Focus::Withdrawn, &[12]),
            (Focus::Unchanged, &[13]),
            (Focus::Changed, &[14]),
            (Focus::Gap, &[15]),
            (Focus::Heavy, &part.heavy),
        ];
        for (focus, ids) in bindings {
            for probe in [Probe::Membership, Probe::Evidence, Probe::History] {
                let mut req = Request {
                    root,
                    partition,
                    focus,
                    probe,
                    continuation: None,
                };
                for (i, expected) in ids.chunks(2).enumerate() {
                    let page = reader.query(&req)?;
                    ensure!(
                        page.root == root
                            && page.root_id == reference.coverage.root_id
                            && page.partition == partition
                            && page.focus == focus
                            && page.probe == probe
                            && usize::from(page.total) == ids.len()
                            && page.results.len() == expected.len(),
                        "page identity or cardinality mismatch"
                    );
                    for (&subject, answer) in expected.iter().zip(&page.results) {
                        let current = reference_observation(reference, partition, subject, probe)?;
                        let previous = parent
                            .filter(|_| probe == Probe::History)
                            .map(|old| reference_observation(old, partition, subject, probe))
                            .transpose()?;
                        ensure!(
                            answer.subject == subject
                                && answer.current == current
                                && answer.previous == previous,
                            "control answer or proof mismatch"
                        );
                    }
                    let more = 2 * (i + 1) < ids.len();
                    ensure!(
                        page.continuation.is_some() == more,
                        "incorrect continuation boundary"
                    );
                    req.continuation = page.continuation;
                    pages += 1;
                }
            }
        }
    }
    Ok(pages)
}

pub(super) fn reject_cross_bindings(reader: &Reader) -> Result<u64> {
    let mut refusals = 0;
    for root in [Root::Old, Root::New] {
        let mut req = Request {
            root,
            partition: Partition::Orders,
            focus: Focus::Heavy,
            probe: Probe::Membership,
            continuation: None,
        };
        req.continuation = reader.query(&req)?.continuation;
        ensure!(req.continuation.is_some(), "missing cursor control");
        let other = if root == Root::Old {
            Root::New
        } else {
            Root::Old
        };
        for wrong in [
            Request {
                root: other,
                ..req.clone()
            },
            Request {
                partition: Partition::Billing,
                ..req.clone()
            },
            Request {
                focus: Focus::Changed,
                ..req.clone()
            },
            Request {
                probe: Probe::History,
                ..req.clone()
            },
        ] {
            ensure!(
                reader.query(&wrong).is_err(),
                "reader accepted a misbound continuation"
            );
            refusals += 1;
        }
    }
    Ok(refusals)
}
