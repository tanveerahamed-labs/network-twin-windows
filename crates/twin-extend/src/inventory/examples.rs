use super::*;

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "index-reset",
        "A new epoch reuses an index and matches the full review",
    ),
    ("missing-page", "An interrupted walk cannot withdraw a port"),
    (
        "missing-replacement",
        "A missing replacement keeps the old answer at its cut",
    ),
    (
        "old-binding",
        "An inherited dependency still names the old epoch",
    ),
    (
        "basis-change",
        "The same down state has a different explanation",
    ),
    ("age-change", "An inherited observation has a different age"),
    (
        "index-conflict",
        "One index names two ports within an epoch",
    ),
    ("closed-empty", "A witnessed empty table establishes zero"),
    (
        "filtered-empty",
        "A filtered empty table leaves coverage open",
    ),
];

fn scope(id: &str, origin: Origin, issuer: &str) -> Scope {
    Scope {
        id: id.into(),
        origin,
        issuer: issuer.into(),
        subject: "unit-a".into(),
        context: "main".into(),
        max_age: 30,
    }
}

fn row(ordinal: u16, if_index: u32, port: &str, state: State, basis: &str) -> Row {
    Row {
        ordinal,
        if_index,
        port: port.into(),
        state,
        basis: Some(basis.into()),
        depends_on: None,
    }
}

fn table(scope: &str, receipt: &str, epoch: &str, observed: u32, pages: Vec<Vec<Row>>) -> Table {
    let snapshot = format!("cut-{receipt}");
    let last = pages.len();
    Table {
        scope: scope.into(),
        receipt: receipt.into(),
        epoch: epoch.into(),
        snapshot: snapshot.clone(),
        observed,
        view: View::Full,
        reported: Some(pages.iter().map(|rows| rows.len() as u32).sum()),
        pages: pages
            .into_iter()
            .enumerate()
            .map(|(i, rows)| Page {
                number: (i + 1) as u8,
                terminal: i + 1 == last,
                snapshot: snapshot.clone(),
                rows,
            })
            .collect(),
    }
}

fn control(ordinal: u16, stale_link: bool) -> Row {
    let mut item = row(ordinal, 7, "logical-a", State::Up, "summary");
    if stale_link {
        item.depends_on = Some(Binding {
            scope: "edge".into(),
            epoch: "boot-1".into(),
            if_index: 7,
        });
    }
    item
}

fn east(ordinal: u16) -> Row {
    let mut item = row(ordinal, 11, "east", State::Up, "carrier");
    item.depends_on = Some(Binding {
        scope: "manager".into(),
        epoch: "generation-1".into(),
        if_index: 7,
    });
    item
}

pub fn example(slug: &str) -> Result<Input> {
    ensure!(
        EXAMPLES.iter().any(|(name, _)| *name == slug),
        "Unknown inventory example"
    );
    let device = scope("edge", Origin::Device, "reader-a");
    if matches!(slug, "closed-empty" | "filtered-empty") {
        let mut empty = table("edge", "empty-a", "boot-1", 99, vec![vec![]]);
        if slug == "filtered-empty" {
            empty.view = View::Filtered;
        }
        return Ok(Input {
            scopes: vec![device],
            original: Cut {
                at: 100,
                tables: vec![empty],
            },
            refresh: None,
        });
    }

    let old_link = slug == "old-binding";
    let epoch = if slug == "index-conflict" {
        "boot-1"
    } else {
        "boot-2"
    };
    let original = Cut {
        at: 100,
        tables: vec![
            table(
                "edge",
                "edge-old",
                "boot-1",
                99,
                vec![vec![row(10, 7, "west", State::Up, "carrier"), east(11)]],
            ),
            table(
                "manager",
                "manager-old",
                "generation-1",
                95,
                vec![vec![control(20, old_link)]],
            ),
        ],
    };
    let mut replacement = table(
        "edge",
        "edge-new",
        epoch,
        109,
        vec![
            vec![row(31, 7, "spare", State::Down, "admin")],
            vec![east(32)],
        ],
    );
    if slug == "missing-page" {
        replacement.pages.retain(|p| p.number == 2);
        // Even an apparently matching row count does not close this walk.
        replacement.reported = Some(1);
    }
    let replacements = if slug == "missing-replacement" {
        Vec::new()
    } else {
        vec![replacement]
    };
    // Independent declarations. A different page layout, row order, ordinal
    // or receipt never acts as the answer to the semantic comparison.
    let basis = if slug == "basis-change" {
        "carrier"
    } else {
        "admin"
    };
    let observed = if slug == "age-change" { 96 } else { 95 };
    let reference = vec![
        table(
            "manager",
            "manager-check",
            "generation-1",
            observed,
            vec![vec![control(40, old_link)]],
        ),
        table(
            "edge",
            "edge-check",
            epoch,
            109,
            vec![vec![east(51), row(52, 7, "spare", State::Down, basis)]],
        ),
    ];
    Ok(Input {
        scopes: vec![device, scope("manager", Origin::Controller, "controller-a")],
        original,
        refresh: Some(Refresh {
            at: 110,
            replace: vec!["edge".into()],
            replacements,
            reference: Some(reference),
        }),
    })
}
