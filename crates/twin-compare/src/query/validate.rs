use super::*;

pub(super) fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && s.bytes().all(|b| b.is_ascii_graphic())
}

fn subject_valid(s: &Incarnation) -> bool {
    identifier(&s.realm) && identifier(&s.object) && s.generation != 0
}

fn valid_prefix(p: Prefix) -> bool {
    p.length <= 32 && u32::from(p.network) & p.mask() == u32::from(p.network)
}

fn normalize_set<T: Ord>(items: &mut Vec<T>) {
    items.sort_unstable();
    items.dedup();
}

fn authorize(input: &Input) -> Result<()> {
    let g = &input.grant;
    let q = &input.question;
    ensure!(
        g.released
            && g.pin == q.pin
            && g.pin == input.snapshot.pin
            && g.audience == q.audience
            && g.access_version == q.access_version
            && g.access_version != 0
            && input.now < g.expires_at
            && input.now < q.expires_at
            && q.pin.cutoff <= input.now
            && identifier(&g.audience)
            && identifier(&g.pin.root)
            && identifier(&g.pin.scope)
            && g.pin.effective.start < g.pin.effective.end,
        "root, scope, dataset, audience, access or clock is not authorized; restart"
    );
    Ok(())
}

fn check_field(field: Field, dataset: Dataset, join: Option<Join>) -> Result<()> {
    match field {
        Field::Site
        | Field::Speed
        | Field::InterfaceCount
        | Field::Prefix
        | Field::PeerSite
        | Field::Role
        | Field::Bay
        | Field::OperationalState => {
            ensure!(
                dataset == Dataset::InventoryV1,
                "field outside inventory schema"
            );
            if field == Field::PeerSite {
                ensure!(join.is_some(), "unbound upstream join");
            }
        }
        Field::Stage | Field::Verdict => {
            ensure!(
                dataset == Dataset::FindingsV1,
                "field outside findings schema"
            );
        }
        _ => {}
    }
    Ok(())
}

fn numeric(field: Field) -> bool {
    matches!(
        field,
        Field::Speed | Field::KnownAt | Field::Bay | Field::InterfaceCount
    )
}

fn check_value(field: Field, value: &Value) -> Result<()> {
    let valid = match (field, value) {
        (Field::Id | Field::Realm | Field::Site | Field::PeerSite, Value::Text(s)) => identifier(s),
        (Field::Stage | Field::Role, Value::Text(s)) => valid_label(s),
        (Field::Subject, Value::Subject(s)) => subject_valid(s),
        (Field::Effective, Value::Interval(i)) => i.start < i.end,
        (Field::Prefix, Value::Prefix(p)) => valid_prefix(*p),
        (Field::OperationalState, Value::OperationalState(state)) => state.concrete(),
        (_, Value::Number(_)) => numeric(field),
        (Field::Verdict, Value::Verdict(_)) => true,
        _ => false,
    };
    ensure!(valid, "invalid or mismatched typed value for {field:?}");
    Ok(())
}

fn valid_label(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

struct FilterCheck<'a> {
    dataset: Dataset,
    join: Option<Join>,
    subjects: &'a BTreeSet<Incarnation>,
    remaining: usize,
}

impl FilterCheck<'_> {
    fn normalize(&mut self, filter: &mut Filter, depth: usize) -> Result<()> {
        ensure!(
            depth <= 8 && self.remaining != 0,
            "filter tree exceeds budget"
        );
        self.remaining -= 1;
        let field = |f| check_field(f, self.dataset, self.join);
        match filter {
            Filter::All => {}
            Filter::Eq { field: f, value } => {
                field(*f)?;
                check_value(*f, value)?;
            }
            Filter::Less { field: f, value } | Filter::AtLeast { field: f, value } => {
                field(*f)?;
                ensure!(numeric(*f), "unsupported order predicate");
                check_value(*f, value)?;
            }
            Filter::In { field: f, values } => {
                field(*f)?;
                ensure!((1..=64).contains(&values.len()), "empty or oversized set");
                for v in values.iter() {
                    check_value(*f, v)?;
                }
                normalize_set(values);
            }
            Filter::Within { field: f, network } => {
                field(*f)?;
                ensure!(
                    *f == Field::Prefix && valid_prefix(*network),
                    "requires canonical IPv4 prefix"
                );
            }
            Filter::Overlaps { field: f, interval } => {
                field(*f)?;
                ensure!(
                    *f == Field::Effective && interval.start < interval.end,
                    "requires a nonempty interval"
                );
            }
            Filter::Related { target } | Filter::PathContains { target } => {
                ensure!(
                    self.join.is_some() && self.subjects.contains(target),
                    "unbound or unresolved scoped relationship"
                );
            }
            Filter::And(items) | Filter::Or(items) => {
                ensure!(
                    (1..=64).contains(&items.len()),
                    "empty or oversized logical group"
                );
                for item in items.iter_mut() {
                    self.normalize(item, depth + 1)?;
                }
                normalize_set(items);
            }
            Filter::Not(child) => self.normalize(child, depth + 1)?,
        }
        Ok(())
    }
}

fn check_shape(q: &Question) -> Result<()> {
    ensure!(
        (1..=MAX_FIELDS).contains(&q.columns.len()) && q.group_by.len() <= MAX_FIELDS,
        "invalid column count"
    );
    ensure!(
        (1..=MAX_ROWS).contains(&q.row_limit)
            && (1..=MAX_ROWS).contains(&q.page_size)
            && (1..=MAX_BYTES).contains(&q.output_budget),
        "invalid query budget"
    );
    ensure!(
        q.join.is_none() || q.pin.dataset == Dataset::InventoryV1,
        "unsupported join"
    );
    for fs in [&q.columns, &q.group_by] {
        let mut seen = BTreeSet::new();
        for &f in fs {
            ensure!(seen.insert(f), "duplicate column");
            check_field(f, q.pin.dataset, q.join)?;
        }
    }
    check_field(q.order.field, q.pin.dataset, q.join)
}

fn check_snapshot(s: &mut Snapshot) -> Result<BTreeSet<Incarnation>> {
    let c = &mut s.coverage;
    ensure!(
        identifier(&c.first_revision)
            && identifier(&c.last_revision)
            && c.expected_ids.iter().all(|id| identifier(id)),
        "invalid source manifest"
    );
    c.expected_ids.sort_unstable();
    ensure!(
        c.expected_ids.windows(2).all(|pair| pair[0] != pair[1]),
        "duplicate expected ID"
    );
    let mut keys = BTreeSet::new();
    for e in &mut s.entities {
        ensure!(
            subject_valid(&e.key) && keys.insert(e.key.clone()),
            "invalid or ambiguous incarnation"
        );
        ensure!(
            e.sites.len() <= 8 && e.sites.iter().all(|site| identifier(site)),
            "invalid site evidence"
        );
        normalize_set(&mut e.sites);
        if let Link::Peer(p) = &e.upstream {
            ensure!(
                subject_valid(p) && p.realm == e.key.realm,
                "invalid cross-realm relationship"
            );
        }
    }
    for e in &s.entities {
        if let Link::Peer(p) = &e.upstream {
            ensure!(keys.contains(p), "unbound scoped incarnation");
        }
    }
    s.entities.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    s.rows.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    ensure!(
        s.rows.windows(2).all(|pair| pair[0].id != pair[1].id),
        "duplicate row ID"
    );
    for row in &mut s.rows {
        ensure!(
            identifier(&row.id) && keys.contains(&row.subject),
            "unbound row or invalid ID"
        );
        ensure!(
            row.known_at <= s.pin.cutoff
                && row.effective.start < row.effective.end
                && row.effective.overlaps(s.pin.effective),
            "observation outside pinned effective interval or knowledge cutoff"
        );
        match &mut row.data {
            Data::Inventory {
                speed_mbps,
                prefixes,
                roles,
                bays,
                operational_states,
                interface_count,
            } => {
                ensure!(
                    s.pin.dataset == Dataset::InventoryV1
                        && speed_mbps.len() <= 8
                        && prefixes.len() <= 8
                        && roles.len() <= 8
                        && bays.len() <= 8
                        && operational_states.len() <= 8
                        && interface_count.len() <= 8
                        && roles.iter().all(|role| valid_label(role)),
                    "invalid inventory evidence"
                );
                ensure!(
                    prefixes.iter().all(|p| valid_prefix(*p)),
                    "invalid observed prefix"
                );
                normalize_set(speed_mbps);
                normalize_set(prefixes);
                normalize_set(roles);
                normalize_set(bays);
                normalize_set(operational_states);
                normalize_set(interface_count);
            }
            Data::Finding { stage, .. } => {
                ensure!(
                    s.pin.dataset == Dataset::FindingsV1 && valid_label(stage),
                    "invalid finding evidence"
                );
            }
        }
    }
    Ok(keys)
}

pub(super) fn normalize(input: &Input) -> Result<(Question, Snapshot)> {
    authorize(input)?;
    check_shape(&input.question)?;
    let s = &input.snapshot;
    ensure!(
        s.entities.len() <= MAX_ROWS
            && s.rows.len() <= MAX_ROWS
            && s.coverage.expected_ids.len() <= MAX_ROWS,
        "population exceeds budget"
    );
    let mut snapshot = s.clone();
    // A restricted view's revision must also be independent of hidden counts.
    if !input.grant.disclose_hidden_count {
        snapshot.coverage.hidden_subjects = 0;
    }
    let subjects = check_snapshot(&mut snapshot)?;
    let mut q = input.question.clone();
    FilterCheck {
        dataset: q.pin.dataset,
        join: q.join,
        subjects: &subjects,
        remaining: 64,
    }
    .normalize(&mut q.filter, 1)?;
    Ok((q, snapshot))
}
