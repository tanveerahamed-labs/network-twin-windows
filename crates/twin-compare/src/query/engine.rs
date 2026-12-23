use super::predicate::Context;
use super::*;

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Key<'a> {
    Record(&'a str),
    Incarnation(&'a Incarnation),
}

fn key(row: &Record, unit: Unit) -> Key<'_> {
    match unit {
        Unit::Record => Key::Record(&row.id),
        Unit::Incarnation => Key::Incarnation(&row.subject),
    }
}

impl Totals {
    fn count(&mut self, truth: Truth) {
        match truth {
            Truth::True => self.confirmed += 1,
            Truth::False => self.excluded += 1,
            Truth::Unknown => self.unknown += 1,
            Truth::Conflict => self.conflict += 1,
        }
    }
}

struct Scan {
    classifications: Vec<Classification>,
    totals: Totals,
    groups: Vec<Group>,
    matches: Vec<ResultRow>,
}

fn issue(field: Field, cell: &Cell) -> Option<(Field, UnresolvedReason)> {
    cell.resolved().err().map(|reason| (field, reason))
}

/// An unprojected conflict belongs to a single conflict bucket. Its
/// underlying values must neither be emitted nor act as a hidden tie-break.
fn limit_detail(q: &Question, field: Field, cell: &mut Cell) {
    if let Cell::Conflict(values) = cell
        && !q.columns.contains(&field)
    {
        values.clear();
    }
}

fn scan(q: &Question, snapshot: &Snapshot) -> Result<Scan> {
    let entities = snapshot.entities.iter().map(|e| (&e.key, e)).collect();
    let mut units = BTreeMap::new();
    let mut classifications = Vec::new();
    let mut ordered = Vec::new();
    let state_witness =
        q.explanation == Explanation::Witness && q.columns.contains(&Field::OperationalState);
    for row in &snapshot.rows {
        let ctx = Context {
            row,
            entities: &entities,
        };
        let (truth, predicate_causes) = ctx.predicate(&q.filter);
        let mut group = ctx.project(&q.group_by);
        // Incarnation consistency and group totals must use the same key.
        for (field, cell) in q.group_by.iter().zip(&mut group) {
            limit_detail(q, *field, cell);
        }
        let mut unresolved_reasons: BTreeMap<_, _> = q
            .group_by
            .iter()
            .zip(&group)
            .filter_map(|(field, cell)| issue(*field, cell))
            .collect();
        let presentation_fields = unresolved_reasons.keys().copied().collect();
        unresolved_reasons.extend(
            predicate_causes
                .iter()
                .filter_map(|cause| cause.field.map(|field| (field, cause.reason))),
        );
        let operational_evidence = match &row.data {
            Data::Inventory {
                operational_states, ..
            } if state_witness => Some(StateEvidence {
                effective: row.effective,
                known_at: row.known_at,
                readings: operational_states.clone(),
            }),
            _ => None,
        };
        let (prior, aggregate) = units
            .entry(key(row, q.unit))
            .or_insert_with(|| (group.clone(), Truth::False));
        ensure!(
            *prior == group,
            "counted incarnation straddles groups; choose record units or invariant fields"
        );
        *aggregate = aggregate.either(truth);
        classifications.push(Classification {
            id: row.id.clone(),
            subject: row.subject.clone(),
            truth,
            unit_truth: truth,
            unresolved_fields: unresolved_reasons.keys().copied().collect(),
            unresolved_reasons,
            predicate_causes,
            presentation_fields,
            operational_evidence,
        });
    }

    for (row, classification) in snapshot.rows.iter().zip(&mut classifications) {
        classification.unit_truth = units[&key(row, q.unit)].1;
        if classification.truth == Truth::True {
            let ctx = Context {
                row,
                entities: &entities,
            };
            let cells = ctx.project(&q.columns);
            let mut order_cell = ctx.read(q.order.field);
            limit_detail(q, q.order.field, &mut order_cell);
            classification.unresolved_reasons.extend(
                q.columns
                    .iter()
                    .zip(&cells)
                    .chain([(&q.order.field, &order_cell)])
                    .filter_map(|(field, cell)| issue(*field, cell)),
            );
            classification.unresolved_fields =
                classification.unresolved_reasons.keys().copied().collect();
            // A true predicate has no unresolved contributing terms.
            debug_assert!(classification.predicate_causes.is_empty());
            classification
                .presentation_fields
                .clone_from(&classification.unresolved_fields);
            let result = ResultRow {
                id: row.id.clone(),
                subject: row.subject.clone(),
                cells,
                witness: (q.explanation == Explanation::Witness).then(|| classification.clone()),
            };
            ordered.push((order_cell, result));
        }
    }

    ordered.sort_unstable_by(|(a, ar), (b, br)| {
        let requested = if q.order.descending {
            b.cmp(a)
        } else {
            a.cmp(b)
        };
        requested
            .then_with(|| ar.subject.cmp(&br.subject))
            .then_with(|| ar.id.cmp(&br.id))
    });
    let mut totals = Totals::default();
    let mut groups = BTreeMap::<_, Totals>::new();
    for (group, truth) in units.into_values() {
        totals.count(truth);
        if !q.group_by.is_empty() {
            groups.entry(group).or_default().count(truth);
        }
    }
    Ok(Scan {
        classifications,
        totals,
        groups: groups
            .into_iter()
            .map(|(key, totals)| Group { key, totals })
            .collect(),
        matches: ordered.into_iter().map(|(_, row)| row).collect(),
    })
}

struct Reconciliation {
    population: Population,
    gaps: Vec<Gap>,
    missing_ids: Vec<String>,
    unexpected_ids: Vec<String>,
}

fn coverage(s: &Snapshot, hidden: Option<usize>) -> Reconciliation {
    let c = &s.coverage;
    let mut gaps = Vec::new();
    if c.first_revision != c.last_revision {
        gaps.push(Gap::MovingPageBoundary);
    }
    if !c.controller_scope_complete {
        gaps.push(Gap::MissingControllerScope);
    }
    let actual: BTreeSet<_> = s.rows.iter().map(|r| &r.id).collect();
    let expected: BTreeSet<_> = c.expected_ids.iter().collect();
    let missing_ids: Vec<_> = expected.difference(&actual).copied().cloned().collect();
    let unexpected_ids: Vec<_> = actual.difference(&expected).copied().cloned().collect();
    if !missing_ids.is_empty() {
        gaps.push(Gap::MissingRecords);
    }
    if !unexpected_ids.is_empty() {
        gaps.push(Gap::UnexpectedRecords);
    }
    let population = if !gaps.is_empty() {
        Population::Partial
    } else {
        match (hidden, s.rows.is_empty()) {
            (None, _) => Population::Restricted,
            (Some(0), true) => Population::Empty,
            (Some(0), false) => Population::Admitted,
            (Some(_), true) => Population::Invisible,
            (Some(_), false) => Population::Restricted,
        }
    };
    Reconciliation {
        population,
        gaps,
        missing_ids,
        unexpected_ids,
    }
}

struct Execution {
    report: Report,
    rows: Vec<ResultRow>,
}

fn execute(input: &Input) -> Result<Execution> {
    let (q, snapshot) = validate::normalize(input)?;
    let Scan {
        classifications,
        totals,
        groups,
        mut matches,
    } = scan(&q, &snapshot)?;
    let hidden_subjects = input
        .grant
        .disclose_hidden_count
        .then_some(snapshot.coverage.hidden_subjects);
    let Reconciliation {
        population,
        gaps,
        missing_ids,
        unexpected_ids,
    } = coverage(&snapshot, hidden_subjects);
    let question_id = fingerprint(&q)?;
    let result_ids: Vec<_> = matches.iter().map(|row| row.id.clone()).collect();
    let result_revision = fingerprint(&(
        "query.result.v1",
        &question_id,
        &input.grant,
        &snapshot,
        &classifications,
        &totals,
        &groups,
        &result_ids,
    ))?;

    // Enforce both limits on the ordered prefix of the entire projection.
    // A new page must never reset either budget.
    let mut available = 0;
    let mut bytes = 2; // array delimiters
    for row in matches.iter().take(q.row_limit) {
        bytes += serde_json::to_vec(row)?.len() + usize::from(available > 0);
        if bytes > q.output_budget {
            break;
        }
        available += 1;
    }
    let truncated = available != matches.len() || q.output_budget < 2;
    matches.truncate(available);

    let unsettled = classifications.iter().any(|c| {
        matches!(c.truth, Truth::Unknown | Truth::Conflict) || !c.unresolved_fields.is_empty()
    });
    let (decision, reason, next) = if !gaps.is_empty() {
        (
            Verdict::Hold,
            "The visible source population is incomplete.",
            "Reconcile the expected records and obtain a stable, scoped snapshot.",
        )
    } else if hidden_subjects != Some(0) {
        (
            Verdict::Hold,
            "The authorized view cannot establish full-population coverage.",
            "Use a view with sufficient coverage for this question.",
        )
    } else if unsettled {
        (
            Verdict::Hold,
            "One or more observations have unknown or conflicting evidence.",
            "Resolve the affected observation fields and repeat the pinned question.",
        )
    } else if truncated {
        (
            Verdict::Hold,
            "The projected rows exceed the requested limit.",
            "Increase the row or byte budget and restart.",
        )
    } else if population == Population::Empty {
        (
            Verdict::Clear,
            "The pinned visible population is verified empty.",
            "Keep the empty population distinct from a passed requirement.",
        )
    } else {
        (
            Verdict::Clear,
            "The pinned population was classified completely.",
            "Inspect matches and exclusions for the declared unit.",
        )
    };
    let findings = vec![Finding::new(
        format!("query.{}", &result_revision[..32]),
        &q.pin.scope,
        "query",
        decision,
        reason,
        vec![question_id.clone(), result_revision.clone()],
        next,
    )];
    let proof = Proof {
        normalized: q,
        question_id,
        result_revision,
        population,
        gaps,
        missing_ids,
        unexpected_ids,
        hidden_subjects,
        classifications,
        truncated,
    };
    Ok(Execution {
        report: Report {
            decision,
            findings,
            result_ids,
            totals,
            groups,
            proof,
            exportable: decision == Verdict::Clear && input.grant.allow_export,
        },
        rows: matches,
    })
}

/// The decision describes query completeness. It never overwrites or promotes
/// a verdict stored in a source finding.
pub fn evaluate(input: &Input) -> Result<Report> {
    Ok(execute(input)?.report)
}

fn cursor_for(run: &Execution, offset: usize, issued_at: u64, expires_at: u64) -> Result<Cursor> {
    let revision = &run.report.proof.result_revision;
    let anchor = &run.rows[offset - 1];
    let boundary = fingerprint(&(
        "query.cursor.v1",
        revision,
        offset,
        issued_at,
        expires_at,
        anchor,
    ))?;
    Ok(Cursor {
        boundary,
        offset,
        issued_at,
        expires_at,
    })
}

/// Preview confirmed observations only. Decision, population, gaps, totals
/// and revision describe the whole query on every page. A partial or later
/// page never grants complete-export permission.
pub fn preview(input: &Input, cursor: Option<&Cursor>) -> Result<Page> {
    let run = execute(input)?;
    let size = input.question.page_size;
    let expiry = input.grant.expires_at.min(input.question.expires_at);
    let offset = if let Some(cursor) = cursor {
        let i = cursor.offset;
        ensure!(
            i > 0
                && i < run.rows.len()
                && i % size == 0
                && cursor.issued_at <= input.now
                && input.now < cursor.expires_at
                && *cursor == cursor_for(&run, i, cursor.issued_at, expiry)?,
            "stale or invalid cursor; restart"
        );
        i
    } else {
        0
    };
    let end = (offset + size).min(run.rows.len());
    let next = if end < run.rows.len() {
        Some(cursor_for(&run, end, input.now, expiry)?)
    } else {
        None
    };
    Ok(Page {
        result_revision: run.report.proof.result_revision,
        decision: run.report.decision,
        population: run.report.proof.population,
        gaps: run.report.proof.gaps,
        rows: run.rows[offset..end].to_vec(),
        exportable: run.report.exportable && offset == 0 && next.is_none(),
        next,
        totals: run.report.totals,
        truncated: run.report.proof.truncated,
    })
}
