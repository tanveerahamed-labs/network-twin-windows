//! Data for one closed Orders population. References describe synthetic
//! evidence. The resolver never imports or emits device instructions.
use super::*;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub tenant: String,
    pub warehouse_id: String,
    pub warehouse: Header,
    pub guest_id: String,
    pub guest: Header,
    pub listener_id: String,
    pub translated: Header,
    pub control_id: String,
    pub control: Header,
    pub interface: String,
    pub guest_rule: String,
    pub a: Branch,
    pub b: Branch,
    #[serde(default)]
    pub variants: Vec<Variant>,
    #[serde(default)]
    pub requirements: Vec<Enforcement>,
    /// Missing evidence affects the explicit subject, without deleting the
    /// rest of its policy or importing a default from the overlapping realm.
    #[serde(default)]
    pub unknown_guest_control: bool,
    #[serde(default)]
    pub unknown_shared_path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub support_choices: Vec<SupportChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_prefix: Option<Unplaced>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unplaced {
    pub hook: Hook,
    pub revision: String,
    pub rule: String,
    pub variable: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub member: String,
    pub upstream: Header,
    pub database: Header,
    #[serde(default)]
    pub response: Option<Payload>,
    #[serde(default)]
    pub transport: Option<Transport>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transport {
    pub early_data: bool,
    pub retry: Presence,
    pub alternate_path: Presence,
    pub connection: String,
    pub generation: u32,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub bytes: u16,
    pub overhead: u16,
    pub mtu: u16,
    pub fragments: Fragments,
    pub stream: String,
    pub set: String,
    pub required_fragment: String,
    pub recovery: Presence,
    pub witness: String,
}
/// Two versions of an installed position, sharing a single choice even
/// when that position changes action, match scope and effective priority.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub variable: String,
    pub hook: Hook,
    pub revision: String,
    pub original_id: String,
    pub alternative: Rule,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enforcement {
    pub subject: Subject,
    pub hook: Hook,
    pub phase: Phase,
    pub rule: String,
    pub action: Act,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Winner {
    pub hook: Hook,
    pub device: String,
    pub interface: String,
    pub revision: Option<String>,
    pub class: Class,
    pub phase: Phase,
    pub header: Header,
    pub rule: Option<String>,
    pub order: Option<u16>,
    pub chain: Option<u8>,
    pub action: Act,
    pub provisional: bool,
    pub step: usize,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Attribution {
    pub requirement: Enforcement,
    pub winner: Option<Winner>,
    pub verdict: Verdict,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Coverage {
    pub hook: Hook,
    pub device: String,
    pub interface: String,
    pub revisions: Vec<String>,
    pub tail: Option<Tail>,
    pub coverage: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PayloadFinding {
    pub profile: Payload,
    pub wire_bytes: u32,
    pub fragmented: bool,
    pub complete: Verdict,
    pub reason: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PhaseEnd {
    pub phase: Phase,
    pub terminal: String,
    pub kind: ResultKind,
    pub non_delivery: Verdict,
    pub header: Header,
}
impl Header {
    pub fn documentation(&self) -> bool {
        [self.src, self.dst]
            .iter()
            .all(|ip| matches!(ip, [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _]))
            && self.sport != 0
            && self.dport != 0
    }
}
impl Default for Card {
    fn default() -> Self {
        let inside = [192, 0, 2, 80];
        let vip = [203, 0, 113, 80];
        let client = [203, 0, 113, 11];
        let b = [198, 51, 100, 20];
        let branch = |member: &str, ip| Branch {
            member: member.into(),
            upstream: hdr(inside, 42000, ip, 8080),
            database: hdr(ip, 51000, [192, 0, 2, 10], 5432),
            response: None,
            transport: None,
        };
        Self {
            tenant: "orders".into(),
            warehouse_id: "warehouse.client".into(),
            guest_id: "guest.client".into(),
            listener_id: "Orders.front".into(),
            control_id: "independent-X".into(),
            interface: "B.db-facing".into(),
            guest_rule: "G".into(),
            warehouse: hdr(client, 41000, vip, 443),
            guest: hdr([203, 0, 113, 21], 41000, vip, 443),
            translated: hdr(client, 41000, inside, 8443),
            a: branch("A-1", [198, 51, 100, 10]),
            b: branch("B-2", b),
            control: hdr([192, 0, 2, 30], 5432, b, 51000),
            variants: vec![],
            requirements: vec![],
            unknown_guest_control: false,
            unknown_shared_path: None,
            support_choices: vec![],
            unknown_prefix: None,
        }
    }
}
impl Card {
    pub(super) fn validate(&mut self) -> Result<()> {
        for value in [
            &self.tenant,
            &self.warehouse_id,
            &self.guest_id,
            &self.listener_id,
            &self.control_id,
            &self.interface,
            &self.guest_rule,
            &self.a.member,
            &self.b.member,
        ] {
            ensure!(token(value), "invalid card identity");
        }
        ensure!(
            self.a.member != self.b.member && self.warehouse_id != self.guest_id,
            "aliased required subject"
        );
        for h in [
            self.warehouse,
            self.guest,
            self.translated,
            self.control,
            self.a.upstream,
            self.b.upstream,
            self.a.database,
            self.b.database,
        ] {
            ensure!(
                h.documentation(),
                "use documentation IPv4 addresses and explicit TCP ports"
            );
        }
        ensure!(
            self.warehouse.src != self.guest.src
                && (self.guest.dst, self.guest.dport) == (self.warehouse.dst, self.warehouse.dport),
            "distinct clients must address the same public service"
        );
        ensure!(
            (self.translated.src, self.translated.sport)
                == (self.warehouse.src, self.warehouse.sport),
            "card destination translation must preserve client identity"
        );
        ensure!(
            self.control.src != self.b.database.dst
                && self.control.dst == self.b.database.src
                && self.control.dport == self.b.database.sport
                && self.control.sport == self.b.database.dport,
            "X must be distinct and bound to B's tested return class"
        );
        for b in [&self.a, &self.b] {
            if let Some(r) = &b.response {
                ensure!(
                    r.mtu >= 60
                        && r.bytes >= 40
                        && [&r.stream, &r.set, &r.required_fragment, &r.witness]
                            .into_iter()
                            .all(|s| token(s)),
                    "invalid response profile"
                );
            }
            if let Some(t) = &b.transport {
                ensure!(
                    token(&t.connection) && t.generation > 0,
                    "invalid DB session"
                );
            }
        }
        ensure!(
            self.unknown_shared_path.as_deref().is_none_or(token),
            "invalid shared path reference"
        );
        ensure!(
            self.variants.len() <= 12 && self.requirements.len() <= 16,
            "card alternatives exceed limits"
        );
        self.variants.sort_by(|a, b| {
            (a.hook, &a.revision, &a.original_id).cmp(&(b.hook, &b.revision, &b.original_id))
        });
        let mut seen = BTreeSet::new();
        for v in &self.variants {
            ensure!(
                token(&v.variable)
                    && token(&v.revision)
                    && token(&v.original_id)
                    && seen.insert((v.hook, &v.revision, &v.original_id)),
                "ambiguous policy alternative"
            );
        }
        self.requirements.sort_by(|a, b| {
            (a.subject, a.hook, a.phase, &a.rule, a.action)
                .cmp(&(b.subject, b.hook, b.phase, &b.rule, b.action))
        });
        for r in &self.requirements {
            ensure!(
                token(&r.rule) && matches!(r.action, Act::Deny | Act::Permit),
                "invalid control obligation"
            );
        }
        ensure!(
            !self.requirements.windows(2).any(|v| v[0] == v[1]),
            "duplicate control obligation"
        );
        Ok(())
    }
}
impl Input {
    pub(super) fn coverage(&self) -> Vec<Coverage> {
        [Hook::Ingress,Hook::ReturnEgress].into_iter().map(|hook| {
            let applicable=self.applicable(hook);
            let (device,interface)=placement(hook);
            let tail=if applicable.len()==1 { Some(applicable[0].tail) } else { None };
            let coverage=match applicable.len(){
                0=>"Missing attachment or effective table. Z cannot supply W.",
                1 if hook==Hook::Ingress && self.card.unknown_guest_control=>"Guest evidence unavailable. Warehouse policy retained.",
                1 if self.card.unknown_prefix.as_ref().is_some_and(|q|q.hook==hook && applicable[0].revision==q.revision)=>"Known instruction. Precedence, earlier controls and default are unobserved.",
                1 if matches!(tail,Some(Tail::Missing))=>"Known ordered prefix. Unseen suffix can differ by class.",
                1 if matches!(tail,Some(Tail::OneAction))=>"Known ordered prefix. One unknown shared action.",
                1=>"Complete ordered table at this attachment.",
                _=>"Conflicting effective revisions.",
            };
            Coverage{ hook, device:device.into(),interface:interface.into(), revisions:applicable.iter().map(|p| p.revision.clone()).collect(),tail,coverage:coverage.into() }
        }).collect()
    }
    /// Resolve all the attributes of one instruction together, once per
    /// world. A replacement is positional evidence, never a second rule.
    pub(super) fn resolve(&self, choices: &Choice) -> Result<Self> {
        let mut result = self.clone();
        let mut installed: Vec<_> = vec![];
        for v in &self.card.variants {
            let key = format!("instruction/{}", v.variable);
            let Some(active) = choices.get(&key) else {
                continue;
            };
            let Some(p) = self
                .applicable(v.hook)
                .into_iter()
                .find(|p| p.revision == v.revision)
            else {
                continue;
            };
            let i = self
                .policies
                .iter()
                .position(|a| std::ptr::eq(a, p))
                .context("unavailable attachment")?;
            let j = p
                .rules
                .iter()
                .position(|r| r.id == v.original_id)
                .context("unbound instruction")?;
            if *active {
                installed.push((i, j, v.alternative.clone()));
            }
        }
        for (i, j, rule) in installed {
            result.policies[i].rules[j] = rule;
        }
        result.card.variants.clear();
        // A candidate order cannot silently erase another instruction.
        let mut resolved = result.canonical()?;
        for conditional in self.card.assign(choices) {
            conditional.apply(&mut resolved.support);
        }
        Ok(resolved)
    }
}
impl Branch {
    pub(super) fn transport(&self, label: &str, s: &Support) -> Transport {
        self.transport.clone().unwrap_or_else(|| Transport {
            early_data: s.early_data,
            retry: Presence::Absent,
            alternate_path: Presence::Absent,
            connection: format!("db-{label}-fresh"),
            generation: 1,
        })
    }
    pub(super) fn payload(&self, label: &str, s: &Support) -> PayloadFinding {
        let profile = self.response.clone().unwrap_or_else(|| Payload {
            bytes: s.response_bytes,
            overhead: 0,
            mtu: s.effective_mtu,
            fragments: s.fragments,
            stream: format!("db-{label}-response"),
            set: format!("{label}-fragments"),
            required_fragment: format!("{label}-required"),
            recovery: Presence::Absent,
            witness: "path.mtu".into(),
        });
        let wire_bytes = u32::from(profile.bytes) + u32::from(profile.overhead);
        let fragmented = wire_bytes > u32::from(profile.mtu);
        let (complete, reason) = match (fragmented, profile.fragments, profile.recovery) {
            (false, _, _) => (Verdict::Clear, "Complete datagram fits the effective MTU"),
            (true, Fragments::Unsupported, _) => (
                Verdict::Hold,
                "Missing fragment fate or reassembly semantics",
            ),
            (true, Fragments::Loss, Presence::Absent) => (
                Verdict::Block,
                "Required fragment lost and no alternate recovery",
            ),
            (true, Fragments::Loss, Presence::Known) => (
                Verdict::Clear,
                "Lost fragment recovered and reassembly witnessed",
            ),
            (true, Fragments::Loss, _) => (
                Verdict::Hold,
                "Required fragment lost. Recovery evidence is incomplete or conflicting",
            ),
            (true, Fragments::Reassembled, _) => (Verdict::Clear, "All required parts reassembled"),
        };
        PayloadFinding {
            profile,
            wire_bytes,
            fragmented,
            complete,
            reason: reason.into(),
        }
    }
}
impl Trace {
    pub(super) fn attribute(mut self, facts: &Input) -> Self {
        self.packet = self.result;
        if self.subject == Subject::Guest {
            let winner = self.winners.last().cloned();
            self.packet = match &winner {
                Some(w) if w.action == Act::Deny => Verdict::Clear,
                Some(_) => Verdict::Block,
                None => Verdict::Hold,
            };
            let requirement = Enforcement {
                subject: Subject::Guest,
                hook: Hook::Ingress,
                phase: Phase::Syn,
                rule: facts.card.guest_rule.clone(),
                action: Act::Deny,
            };
            self.attribution.push(Attribution {
                requirement,
                winner,
                verdict: self.result,
            });
        }
        for r in facts
            .card
            .requirements
            .iter()
            .filter(|r| r.subject == self.subject)
        {
            let winner = self
                .winners
                .iter()
                .find(|w| w.hook == r.hook && w.phase == r.phase)
                .cloned();
            let verdict = match &winner {
                Some(w) if w.action != r.action => Verdict::Block,
                Some(w) if w.provisional => Verdict::Hold,
                Some(w) if w.rule.as_ref() == Some(&r.rule) && w.action == r.action => {
                    Verdict::Clear
                }
                Some(_) => Verdict::Block,
                None if matches!(self.kind, ResultKind::Conflict | ResultKind::Open) => {
                    Verdict::Hold
                }
                None if self
                    .control_phases
                    .iter()
                    .any(|p| p.phase == r.phase && p.non_delivery == Verdict::Hold) =>
                {
                    Verdict::Hold
                }
                None => Verdict::Block,
            };
            self.attribution.push(Attribution {
                requirement: r.clone(),
                winner,
                verdict,
            });
            self.result = Verdict::all([self.result, verdict]);
        }
        if self.packet != self.result {
            self.reason.push_str(" Packet outcome and named-control attribution differ. See the separate control proof.");
        }
        self
    }
}
impl Path<'_> {
    pub(super) fn win(
        &mut self,
        hook: Hook,
        class: Class,
        policy: Option<&Policy>,
        rule: Option<&Rule>,
        action: Act,
        provisional: bool,
    ) {
        let (device, interface) = placement(hook);
        self.trace.winners.push(Winner {
            hook,
            device: device.into(),
            interface: interface.into(),
            revision: policy.map(|p| p.revision.clone()),
            class,
            phase: self.phase,
            header: self.current,
            rule: rule.map(|r| r.id.clone()),
            order: rule.map(|r| r.order),
            chain: rule.map(|r| r.chain),
            action,
            provisional,
            step: self.trace.steps.len().saturating_sub(1),
        });
    }
}
