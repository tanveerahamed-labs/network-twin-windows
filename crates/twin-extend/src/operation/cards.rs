//! Public synthetic exercise data. The installation is independent of reader
//! examples, the supplied grant, and every value calculated from the payload.
use super::Input;
use crate::{Decision, digest, reader};
use std::fmt::Display;

struct Profile {
    vendor: &'static str,
    family: &'static str,
    release: &'static str,
    method: &'static str,
    interpretation: &'static str,
    operation: &'static str,
}

const RIBBON: Profile = Profile {
    vendor: "Lumen",
    family: "Ribbon",
    release: "3.2",
    method: "text-file",
    interpretation: "r1",
    operation: "lane-list",
};
const PRISM: Profile = Profile {
    vendor: "Umber",
    family: "Prism",
    release: "5.0",
    method: "jsonl-file",
    interpretation: "p1",
    operation: "lane-cards",
};

struct Object {
    profile: Profile,
    length: u32,
    sha256: &'static str,
}

pub(super) struct Card {
    pub id: &'static str,
    pub target: &'static str,
    objects: [Object; 2],
}

static INSTALLED: [Card; 2] = [
    Card {
        id: "bay7-read",
        target: "bay7",
        objects: [
            Object {
                profile: RIBBON,
                length: 66,
                sha256: "12cfe4220d9161dd9871b4713e7f00a258447508e8e087fecd99ec736cd4d916",
            },
            Object {
                profile: PRISM,
                length: 205,
                sha256: "c1bffa182bd1fb8517f2e181a3939c1a0d286da5e86fef04b6b46282d8be4c92",
            },
        ],
    },
    Card {
        id: "bay8-read",
        target: "bay8",
        objects: [
            Object {
                profile: RIBBON,
                length: 66,
                sha256: "6098e325ca5d5922107b2a96d5f25c3fbafb25011795d94100a7ca104c6b96d7",
            },
            Object {
                profile: PRISM,
                length: 205,
                sha256: "b52326569515bc2d98b8d12cfc108fb445c9baeb9dfeb35c09b42544ee8d77af",
            },
        ],
    },
];

pub(super) fn lookup(id: Option<&str>) -> Option<&'static Card> {
    let id = id?;
    INSTALLED.iter().find(|c| c.id == id)
}

pub(super) struct Verdict {
    pub decision: Decision,
    pub detail: String,
    pub first: Vec<String>,
}

#[derive(Default)]
struct Checks {
    conflicts: Vec<String>,
    missing: Vec<String>,
    first: Vec<String>,
}

impl Checks {
    fn conflict(&mut self, name: &str, path: &str, actual: impl Display, expected: impl Display) {
        self.conflicts
            .push(format!("Saved {name} is {actual}. Expected {expected}."));
        self.first.push(format!("/input/{path}"));
    }

    fn expect<T: PartialEq + Display>(
        &mut self,
        name: &str,
        path: &str,
        actual: Option<T>,
        expected: T,
    ) {
        match actual {
            Some(value) if value != expected => self.conflict(name, path, value, expected),
            Some(_) => (),
            None => self.missing.push(name.to_owned()),
        }
    }

    fn claim<T: PartialEq + Display>(&mut self, name: &str, actual: Option<T>, expected: T) {
        self.expect(name, name, actual, expected);
    }

    fn compatible(&self) -> bool {
        self.conflicts.is_empty()
    }

    fn verdict(&self, rule: &str) -> Verdict {
        let mut detail = Vec::new();
        let mut decision = Decision::Clear;
        if !self.compatible() {
            decision = Decision::Block;
            detail.push(self.conflicts.join(" "));
        }
        if !self.missing.is_empty() {
            decision = decision.max(Decision::Hold);
            detail.push(format!("Missing {}.", self.missing.join(", ")));
        }
        detail.push(rule.to_owned());
        Verdict {
            decision,
            detail: detail.join(" "),
            first: self.first.clone(),
        }
    }
}

fn job(input: &Input) -> Verdict {
    let mut checks = Checks::default();
    checks.claim("environment", input.environment.as_deref(), "synthetic");
    checks.claim("tenant", input.tenant.as_deref(), "training");
    checks.claim("actor", input.actor.as_deref(), "learner");
    checks.claim("work", input.work.as_deref(), "review-7");
    checks.claim("generation", input.generation, 1);
    checks.claim("grant_id", input.grant_id.as_deref(), "grant-7");
    checks.claim("purpose", input.purpose.as_deref(), "lane-review");
    checks.verdict(
        "The synthetic batch is review-7 generation 1. The card also requires environment synthetic, tenant training, actor learner, grant grant-7 and purpose lane-review. These labels cannot identify a real attempt.",
    )
}

fn period(read: &reader::Input) -> Verdict {
    let mut checks = Checks::default();
    let grant = read.grant.as_ref();
    let tick = read.receipt.as_ref().and_then(|r| r.tick);
    checks.expect(
        "grant start",
        "read/grant/from",
        grant.and_then(|g| g.from),
        10,
    );
    checks.expect(
        "grant end",
        "read/grant/until",
        grant.and_then(|g| g.until),
        30,
    );
    for (name, path, time) in [
        ("receipt tick", "read/receipt/tick", tick),
        ("review tick", "read/review_tick", read.review_tick),
    ] {
        match time {
            Some(t) if !(10..30).contains(&t) => {
                checks.conflict(name, path, t, "a tick in [10,30)")
            }
            Some(_) => (),
            None => checks.missing.push(name.to_owned()),
        }
    }
    if let (Some(t), Some(review)) = (tick, read.review_tick)
        && t > review
    {
        checks.conflict(
            "receipt tick",
            "read/receipt/tick",
            t,
            format!("a tick no later than review tick {review}"),
        );
        checks.first.push("/input/read/review_tick".into());
    }
    checks.verdict(
        "The grant must equal [10,30). Both ticks must be inside it and the receipt cannot follow review.",
    )
}

impl Profile {
    // Only these six fields distinguish the installed dialects. The complete
    // source comparison also checks matching context, target and privileges.
    fn dialect<'a>(
        &self,
        s: &'a reader::Source,
    ) -> [(&'static str, Option<&'a str>, &'static str); 6] {
        [
            ("vendor", s.vendor.as_deref(), self.vendor),
            ("family", s.family.as_deref(), self.family),
            ("release", s.release.as_deref(), self.release),
            ("method", s.method.as_deref(), self.method),
            (
                "interpretation",
                s.interpretation.as_deref(),
                self.interpretation,
            ),
            ("operation", s.operation.as_deref(), self.operation),
        ]
    }

    fn check_source(
        &self,
        checks: &mut Checks,
        side: &str,
        source: Option<&reader::Source>,
        target: &'static str,
    ) {
        let Some(s) = source else {
            checks.missing.push(format!("{side}.source"));
            return;
        };
        for (name, actual, required) in self.dialect(s).into_iter().chain([
            ("role", s.role.as_deref(), "lane-table"),
            ("encoding", s.encoding.as_deref(), "utf8"),
            ("argument", s.argument.as_deref(), "all"),
            ("privilege", s.privilege.as_deref(), "reader"),
            ("target", s.target.as_deref(), target),
            ("observer", s.observer.as_deref(), "learner"),
            ("context", s.context.as_deref(), "north"),
            ("scope", s.scope.as_deref(), "c2"),
            ("revision", s.revision.as_deref(), "cut8"),
        ]) {
            checks.expect(
                &format!("{side}.{name}"),
                &format!("read/{side}/source/{name}"),
                actual,
                required,
            );
        }
        for (name, actual, required) in [
            ("features", s.features.as_deref(), &["lanes", "wide"][..]),
            ("deviations", s.deviations.as_deref(), &[][..]),
        ] {
            let Some(values) = actual else {
                checks.missing.push(format!("{side}.{name}"));
                continue;
            };
            if values.len() != required.len()
                || !required.iter().all(|key| values.iter().any(|v| v == *key))
            {
                checks.conflict(
                    &format!("{side}.{name}"),
                    &format!("read/{side}/source/{name}"),
                    format!("[{}]", values.join(", ")),
                    if required.is_empty() {
                        "[]".to_string()
                    } else {
                        format!("[{}] in either order", required.join(", "))
                    },
                );
            }
        }
    }

    // A known identifier on either side constrains the object even when
    // the rest of the declaration is incomplete, unsupported or conflicting.
    // No tie-breaking or fallback to all objects after a source conflict.
    fn bind_object(
        &self,
        other: &Self,
        read: &reader::Input,
        checks: &mut Checks,
    ) -> Option<Vec<String>> {
        let grant = read.grant.as_ref().and_then(|g| g.source.as_ref());
        let receipt = read.receipt.as_ref().and_then(|r| r.source.as_ref());
        let mut declared = false;
        let mut consistent = true;
        let mut bindings = Vec::new();
        for (side, source) in [("grant", grant), ("receipt", receipt)] {
            let Some(s) = source else { continue };
            for ((name, actual, required), (_, _, alternative)) in
                self.dialect(s).into_iter().zip(other.dialect(s))
            {
                if required != alternative
                    && (actual == Some(required) || actual == Some(alternative))
                {
                    declared = true;
                    if actual == Some(required) {
                        bindings.push(format!("{side}.{name}={required}"));
                    } else {
                        consistent = false;
                    }
                    checks.expect(
                        &format!("{side}.{name}"),
                        &format!("read/{side}/source/{name}"),
                        actual,
                        required,
                    );
                }
            }
        }
        if !declared {
            checks.missing.push("recognized dialect declaration".into());
        }
        // This identifies a comparison to explain, never a successful read.
        (declared && consistent).then_some(bindings)
    }

    fn source(&self, read: &reader::Input, target: &'static str) -> Checks {
        let mut checks = Checks::default();
        let grant = read.grant.as_ref().and_then(|g| g.source.as_ref());
        let receipt = read.receipt.as_ref().and_then(|r| r.source.as_ref());
        self.check_source(&mut checks, "grant", grant, target);
        self.check_source(&mut checks, "receipt", receipt, target);
        checks
    }
}

impl Object {
    fn bytes(&self, read: &reader::Input, hash: &str) -> Checks {
        let receipt = read.receipt.as_ref();
        let mut checks = Checks::default();
        checks.expect(
            "receipt length",
            "read/receipt/length",
            receipt.and_then(|r| r.length),
            self.length,
        );
        checks.expect(
            "receipt SHA-256",
            "read/receipt/sha256",
            receipt.and_then(|r| r.sha256.as_deref()),
            self.sha256,
        );
        if read.payload.is_empty() {
            checks.missing.push("payload".into());
        } else {
            checks.expect(
                "payload length",
                "read/payload",
                Some(read.payload.len()),
                self.length as usize,
            );
            checks.expect("payload SHA-256", "read/payload", Some(hash), self.sha256);
        }
        checks
    }
}

// All variants require the same fields. An incomplete compatible declaration
// can only hold. Consider every possibility before narrowing the explanation.
fn alternatives(
    possibilities: &[(&Object, Checks)],
    focus: Option<&str>,
    rule: impl Fn(&Object) -> String,
) -> Verdict {
    if let Some((object, checks)) = possibilities.iter().find(|(_, c)| c.compatible()) {
        if !checks.missing.is_empty() {
            return checks.verdict("Evidence for the installed card is incomplete.");
        }
        return checks.verdict(&rule(object));
    }
    if let Some((object, checks)) = possibilities
        .iter()
        .find(|(object, _)| Some(object.profile.family) == focus)
    {
        return checks.verdict(&rule(object));
    }
    // No unique declaration. Keep the conflicts for both possibilities,
    // grouped by profile so each expected value has an explicit context.
    let mut detail = Vec::new();
    let mut first = Vec::new();
    for (object, checks) in possibilities {
        let verdict = checks.verdict(&rule(object));
        detail.push(format!(
            "{} comparison. {}",
            object.profile.family, verdict.detail
        ));
        first.extend(verdict.first);
    }
    Verdict {
        decision: Decision::Block,
        detail: detail.join(" "),
        first,
    }
}

impl Card {
    // Render the installed assignment only after all comparisons and the
    // original reader have cleared. The batch alone is shared by four files.
    pub(super) fn assignment(&self, read: &reader::Input) -> Option<String> {
        let hash = digest(read.payload.as_bytes());
        let object = self.objects.iter().find(|o| o.sha256 == hash)?;
        let p = &object.profile;
        Some(format!(
            "Synthetic batch review-7 generation 1. Card {} covers {} for {} {} {} using {} and {}. Operation {} with argument all. Exercise grant grant-7 covers [10,30). The original file has {} bytes and SHA-256 {}.",
            self.id,
            self.target,
            p.vendor,
            p.family,
            p.release,
            p.method,
            p.interpretation,
            p.operation,
            object.length,
            object.sha256
        ))
    }

    pub(super) fn compare(&self, input: &Input) -> [Verdict; 4] {
        let read = &input.read;
        let hash = digest(read.payload.as_bytes());
        let sources = self.objects.each_ref().map(|object| {
            let checks = object.profile.source(read, self.target);
            (object, checks)
        });
        let [first, second] = &self.objects;
        let mut declared = None;
        let mut compatible_bytes = None;
        let files = [(first, second), (second, first)].map(|(object, other)| {
            let mut checks = object.bytes(read, &hash);
            if checks.compatible() {
                compatible_bytes = Some(object.profile.family);
            }
            if let Some(bindings) = object
                .profile
                .bind_object(&other.profile, read, &mut checks)
            {
                declared = Some((object.profile.family, bindings));
            }
            (object, checks)
        });
        let focus = declared.as_ref().map(|(family, _)| *family);
        let source = alternatives(&sources, focus, |o| {
            let p = &o.profile;
            format!(
                "The {} {} profile requires {} all on {} for learner in north, scope c2, revision cut8.",
                p.family, p.release, p.operation, self.target
            )
        });
        let mut object = alternatives(&files, focus, |o| {
            format!(
                "The installed {} object for {} requires {} bytes and SHA-256 {}.",
                o.profile.family, self.target, o.length, o.sha256
            )
        });
        // When the supplied byte evidence fits another profile, retain the
        // identifiers that constrain the comparison, even beside omissions.
        if let Some((family, bindings)) = declared
            && object.decision == Decision::Block
            && compatible_bytes.is_some_and(|other| other != family)
        {
            object.detail.push_str(&format!(
                " The comparison is constrained to {family} by {}.",
                bindings.join(", ")
            ));
        }
        [job(input), period(read), source, object]
    }
}
