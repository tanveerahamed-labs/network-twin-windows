//! Synthetic concurrent slots under one authority. Intervals are half-open.
//! The compact pair format and explicit ordered selections are both supported.
use crate::Verdict::{self, Block, Clear, Hold};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

mod vectors;
pub use vectors::*;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Selector {
    Independent,
    Split,
    Uncertain,
    Rejected,
    /// The complete selector description is supplied in `scope`.
    Declared,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    A,
    B,
    Reject,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    pub start: u32,
    pub end: u32,
}

impl Interval {
    fn covers(self, other: Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Supply {
    pub physical_id: String,
    pub capacity: u32,
    pub reserve: u32,
    pub eligible: Interval,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entitlement {
    pub tenant: String,
    pub request_id: String,
    pub physical_id: String,
    pub amount: u32,
    pub interval: Interval,
    pub generation: u64,
    pub enforceable: bool,
    /// Authority attests to competing guarantees and total allocation.
    pub totals_verified: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub tenant: String,
    pub id: String,
    pub amount: u32,
    pub interval: Interval,
    pub alternate_interval: Option<Interval>,
    pub release_verified: bool,
    /// The resource named by the separate individual allocation question.
    pub allocation: String,
    pub entitlement: Option<Entitlement>,
}

impl Request {
    fn intervals(&self) -> impl Iterator<Item = Interval> {
        std::iter::once(self.interval)
            .chain(self.alternate_interval.filter(|x| *x != self.interval))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.tenant.trim().is_empty() && !self.id.trim().is_empty(),
            "missing request identity"
        );
        ensure!(
            self.amount > 0 && self.intervals().all(|t| t.start < t.end),
            "invalid demand or interval"
        );
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub selector: Selector,
    pub requests: Vec<Request>,
    pub servers: Vec<Supply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
    pub aggregate_authorized: bool,
    /// Completeness of the demand population only. With authorization, the
    /// supplied current physical ceilings are authoritative. A known overload
    /// survives additional commitments. No positive guarantee survives them.
    pub aggregate_complete: bool,
    pub generation: u64,
    pub review_generation: u64,
    pub acceptance_generation: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub pair: [Target; 2],
    pub peak_a: u64,
    pub peak_b: u64,
    pub shared_peak: Option<u64>,
    pub result: Verdict,
    pub reasons: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct World {
    pub selector: Selector,
    pub intervals: [Interval; 2],
    pub overlap: bool,
    pub assignments: Vec<Assignment>,
    pub current: Verdict,
    pub existence: Verdict,
}

/// Only the bounded allocation predicate crosses the tenant boundary.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub result: Verdict,
    pub reason: String,
    pub next_step: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Report {
    #[serde(default = "unasked")]
    pub current: Verdict,
    #[serde(default = "unasked")]
    pub existence: Verdict,
    #[serde(default = "unasked")]
    pub robust: Verdict,
    #[serde(default)]
    pub worlds: Vec<World>,
    #[serde(default)]
    pub individual: Vec<Receipt>,
    #[serde(default)]
    pub review: Option<VectorReview>,
    pub reasons: Vec<String>,
    pub limitations: Vec<String>,
    pub next_steps: Vec<String>,
}

fn unasked() -> Verdict {
    Hold
}

impl Report {
    pub fn possibility_only(&self) -> bool {
        self.review
            .as_ref()
            .is_some_and(|r| r.objective == Objective::Existence)
    }
}

// A possibility response has no deployed-selector or entitlement conclusions.
// Keep the original pair JSON shape and the Rust summary accessors for callers.
impl Serialize for Report {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        if !self.possibility_only() {
            map.serialize_entry("current", &self.current)?;
            map.serialize_entry("existence", &self.existence)?;
            if self.review.as_ref().is_none_or(|r| !r.guarantee.is_empty()) {
                map.serialize_entry("robust", &self.robust)?;
            }
            if self.review.is_none() {
                map.serialize_entry("worlds", &self.worlds)?;
            }
            map.serialize_entry("individual", &self.individual)?;
        }
        if let Some(review) = &self.review {
            map.serialize_entry("review", review)?;
        }
        map.serialize_entry("reasons", &self.reasons)?;
        map.serialize_entry("limitations", &self.limitations)?;
        map.serialize_entry("next_steps", &self.next_steps)?;
        map.end()
    }
}

fn neutral() -> Receipt {
    Receipt {
        result: Hold,
        reason: "allocation_unverified".into(),
        next_step: "Obtain a current, enforceable allocation for this request.".into(),
    }
}

// Both alternatives describe the same question even if recorded in reverse.
fn same_times(a: &Request, b: &Request) -> bool {
    a.intervals().all(|x| b.intervals().any(|y| x == y))
        && b.intervals().all(|x| a.intervals().any(|y| x == y))
}

// Trusted routing boundary. Check tenant first, then request, resource and
// time. Only the routed principal's own observations enter the adjudicator.
fn same_claim<'a>(own: &Request, candidate: &'a Request) -> Option<&'a Request> {
    if own.tenant != candidate.tenant {
        return None;
    }
    if own.id != candidate.id
        || own.allocation != candidate.allocation
        || !same_times(own, candidate)
    {
        return None;
    }
    Some(candidate)
}

// An enforceable reservation consumes headroom throughout its own interval,
// independently of the amount or timing of a later request for that grant.
fn attested_grant(r: &Request, generation: u64) -> Option<&Entitlement> {
    let e = r.entitlement.as_ref()?;
    if e.tenant != r.tenant
        || e.request_id != r.id
        || e.physical_id.trim().is_empty()
        || e.generation != generation
        || e.interval.start >= e.interval.end
        || !e.enforceable
        || !e.totals_verified
    {
        return None;
    }
    Some(e)
}

fn verified_limit(r: &Request, generation: u64, review: u64, acceptance: u64) -> Option<u32> {
    let e = attested_grant(r, generation)?;
    (generation == review
        && generation == acceptance
        && e.physical_id == r.allocation
        && r.intervals().all(|t| e.interval.covers(t)))
    .then_some(e.amount)
}

/// A veto from the authority's own ledger survives a narrower projection.
/// Only the grant and supply facts enter the check. No competing request's
/// load, schedule or delivery enters the routed receipt.
fn consistent_limit(input: &Input, request: &Request) -> bool {
    let Some(entitlement) =
        attested_grant(request, input.generation).filter(|e| e.physical_id == request.allocation)
    else {
        return true;
    };
    // A selected grant can fit by itself while simultaneous guarantees
    // on the same authorized physical supply cannot all be honored.
    let Some((promised, _, _)) = vectors::simultaneous_grants(input, entitlement) else {
        return false;
    };
    input
        .servers
        .iter()
        .filter(|s| s.physical_id == entitlement.physical_id)
        .all(|s| {
            s.capacity
                .checked_sub(s.reserve)
                .is_some_and(|usable| u64::from(usable) >= promised)
                && s.eligible.covers(entitlement.interval)
        })
}

// The conflict flag stays with the authority. No ledger, selector, competing
// demand or aggregate decision enters this calculation.
fn individual(
    r: &Request,
    other: Option<&Request>,
    generation: u64,
    review: u64,
    acceptance: u64,
) -> (Receipt, bool) {
    let admitted = |x: &Request| verified_limit(x, generation, review, acceptance);
    let mut amount = admitted(r);
    if let Some(copy) = other {
        if r.amount != copy.amount || r.release_verified != copy.release_verified {
            return (neutral(), true);
        }
        let second = admitted(copy);
        if matches!((amount, second), (Some(a), Some(b)) if a != b) {
            return (neutral(), true);
        }
        // Missing or inadmissible evidence cannot contradict a current verified grant.
        amount = amount.or(second);
    }
    let Some(limit) = amount else {
        return (neutral(), false);
    };
    let receipt = if r.amount > limit {
        Receipt {
            result: Block,
            reason: "allocation_exceeded".into(),
            next_step: "Reduce this request or obtain a larger allocation.".into(),
        }
    } else {
        Receipt {
            result: Clear,
            reason: "within_allocation".into(),
            next_step: "Revalidate the allocation before use.".into(),
        }
    };
    (receipt, false)
}

/// The caller authorizes record zero and its generation facts. The router
/// checks the other record's tenant discriminator before any subject fields.
pub fn restricted(i: &Input) -> Result<Receipt> {
    if i.selector == Selector::Declared || i.scope.is_some() {
        return vectors::limited(i);
    }
    let [own, candidate] = i.requests.as_slice() else {
        bail!("a compact selector needs two request records")
    };
    own.validate()?;
    let other = same_claim(own, candidate);
    if !consistent_limit(i, own) || other.is_some_and(|copy| !consistent_limit(i, copy)) {
        return Ok(neutral());
    }
    Ok(individual(
        own,
        other,
        i.generation,
        i.review_generation,
        i.acceptance_generation,
    )
    .0)
}

fn dispatches(selector: Selector, duplicate: bool) -> &'static [[Target; 2]] {
    use Target::*;
    // A repeated observation inherits its original choice. Rejection here means
    // the selector always refuses the last distinct request.
    match (selector, duplicate) {
        (Selector::Rejected, true) => &[[Reject, Reject]],
        (_, true) => &[[A, A], [B, B]],
        (Selector::Independent, false) => &[[A, A], [A, B], [B, A], [B, B]],
        (Selector::Split, false) => &[[A, B], [B, A]],
        (Selector::Rejected, false) => &[[A, Reject], [B, Reject]],
        (Selector::Uncertain | Selector::Declared, false) => &[], // Expanded into concrete worlds first.
    }
}

fn check(
    i: &Input,
    pair: [Target; 2],
    times: [Interval; 2],
    overlap: bool,
    duplicate: bool,
) -> Assignment {
    use Target::*;
    let (a, b) = (&i.servers[0], &i.servers[1]);
    let shared = a.physical_id == b.physical_id;
    let peak = |target: Option<Target>| {
        let amount = |j: usize| {
            if (j == 1 && duplicate) || pair[j] == Reject || target.is_some_and(|t| t != pair[j]) {
                0
            } else {
                u64::from(i.requests[j].amount)
            }
        };
        if overlap {
            amount(0) + amount(1)
        } else {
            amount(0).max(amount(1))
        }
    };
    let (peak_a, peak_b) = (peak(Some(A)), peak(Some(B)));
    let shared_peak = shared.then(|| peak(None));
    let mut failures = Vec::new();
    let mut gaps: Vec<String> = Vec::new();
    if pair.contains(&Reject) {
        failures.push("delivery_rejected".into());
    }
    if i.generation != i.review_generation || i.generation != i.acceptance_generation {
        gaps.push("stale_generation".into());
    } else if shared && a != b {
        gaps.push("conflicting_supply_evidence".into());
    } else {
        // Authorized, current, consistent ceilings bound even a partial set
        // of commitments. Missing commitments can only increase its load.
        let usable = |s: &Supply| u64::from(s.capacity - s.reserve);
        for j in 0..2 {
            let server = match pair[j] {
                A => a,
                B => b,
                Reject => continue,
            };
            if !server.eligible.covers(times[j]) {
                failures.push(format!("request_{}_outside_supply_window", j + 1));
            }
        }
        if let Some(total) = shared_peak {
            if total > usable(a) {
                failures.push("shared_capacity_exceeded".into());
            }
        } else {
            if peak_a > usable(a) {
                failures.push("capacity_exceeded_a".into());
            }
            if peak_b > usable(b) {
                failures.push("capacity_exceeded_b".into());
            }
        }
    }
    if !i.aggregate_complete {
        gaps.push("aggregate_incomplete".into());
    }
    let result = if !failures.is_empty() {
        Block
    } else if gaps.is_empty() {
        Clear
    } else {
        Hold
    };
    failures.extend(gaps);
    Assignment {
        pair,
        peak_a,
        peak_b,
        shared_peak,
        result,
        reasons: failures,
    }
}

fn quantify(mut iter: impl Iterator<Item = Verdict>, universal: bool) -> Verdict {
    let decisive = if universal { Block } else { Clear };
    let mut result = None;
    for v in &mut iter {
        if v == decisive {
            return decisive;
        }
        if result != Some(Hold) {
            result = Some(v);
        }
    }
    result.unwrap_or(Hold)
}

fn consensus(mut iter: impl Iterator<Item = Verdict>) -> Verdict {
    let Some(first) = iter.next() else {
        return Hold;
    };
    if iter.all(|v| v == first) {
        first
    } else {
        Hold
    }
}

pub fn evaluate(i: &Input) -> Result<Report> {
    if i.selector == Selector::Declared || i.scope.is_some() {
        return vectors::evaluate_declared(i);
    }
    let mut report = Report {
        current: Hold, existence: Hold, robust: Hold, worlds: vec![],
        individual: vec![restricted(i)?, neutral()], review: None, reasons: vec![],
        limitations: vec![
            "Two request records and two servers. One slot dimension, no queues, retry or migration.".into(),
            "Intervals are half-open. Alternate times vary independently for distinct requests.".into(),
            "Authority attestations are assumed inputs. This simulation grants no capacity.".into(),
        ],
        next_steps: vec![],
    };
    if !i.aggregate_authorized {
        report.reasons.push("aggregate_unauthorized".into());
        report
            .next_steps
            .push("Request an authorized aggregate check.".into());
        return Ok(report);
    }
    ensure!(
        i.servers.len() == 2,
        "a compact selector needs two server aliases"
    );
    let [x, y] = i.requests.as_slice() else {
        bail!("a compact selector needs two request records")
    };
    y.validate()?;
    let (second, conflicting_claim) = individual(
        y,
        same_claim(y, x),
        i.generation,
        i.review_generation,
        i.acceptance_generation,
    );
    let contradictory_supply = !consistent_limit(i, x) || !consistent_limit(i, y);
    report.individual[1] = if !consistent_limit(i, y)
        || same_claim(y, x).is_some_and(|copy| !consistent_limit(i, copy))
    {
        neutral()
    } else {
        second
    };
    if contradictory_supply {
        report
            .reasons
            .push("allocation_conflicts_with_supply".into());
    }
    if conflicting_claim {
        report
            .reasons
            .push("conflicting_individual_evidence".into());
        report
            .next_steps
            .push("Reconcile the conflicting records for this allocation.".into());
    }
    for s in &i.servers {
        ensure!(
            !s.physical_id.trim().is_empty()
                && s.reserve <= s.capacity
                && s.eligible.start < s.eligible.end,
            "invalid physical supply"
        );
    }
    let duplicate = x.tenant == y.tenant && x.id == y.id;
    if duplicate {
        if x.amount != y.amount || x.release_verified != y.release_verified || !same_times(x, y) {
            report.reasons.push("conflicting_demand_evidence".into());
            report
                .next_steps
                .push("Resolve contradictory observations of the same demand.".into());
            // No consistent capacity world. The selector can independently
            // disprove delivery without selecting either disputed observation.
            let choices = dispatches(i.selector, true);
            if !choices.is_empty() && choices.iter().all(|pair| pair.contains(&Target::Reject)) {
                report.current = Block;
                report.existence = Block;
                report.robust = Block;
                report.reasons.push("delivery_rejected".into());
                report
                    .next_steps
                    .push("Remove the proven delivery rejection and replay.".into());
            }
            return Ok(report);
        }
        report.reasons.push("duplicate_observation".into());
    }
    let selectors: &[Selector] = match i.selector {
        Selector::Uncertain => &[Selector::Independent, Selector::Split],
        _ => std::slice::from_ref(&i.selector),
    };
    // At most 2 selectors × 2² time choices × 2 release states × 4 dispatches.
    for &selector in selectors {
        let choices = dispatches(selector, duplicate);
        for t in x.intervals() {
            for u in y.intervals() {
                if duplicate && t != u {
                    continue;
                }
                let overlaps: &[bool] = if t.end <= u.start {
                    if x.release_verified {
                        &[false]
                    } else {
                        &[false, true]
                    }
                } else if u.end <= t.start {
                    if y.release_verified {
                        &[false]
                    } else {
                        &[false, true]
                    }
                } else {
                    &[true]
                };
                for &overlap in overlaps {
                    let intervals = [t, u];
                    let assignments: Vec<_> = choices
                        .iter()
                        .map(|&p| check(i, p, intervals, overlap, duplicate))
                        .collect();
                    let results = || assignments.iter().map(|a| a.result);
                    report.worlds.push(World {
                        selector,
                        intervals,
                        overlap,
                        current: quantify(results(), true),
                        existence: quantify(results(), false),
                        assignments,
                    });
                }
            }
        }
    }
    report.current = consensus(report.worlds.iter().map(|w| w.current));
    report.existence = consensus(report.worlds.iter().map(|w| w.existence));
    report.robust = quantify(report.worlds.iter().map(|w| w.current), true);
    for w in &report.worlds {
        for reason in w.assignments.iter().flat_map(|a| &a.reasons) {
            if !report.reasons.contains(reason) {
                report.reasons.push(reason.clone());
            }
        }
    }
    if report.worlds.iter().any(|w| w.current == Clear)
        && report.worlds.iter().any(|w| w.current == Block)
    {
        report.reasons.push("mixed_current_worlds".into());
    }
    report.next_steps.push(match report.current {
        Clear => "Revalidate the authority generation before relying on this scenario.",
        Block => "Inspect the failing dispatches, then change the selector, demand or supply and replay.",
        Hold => "Verify the installed selector, release times and current supply ledger, then replay.",
    }.into());
    Ok(report)
}

pub fn example(name: &str) -> Result<Input> {
    let interval = Interval { start: 0, end: 10 };
    let later = Interval { start: 10, end: 20 };
    let eligible = Interval { start: 0, end: 20 };
    let server = |id: &str| Supply {
        physical_id: id.into(),
        capacity: 100,
        reserve: 0,
        eligible,
    };
    let request = |id: &str| Request {
        tenant: "orchard".into(),
        id: id.into(),
        amount: 60,
        interval,
        alternate_interval: None,
        release_verified: true,
        allocation: "rack-1".into(),
        entitlement: None,
    };
    let mut i = Input {
        selector: Selector::Independent,
        requests: vec![request("first"), request("second")],
        servers: vec![server("rack-1"), server("rack-2")],
        scope: None,
        aggregate_authorized: true,
        aggregate_complete: true,
        generation: 7,
        review_generation: 7,
        acceptance_generation: 7,
    };
    match name {
        "independent" => {}
        "split" => i.selector = Selector::Split,
        "uncertain" => i.selector = Selector::Uncertain,
        "rejected" => i.selector = Selector::Rejected,
        "disjoint" => i.requests[1].interval = later,
        "unknown-overlap" => i.requests[1].alternate_interval = Some(later),
        "shared" | "entitled" => {
            i.selector = Selector::Split;
            i.servers[1] = i.servers[0].clone();
            i.requests[1].tenant = "meadow".into();
            if name == "entitled" {
                i.requests[1].amount = 40;
                for r in &mut i.requests {
                    r.entitlement = Some(Entitlement {
                        tenant: r.tenant.clone(),
                        request_id: r.id.clone(),
                        physical_id: r.allocation.clone(),
                        amount: r.amount,
                        interval,
                        generation: i.generation,
                        enforceable: true,
                        totals_verified: true,
                    });
                }
            }
        }
        _ => return vectors::declared_example(name, i),
    }
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_ordered_choices_precede_any_capacity_filter() -> Result<()> {
        use Target::*;
        let mut i = example("independent")?;
        let r = evaluate(&i)?;
        let pairs: Vec<_> = r.worlds[0]
            .assignments
            .iter()
            .map(|a| (a.pair, a.peak_a, a.peak_b, a.result))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ([A, A], 120, 0, Block),
                ([A, B], 60, 60, Clear),
                ([B, A], 60, 60, Clear),
                ([B, B], 0, 120, Block),
            ]
        );
        assert_eq!((r.current, r.existence, r.robust), (Block, Clear, Block));
        i.selector = Selector::Split;
        assert_eq!(evaluate(&i)?.current, Clear);
        i.selector = Selector::Uncertain;
        let r = evaluate(&i)?;
        assert_eq!((r.current, r.existence, r.robust), (Hold, Clear, Block));
        i.selector = Selector::Rejected;
        for s in &mut i.servers {
            s.capacity = u32::MAX;
        }
        assert_eq!(evaluate(&i)?.existence, Block);
        Ok(())
    }

    #[test]
    fn timing_and_release_are_joint_world_facts() -> Result<()> {
        let mut i = example("disjoint")?;
        assert_eq!(evaluate(&i)?.current, Clear);
        i.requests[0].release_verified = false;
        for case in [i, example("unknown-overlap")?] {
            let r = evaluate(&case)?;
            assert_eq!(r.worlds.len(), 2);
            assert_eq!((r.current, r.robust), (Hold, Block));
        }
        let mut i = example("shared")?;
        i.requests[1].interval = Interval { start: 10, end: 20 };
        assert_eq!(evaluate(&i)?.current, Clear);
        i.requests[1].interval.start = 9;
        assert_eq!(evaluate(&i)?.existence, Block);
        Ok(())
    }

    #[test]
    fn aggregate_and_personal_questions_do_not_overwrite_each_other() -> Result<()> {
        let mut i = example("shared")?;
        let r = evaluate(&i)?;
        assert_eq!(
            (r.current, r.existence, restricted(&i)?.result),
            (Block, Block, Hold)
        );
        assert_eq!(r.worlds[0].assignments[0].shared_peak, Some(120));
        i.aggregate_complete = false;
        assert_eq!(evaluate(&i)?.current, Block);
        i.servers[1].physical_id = "separate".into();
        assert_eq!(evaluate(&i)?.current, Hold);
        i.aggregate_complete = true;
        assert_eq!(evaluate(&i)?.current, Clear);
        i.servers[0].reserve = 41;
        assert_eq!(evaluate(&i)?.current, Block);
        Ok(())
    }

    #[test]
    fn grants_are_scoped_and_must_be_current() -> Result<()> {
        let mut i = example("entitled")?;
        let r = evaluate(&i)?;
        assert_eq!(
            (r.current, r.individual[0].result, r.individual[1].result),
            (Clear, Clear, Clear)
        );
        i.requests.swap(0, 1);
        i.requests[0].amount = 60;
        assert_eq!(restricted(&i)?.result, Block);
        i.requests[0].entitlement.as_mut().unwrap().totals_verified = false;
        assert_eq!(restricted(&i)?.result, Hold);
        let mut i = example("entitled")?;
        i.review_generation += 1;
        assert_eq!(
            (evaluate(&i)?.current, restricted(&i)?.result),
            (Hold, Hold)
        );
        i.review_generation -= 1;
        i.acceptance_generation += 1;
        assert_eq!(
            (evaluate(&i)?.current, restricted(&i)?.result),
            (Hold, Hold)
        );
        i.selector = Selector::Rejected;
        assert_eq!(evaluate(&i)?.current, Block);
        Ok(())
    }

    #[test]
    fn receipt_is_independent_of_competing_records_even_if_invalid() -> Result<()> {
        for name in ["shared", "entitled"] {
            let mut i = example(name)?;
            let before = serde_json::to_string(&restricted(&i)?)?;
            i.requests[1].tenant = "private-canary".into();
            i.requests[1].amount = 0;
            i.servers[1].physical_id.clear();
            i.aggregate_authorized = false;
            let after = serde_json::to_string(&restricted(&i)?)?;
            assert_eq!(before, after);
            assert!(!after.contains("private-canary"));
            assert!(evaluate(&i)?.worlds.is_empty());
        }
        Ok(())
    }

    #[test]
    fn duplicate_evidence_never_creates_demand_or_guesses_at_conflicts() -> Result<()> {
        let mut i = example("independent")?;
        i.requests[1] = i.requests[0].clone();
        assert_eq!(evaluate(&i)?.current, Clear);
        i.requests[1].amount += 1;
        let r = evaluate(&i)?;
        assert_eq!((r.current, r.worlds.len()), (Hold, 0));
        i.requests[1].tenant = "other".into();
        assert_eq!(evaluate(&i)?.current, Block);
        let mut i = example("shared")?;
        i.servers[1].capacity = 200;
        assert_eq!(evaluate(&i)?.current, Hold);
        Ok(())
    }

    #[test]
    fn conflicting_personal_claims_are_neutral_in_both_orders() -> Result<()> {
        for change_demand in [false, true] {
            let mut i = example("entitled")?;
            i.requests[1] = i.requests[0].clone();
            if change_demand {
                i.requests[1].amount = 61;
            } else {
                i.requests[1].entitlement.as_mut().unwrap().amount = 40;
            }
            for _ in 0..2 {
                let report = evaluate(&i)?;
                assert_eq!(report.current, if change_demand { Hold } else { Clear });
                assert!(
                    report
                        .reasons
                        .iter()
                        .any(|s| s == "conflicting_individual_evidence")
                );
                assert_eq!(report.individual, [neutral(), neutral()]);
                assert_eq!(restricted(&i)?, neutral());
                i.aggregate_authorized = false;
                assert_eq!(restricted(&i)?, neutral());
                i.aggregate_authorized = true;
                i.requests.swap(0, 1);
            }
        }
        Ok(())
    }

    #[test]
    fn routed_evidence_is_limited_to_the_same_authorized_question() -> Result<()> {
        let mut i = example("entitled")?;
        let bound = restricted(&i)?;
        i.requests[1] = i.requests[0].clone();
        i.requests[1].entitlement = None;
        for _ in 0..2 {
            assert_eq!(restricted(&i)?, bound);
            i.requests.swap(0, 1);
        }
        i.requests[1].amount = 61;
        i.requests[1].tenant = "unrelated".into();
        assert_eq!(restricted(&i)?, bound);
        i.requests[1].tenant = i.requests[0].tenant.clone();
        i.requests[1].id = "unrelated".into();
        assert_eq!(restricted(&i)?, bound);
        i.requests[1].id = i.requests[0].id.clone();
        i.requests[1].allocation = "unrelated".into();
        assert_eq!(restricted(&i)?, bound);
        i.requests[1].allocation = i.requests[0].allocation.clone();
        i.requests[1].interval = Interval { start: 10, end: 20 };
        assert_eq!(restricted(&i)?, bound);
        Ok(())
    }

    #[test]
    fn contradictory_amount_cannot_erase_proven_rejection() -> Result<()> {
        let mut i = example("rejected")?;
        i.requests[1] = i.requests[0].clone();
        i.requests[1].amount += 1;
        for _ in 0..2 {
            let report = evaluate(&i)?;
            assert_eq!(
                (report.current, report.existence, report.robust),
                (Block, Block, Block)
            );
            assert!(report.worlds.is_empty());
            for reason in ["delivery_rejected", "conflicting_demand_evidence"] {
                assert!(report.reasons.iter().any(|s| s == reason));
            }
            i.requests.swap(0, 1);
        }
        i.selector = Selector::Uncertain;
        assert_eq!(evaluate(&i)?.current, Hold);
        Ok(())
    }

    #[test]
    fn lower_bound_requires_current_consistent_authoritative_supply() -> Result<()> {
        let mut i = example("shared")?;
        i.aggregate_complete = false;
        assert_eq!(evaluate(&i)?.current, Block);
        i.aggregate_authorized = false;
        assert_eq!(evaluate(&i)?.current, Hold);
        i.aggregate_authorized = true;
        i.acceptance_generation += 1;
        assert_eq!(evaluate(&i)?.current, Hold);
        i.acceptance_generation -= 1;
        i.servers[1].capacity = 120;
        assert_eq!(evaluate(&i)?.current, Hold);
        i.servers[0].capacity = 120;
        assert_eq!(evaluate(&i)?.current, Hold);
        i.aggregate_complete = true;
        assert_eq!(evaluate(&i)?.current, Clear);
        Ok(())
    }
}

#[cfg(test)]
mod supply_checks {
    use super::*;
    #[test]
    fn allocation_conflicting_with_current_physical_supply_is_held() -> Result<()> {
        let mut data = example("entitled")?;
        for server in &mut data.servers {
            server.capacity = 50;
        }
        let full = evaluate(&data)?;
        assert_eq!(full.current, Block);
        assert_eq!(full.individual[0].result, Hold);
        assert_eq!(restricted(&data)?.result, Hold);
        Ok(())
    }
}

#[cfg(test)]
mod joint_guarantee_checks {
    use super::*;
    #[test]
    fn overlapping_allocations_cannot_promise_more_than_physical_supply() -> Result<()> {
        let mut i = example("entitled")?;
        i.requests[1].amount = 39;
        for supply in &mut i.servers {
            supply.reserve = 1;
        }
        let report = evaluate(&i)?;
        assert_eq!(report.current, Clear);
        assert!(report.individual.iter().all(|r| r.result == Hold));
        assert_eq!(restricted(&i)?.result, Hold);
        i.requests.swap(0, 1);
        assert_eq!(restricted(&i)?.result, Hold);
        Ok(())
    }
}
