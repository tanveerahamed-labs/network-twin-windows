//! Independent frontend, backend cache and journal observations.
use super::*;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResponseOrigin {
    Frontend,
    FrontendCache,
    Upstream,
    BackendCache,
}

pub(super) struct Reply {
    pub(super) response: Claim,
    pub(super) observed: Claim,
    pub(super) producer: Option<String>,
    pub(super) status: Option<u16>,
    pub(super) origin: Option<ResponseOrigin>,
    pub(super) cache: Claim,
    pub(super) transaction: Option<String>,
    pub(super) effect_link: Claim,
}

fn cache_effect(
    cache: &[&Event],
    upstream: &[&Event],
    transaction: Option<&str>,
    effects: &[Transaction],
    all: &[&Event],
) -> Claim {
    let Some(effect) = effects
        .iter()
        .find(|t| Some(t.transaction.as_str()) == transaction)
    else {
        return claim(
            Hold,
            "No linked journal evidence for a backend cache result",
            cache,
            "Obtain the original transaction and backend cache records",
        );
    };
    let mut proof = cache.to_vec();
    proof.extend(
        all.iter()
            .copied()
            .filter(|e| effect.reports.contains(&e.id)),
    );
    if effect.identity.verdict == Clear
        && let Some(time) = &effect.time
        && let Some((hit, _)) = intersection(cache)
        && time.through <= hit
    {
        proof.extend_from_slice(upstream);
        return claim(
            Clear,
            "Backend cache references an earlier authorized transaction",
            &proof,
            "",
        );
    }
    claim(
        Hold,
        "Cached transaction identity or prior commit time is unresolved",
        &proof,
        "Reconcile the cache reference with the original journal entry",
    )
}

pub(super) fn evaluate(
    d: &Dispatch,
    local: &[&Event],
    all: &[&Event],
    effects: &[Transaction],
) -> Reply {
    let mut replies = Vec::new();
    let mut statuses = BTreeSet::new();
    let mut accepted = Vec::new();
    let mut bridges = Vec::new();
    let mut caches = Vec::new();
    let mut references = BTreeSet::new();
    let mut frontend = false;
    let mut local_cache = false;
    let mut upstream = false;
    let mut cache_matches = true;
    for &e in local {
        match &e.fact {
            Fact::Accepted { .. } => accepted.push(e),
            Fact::Bridge { .. } => bridges.push(e),
            Fact::Reply { source, status, .. } => {
                frontend |= *source == ReplySource::Frontend;
                upstream |= *source == ReplySource::Upstream;
                statuses.insert(*status);
                replies.push(e);
            }
            Fact::CacheOnly { status, .. } => {
                local_cache = true;
                statuses.insert(*status);
                replies.push(e);
            }
            Fact::BackendCache {
                peer,
                exchange,
                stream,
                transaction,
                status,
                ..
            } => {
                references.insert((transaction, *status));
                cache_matches &= d.peer.as_ref() == Some(peer)
                    && d.exchange.as_ref() == Some(exchange)
                    && d.stream.as_ref() == Some(stream);
                caches.push(e);
            }
            _ => {}
        }
    }
    let exchanges: Vec<_> = all
        .iter()
        .copied()
        .filter(|e| {
            matches!(&e.fact, Fact::Exchange { exchange, peer, stream }
            if Some(exchange) == d.exchange.as_ref() && Some(peer) == d.peer.as_ref()
                && stream == &d.stream)
        })
        .collect();
    let mut upstream_proof: Vec<_> = all
        .iter()
        .copied()
        .filter(|e| d.base.witnesses.contains(&e.id))
        .collect();
    upstream_proof.extend_from_slice(&accepted);
    upstream_proof.extend_from_slice(&caches);
    let linked = d.peer.is_some() && !accepted.is_empty() && !exchanges.is_empty();
    let cache = if caches.is_empty() {
        claim(
            Hold,
            "No backend cache observation",
            &[],
            "Obtain a backend cache event for this stream",
        )
    } else if linked
        && cache_matches
        && references.len() == 1
        && feasible(&[&accepted, &bridges, &exchanges, &caches])
    {
        claim(
            Clear,
            "Backend cache hit bound to the dispatched stream",
            &upstream_proof,
            "",
        )
    } else {
        claim(
            Hold,
            "Incompatible or incomplete backend cache linkage",
            &upstream_proof,
            "Check the attempt, generation, stream, transaction and backend clock",
        )
    };
    let cached = references.first().filter(|_| cache.verdict == Clear);
    let transaction = cached.map(|(tx, _)| (*tx).clone());
    let effect_link = cache_effect(
        &caches,
        &upstream_proof,
        transaction.as_deref(),
        effects,
        all,
    );
    let observed = if replies.is_empty() {
        claim(
            Hold,
            "Frontend reply unobserved",
            &[],
            "Obtain the client reply event",
        )
    } else {
        claim(Clear, "Frontend reply event observed", &replies, "")
    };
    let status = statuses.first().copied().filter(|_| statuses.len() == 1);
    let mut proof = replies.clone();
    proof.extend_from_slice(&accepted);
    if upstream || (local_cache && d.base.verdict != Block) {
        proof.extend_from_slice(&upstream_proof);
    }
    let mut producer = None;
    let mut origin = None;
    let response = if replies.is_empty() {
        observed.clone()
    } else if status.is_none() || (upstream && (frontend || local_cache)) {
        claim(
            Hold,
            "Conflicting frontend replies",
            &proof,
            "Reconcile the reply status and producer",
        )
    } else if local_cache && d.base.verdict != Block {
        claim(
            Hold,
            "Frontend cache origin conflicts with the same attempt's dispatch evidence",
            &proof,
            "Reconcile the cache-only assertion and dispatch records",
        )
    } else if !upstream {
        if feasible(&[&accepted, &replies]) {
            let (name, source) = if local_cache {
                ("frontend_cache", ResponseOrigin::FrontendCache)
            } else {
                ("frontend", ResponseOrigin::Frontend)
            };
            producer = Some(name.into());
            origin = Some(source);
            claim(Clear, "Frontend reply observed", &proof, "")
        } else {
            claim(
                Hold,
                "Incompatible frontend acceptance and reply times",
                &proof,
                "Reconcile the frontend event intervals",
            )
        }
    } else if let Some(peer) = &d.peer
        && linked
        && (caches.is_empty() || cached.is_some_and(|(_, s)| Some(*s) == status))
        && feasible(&[&accepted, &bridges, &exchanges, &caches, &replies])
    {
        producer = Some(peer.identity.member.clone());
        let (source, reason) = if caches.is_empty() {
            (
                ResponseOrigin::Upstream,
                "Reply linked through acceptance, dispatch and exchange",
            )
        } else {
            (
                ResponseOrigin::BackendCache,
                "Reply linked to a witnessed backend cache hit",
            )
        };
        origin = Some(source);
        claim(Clear, reason, &proof, "")
    } else {
        claim(
            Hold,
            "Observed reply lacks a feasible upstream producer chain",
            &proof,
            "Reconcile acceptance, dispatch, exchange, cache and reply intervals",
        )
    };
    Reply {
        response,
        observed,
        producer,
        status,
        origin,
        cache,
        transaction,
        effect_link,
    }
}
