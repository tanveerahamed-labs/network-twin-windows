use super::*;

// An uncertain assignment can affect another claim's clearance in this
// interval, but cannot establish a pool, a port limit or a minimum load.
struct RatedPart {
    row: ReservationReview,
    possible_pool: Option<String>,
}

impl RatedPart {
    fn rate(&mut self, input: &Input) {
        let row = &mut self.row;
        let Some(socket) = input.sockets.iter().find(|s| s.id == row.claim.port.socket) else {
            row.issue(Hold, "Socket missing from the physical census.");
            return;
        };
        let mut bound = row.claim.port.location == socket.location;
        if !bound {
            row.issue(
                Block,
                "Reservation refers to a different socket incarnation or lane.",
            );
        }
        if row.claim.owner.trim().is_empty() || row.claim.service.trim().is_empty() {
            row.issue(Hold, "Service or owner is not supplied.");
        }
        if !socket.valid.covers(row.claim.valid) || socket.member_verified.is_none() {
            bound = false;
            row.issue(
                Hold,
                "Socket lifetime or stack membership is not fully evidenced.",
            );
        }
        if socket.member_verified == Some(false) {
            bound = false;
            row.issue(Block, "Stack member verification failed.");
        }
        let (profile, pool) = if let Some(r) = input
            .replacements
            .iter()
            .find(|r| r.chassis == socket.location.chassis && r.valid.covers(row.claim.valid))
        {
            row.replacement = Some(r.id.clone());
            let Some(map) = r.mappings.iter().find(|p| p.port.socket == socket.id) else {
                row.issue(Hold, "Replacement port availability is unknown.");
                return;
            };
            if map.port.location != socket.location {
                bound = false;
                row.issue(Block, "Replacement is mapped to another physical binding.");
            }
            (&map.profile, &map.pool)
        } else {
            (&socket.profile, &socket.pool)
        };
        if !bound {
            if row.claim.demand.watts == Some(0) {
                row.watt_deficit = Some(0);
            } else {
                self.possible_pool = Some(pool.clone());
            }
            return;
        }
        row.capacity(input, profile, pool);
    }
}

impl ReservationReview {
    fn issue(&mut self, decision: Verdict, reason: impl Into<String>) {
        self.decision = Verdict::all([self.decision, decision]);
        self.issues.push(reason.into());
    }

    fn capacity(&mut self, input: &Input, profile: &str, pool: &str) {
        self.profile = Some(profile.to_owned());
        self.pool = Some(pool.to_owned());
        if !input.pools.iter().any(|p| p.id == pool) {
            self.issue(Hold, "Power domain has no declared supply.");
        }
        let Some(c) = input.profiles.iter().find(|c| c.id == profile) else {
            self.issue(Hold, "Missing port capability.");
            return;
        };
        let covered = c.valid.covers(self.claim.valid);
        if !covered {
            self.issue(Hold, "Capability does not cover the reservation interval.");
            if !c.valid.overlaps(self.claim.valid) {
                return;
            }
        }
        match c.available {
            None => self.issue(Hold, "Availability is unknown."),
            Some(false) => self.issue(Block, "Physical socket is unavailable."),
            Some(true) => {}
        }
        let d = self.claim.demand.clone();
        match (d.watts, c.watts) {
            (Some(0), _) => self.watt_deficit = Some(0),
            (Some(required), Some(limit)) => {
                self.watt_deficit =
                    (covered || required > limit).then_some(required.saturating_sub(limit));
                if required > limit {
                    self.issue(Block, format!("Requires {required} W on a {limit} W port."));
                }
            }
            _ => self.issue(Hold, "Port power demand or limit is unknown."),
        }
        match c.mbps {
            Some(limit) if d.mbps != 0 => {
                self.mbps_deficit =
                    (covered || d.mbps > limit).then_some(d.mbps.saturating_sub(limit));
                if d.mbps > limit {
                    self.issue(
                        Block,
                        format!("Requires {} Mbps on a {limit} Mbps port.", d.mbps),
                    );
                }
            }
            _ => self.issue(Hold, "Bandwidth demand or limit is unknown."),
        }
        match &c.media {
            Some(media) if !media.contains(&d.medium) => {
                self.issue(Block, "Medium is unsupported.")
            }
            None => self.issue(Hold, "Supported media are unknown."),
            _ => {}
        }
        match (&d.optic, &c.optics) {
            (Some(optic), _) if optic.trim().is_empty() => {
                self.issue(Hold, "Required optic is blank.")
            }
            (Some(optic), Some(optics)) if !optics.contains(optic) => {
                self.issue(Block, format!("Optic {optic} is unsupported."))
            }
            (Some(_), None) => self.issue(Hold, "Optic compatibility is unknown."),
            (None, _) if d.medium == Medium::Fiber => {
                self.issue(Hold, "Required optic is unknown.")
            }
            _ => {}
        }
    }
}

fn reserve(
    input: &Input,
    kind: ReservationKind,
    movement: Option<String>,
    claim: Claim,
) -> Vec<RatedPart> {
    // A replacement changes both the port limits and the power domain, but
    // only inside its own interval. Use the census binding to find its chassis.
    let mut boundaries = BTreeSet::from([claim.valid.start, claim.valid.end]);
    if let Some(socket) = input.sockets.iter().find(|s| s.id == claim.port.socket) {
        if socket.valid.overlaps(claim.valid) {
            boundaries.insert(socket.valid.start.max(claim.valid.start));
            boundaries.insert(socket.valid.end.min(claim.valid.end));
        }
        for r in &input.replacements {
            if r.chassis == socket.location.chassis && r.valid.overlaps(claim.valid) {
                boundaries.insert(r.valid.start.max(claim.valid.start));
                boundaries.insert(r.valid.end.min(claim.valid.end));
            }
        }
    }
    let prefix = match kind {
        ReservationKind::Old => "old",
        ReservationKind::New => "new",
        ReservationKind::Independent => "other",
    };
    let template = ReservationReview {
        id: format!("{prefix}-{}", claim.id),
        kind,
        movement,
        claim,
        replacement: None,
        pool: None,
        profile: None,
        conflicting: Vec::new(),
        watt_deficit: None,
        mbps_deficit: None,
        issues: Vec::new(),
        decision: Clear,
    };
    let boundaries: Vec<_> = boundaries.into_iter().collect();
    boundaries
        .windows(2)
        .map(|pair| {
            let mut row = template.clone();
            row.claim.valid = Window {
                start: pair[0],
                end: pair[1],
            };
            let mut part = RatedPart {
                row,
                possible_pool: None,
            };
            part.rate(input);
            part
        })
        .collect()
}

// Keep one externally addressable reservation per claim. Unknown limits
// preclude a zero shortfall, but cannot erase a positive lower bound.
fn combined(parts: &[RatedPart]) -> ReservationReview {
    fn worst(a: Option<u32>, b: Option<u32>) -> Option<u32> {
        a.max(b).filter(|n| *n > 0 || (a.is_some() && b.is_some()))
    }
    let mut row = parts[0].row.clone();
    for part in &parts[1..] {
        let part = &part.row;
        row.claim.valid.end = part.claim.valid.end;
        row.decision = Verdict::all([row.decision, part.decision]);
        if row.pool != part.pool {
            row.pool = None;
        }
        if row.profile != part.profile {
            row.profile = None;
        }
        if part.replacement.is_some() {
            row.replacement.clone_from(&part.replacement);
        }
        row.watt_deficit = worst(row.watt_deficit, part.watt_deficit);
        row.mbps_deficit = worst(row.mbps_deficit, part.mbps_deficit);
        for issue in &part.issues {
            if !row.issues.contains(issue) {
                row.issues.push(issue.clone());
            }
        }
    }
    row
}

fn collides(a: &Claim, b: &Claim) -> bool {
    let l = &a.port.location;
    let r = &b.port.location;
    a.valid.overlaps(b.valid)
        && (a.port.socket == b.port.socket
            || (l.site == r.site
                && l.rack == r.rack
                && l.position == r.position
                && l.member == r.member
                && l.slot == r.slot
                && l.socket == r.socket
                && (l.lane == r.lane || l.breakout != r.breakout)))
}

fn power(pool: &Pool, rows: &mut [Vec<RatedPart>]) -> Option<PowerReview> {
    let mut claims: Vec<_> = rows
        .iter_mut()
        .flatten()
        .filter(|part| part.row.pool.as_ref().or(part.possible_pool.as_ref()) == Some(&pool.id))
        .map(|part| &mut part.row)
        .collect();
    if claims.is_empty() {
        return None;
    }
    let events: BTreeSet<_> = claims
        .iter()
        .flat_map(|r| [r.claim.valid.start, r.claim.valid.end])
        .chain([pool.valid.start, pool.valid.end])
        .collect();
    let events: Vec<_> = events.into_iter().collect();
    let mut windows = Vec::new();
    let mut affected = BTreeSet::new();
    let mut moves = BTreeSet::new();
    for pair in events.windows(2) {
        let valid = Window {
            start: pair[0],
            end: pair[1],
        };
        let active: Vec<_> = claims
            .iter_mut()
            .filter(|r| r.claim.valid.covers(valid))
            .collect();
        if active.is_empty() {
            continue;
        }
        let known_demand_w = active
            .iter()
            .filter(|r| r.pool.is_some())
            .filter_map(|r| r.claim.demand.watts)
            .map(u64::from)
            .sum::<u64>();
        let capacity_w = pool.watts.filter(|_| pool.valid.covers(valid));
        let complete = pool.census_complete
            && active
                .iter()
                .all(|r| r.pool.is_some() && r.claim.demand.watts.is_some());
        // Missing load evidence can increase a proved deficit. It cannot
        // establish that zero is the actual deficit.
        let deficit_w = capacity_w
            .map(|limit| known_demand_w.saturating_sub(u64::from(limit)))
            .filter(|gap| complete || *gap > 0);
        let decision = match deficit_w {
            Some(0) => Clear,
            Some(_) => Block,
            None => Hold,
        };
        windows.push(PowerWindow {
            valid,
            reservations: active.iter().map(|r| r.id.clone()).collect(),
            moves: active.iter().filter_map(|r| r.movement.clone()).collect(),
            owners: active.iter().map(|r| r.claim.owner.clone()).collect(),
            known_demand_w,
            capacity_w,
            deficit_w,
            decision,
        });
        if decision != Clear {
            for r in active {
                let first = affected.insert(r.id.clone());
                moves.extend(r.movement.clone());
                let issue = if decision == Block {
                    "Combined power reservation exceeds supply."
                } else {
                    "Aggregate supply or demand evidence is incomplete."
                };
                if first || !r.issues.iter().any(|s| s == issue) {
                    r.issue(decision, issue);
                }
            }
        }
    }
    let decision = Verdict::all(windows.iter().map(|w| w.decision));
    Some(PowerReview {
        pool: pool.id.clone(),
        windows,
        affected_reservations: affected.into_iter().collect(),
        affected_moves: moves.into_iter().collect(),
        decision,
    })
}

pub(super) fn review(
    input: &Input,
    findings: &mut Vec<Finding>,
) -> (Vec<ReservationReview>, Vec<PowerReview>) {
    let mut rated = Vec::new();
    for m in &input.moves {
        for (kind, target) in [
            (ReservationKind::Old, &m.old),
            (ReservationKind::New, &m.new),
        ] {
            let claim = Claim {
                id: m.id.clone(),
                port: target.port.clone(),
                service: m.service.clone(),
                owner: m.owner.clone(),
                valid: m.reserved(),
                demand: m.demand.clone(),
            };
            rated.push(reserve(input, kind, Some(m.id.clone()), claim));
        }
    }
    for c in &input.commitments {
        rated.push(reserve(
            input,
            ReservationKind::Independent,
            None,
            c.clone(),
        ));
    }
    let mut pools = Vec::new();
    for pool in &input.pools {
        if let Some(p) = power(pool, &mut rated) {
            let peak = p
                .windows
                .iter()
                .map(|w| w.known_demand_w)
                .max()
                .unwrap_or_default();
            let worst = p
                .windows
                .iter()
                .filter_map(|w| w.deficit_w)
                .max()
                .filter(|gap| *gap > 0 || p.decision == Clear);
            let gap = worst.map_or_else(|| "unknown".to_string(), |n| format!("{n} W"));
            note(
                findings,
                "power",
                &pool.id,
                p.decision,
                format!("Peak known concurrent demand {peak} W. Largest evidenced deficit {gap}."),
                p.windows
                    .iter()
                    .flat_map(|w| w.reservations.clone())
                    .collect(),
                "Confirm supply and active loads, then reassign the affected reservations.",
            );
            pools.push(p);
        }
    }
    let mut rows: Vec<_> = rated.iter().map(|parts| combined(parts)).collect();
    let binding_matches = |claim: &Claim| {
        input
            .sockets
            .iter()
            .any(|s| s.id == claim.port.socket && s.location == claim.port.location)
    };
    for index in 0..rows.len() {
        let (earlier, rest) = rows.split_at_mut(index);
        let row = &mut rest[0];
        for other in earlier {
            if !collides(&other.claim, &row.claim) {
                continue;
            }
            // False coordinates cannot establish a collision on a different
            // socket. The same named socket may still be contested.
            if !binding_matches(&other.claim) || !binding_matches(&row.claim) {
                if other.claim.port.socket == row.claim.port.socket {
                    other.issue(Hold, format!("Possible lane overlap with {}.", row.id));
                    row.issue(Hold, format!("Possible lane overlap with {}.", other.id));
                }
                continue;
            }
            other.conflicting.push(row.id.clone());
            row.conflicting.push(other.id.clone());
            other.issue(Block, format!("Overlaps {} on this lane.", row.id));
            row.issue(Block, format!("Overlaps {} on this lane.", other.id));
        }
    }
    for (r, parts) in rows.iter().zip(rated) {
        let mut evidence = vec![
            r.claim.port.socket.clone(),
            r.claim.service.clone(),
            r.claim.owner.clone(),
        ];
        evidence.extend(r.conflicting.clone());
        let mut reason = if r.issues.is_empty() {
            "Binding and declared capacity cover this reservation.".to_owned()
        } else {
            r.issues.join(" ")
        };
        for part in &parts {
            if let Some(pool) = &part.possible_pool {
                evidence.push(pool.clone());
                reason.push_str(&format!(
                    " [{}, {}) may compete for pool {pool}. Its demand is unconfirmed.",
                    part.row.claim.valid.start, part.row.claim.valid.end
                ));
            }
            let part = &part.row;
            evidence.extend(part.pool.clone());
            evidence.extend(part.profile.clone());
            evidence.extend(part.replacement.clone());
            if parts.len() > 1 {
                reason.push_str(&format!(
                    " [{}, {}) profile {}, pool {}, {}.",
                    part.claim.valid.start,
                    part.claim.valid.end,
                    part.profile.as_deref().unwrap_or("unknown"),
                    part.pool.as_deref().unwrap_or("unknown"),
                    part.decision.label(),
                ));
            }
        }
        note(
            findings,
            "reservation",
            &r.id,
            r.decision,
            reason,
            evidence,
            "Validate the exact replacement mapping and reassign the affected service before cutover.",
        );
    }
    (rows, pools)
}
