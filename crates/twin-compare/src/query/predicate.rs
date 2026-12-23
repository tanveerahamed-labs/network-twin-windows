use super::*;

impl Truth {
    fn negate(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            other => other,
        }
    }

    pub(super) fn either(self, other: Self) -> Self {
        match (self, other) {
            (Self::True, _) | (_, Self::True) => Self::True,
            (Self::Conflict, _) | (_, Self::Conflict) => Self::Conflict,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            _ => Self::False,
        }
    }

    fn both(self, other: Self) -> Self {
        self.negate().either(other.negate()).negate()
    }
}

impl From<bool> for Truth {
    fn from(matched: bool) -> Self {
        if matched { Self::True } else { Self::False }
    }
}

impl Cell {
    pub(super) fn resolved(&self) -> Result<&Value, UnresolvedReason> {
        match self {
            Self::Known(Value::OperationalState(OperationalState::Unknown)) => {
                Err(UnresolvedReason::ReportedUnknown)
            }
            Self::Known(Value::OperationalState(OperationalState::Unsupported)) => {
                Err(UnresolvedReason::Unsupported)
            }
            Self::Known(value) => Ok(value),
            Self::Unknown => Err(UnresolvedReason::Unknown),
            Self::Conflict(_) => Err(UnresolvedReason::Conflict),
        }
    }

    fn observations<T: Clone>(values: &[T], convert: impl Fn(T) -> Value) -> Self {
        match values {
            [] => Self::Unknown,
            [one] => Self::Known(convert(one.clone())),
            many => Self::Conflict(many.iter().cloned().map(convert).collect()),
        }
    }
}

#[derive(Default)]
struct Trace {
    leaves: usize,
    causes: Vec<PredicateCause>,
}

impl Trace {
    fn record(&mut self, field: Option<Field>, result: Result<bool, UnresolvedReason>) -> Truth {
        let leaf = self.leaves;
        self.leaves += 1;
        match result {
            Ok(matched) => matched.into(),
            Err(reason) => {
                self.causes.push(PredicateCause {
                    leaf,
                    field,
                    reason,
                });
                match reason {
                    UnresolvedReason::Conflict => Truth::Conflict,
                    _ => Truth::Unknown,
                }
            }
        }
    }
}

pub(super) struct Context<'a> {
    pub entities: &'a BTreeMap<&'a Incarnation, &'a Entity>,
    pub row: &'a Record,
}

impl Context<'_> {
    pub fn read(&self, field: Field) -> Cell {
        let row = self.row;
        let local = self.entities[&row.subject];
        match field {
            Field::Id => Cell::Known(Value::Text(row.id.clone())),
            Field::Subject => Cell::Known(Value::Subject(row.subject.clone())),
            Field::Realm => Cell::Known(Value::Text(row.subject.realm.clone())),
            Field::Effective => Cell::Known(Value::Interval(row.effective)),
            Field::KnownAt => Cell::Known(Value::Number(row.known_at)),
            Field::Site => Cell::observations(&local.sites, Value::Text),
            Field::PeerSite => match &local.upstream {
                Link::Peer(key) => Cell::observations(&self.entities[key].sites, Value::Text),
                Link::Conflict => Cell::Conflict(Vec::new()),
                Link::End | Link::Unknown => Cell::Unknown,
            },
            _ => match (field, &row.data) {
                (Field::Speed, Data::Inventory { speed_mbps, .. }) => {
                    Cell::observations(speed_mbps, Value::Number)
                }
                (
                    Field::InterfaceCount,
                    Data::Inventory {
                        interface_count, ..
                    },
                ) => Cell::observations(interface_count, Value::Number),
                (Field::Prefix, Data::Inventory { prefixes, .. }) => {
                    Cell::observations(prefixes, Value::Prefix)
                }
                (Field::Role, Data::Inventory { roles, .. }) => {
                    Cell::observations(roles, Value::Text)
                }
                (Field::Bay, Data::Inventory { bays, .. }) => {
                    Cell::observations(bays, Value::Number)
                }
                (
                    Field::OperationalState,
                    Data::Inventory {
                        operational_states, ..
                    },
                ) => Cell::observations(operational_states, Value::OperationalState),
                (Field::Stage, Data::Finding { stage, .. }) => {
                    Cell::Known(Value::Text(stage.clone()))
                }
                (Field::Verdict, Data::Finding { verdict, .. }) => {
                    Cell::Known(Value::Verdict(*verdict))
                }
                _ => unreachable!("dataset and fields validated before evaluation"),
            },
        }
    }

    pub fn project(&self, fields: &[Field]) -> Vec<Cell> {
        fields.iter().map(|f| self.read(*f)).collect()
    }

    /// Only explicit same-realm upstream links, never label or address joins.
    /// An unfinished path (including a cycle) cannot prove a negative.
    fn relationship(
        &self,
        target: &Incarnation,
        transitive: bool,
    ) -> Result<bool, UnresolvedReason> {
        let mut current = &self.row.subject;
        let mut seen = BTreeSet::new();
        for _ in 0..64 {
            if !seen.insert(current) {
                return Err(UnresolvedReason::Unknown);
            }
            match &self.entities[current].upstream {
                Link::Unknown => return Err(UnresolvedReason::Unknown),
                Link::Conflict => return Err(UnresolvedReason::Conflict),
                Link::End => return Ok(false),
                Link::Peer(other) if !transitive || other == target => {
                    return Ok(other == target);
                }
                Link::Peer(other) => current = other,
            }
        }
        Err(UnresolvedReason::Unknown)
    }

    pub fn predicate(&self, filter: &Filter) -> (Truth, Vec<PredicateCause>) {
        let mut trace = Trace::default();
        let truth = self.term(filter, &mut trace);
        (truth, trace.causes)
    }

    fn term(&self, filter: &Filter, trace: &mut Trace) -> Truth {
        match filter {
            Filter::All => trace.record(None, Ok(true)),
            Filter::Eq { field, value } => trace.record(
                Some(*field),
                self.read(*field).resolved().map(|v| v == value),
            ),
            Filter::Less { field, value } => trace.record(
                Some(*field),
                self.read(*field).resolved().map(|v| v < value),
            ),
            Filter::AtLeast { field, value } => trace.record(
                Some(*field),
                self.read(*field).resolved().map(|v| v >= value),
            ),
            Filter::In { field, values } => trace.record(
                Some(*field),
                self.read(*field)
                    .resolved()
                    .map(|v| values.binary_search(v).is_ok()),
            ),
            Filter::Within { field, network } => trace.record(
                Some(*field),
                self.read(*field)
                    .resolved()
                    .map(|v| matches!(v, Value::Prefix(p) if network.contains(*p))),
            ),
            Filter::Overlaps { field, interval } => trace.record(
                Some(*field),
                self.read(*field)
                    .resolved()
                    .map(|v| matches!(v, Value::Interval(i) if interval.overlaps(*i))),
            ),
            Filter::Related { target } => trace.record(None, self.relationship(target, false)),
            Filter::PathContains { target } => trace.record(None, self.relationship(target, true)),
            Filter::Not(inner) => self.term(inner, trace).negate(),
            Filter::And(items) | Filter::Or(items) => {
                let start = trace.causes.len();
                let truth = if matches!(filter, Filter::And(_)) {
                    items
                        .iter()
                        .fold(Truth::True, |a, f| a.both(self.term(f, trace)))
                } else {
                    items
                        .iter()
                        .fold(Truth::False, |a, f| a.either(self.term(f, trace)))
                };
                // False AND or true OR settles this subtree. Keep the leaf
                // numbering and any unresolved siblings outside the subtree.
                if matches!(truth, Truth::True | Truth::False) {
                    trace.causes.truncate(start);
                }
                truth
            }
        }
    }
}
