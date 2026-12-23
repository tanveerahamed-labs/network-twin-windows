use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "owner-only",
    "serial-only",
    "owner-and-serial",
    "stale-revision",
    "stale-value",
    "late-evidence",
    "wrong-scope",
    "expired-review",
    "unreviewed",
    "invalid-extension",
    "undeclared-extension",
    "near-model",
    "wrong-release",
    "expired-notice",
    "future-publication",
    "late-publication",
    "ambiguous-notices",
    "support-ended",
    "superseded-notice",
];

const VALID: Window = Window {
    from: 1,
    until: 100,
};

fn add_field(
    input: &mut Input,
    field: Field,
    definition: Option<Definition>,
    streams: Vec<(Layer, &str, Value)>,
) {
    let mut sources = Vec::new();
    for (layer, issuer, value) in streams {
        sources.push(Source {
            issuer: issuer.into(),
            layer,
            head: 1,
            valid: VALID,
        });
        input.rows.push(Row {
            id: format!("{}-{issuer}-1", field.key()),
            scope: input.asset.clone(),
            field: field.clone(),
            layer,
            issuer: issuer.into(),
            revision: 1,
            previous: None,
            issued: 10,
            received: 12,
            effective: VALID,
            value,
        });
    }
    input.policies.push(Policy {
        dependents: vec![format!("{}-review", field.key())],
        field,
        definition,
        sources,
        reviewer: Grant {
            scope: input.asset.clone(),
            reviewer: "steward".into(),
            revision: 3,
            valid: VALID,
        },
    });
}

fn approved(input: &mut Input, field: Field) -> Result<()> {
    let id = format!("correct-{}", field.key());
    let source = |layer| {
        input
            .rows
            .iter()
            .find(|r| r.field == field && r.layer == layer)
            .ok_or_else(|| anyhow::anyhow!("missing synthetic field source"))
    };
    let old = source(Layer::Intended)?;
    let verified = source(Layer::ManuallyVerified)?;
    input.proposals.push(Proposal {
        id: id.clone(),
        scope: input.asset.clone(),
        expected: Expected {
            id: old.id.clone(),
            revision: old.revision,
            value: old.value.clone(),
        },
        proposed: verified.value.clone(),
        verified_by: verified.id.clone(),
        field,
        submitted_by: "planner".into(),
        submitted: 26,
        expires: 80,
    });
    input.reviews.push(Review {
        id: format!("review-{id}"),
        digest: review_digest(input, &id)?,
        proposal: id,
        reviewer: "steward".into(),
        grant_revision: 3,
        action: Action::Approve,
        decided: 30,
        received: 31,
        expires: 70,
    });
    Ok(())
}

fn base(serial_conflict: bool) -> Input {
    use Layer::{Detected, Inferred, Installed, Intended, ManuallyVerified, Operational};
    let asset = Scope {
        tenant: "training".into(),
        environment: "synthetic".into(),
        kind: AssetKind::Chassis,
        incarnation: "chassis-a-2".into(),
    };
    let product = Product {
        manufacturer: "Example".into(),
        product: "Access".into(),
        model: "M48".into(),
        part: "M48-B".into(),
        version: "2.1.3a".into(),
    };
    let mut input = Input {
        asset: asset.clone(),
        at: 20,
        known_by: 40,
        policies: Vec::new(),
        rows: Vec::new(),
        proposals: Vec::new(),
        reviews: Vec::new(),
        catalog: Catalog {
            scope: asset.clone(),
            publisher: "publisher".into(),
            advisory: Advisory::SoftwareSupport,
            publication_cut: 35,
            authorization: VALID,
            articles: vec![Article {
                name: "support".into(),
                head: 1,
            }],
        },
        notices: vec![Notice {
            id: "support-1".into(),
            scope: asset,
            publisher: "publisher".into(),
            article: "support".into(),
            revision: 1,
            previous: None,
            advisory: Advisory::SoftwareSupport,
            product: product.clone(),
            published: 14,
            received: 16,
            effective: VALID,
            support: Support::Supported,
        }],
    };
    let owner = Value::Owner("operations".into());
    add_field(
        &mut input,
        Field::Owner,
        None,
        vec![
            (Intended, "registry", Value::Owner("build".into())),
            (Detected, "directory", owner.clone()),
            (Inferred, "mapping", owner.clone()),
            (ManuallyVerified, "inspection", owner),
        ],
    );
    let serial = Value::Serial("SN002".into());
    add_field(
        &mut input,
        Field::Serial,
        None,
        vec![
            (
                Intended,
                "registry",
                if serial_conflict {
                    Value::Serial("SN001".into())
                } else {
                    serial.clone()
                },
            ),
            (Installed, "hardware", serial.clone()),
            (ManuallyVerified, "inspection", serial),
        ],
    );
    let iface = Value::Interface("uplink-a".into());
    add_field(
        &mut input,
        Field::Interface,
        None,
        vec![
            (Intended, "registry", iface.clone()),
            (Operational, "telemetry", iface),
        ],
    );
    add_field(
        &mut input,
        Field::Product,
        None,
        vec![
            (Intended, "registry", Value::Product(product.clone())),
            (Installed, "hardware", Value::Product(product)),
        ],
    );
    let ext = Value::Custom {
        revision: 1,
        unit: Unit::Count,
        data: Datum::Integer(2),
    };
    add_field(
        &mut input,
        Field::Custom("spares".into()),
        Some(Definition {
            revision: 1,
            domain: AssetKind::Chassis,
            unit: Unit::Count,
            visibility: Visibility::Private,
            validation: Validation::Integer { min: 0, max: 8 },
        }),
        vec![
            (Intended, "registry", ext.clone()),
            (Detected, "store", ext),
        ],
    );
    input
}

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown inventory example");
    let mut input = base(matches!(
        name,
        "owner-only" | "serial-only" | "owner-and-serial"
    ));
    if name != "serial-only" {
        approved(&mut input, Field::Owner)?;
    }
    if matches!(name, "serial-only" | "owner-and-serial") {
        approved(&mut input, Field::Serial)?;
    }
    match name {
        "stale-revision" | "late-evidence" => {
            let issuer = if name == "stale-revision" {
                "registry"
            } else {
                "directory"
            };
            let mut row = input
                .rows
                .iter()
                .find(|r| r.field == Field::Owner && r.issuer == issuer)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing owner stream"))?;
            row.previous = Some(row.id);
            row.id = format!("owner-{issuer}-2");
            row.revision = 2;
            row.issued = 18;
            row.received = 34;
            if issuer == "directory" {
                row.value = Value::Owner("dispatch".into());
            }
            input.rows.push(row);
            for policy in input
                .policies
                .iter_mut()
                .filter(|p| p.field == Field::Owner)
            {
                for source in policy.sources.iter_mut().filter(|s| s.issuer == issuer) {
                    source.head = 2;
                }
            }
        }
        "stale-value" => input.proposals[0].expected.value = Value::Owner("sales".into()),
        "wrong-scope" => input.proposals[0].scope.incarnation = "chassis-a-1".into(),
        "expired-review" => input.reviews[0].expires = input.known_by,
        "unreviewed" => input.reviews.clear(),
        "invalid-extension" => {
            for row in &mut input.rows {
                if let Value::Custom { data, .. } = &mut row.value {
                    *data = Datum::Integer(9);
                }
            }
        }
        "undeclared-extension" => input
            .policies
            .retain(|p| !matches!(p.field, Field::Custom(_))),
        "near-model" => input.notices[0].product.model.push('X'),
        "wrong-release" => input.notices[0].product.version = "2.1.3".into(),
        "expired-notice" => input.notices[0].effective.until = input.at,
        "future-publication" => {
            input.notices[0].published = 36;
            input.notices[0].received = 37;
        }
        "late-publication" => input.notices[0].received = 41,
        "ambiguous-notices" => {
            input.catalog.articles.push(Article {
                name: "alternate".into(),
                head: 1,
            });
            input.notices.push(Notice {
                id: "alternate-1".into(),
                article: "alternate".into(),
                support: Support::SupportEnded,
                ..input.notices[0].clone()
            });
        }
        "support-ended" => input.notices[0].support = Support::SupportEnded,
        "superseded-notice" => {
            input.catalog.articles[0].head = 2;
            let mut next = Notice {
                id: "support-2".into(),
                revision: 2,
                previous: Some("support-1".into()),
                published: 19,
                received: 33,
                ..input.notices[0].clone()
            };
            next.product.part.push('X');
            input.notices.push(next);
        }
        _ => {}
    }
    Ok(input)
}
