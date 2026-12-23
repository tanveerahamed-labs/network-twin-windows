use super::*;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    Current,
    Superseded,
    OutsideScope,
    AfterCut,
    UnknownSource,
    InvalidValue,
    BrokenHistory,
    SourceExpired,
    OutsideInterval,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldProof {
    pub field: Field,
    pub policy: Option<Policy>,
    pub history: Vec<(Row, RowState)>,
    pub gaps: Vec<String>,
    pub authoritative: Option<Expected>,
    pub projected: Option<Value>,
    pub conflicts_before: Vec<String>,
    pub conflicts_after: Vec<String>,
    pub decision: Verdict,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Projected,
    Undeclared,
    InvalidValue,
    WrongScope,
    StaleExpected,
    Expired,
    Unverified,
    MissingReview,
    CompetingReviews,
    Unauthorized,
    ReviewStale,
    Rejected,
    CompetingProposals,
    IncompleteHistory,
}

impl Outcome {
    fn verdict(self) -> Verdict {
        match self {
            Self::Projected => Verdict::Clear,
            Self::Unverified
            | Self::MissingReview
            | Self::CompetingReviews
            | Self::CompetingProposals
            | Self::IncompleteHistory => Verdict::Hold,
            _ => Verdict::Block,
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::Projected => "Reviewed correction projected on this field only",
            Self::Undeclared => "No declaration authorizes this field",
            Self::InvalidValue => "Correction violates its typed field definition",
            Self::WrongScope => "Correction belongs to a different asset or scope",
            Self::StaleExpected => "Expected authoritative record, revision or value changed",
            Self::Expired => "Proposal or reviewer decision falls outside its valid interval",
            Self::Unverified => "Independent current manual evidence does not support this value",
            Self::MissingReview => "No review was available at the evidence cut",
            Self::CompetingReviews => {
                "More than one current reviewer record requires reconciliation"
            }
            Self::Unauthorized => "Reviewer eligibility, independence or grant revision failed",
            Self::ReviewStale => "The reviewed field, dependencies or evidence changed",
            Self::Rejected => "Eligible reviewer rejected the correction",
            Self::CompetingProposals => {
                "Multiple corrections target this authoritative field revision"
            }
            Self::IncompleteHistory => {
                "The current value or a required source history cannot be established"
            }
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationProof {
    pub proposal: Proposal,
    pub reviews: Vec<Review>,
    pub current_digest: String,
    pub outcome: Outcome,
}

type Journal<'a> = BTreeMap<(&'a str, Layer), Vec<&'a Row>>;

impl FieldProof {
    fn snapshot(input: &Input, field: &Field) -> Self {
        let mut policy = input.policies.iter().find(|p| &p.field == field).cloned();
        if let Some(p) = &mut policy {
            p.sources
                .sort_by(|a, b| (&a.issuer, a.layer).cmp(&(&b.issuer, b.layer)));
            p.dependents.sort();
        }
        let mut proof = Self {
            field: field.clone(),
            policy,
            history: Vec::new(),
            gaps: Vec::new(),
            authoritative: None,
            projected: None,
            conflicts_before: Vec::new(),
            conflicts_after: Vec::new(),
            decision: Verdict::Clear,
        };
        let mut journals = Journal::new();
        let mut states = BTreeMap::new();
        let rows = input.rows.iter().filter(|r| &r.field == field);
        for row in rows.clone() {
            let state = if row.scope != input.asset {
                RowState::OutsideScope
            } else if row.received > input.known_by {
                RowState::AfterCut
            } else {
                journals
                    .entry((&row.issuer, row.layer))
                    .or_default()
                    .push(row);
                RowState::UnknownSource
            };
            states.insert(&row.id, state);
        }
        if let Some(policy) = &proof.policy {
            if !policy.valid_schema(input.asset.kind) {
                proof.decision = Verdict::Block;
            }
            let intended = policy
                .sources
                .iter()
                .filter(|s| s.layer == Layer::Intended)
                .count();
            if intended != 1 {
                proof
                    .gaps
                    .push("one authoritative intent stream required".into());
            }
            for source in &policy.sources {
                let mut journal = journals
                    .remove(&(source.issuer.as_str(), source.layer))
                    .unwrap_or_default();
                journal.sort_by_key(|r| (r.revision, &r.id));
                let valid_chain = contiguous(
                    source.head,
                    journal
                        .iter()
                        .map(|r| (r.id.as_str(), r.revision, r.previous.as_deref(), r.issued)),
                ) && journal
                    .iter()
                    .all(|r| r.issued <= r.received && r.effective.from < r.effective.until);
                let authorized_history = source.valid.contains(input.known_by)
                    && journal.iter().all(|r| source.valid.contains(r.issued));
                let typed_history = journal.iter().all(|r| policy.accepts(&r.value));
                let mut current = false;
                // Revisions replace prior assertions at this knowledge cut.
                // A future-effective head leaves a gap at an earlier instant.
                // A correction covering that instant may establish intent.
                for row in journal {
                    let state =
                        if !policy.valid_schema(input.asset.kind) || !policy.accepts(&row.value) {
                            proof.decision = Verdict::Block;
                            RowState::InvalidValue
                        } else if !valid_chain || !typed_history {
                            RowState::BrokenHistory
                        } else if !authorized_history {
                            RowState::SourceExpired
                        } else if row.revision < source.head {
                            RowState::Superseded
                        } else if !row.effective.contains(input.at)
                            || (row.issued > input.at && row.layer != Layer::Intended)
                        {
                            RowState::OutsideInterval
                        } else {
                            current = true;
                            if intended == 1 && row.layer == Layer::Intended {
                                proof.authoritative = Some(Expected {
                                    id: row.id.clone(),
                                    revision: row.revision,
                                    value: row.value.clone(),
                                });
                                proof.projected = Some(row.value.clone());
                            }
                            RowState::Current
                        };
                    states.insert(&row.id, state);
                }
                if !current {
                    proof
                        .gaps
                        .push(format!("{}.{:?}", source.issuer, source.layer));
                }
            }
        } else {
            proof.decision = Verdict::Block;
        }
        proof.history = rows.map(|r| (r.clone(), states[&r.id])).collect();
        proof.history.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        proof.conflicts_before = proof.conflicts();
        proof
    }

    fn conflicts(&self) -> Vec<String> {
        let current = self
            .history
            .iter()
            .filter(|(_, state)| *state == RowState::Current)
            .map(|(row, _)| row);
        if let Some(projected) = &self.projected {
            return current
                .filter(|r| r.layer != Layer::Intended && &r.value != projected)
                .map(|r| r.id.clone())
                .collect();
        }
        // With no unique baseline, every current source participates in
        // a disagreement. Choosing the first as authority would hide peers.
        let mut values = current.clone().map(|r| &r.value);
        if let Some(first) = values.next()
            && values.any(|value| value != first)
        {
            return current.map(|r| r.id.clone()).collect();
        }
        Vec::new()
    }

    /// Freeze the exact field payload. Unrelated fields and rows beyond
    /// the receipt boundary do not participate in this approval.
    fn digest(&self, input: &Input, proposal: &Proposal) -> Result<String> {
        let history: Vec<_> = self
            .history
            .iter()
            .filter(|(_, state)| {
                !matches!(
                    state,
                    RowState::AfterCut | RowState::OutsideScope | RowState::UnknownSource
                )
            })
            .collect();
        fingerprint(&(
            "inventory-review-v1",
            &input.asset,
            input.at,
            &self.policy,
            history,
            proposal,
        ))
    }

    fn outcome(&self, input: &Input, op: &OperationProof) -> Outcome {
        let p = &op.proposal;
        let Some(policy) = &self.policy else {
            return Outcome::Undeclared;
        };
        if p.scope != input.asset {
            return Outcome::WrongScope;
        }
        if self.decision == Verdict::Block
            || !policy.accepts(&p.proposed)
            || !policy.accepts(&p.expected.value)
        {
            return Outcome::InvalidValue;
        }
        if self.authoritative.is_none() || !self.gaps.is_empty() {
            return Outcome::IncompleteHistory;
        }
        if self.authoritative.as_ref() != Some(&p.expected)
            || self.history.iter().any(|(r, s)| {
                *s == RowState::Current && r.layer == Layer::Intended && r.received > p.submitted
            })
        {
            return Outcome::StaleExpected;
        }
        if p.expires <= input.known_by {
            return Outcome::Expired;
        }
        let verified = self.history.iter().find(|(r, state)| {
            *state == RowState::Current
                && r.id == p.verified_by
                && r.layer == Layer::ManuallyVerified
                && r.value == p.proposed
                && r.received <= p.submitted
        });
        let Some((verified, _)) = verified else {
            return Outcome::Unverified;
        };
        if op.reviews.is_empty() {
            return Outcome::MissingReview;
        }
        let grant = &policy.reviewer;
        if !valid_id(&grant.reviewer)
            || !valid_id(&p.submitted_by)
            || grant.scope != input.asset
            || grant.revision == 0
            || !grant.valid.contains(input.known_by)
            || p.submitted_by == grant.reviewer
            || verified.issuer == grant.reviewer
            || verified.issuer == p.submitted_by
            || policy.sources.iter().any(|s| {
                s.layer == Layer::Intended
                    && (s.issuer == verified.issuer || s.issuer == grant.reviewer)
            })
        {
            return Outcome::Unauthorized;
        }
        // Preserve the full received history in the proof. Only independently
        // eligible decisions can compete, regardless of input or ID order.
        let mut authorized = op
            .reviews
            .iter()
            .filter(|r| {
                r.reviewer == grant.reviewer
                    && r.grant_revision == grant.revision
                    && grant.valid.contains(r.decided)
            })
            .peekable();
        if authorized.peek().is_none() {
            return Outcome::Unauthorized;
        }
        let mut current = authorized
            .filter(|r| {
                p.submitted <= r.decided && r.decided <= r.received && input.known_by < r.expires
            })
            .peekable();
        if current.peek().is_none() {
            return Outcome::Expired;
        }
        let latest_receipt = self
            .history
            .iter()
            .filter(|(_, state)| matches!(state, RowState::Current | RowState::Superseded))
            .map(|(row, _)| row.received)
            .max();
        let mut bound = current.filter(|r| {
            r.digest == op.current_digest && latest_receipt.is_none_or(|tick| tick <= r.decided)
        });
        let Some(review) = bound.next() else {
            return Outcome::ReviewStale;
        };
        if bound.next().is_some() {
            return Outcome::CompetingReviews;
        }
        match review.action {
            Action::Approve => Outcome::Projected,
            Action::Reject => Outcome::Rejected,
        }
    }

    fn finding(&self, input: &Input) -> Finding {
        let (reason, next) = match self.decision {
            Verdict::Block => (
                "Missing declaration, invalid schema or invalid typed evidence",
                "Obtain the scoped declaration and corrected import",
            ),
            Verdict::Hold if !self.gaps.is_empty() && !self.conflicts_after.is_empty() => (
                "Current source values disagree and required source histories are unresolved",
                "Recover the missing revisions and reconcile the conflicting evidence",
            ),
            Verdict::Hold if !self.gaps.is_empty() => (
                "One or more required source histories are unresolved",
                "Recover the scoped, current source revisions",
            ),
            Verdict::Hold => (
                "Current source values still disagree",
                "Review the remaining conflicting evidence for this field",
            ),
            Verdict::Clear => (
                "Current field evidence agrees with the projection",
                "Retain the original evidence and projected result",
            ),
        };
        Finding::new(
            format!("inventory.field.{}", self.field.key()),
            &input.asset.incarnation,
            "inventory",
            self.decision,
            reason,
            self.history
                .iter()
                .filter(|(_, s)| {
                    !matches!(
                        s,
                        RowState::OutsideScope | RowState::AfterCut | RowState::UnknownSource
                    )
                })
                .map(|(r, _)| r.id.clone())
                .collect(),
            next,
        )
    }
}

fn known_proposals(input: &Input) -> impl Iterator<Item = &Proposal> {
    input
        .proposals
        .iter()
        .filter(|p| p.submitted <= input.known_by)
}

/// Deterministic content binding for a supplied synthetic reviewer record.
/// This does not authenticate the issuer or create a review.
pub fn review_digest(input: &Input, proposal_id: &str) -> Result<String> {
    check_input(input)?;
    let p = known_proposals(input)
        .find(|p| p.id == proposal_id)
        .ok_or_else(|| anyhow::anyhow!("proposal is not present at this evidence cut"))?;
    FieldProof::snapshot(input, &p.field).digest(input, p)
}

pub(super) fn run(
    input: &Input,
    findings: &mut Vec<Finding>,
) -> Result<(Vec<FieldProof>, Vec<OperationProof>)> {
    let keys: BTreeSet<_> = input
        .policies
        .iter()
        .map(|p| &p.field)
        .chain(
            input
                .rows
                .iter()
                .filter(|r| r.scope == input.asset && r.received <= input.known_by)
                .map(|r| &r.field),
        )
        .chain(known_proposals(input).map(|p| &p.field))
        .collect();
    let mut fields = Vec::new();
    let mut operations = Vec::new();
    for field in keys {
        let mut proof = FieldProof::snapshot(input, field);
        let mut pending = Vec::new();
        for p in known_proposals(input).filter(|p| &p.field == field) {
            let mut reviews: Vec<_> = input
                .reviews
                .iter()
                .filter(|r| r.proposal == p.id && r.received <= input.known_by)
                .cloned()
                .collect();
            reviews.sort_by(|a, b| a.id.cmp(&b.id));
            let mut op = OperationProof {
                proposal: p.clone(),
                reviews,
                current_digest: proof.digest(input, p)?,
                outcome: Outcome::MissingReview,
            };
            op.outcome = proof.outcome(input, &op);
            pending.push(op);
        }
        let competing = pending
            .iter()
            .filter(|op| op.outcome == Outcome::Projected)
            .count()
            > 1;
        for mut op in pending {
            if op.outcome == Outcome::Projected {
                if competing {
                    op.outcome = Outcome::CompetingProposals;
                } else {
                    proof.projected = Some(op.proposal.proposed.clone());
                }
            }
            let p = &op.proposal;
            let mut witnesses = vec![p.id.clone()];
            witnesses.extend(
                proof
                    .history
                    .iter()
                    .filter(|(r, s)| {
                        matches!(s, RowState::Current | RowState::Superseded)
                            && (r.id == p.expected.id
                                || r.id == p.verified_by
                                || (r.layer == Layer::Intended && *s == RowState::Current))
                    })
                    .map(|(r, _)| r.id.clone()),
            );
            witnesses.extend(op.reviews.iter().map(|r| r.id.clone()));
            findings.push(Finding::new(
                format!("inventory.operation.{}", p.id),
                &input.asset.incarnation,
                "reconciliation",
                op.outcome.verdict(),
                op.outcome.reason(),
                witnesses,
                if op.outcome == Outcome::Projected {
                    "Recheck the listed dependent decisions"
                } else {
                    "Recalculate against current field evidence and obtain an eligible review"
                },
            ));
            operations.push(op);
        }
        proof.conflicts_after = proof.conflicts();
        if proof.decision != Verdict::Block
            && (!proof.gaps.is_empty() || !proof.conflicts_after.is_empty())
        {
            proof.decision = Verdict::Hold;
        }
        findings.push(proof.finding(input));
        fields.push(proof);
    }
    operations.sort_by(|a, b| a.proposal.id.cmp(&b.proposal.id));
    Ok((fields, operations))
}
