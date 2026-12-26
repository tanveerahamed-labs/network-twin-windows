use super::{
    Action, BTreeMap, BTreeSet, Case, History, LocalContext, Outcome, Policy, Reason, Receipt,
    Result, Terminal, Version, ensure,
};

impl Case {
    const ALL: [Self; 5] = [
        Self::Primary,
        Self::Held,
        Self::Source,
        Self::Derived,
        Self::Independent,
    ];

    // Exhaustive direct acquisition manifests for the fixed tutorial tenant.
    // SourceV2 shares an object family with SourceV1, never its dependency.
    fn direct(self) -> &'static [Version] {
        match self {
            Self::Primary => &[Version::SharedV1, Version::PrivateV1],
            Self::Held => &[Version::SharedV1],
            Self::Source => &[Version::SourceV1],
            Self::Derived => &[Version::DerivedV1],
            Self::Independent => &[Version::SourceV2],
        }
    }

    fn parents(self) -> &'static [Self] {
        match self {
            Self::Derived => &[Self::Source],
            Self::Primary | Self::Held | Self::Source | Self::Independent => &[],
        }
    }

    fn closure(self) -> Dependencies {
        let mut dependencies = Dependencies::default();
        dependencies.visit(self);
        dependencies
    }
}

#[derive(Default)]
struct Dependencies {
    roots: BTreeSet<Case>,
    versions: BTreeSet<Version>,
}

impl Dependencies {
    fn visit(&mut self, root: Case) {
        if self.roots.insert(root) {
            self.versions.extend(root.direct());
            for parent in root.parents() {
                self.visit(*parent);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Pin {
    root: Case,
    start: LocalContext,
    end: Option<(End, u64)>,
}

#[derive(Clone, Copy)]
enum End {
    Released,
    Exported,
    Interrupted,
}

#[derive(Default)]
struct Catalog {
    deleted: BTreeMap<Case, u64>,
    retired: BTreeMap<Version, u64>,
    reclaimed: BTreeSet<Version>,
    pins: BTreeMap<u16, Pin>,
    missing: BTreeSet<Version>,
    unproved: BTreeSet<Case>,
}

impl Catalog {
    // Rebuilding starts from the immutable pre-erasure catalog. Apply every
    // terminal record before assessing the required object set on a read.
    // An earlier Restore is a local import, never an authority rollback.
    fn record(&mut self, receipt: &Receipt) {
        let at = receipt.context.position;
        match receipt.operation {
            Action::Delete { case } => {
                self.deleted.insert(case, at);
            }
            Action::Pin { case, pin } => {
                self.pins.insert(
                    pin,
                    Pin {
                        root: case,
                        start: receipt.context,
                        end: None,
                    },
                );
            }
            Action::Export { pin, .. } | Action::Unpin { pin, .. } => {
                let end = if matches!(receipt.operation, Action::Export { .. }) {
                    End::Exported
                } else {
                    End::Released
                };
                if let Some(reader) = self.pins.get_mut(&pin) {
                    reader.end = Some((end, at));
                }
            }
            Action::Retire { version } => {
                self.retired.insert(version, at);
            }
            Action::Reclaim { version } => {
                self.reclaimed.insert(version);
            }
            Action::Lose { version } => {
                self.missing.insert(version);
            }
            Action::LoseManifest { case } => {
                self.unproved.insert(case);
            }
            Action::Reconcile { .. } => {
                for reader in self.pins.values_mut() {
                    reader.end.get_or_insert((End::Interrupted, at));
                }
            }
            Action::Restore { .. } | Action::Inspect { .. } | Action::Retrieve { .. } => {}
        }
    }

    fn inspect(&self, case: Case) -> Outcome {
        let deps = case.closure();
        if deps.roots.contains(&Case::Held) {
            return Outcome::Held;
        }
        if deps
            .roots
            .iter()
            .any(|root| self.deleted.contains_key(root))
        {
            return Outcome::Suppressed;
        }
        if !deps.roots.is_disjoint(&self.unproved) {
            return Outcome::InventoryGap;
        }
        if deps.versions.iter().any(|v| self.retired.contains_key(v)) {
            return Outcome::Retired;
        }
        if !deps.versions.is_disjoint(&self.missing) || !deps.versions.is_disjoint(&self.reclaimed)
        {
            return Outcome::Quarantined;
        }
        Outcome::Available
    }

    fn pin(&self, case: Case, pin: u16, context: LocalContext) -> Outcome {
        let eligibility = self.inspect(case);
        if eligibility != Outcome::Available {
            return eligibility;
        }
        match self.pins.get(&pin) {
            None => Outcome::Pinned,
            Some(reader) if reader.root != case => Outcome::Conflict,
            Some(reader) if reader.end.is_some() || !reader.current(context) => Outcome::Restart,
            Some(_) => Outcome::AlreadyRecorded,
        }
    }

    fn export(&self, case: Case, pin: u16, context: LocalContext) -> Outcome {
        let eligibility = self.inspect(case);
        if eligibility != Outcome::Available {
            return eligibility;
        }
        let Some(reader) = self.pins.get(&pin) else {
            return Outcome::UnknownPin;
        };
        if reader.root != case {
            return Outcome::Conflict;
        }
        match reader.end {
            Some((End::Exported, at)) if at <= context.covered => Outcome::PriorExport,
            Some((End::Exported, _)) => Outcome::NeedCoverage,
            Some(_) => Outcome::Restart,
            None if !reader.current(context) => Outcome::Restart,
            None if reader.start.position > context.covered => Outcome::NeedCoverage,
            None => Outcome::Exported,
        }
    }

    fn release(&self, case: Case, pin: u16) -> Outcome {
        // Allow cleanup after suppression. Releasing can never disclose bytes.
        match self.pins.get(&pin) {
            None => Outcome::UnknownPin,
            Some(reader) if reader.root != case => Outcome::Conflict,
            Some(reader) => match reader.end {
                None => Outcome::Released,
                Some((End::Released, _)) => Outcome::AlreadyRecorded,
                Some(_) => Outcome::Restart,
            },
        }
    }

    fn obstacle(&self, version: Version) -> Option<Outcome> {
        let depends = |root: Case| root.closure().versions.contains(&version);
        if depends(Case::Held) {
            return Some(Outcome::Held);
        }
        // Reclamation needs a global reverse-reference proof. One missing
        // inventory cannot be treated as a closed empty list of consumers.
        if !self.unproved.is_empty() {
            return Some(Outcome::InventoryGap);
        }
        if self.missing.contains(&version) {
            return Some(Outcome::Quarantined);
        }
        if self
            .pins
            .values()
            .any(|reader| reader.end.is_none() && depends(reader.root))
        {
            return Some(Outcome::ActivePin);
        }
        if Case::ALL
            .into_iter()
            .any(|root| depends(root) && !self.deleted.contains_key(&root))
        {
            return Some(Outcome::LiveReference);
        }
        None
    }

    fn terminal(&self, version: Version, decision: u64) -> Terminal {
        let mut erasures = Vec::new();
        let mut retained = Vec::new();
        for root in Case::ALL {
            let dependencies = root.closure();
            match self.deleted.get(&root) {
                Some(&at) if dependencies.versions.contains(&version) => erasures.push((root, at)),
                Some(_) => {}
                None => retained.extend(dependencies.versions.into_iter().map(|v| (root, v))),
            }
        }
        let settled_pins = self
            .pins
            .iter()
            .filter_map(|(&pin, reader)| {
                let (_, at) = reader.end?;
                reader
                    .root
                    .closure()
                    .versions
                    .contains(&version)
                    .then_some((pin, at))
            })
            .collect();
        Terminal {
            decision,
            version,
            policy: Policy::TutorialExpiryV1,
            reason: Reason::AllReferencingCasesErased,
            erasures,
            settled_pins,
            retained,
        }
    }

    fn decide(&self, action: Action, context: LocalContext) -> Outcome {
        match action {
            Action::Inspect { case } => self.inspect(case),
            Action::Retrieve {
                case: Case::Held, ..
            } => Outcome::Held,
            Action::Retrieve { case, version } => {
                if !case.direct().contains(&version) {
                    Outcome::NotReferenced
                } else if self.retired.contains_key(&version) {
                    Outcome::Retired
                } else {
                    self.inspect(case)
                }
            }
            Action::Delete { case: Case::Held } => Outcome::Held,
            Action::Delete { case } if self.deleted.contains_key(&case) => Outcome::AlreadyRecorded,
            Action::Delete { .. } => Outcome::Deleted,
            Action::Pin { case, pin } => self.pin(case, pin, context),
            Action::Export { case, pin } => self.export(case, pin, context),
            Action::Unpin { case, pin } => self.release(case, pin),
            Action::Retire { version } if self.retired.contains_key(&version) => {
                Outcome::AlreadyRecorded
            }
            Action::Retire { version } => self
                .obstacle(version)
                .unwrap_or(Outcome::RetirementRecorded),
            Action::Reclaim { version } => {
                if self.reclaimed.contains(&version) {
                    return Outcome::AlreadyRecorded;
                }
                if let Some(reason) = self.obstacle(version) {
                    return reason;
                }
                match self.retired.get(&version) {
                    None => Outcome::NeedRetirement,
                    Some(&at) if at > context.covered => Outcome::NeedCoverage,
                    Some(_) => Outcome::Reclaimed,
                }
            }
            Action::Lose { version } if self.reclaimed.contains(&version) => Outcome::Retired,
            Action::Lose { version } if self.missing.contains(&version) => Outcome::AlreadyRecorded,
            Action::Lose { .. } => Outcome::LossRecorded,
            Action::LoseManifest { case } if self.unproved.contains(&case) => {
                Outcome::AlreadyRecorded
            }
            Action::LoseManifest { .. } => Outcome::ManifestLost,
            Action::Restore { .. } => Outcome::Isolated,
            Action::Reconcile { .. } => Outcome::NoRestore,
        }
    }
}

impl Pin {
    fn current(&self, context: LocalContext) -> bool {
        self.start.epoch == context.epoch && self.start.generation == context.generation
    }
}

struct Import {
    started: LocalContext,
    history: History,
    uncertain: bool,
}

impl Import {
    fn decide(&self, action: Action, context: LocalContext) -> Outcome {
        let Action::Reconcile { history } = action else {
            return Outcome::NeedReplay;
        };
        if self.history != History::Complete || history != History::Complete {
            Outcome::MissingHistory
        } else if self.uncertain {
            Outcome::Uncertain
        } else if context.epoch <= self.started.epoch {
            Outcome::NeedEpoch
        } else if context.covered < self.started.position {
            Outcome::NeedCoverage
        } else {
            Outcome::Reconciled
        }
    }
}

#[derive(Default)]
pub(super) struct View {
    catalog: Catalog,
    import: Option<Import>,
    last: Option<LocalContext>,
    activation: u64,
}

impl View {
    pub(super) fn settlement(&self, epoch: u64) -> u64 {
        if let Some(import) = &self.import {
            // Complete replay supersedes the old pins. It needs a newer
            // covered epoch before a single reconciliation record can land.
            return 1 + u64::from(epoch <= import.started.epoch);
        }
        self.catalog
            .pins
            .values()
            .filter(|p| p.end.is_none())
            .count() as u64
    }

    pub(super) fn pending(&self) -> bool {
        self.import.is_some()
            || !self.catalog.missing.is_empty()
            || !self.catalog.unproved.is_empty()
            || self
                .catalog
                .pins
                .values()
                .any(|reader| reader.end.is_none())
    }

    // Cancellation may drain an existing reservation after the enclosing
    // service rechecks the custodian's grant and current fences. Do not
    // distinguish an unknown ID, wrong root, completed pin or other action.
    fn cleanup(&self, operation: Action) -> Outcome {
        if let Action::Unpin { case, pin } = operation
            && self.import.is_none()
            && self.catalog.release(case, pin) == Outcome::Released
        {
            Outcome::Released
        } else {
            Outcome::Cancelled
        }
    }

    pub(super) fn propose(
        &self,
        operation: Action,
        context: LocalContext,
    ) -> Result<(Outcome, Option<Receipt>)> {
        ensure!(
            context.epoch > 0 && context.generation > 0,
            "Retention authority must have a positive epoch and generation"
        );
        ensure!(
            context.covered < context.position,
            "Coverage must be strictly before the event"
        );
        let stale = self.last.is_some_and(|last| {
            context.position <= last.position
                || context.covered < last.covered
                || context.epoch < last.epoch
                || (last.cancelled && !context.cancelled)
                || (context.epoch == last.epoch && context.generation < last.generation)
        });
        let result = if stale {
            Outcome::Stale
        } else if context.cancelled {
            self.cleanup(operation)
        } else if let Some(import) = &self.import {
            import.decide(operation, context)
        } else if context.covered < self.activation && !matches!(operation, Action::Restore { .. })
        {
            Outcome::NeedCoverage
        } else {
            self.catalog.decide(operation, context)
        };
        let receipt = result.facts().2.then(|| {
            let retirement = match operation {
                Action::Retire { version } => {
                    Some(self.catalog.terminal(version, context.position))
                }
                _ => None,
            };
            Receipt {
                context,
                operation,
                retirement,
            }
        });
        Ok((result, receipt))
    }

    pub(super) fn accept(&mut self, record: &Receipt, prefix: &[Receipt]) {
        let context = record.context;
        match record.operation {
            Action::Restore { history } => {
                // The backup predates every mutable action. The prefix observed
                // here is frozen. A late coverage advance must never backdate it.
                self.import = Some(Import {
                    started: context,
                    history,
                    uncertain: self
                        .last
                        .is_some_and(|last| last.position > context.covered),
                });
                self.catalog = Catalog::default();
            }
            Action::Reconcile { .. } => {
                // Replay accepted authority records in order. Earlier imports
                // do not erase history. Supersede every open pre-takeover pin.
                let mut recovered = Catalog::default();
                for receipt in prefix {
                    recovered.record(receipt);
                }
                recovered.record(record);
                self.catalog = recovered;
                self.import = None;
                self.activation = context.position;
            }
            _ => self.catalog.record(record),
        }
        self.last = Some(context);
    }

    pub(super) fn status(&self) -> String {
        if self.import.is_some() {
            return "Backup isolated. Custody unresolved. Reads and exports suspended.".into();
        }
        let active = self
            .catalog
            .pins
            .values()
            .filter(|pin| pin.end.is_none())
            .count();
        format!(
            "{} erased, {} retired, {} reclaimed, {active} pins, {} losses, {} proof gaps. Replay fence {}.",
            self.catalog.deleted.len(),
            self.catalog.retired.len(),
            self.catalog.reclaimed.len(),
            self.catalog.missing.len(),
            self.catalog.unproved.len(),
            self.activation
        )
    }
}
