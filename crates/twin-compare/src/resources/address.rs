use super::*;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    V4,
    V6,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressScope {
    pub realm: String,
    pub family: Family,
    pub prefixes: Census,
    pub occupancy: Census,
}

/// Inclusive endpoints. Each span lies within one documentation block.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressRange {
    pub first: IpAddr,
    pub last: IpAddr,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    pub id: String,
    pub realm: String,
    pub network: IpAddr,
    pub prefix_len: u8,
    /// Explicit inclusions. No network or broadcast convention is inferred.
    pub usable: Vec<AddressRange>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OccupancyKind {
    Endpoint,
    Delegation,
    Reservation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Occupancy {
    pub id: String,
    pub realm: String,
    pub kind: OccupancyKind,
    pub range: AddressRange,
    pub window: Window,
}

/// A dated, affirmative observation of free addresses. A gap in occupancy
/// observations is never by itself a witness in an open census.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreeEvidence {
    pub id: String,
    pub realm: String,
    pub range: AddressRange,
    pub window: Window,
}

/// Several observations might describe the same endpoint. This is a review
/// of claim overlap, without asserting distinct device identities.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DuplicateEndpoint {
    pub realm: String,
    pub address: IpAddr,
    pub observations: Vec<String>,
    pub window: Window,
    pub decision: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allocation {
    pub id: String,
    pub pool: String,
    pub range: AddressRange,
    pub window: Window,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Utilization {
    pub pool: String,
    pub realm: String,
    pub family: Family,
    pub network: IpAddr,
    pub prefix_len: u8,
    pub parent: Option<String>,
    pub children: Vec<String>,
    pub prefix_census: Census,
    pub occupancy_census: Census,
    pub usable: Vec<AddressRange>,
    pub occupied: Vec<AddressRange>,
    pub contributors: Vec<String>,
    /// Original active witnesses intersecting this pool's usable set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_evidence: Vec<FreeEvidence>,
    /// The usable set is partitioned into occupied, confirmed free and unknown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmed_free: Vec<AddressRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<AddressRange>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unknown_count: String,
    /// Decimal strings preserve every bit of a full IPv6 documentation block in JSON.
    pub usable_count: String,
    pub occupied_lower: String,
    pub occupied_upper: String,
    pub free_lower: String,
    pub free_upper: String,
    pub decision: Verdict,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ConflictSource {
    Recorded(OccupancyKind),
    Proposal,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressConflict {
    pub id: String,
    pub source: ConflictSource,
    pub overlap: AddressRange,
    pub window: Window,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationProof {
    pub request: Allocation,
    pub realm: Option<String>,
    pub inside_usable: Option<bool>,
    pub complete: bool,
    pub conflicts: Vec<AddressConflict>,
    pub unresolved_peers: Vec<String>,
    pub decision: Verdict,
}

fn family(ip: IpAddr) -> Family {
    if ip.is_ipv4() { Family::V4 } else { Family::V6 }
}

fn number(ip: IpAddr) -> u128 {
    match ip {
        IpAddr::V4(address) => u32::from(address) as u128,
        IpAddr::V6(address) => u128::from(address),
    }
}

impl AddressRange {
    fn validate(self) -> Result<()> {
        let documented = match (self.first, self.last) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                a.is_documentation() && a.octets()[..3] == b.octets()[..3]
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                [a, b].iter().all(|v| v.segments()[..2] == [0x2001, 0xdb8])
            }
            _ => false,
        };
        ensure!(
            documented && self.first <= self.last,
            "expected an ordered range within one documentation block"
        );
        Ok(())
    }
    fn contains(self, other: Self) -> bool {
        self.first <= other.first && self.last >= other.last
    }
    fn intersect(self, other: Self) -> Option<Self> {
        let first = self.first.max(other.first);
        let last = self.last.min(other.last);
        (first <= last).then_some(Self { first, last })
    }
}

impl Pool {
    fn span(&self) -> Result<AddressRange> {
        ensure!(
            valid_id(&self.id) && valid_id(&self.realm),
            "invalid pool identity"
        );
        let last = match self.network {
            IpAddr::V4(v) => {
                ensure!(
                    (24..=32).contains(&self.prefix_len),
                    "invalid documentation IPv4 prefix"
                );
                let mask = (1u32 << (32 - self.prefix_len)) - 1;
                ensure!(u32::from(v) & mask == 0, "prefix has nonzero host bits");
                IpAddr::V4(Ipv4Addr::from(u32::from(v) | mask))
            }
            IpAddr::V6(v) => {
                ensure!(
                    (32..=128).contains(&self.prefix_len),
                    "invalid documentation IPv6 prefix"
                );
                let mask = (1u128 << (128 - self.prefix_len)) - 1;
                ensure!(u128::from(v) & mask == 0, "prefix has nonzero host bits");
                IpAddr::V6(Ipv6Addr::from(u128::from(v) | mask))
            }
        };
        let prefix = AddressRange {
            first: self.network,
            last,
        };
        prefix.validate()?;
        ensure!(self.usable.len() <= 32, "too many usable segments");
        for range in &self.usable {
            range.validate()?;
            ensure!(prefix.contains(*range), "usable segment exceeds its prefix");
        }
        Ok(prefix)
    }
}

/// Merge only validated ranges. A documentation endpoint plus one fits in u128.
fn union(mut spans: Vec<AddressRange>) -> Vec<AddressRange> {
    spans.sort_unstable();
    let mut merged: Vec<AddressRange> = Vec::new();
    for interval in spans {
        if let Some(tail) = merged.last_mut()
            && family(tail.first) == family(interval.first)
            && number(interval.first) <= number(tail.last) + 1
        {
            tail.last = tail.last.max(interval.last);
        } else {
            merged.push(interval);
        }
    }
    merged
}

fn cardinality(spans: &[AddressRange]) -> u128 {
    spans
        .iter()
        .map(|s| number(s.last) - number(s.first) + 1)
        .sum()
}

fn address(af: Family, n: u128) -> IpAddr {
    match af {
        Family::V4 => Ipv4Addr::from(n as u32).into(),
        Family::V6 => Ipv6Addr::from(n).into(),
    }
}

/// Both inputs are sorted disjoint unions of validated documentation ranges.
/// Work on inclusive endpoints so even an IPv6 /32 requires no enumeration.
fn difference(spans: &[AddressRange], cuts: &[AddressRange]) -> Vec<AddressRange> {
    let mut result = Vec::new();
    for span in spans {
        let af = family(span.first);
        let mut first = number(span.first);
        for cut in cuts.iter().filter_map(|c| span.intersect(*c)) {
            if first < number(cut.first) {
                result.push(AddressRange {
                    first: address(af, first),
                    last: address(af, number(cut.first) - 1),
                });
            }
            first = number(cut.last) + 1;
        }
        if first <= number(span.last) {
            result.push(AddressRange {
                first: address(af, first),
                last: span.last,
            });
        }
    }
    result
}

fn duplicate_endpoints(
    as_of: u32,
    occupancies: &Index<'_, Occupancy>,
    findings: &mut Vec<Finding>,
) -> Vec<DuplicateEndpoint> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for &o in occupancies
        .values()
        .filter(|o| o.kind == OccupancyKind::Endpoint && o.window.contains(as_of))
    {
        groups
            .entry((o.realm.as_str(), o.range.first))
            .or_default()
            .push(o);
    }
    let mut duplicates = Vec::new();
    for ((realm, address), rows) in groups {
        if rows.len() < 2 {
            continue;
        }
        // Every row covers as_of, so the group has a nonempty common window.
        let mut window = rows[0].window;
        let mut observations = Vec::new();
        for row in rows {
            window.start = window.start.max(row.window.start);
            window.end = window.end.min(row.window.end);
            observations.push(row.id.clone());
        }
        findings.push(finding(
            "duplicate",
            &observations[0],
            Verdict::Hold,
            "Several active endpoint observations claim one address in the same realm.",
            observations.clone(),
            "Check whether the observations describe one endpoint or distinct users.",
        ));
        duplicates.push(DuplicateEndpoint {
            realm: realm.to_owned(),
            address,
            observations,
            window,
            decision: Verdict::Hold,
        });
    }
    duplicates
}

pub(super) fn review(
    input: &Input,
    findings: &mut Vec<Finding>,
) -> Result<(
    Vec<Utilization>,
    Vec<AllocationProof>,
    Vec<DuplicateEndpoint>,
)> {
    let scopes = unique(&input.scopes, 64, |s| (s.realm.as_str(), s.family))?;
    let pools = unique(&input.pools, 64, |p| p.id.as_str())?;
    let occupancies = unique(&input.occupancies, 256, |o| o.id.as_str())?;
    let free = unique(&input.free_evidence, 256, |e| e.id.as_str())?;
    let requests = unique(&input.requests, 64, |r| r.id.as_str())?;
    for scope in scopes.values() {
        ensure!(valid_id(&scope.realm), "invalid realm");
    }
    for o in occupancies.values() {
        ensure!(
            valid_id(&o.id) && valid_id(&o.realm),
            "invalid occupancy identity"
        );
        o.range.validate()?;
        o.window.validate()?;
        ensure!(
            o.kind != OccupancyKind::Endpoint || o.range.first == o.range.last,
            "endpoint must name one address"
        );
    }
    for e in free.values() {
        ensure!(
            valid_id(&e.id) && valid_id(&e.realm),
            "invalid free witness identity"
        );
        e.range.validate()?;
        e.window.validate()?;
    }
    for request in requests.values() {
        ensure!(
            valid_id(&request.id) && valid_id(&request.pool),
            "invalid allocation identity"
        );
        request.range.validate()?;
        request.window.validate()?;
    }
    let mut spans = BTreeMap::new();
    let mut prefixes = BTreeSet::new();
    for (&id, pool) in &pools {
        let prefix = pool.span()?;
        ensure!(
            prefixes.insert((&pool.realm, prefix)),
            "duplicate prefix identity in one realm"
        );
        spans.insert(id, prefix);
    }
    let mut parents = BTreeMap::new();
    for (&id, pool) in &pools {
        let parent = pools
            .values()
            .filter(|p| {
                p.realm == pool.realm
                    && p.prefix_len < pool.prefix_len
                    && spans[p.id.as_str()].contains(spans[id])
            })
            .max_by_key(|p| p.prefix_len)
            .map(|p| p.id.clone());
        parents.insert(id, parent);
    }
    let mut unmatched_free: BTreeSet<_> = free
        .values()
        .filter(|e| e.window.contains(input.as_of))
        .map(|e| e.id.as_str())
        .collect();
    let mut usage = BTreeMap::new();
    for (&id, pool) in &pools {
        let af = family(pool.network);
        let scope = scopes.get(&(pool.realm.as_str(), af));
        let (prefix_census, occupancy_census) =
            scope.map_or((Census::Open, Census::Open), |s| (s.prefixes, s.occupancy));
        let usable = union(pool.usable.clone());
        let mut occupied = Vec::new();
        let mut contributors = Vec::new();
        for o in occupancies.values().filter(|o| {
            o.realm == pool.realm && family(o.range.first) == af && o.window.contains(input.as_of)
        }) {
            let prior = occupied.len();
            occupied.extend(usable.iter().filter_map(|u| u.intersect(o.range)));
            if occupied.len() != prior {
                contributors.push(o.id.clone());
            }
        }
        let occupied = union(occupied);
        let mut free_evidence = Vec::new();
        let mut observed_free = Vec::new();
        for &e in free.values().filter(|e| {
            e.realm == pool.realm && family(e.range.first) == af && e.window.contains(input.as_of)
        }) {
            let prior = observed_free.len();
            observed_free.extend(usable.iter().filter_map(|u| u.intersect(e.range)));
            if observed_free.len() != prior {
                unmatched_free.remove(e.id.as_str());
                free_evidence.push(e.clone());
            }
        }
        let observed_free = union(observed_free);
        let explicit_free = difference(&observed_free, &occupied);
        if explicit_free != observed_free {
            let disputed = free_evidence
                .iter()
                .filter(|e| occupied.iter().any(|s| s.intersect(e.range).is_some()))
                .map(|e| e.id.clone())
                .collect();
            findings.push(finding(
                "free-conflict",
                id,
                Verdict::Hold,
                "Recorded occupancy overrides part or all of a free observation.",
                disputed,
                "Reconcile the conflicting witnesses before relying on the free observation.",
            ));
        }
        let total = cardinality(&usable);
        let lower = cardinality(&occupied);
        let closed = prefix_census == Census::Closed && occupancy_census == Census::Closed;
        let remainder = difference(&usable, &occupied);
        let (confirmed_free, unknown) = if closed {
            (remainder, Vec::new())
        } else {
            let unknown = difference(&remainder, &explicit_free);
            (explicit_free, unknown)
        };
        let upper = total - cardinality(&confirmed_free);
        let decision = if closed {
            Verdict::Clear
        } else {
            Verdict::Hold
        };
        let children = parents
            .iter()
            .filter(|(_, parent)| parent.as_deref() == Some(id))
            .map(|(child, _)| (*child).to_owned())
            .collect();
        findings.push(finding(
            "pool",
            id,
            decision,
            if closed {
                "The scoped hierarchy and union of occupied usable addresses are covered."
            } else {
                "Incomplete coverage leaves the hierarchy or utilization unresolved."
            },
            contributors
                .iter()
                .cloned()
                .chain(free_evidence.iter().map(|e| e.id.clone()))
                .collect(),
            if closed {
                "Keep the usage snapshot separate from pending requests."
            } else {
                "Supply the missing prefix and occupancy census for this realm and family."
            },
        ));
        usage.insert(
            id,
            Utilization {
                pool: pool.id.clone(),
                realm: pool.realm.clone(),
                family: af,
                network: pool.network,
                prefix_len: pool.prefix_len,
                parent: parents[id].clone(),
                children,
                prefix_census,
                occupancy_census,
                usable,
                occupied,
                contributors,
                free_evidence,
                confirmed_free,
                unknown_count: cardinality(&unknown).to_string(),
                unknown,
                usable_count: total.to_string(),
                occupied_lower: lower.to_string(),
                occupied_upper: upper.to_string(),
                free_lower: (total - upper).to_string(),
                free_upper: (total - lower).to_string(),
                decision,
            },
        );
    }
    review_coverage(input.as_of, &scopes, &occupancies, &spans, &usage, findings);
    for id in unmatched_free {
        findings.push(finding(
            "free-unbound",
            id,
            Verdict::Hold,
            "An active free observation has no matching usable addresses.",
            vec![free[id].realm.clone()],
            "Verify the witness against the realm, address family and pool exclusions.",
        ));
    }
    let possible_duplicates = duplicate_endpoints(input.as_of, &occupancies, findings);
    // A snapshot of free addresses does not close the request's entire time window.
    let allocations = requests
        .values()
        .map(|r| review_request(r, &usage, &occupancies, &requests, findings))
        .collect();
    Ok((
        usage.into_values().collect(),
        allocations,
        possible_duplicates,
    ))
}

// Review active observations independently of the pool loop. A recorded
// range may span adjacent prefixes or include explicitly excluded addresses.
// Only usable intersections contribute to the pool counts.
fn review_coverage(
    as_of: u32,
    scopes: &BTreeMap<(&str, Family), &AddressScope>,
    occupancies: &Index<'_, Occupancy>,
    spans: &BTreeMap<&str, AddressRange>,
    usage: &BTreeMap<&str, Utilization>,
    findings: &mut Vec<Finding>,
) {
    let mut prefixes = BTreeMap::<_, Vec<_>>::new();
    let mut attributed = BTreeSet::new();
    for pool in usage.values() {
        prefixes
            .entry((pool.realm.as_str(), pool.family))
            .or_default()
            .push(spans[pool.pool.as_str()]);
        attributed.extend(pool.contributors.iter().map(String::as_str));
    }
    for ranges in prefixes.values_mut() {
        *ranges = union(std::mem::take(ranges));
    }
    let mut gaps = BTreeMap::<_, Vec<_>>::new();
    for (&key, scope) in scopes {
        if (scope.prefixes == Census::Open || scope.occupancy == Census::Open)
            && !prefixes.contains_key(&key)
        {
            gaps.entry(key).or_default();
        }
    }
    let mut excluded = BTreeMap::<_, Vec<_>>::new();
    for (&id, o) in occupancies.iter().filter(|(_, o)| o.window.contains(as_of)) {
        let key = (o.realm.as_str(), family(o.range.first));
        if !scopes.contains_key(&key)
            || !prefixes
                .get(&key)
                .is_some_and(|ranges| ranges.iter().any(|r| r.contains(o.range)))
        {
            gaps.entry(key).or_default().push(id.to_owned());
        } else if !attributed.contains(id) {
            excluded.entry(key).or_default().push(id.to_owned());
        }
    }
    for ((realm, af), observations) in gaps {
        let stage = match af {
            Family::V4 => "scope-v4",
            Family::V6 => "scope-v6",
        };
        findings.push(finding(
            stage,
            realm,
            Verdict::Hold,
            if observations.is_empty() {
                "An incompletely covered scope has no pool inventory."
            } else {
                "Active observations lack a matching scope or full prefix coverage."
            },
            observations,
            "Supply the prefix and occupancy census for this realm and family.",
        ));
    }
    for ((realm, af), observations) in excluded {
        let stage = match af {
            Family::V4 => "excluded-v4",
            Family::V6 => "excluded-v6",
        };
        let scope = scopes[&(realm, af)];
        let closed = scope.prefixes == Census::Closed && scope.occupancy == Census::Closed;
        findings.push(finding(
            stage,
            realm,
            if closed { Verdict::Clear } else { Verdict::Hold },
            "Active observations fall inside known prefixes but outside all supplied usable ranges.",
            observations,
            "Keep excluded addresses separate from usable occupancy.",
        ));
    }
}

fn review_request(
    request: &Allocation,
    usage: &BTreeMap<&str, Utilization>,
    occupancies: &Index<'_, Occupancy>,
    requests: &Index<'_, Allocation>,
    findings: &mut Vec<Finding>,
) -> AllocationProof {
    let pool = usage.get(request.pool.as_str());
    let inside_usable = pool.map(|p| p.usable.iter().any(|span| span.contains(request.range)));
    let unresolved_peers: Vec<_> = requests
        .values()
        .filter(|other| {
            other.id != request.id
                && !usage.contains_key(other.pool.as_str())
                && request.range.intersect(other.range).is_some()
                && request.window.intersection(other.window).is_some()
        })
        .map(|other| other.id.clone())
        .collect();
    let complete =
        pool.is_some_and(|p| p.decision == Verdict::Clear) && unresolved_peers.is_empty();
    let mut conflicts = Vec::new();
    if let Some(pool) = pool.filter(|p| p.family == family(request.range.first)) {
        let mut record = |id: &str, source, range, period| {
            if let (Some(overlap), Some(window)) = (
                request.range.intersect(range),
                request.window.intersection(period),
            ) {
                conflicts.push(AddressConflict {
                    id: id.to_owned(),
                    source,
                    overlap,
                    window,
                });
            }
        };
        for o in occupancies
            .values()
            .filter(|o| o.realm == pool.realm && family(o.range.first) == pool.family)
        {
            record(&o.id, ConflictSource::Recorded(o.kind), o.range, o.window);
        }
        for other in requests.values().filter(|r| {
            r.id != request.id
                && usage
                    .get(r.pool.as_str())
                    .is_some_and(|p| p.realm == pool.realm && p.family == pool.family)
        }) {
            record(
                &other.id,
                ConflictSource::Proposal,
                other.range,
                other.window,
            );
        }
    }
    let (decision, reason, next) = if inside_usable == Some(false) {
        (
            Verdict::Block,
            "The requested range extends outside the usable set.",
            "Check pool exclusions and request boundaries.",
        )
    } else if !conflicts.is_empty() {
        (
            Verdict::Block,
            "The address and time intervals overlap an existing claim or another proposal.",
            "Reconcile the conflicting intervals.",
        )
    } else if !complete {
        (
            Verdict::Hold,
            "The pool inventory or the context of another request is incomplete.",
            "Bind each overlapping request to a pool with complete coverage.",
        )
    } else {
        (
            Verdict::Clear,
            "The whole request fits with no observed conflict in a closed scope.",
            "Retain the imported request for review.",
        )
    };
    let mut witnesses = vec![request.pool.clone()];
    witnesses.extend(conflicts.iter().map(|c| c.id.clone()));
    witnesses.extend(unresolved_peers.iter().cloned());
    findings.push(finding(
        "allocation",
        &request.id,
        decision,
        reason,
        witnesses,
        next,
    ));
    AllocationProof {
        request: request.clone(),
        realm: pool.map(|p| p.realm.clone()),
        inside_usable,
        complete,
        conflicts,
        unresolved_peers,
        decision,
    }
}
