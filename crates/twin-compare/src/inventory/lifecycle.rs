use super::*;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Advisory {
    HardwareSupport,
    SoftwareSupport,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Article {
    pub name: String,
    pub head: u32,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub scope: Scope,
    pub publisher: String,
    pub advisory: Advisory,
    pub publication_cut: u64,
    pub authorization: Window,
    pub articles: Vec<Article>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Supported,
    SupportEnded,
    Withdrawn,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    pub id: String,
    pub scope: Scope,
    pub publisher: String,
    pub article: String,
    pub revision: u32,
    pub previous: Option<String>,
    pub advisory: Advisory,
    pub product: Product,
    pub published: u64,
    pub received: u64,
    pub effective: Window,
    pub support: Support,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeState {
    WrongAuthority,
    AfterPublicationCut,
    ReceivedLate,
    Unlisted,
    BrokenHistory,
    Superseded,
    WrongAdvisory,
    WrongProduct,
    OutsideInterval,
    Withdrawn,
    Applicable,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleProof {
    pub catalog: Catalog,
    pub installed: Option<Product>,
    pub installed_evidence: Vec<String>,
    pub history: Vec<(Notice, NoticeState)>,
    pub incomplete_articles: Vec<String>,
    pub decision: Verdict,
}

/// A proposed inventory correction cannot establish what is installed.
fn installed(fields: &[FieldProof]) -> (Option<Product>, Vec<String>) {
    let Some(field) = fields.iter().find(|f| f.field == Field::Product) else {
        return (None, Vec::new());
    };
    let required = field
        .policy
        .iter()
        .flat_map(|p| &p.sources)
        .filter(|s| s.layer == Layer::Installed)
        .count();
    let rows: Vec<_> = field
        .history
        .iter()
        .filter_map(|(row, state)| {
            if let Value::Product(product) = &row.value
                && *state == RowState::Current
                && row.layer == Layer::Installed
            {
                Some((&row.id, product))
            } else {
                None
            }
        })
        .collect();
    let product = rows
        .first()
        .filter(|(_, product)| rows.len() == required && rows.iter().all(|(_, v)| v == product))
        .map(|(_, v)| (*v).clone());
    (
        product,
        rows.into_iter().map(|(id, _)| id.clone()).collect(),
    )
}

pub(super) fn assess(
    input: &Input,
    fields: &[FieldProof],
    findings: &mut Vec<Finding>,
) -> LifecycleProof {
    let (installed, installed_evidence) = installed(fields);
    let mut catalog = input.catalog.clone();
    catalog.articles.sort_by(|a, b| a.name.cmp(&b.name));
    let mut names = BTreeSet::new();
    let authorized = catalog.scope == input.asset
        && valid_id(&catalog.publisher)
        && catalog.authorization.contains(input.known_by)
        && (input.at..=input.known_by).contains(&catalog.publication_cut)
        && catalog
            .articles
            .iter()
            .all(|a| valid_id(&a.name) && names.insert(&a.name));
    let mut journals: BTreeMap<&str, Vec<&Notice>> = BTreeMap::new();
    let mut states = BTreeMap::new();
    for n in &input.notices {
        let state = if !authorized
            || n.scope != input.asset
            || n.publisher != catalog.publisher
            || !catalog.authorization.contains(n.published)
        {
            NoticeState::WrongAuthority
        } else if n.published > catalog.publication_cut {
            NoticeState::AfterPublicationCut
        } else if n.received > input.known_by {
            NoticeState::ReceivedLate
        } else {
            journals.entry(&n.article).or_default().push(n);
            NoticeState::Unlisted
        };
        states.insert(&n.id, state);
    }
    let mut incomplete_articles = Vec::new();
    let mut applicable = Vec::new();
    if authorized {
        for article in &catalog.articles {
            let mut journal = journals.remove(article.name.as_str()).unwrap_or_default();
            journal.sort_by_key(|n| (n.revision, &n.id));
            // This journal represents replacement publications. Only the
            // declared head can apply, even if it moves the start date into
            // the future. Filtering by product or time first could resurrect
            // a withdrawn or superseded match.
            let valid = contiguous(
                article.head,
                journal.iter().map(|n| {
                    (
                        n.id.as_str(),
                        n.revision,
                        n.previous.as_deref(),
                        n.published,
                    )
                }),
            ) && journal.iter().all(|n| {
                n.published <= n.received
                    && n.product.valid()
                    && n.effective.from < n.effective.until
            });
            if !valid {
                incomplete_articles.push(article.name.clone());
            }
            for n in journal {
                let state = if !valid {
                    NoticeState::BrokenHistory
                } else if n.revision < article.head {
                    NoticeState::Superseded
                } else if n.advisory != catalog.advisory {
                    NoticeState::WrongAdvisory
                } else if Some(&n.product) != installed.as_ref() {
                    NoticeState::WrongProduct
                } else if !n.effective.contains(input.at) {
                    NoticeState::OutsideInterval
                } else if n.support == Support::Withdrawn {
                    NoticeState::Withdrawn
                } else {
                    applicable.push(n);
                    NoticeState::Applicable
                };
                states.insert(&n.id, state);
            }
        }
    }
    let (decision, reason) = if !authorized {
        (
            Verdict::Hold,
            "Notice authority, scope or publication cut is invalid",
        )
    } else if installed.is_none() {
        (
            Verdict::Hold,
            "Installed product identity is missing or ambiguous",
        )
    } else if !applicable.is_empty()
        && applicable
            .iter()
            .all(|n| n.support == Support::SupportEnded)
    {
        (
            Verdict::Block,
            "An exact, effective notice confirms that support ended",
        )
    } else if applicable
        .iter()
        .any(|n| n.support == Support::SupportEnded)
    {
        (
            Verdict::Hold,
            "Current notices disagree about support for the exact installed product",
        )
    } else if applicable.len() > 1 {
        (
            Verdict::Hold,
            "Multiple current notices match the exact installed product",
        )
    } else if !incomplete_articles.is_empty() {
        (
            Verdict::Hold,
            "A required publication history is incomplete or ambiguous",
        )
    } else if applicable.is_empty() {
        (
            Verdict::Hold,
            "No effective notice matches the exact installed product and release",
        )
    } else {
        (
            Verdict::Clear,
            "One current notice confirms support for the exact installed product and release",
        )
    };
    let mut history: Vec<_> = input
        .notices
        .iter()
        .map(|n| (n.clone(), states[&n.id]))
        .collect();
    history.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    let mut witnesses = installed_evidence.clone();
    witnesses.extend(
        history
            .iter()
            .filter(|(_, s)| {
                !matches!(
                    s,
                    NoticeState::WrongAuthority
                        | NoticeState::AfterPublicationCut
                        | NoticeState::ReceivedLate
                        | NoticeState::Unlisted
                )
            })
            .map(|(n, _)| n.id.clone()),
    );
    findings.push(Finding::new(
        "inventory.lifecycle",
        &input.asset.incarnation,
        "lifecycle",
        decision,
        reason,
        witnesses,
        match decision {
            Verdict::Clear => "Keep the dated notice with this installed identity",
            Verdict::Block => "Resolve the known support gap before relying on this product",
            Verdict::Hold => {
                "Obtain the exact installed identity and current authorized notice history"
            }
        },
    ));
    LifecycleProof {
        catalog,
        installed,
        installed_evidence,
        history,
        incomplete_articles,
        decision,
    }
}
