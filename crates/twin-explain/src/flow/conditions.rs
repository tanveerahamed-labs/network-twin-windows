//! A missing observation is not a two-way closed choice by default.
//! Only the declared observation model can bound the domain to present
//! versus absent. Repeated names share one truth assignment.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prerequisite {
    Dnat,
    ReverseBinding,
    Listener,
    PathA,
    PathB,
    PathX,
    PriorControl,
    FinalPolicy,
    ReturnPath,
}
impl Prerequisite {
    fn slot(self, x: &mut Support) -> &mut Presence {
        match self {
            Self::Dnat => &mut x.dnat,
            Self::ReverseBinding => &mut x.reverse_binding,
            Self::Listener => &mut x.listener,
            Self::PathA => &mut x.path_a,
            Self::PathB => &mut x.path_b,
            Self::PathX => &mut x.path_x,
            Self::PriorControl => &mut x.prior_control,
            Self::FinalPolicy => &mut x.final_policy,
            Self::ReturnPath => &mut x.return_path,
        }
    }
    fn caption(self) -> &'static str {
        match self {
            Self::Dnat => "warehouse destination mapping",
            Self::ReverseBinding => "frontend inverse binding",
            Self::Listener => "listener path",
            Self::PathA => "proxy adjacency to A",
            Self::PathB => "proxy adjacency to B",
            Self::PathX => "X path before the return filter",
            Self::PriorControl => "X sender control",
            Self::FinalPolicy => "independent database egress",
            Self::ReturnPath => "client return path",
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupportChoice {
    pub stage: Prerequisite,
    pub variable: String,
    pub available_when: bool,
    pub source: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub stage: Prerequisite,
    pub variable: String,
    pub source: String,
    pub available: bool,
}
impl SupportChoice {
    fn key(&self) -> String {
        format!("path/{}", self.variable)
    }
    fn at(&self, w: &Choice) -> Assignment {
        Assignment {
            stage: self.stage,
            variable: self.key(),
            source: self.source.clone(),
            available: w[&self.key()] == self.available_when,
        }
    }
    pub(super) fn request(&self) -> String {
        format!(
            "Resolve the {} at {} for the {} alternatives.",
            self.stage.caption(),
            self.source,
            self.variable
        )
    }
}
impl Card {
    pub(super) fn normalize_conditions(&mut self, s: &Support) -> Result<()> {
        if let Some(key) = self.unknown_shared_path.take() {
            for stage in [Prerequisite::Dnat, Prerequisite::PriorControl] {
                self.support_choices.push(SupportChoice {
                    stage,
                    variable: key.clone(),
                    available_when: true,
                    source: "common-stage".into(),
                });
            }
        }
        self.support_choices.sort_by_key(|v| v.stage);
        let mut fields = BTreeSet::new();
        let mut unresolved = s.clone();
        for c in &self.support_choices {
            ensure!(
                token(&c.variable)
                    && token(&c.source)
                    && fields.insert(c.stage)
                    && *c.stage.slot(&mut unresolved) == Presence::Unknown,
                "each bounded condition must identify one unresolved prerequisite"
            );
        }
        Ok(())
    }
    pub(super) fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.support_choices.iter().map(SupportChoice::key)
    }
    pub(super) fn assign(&self, choices: &Choice) -> Vec<Assignment> {
        self.support_choices.iter().map(|v| v.at(choices)).collect()
    }
}
impl Assignment {
    pub(super) fn apply(&self, x: &mut Support) {
        *self.stage.slot(x) = if self.available {
            Presence::Known
        } else {
            Presence::Absent
        };
    }
}
