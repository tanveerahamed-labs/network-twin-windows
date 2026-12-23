//! A roster describes modeled eligibility. Only a reconciled request bridge
//! supplies the observed dispatch window and the actual member identity.
use super::*;

/// One applicable roster row clipped to this attempt's inclusive bounds.
/// The source model has no row identifier, so keep its identity and known time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct EligibilityWindow {
    pub identity: Identity,
    pub from: u32,
    pub through: u32,
    pub known_at: u32,
    pub qualifies: bool,
}

pub(super) struct Projection {
    pub(super) legacy: Vec<String>,
    pub(super) possible: Vec<String>,
    pub(super) whole: Vec<String>,
    pub(super) windows: Vec<EligibilityWindow>,
    pub(super) at_dispatch: Option<Vec<String>>,
    pub(super) finding: Claim,
}

fn windows(input: &Input, attempt: &Attempt) -> Vec<EligibilityWindow> {
    let p = &input.profile;
    sorted(input.members.iter().filter_map(|m| {
        let from = attempt.start.max(m.from);
        let through = attempt.finish.min(m.through);
        if m.scope != p.scope
            || m.pool != p.pool
            || m.rule != p.rule
            || !valid_identity(&m.identity)
            || m.known_at > input.cutoff
            || m.through >= 86_400
            || from > through
        {
            return None;
        }
        Some(EligibilityWindow {
            identity: m.identity.clone(),
            from,
            through,
            known_at: m.known_at,
            qualifies: m.enabled && m.healthy && !m.draining && m.policy_permits,
        })
    }))
}

// Each label can be supported by at most one unambiguous eligible identity at
// a tick. Adjacent generations never combine into one continuous incarnation.
fn state<'a>(
    rows: &[&'a EligibilityWindow],
    at: u32,
    actual: Option<&Identity>,
) -> (Option<&'a Identity>, Verdict) {
    let current = || {
        rows.iter()
            .copied()
            .filter(|w| w.from <= at && at <= w.through)
    };
    let mut positive = current().filter(|w| w.qualifies).map(|w| &w.identity);
    let eligible = positive.next().filter(|id| {
        positive.all(|other| other == *id)
            && !current().any(|w| {
                w.identity.incarnation == id.incarnation && (!w.qualifies || &w.identity != *id)
            })
    });
    let membership = match actual {
        Some(id) if eligible == Some(id) => Clear,
        Some(id)
            if current().any(|w| &w.identity == id && !w.qualifies)
                && !current().any(|w| {
                    w.identity.incarnation == id.incarnation && (w.qualifies || &w.identity != id)
                }) =>
        {
            Block
        }
        _ => Hold,
    };
    (eligible, membership)
}

pub(super) fn project(input: &Input, a: &Attempt, d: &Dispatch) -> Projection {
    let windows = windows(input, a);
    // Keep the earlier one-row test unchanged for legacy consumers.
    let legacy = sorted(
        windows
            .iter()
            .filter(|w| w.qualifies && w.from == a.start && w.through == a.finish)
            .map(|w| w.identity.member.clone()),
    );
    let actual = d.peer.as_ref().map(|p| &p.identity);
    let instant = d.window.filter(|t| t.from == t.through).map(|t| t.from);
    let mut at_dispatch = instant.map(|_| Vec::new());
    let mut possible = Vec::new();
    let mut whole = Vec::new();
    let mut membership = Vec::new();
    let mut roster = BTreeMap::<&str, Vec<&EligibilityWindow>>::new();
    for w in &windows {
        roster.entry(&w.identity.member).or_default().push(w);
    }
    for (name, rows) in roster {
        // At most two boundaries per input row plus the attempt limits.
        // State is constant in each span, including a one-second span.
        let cuts = sorted(
            [a.start, a.finish + 1]
                .into_iter()
                .chain(rows.iter().flat_map(|w| [w.from, w.through + 1])),
        );
        let selected = actual.filter(|id| id.member == name);
        let mut supported = false;
        let mut continuous = true;
        let mut first = None;
        for pair in cuts.windows(2) {
            let (from, through) = (pair[0], pair[1] - 1);
            let (eligible, status) = state(&rows, from, selected);
            if from == a.start {
                first = eligible;
            }
            continuous &= eligible.is_some() && first == eligible;
            supported |= eligible.is_some();
            if eligible.is_some()
                && instant.is_some_and(|t| from <= t && t <= through)
                && let Some(names) = &mut at_dispatch
            {
                names.push(name.to_owned());
            }
            if selected.is_some()
                && d.window
                    .is_some_and(|t| t.from <= through && from <= t.through)
            {
                membership.push(status);
            }
        }
        if supported {
            possible.push(name.to_owned());
        }
        if continuous {
            whole.push(name.to_owned());
        }
    }
    let verdict = Verdict::across(membership);
    let (reason, action) = match verdict {
        Clear => (
            "The witnessed member qualifies throughout the possible dispatch times",
            "",
        ),
        Block => (
            "The roster explicitly disqualifies the witnessed member throughout the possible dispatch times",
            "Reconcile the observed dispatch with the active member policy",
        ),
        Hold if actual.is_none() => (
            "No attributed dispatch to compare with the modeled roster",
            "Resolve the dispatch evidence for this attempt",
        ),
        Hold => (
            "The roster does not resolve this incarnation at every possible dispatch time",
            "Reconcile the exact dispatch time and the corresponding roster records",
        ),
    };
    let finding = Claim {
        verdict,
        reason: reason.into(),
        next_action: action.into(),
        witnesses: d.base.witnesses.clone(),
    };
    Projection {
        legacy,
        possible,
        whole,
        windows,
        at_dispatch,
        finding,
    }
}
