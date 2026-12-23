//! Versioned, deterministic questions shared by the Windows and command-line views.
//! Only explicit input documents cross the isolated reader. Saved answers must
//! be recomputed, including evidence attached in a separate workbook.
use crate::{asset_book, case, civil, fingerprint, forwarding, rollout, schedule};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "network-twin/local-study/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Study {
    Rollout,
    Schedule,
    Forwarding,
    Validity,
    Assets,
}

impl Study {
    pub const ALL: [Self; 5] = [
        Self::Rollout,
        Self::Schedule,
        Self::Forwarding,
        Self::Validity,
        Self::Assets,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Rollout => "rollout",
            Self::Schedule => "schedule",
            Self::Forwarding => "forwarding",
            Self::Validity => "validity",
            Self::Assets => "assets",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Rollout => "Phased inventory",
            Self::Schedule => "Slot schedule",
            Self::Forwarding => "Forwarding path",
            Self::Validity => "Time windows",
            Self::Assets => "Asset workbook",
        }
    }
    pub fn cases(self) -> &'static [&'static str] {
        match self {
            Self::Rollout => rollout::CASES,
            Self::Schedule => schedule::CASES,
            Self::Forwarding => forwarding::CASES,
            Self::Validity => civil::CASES,
            Self::Assets => asset_book::CASES,
        }
    }
    pub fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|x| x.name() == name)
            .ok_or_else(|| anyhow::anyhow!("unknown review tool"))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "study",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Evidence {
    Rollout(rollout::Input),
    Schedule(schedule::Input),
    Forwarding(forwarding::Input),
    Validity(civil::Input),
    Assets(asset_book::Input),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub schema: String,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "study", content = "result", rename_all = "snake_case")]
pub enum Analysis {
    Rollout(rollout::Report),
    Schedule(schedule::Report),
    Forwarding(forwarding::Report),
    Validity(civil::Report),
    Assets(asset_book::Report),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Output {
    pub schema: &'static str,
    pub synthetic_only: bool,
    pub external_actions: bool,
    pub revision: String,
    pub analysis: Analysis,
}

impl Document {
    pub fn example(study: Study, name: &str) -> Result<(Self, Option<Vec<u8>>)> {
        let mut attachment = None;
        let evidence = match study {
            Study::Rollout => Evidence::Rollout(rollout::example(name)?),
            Study::Schedule => Evidence::Schedule(schedule::example(name)?),
            Study::Forwarding => Evidence::Forwarding(forwarding::example(name)?),
            Study::Validity => Evidence::Validity(civil::example(name)?),
            Study::Assets => {
                let (request, bytes) = asset_book::example(name)?;
                attachment = Some(bytes);
                Evidence::Assets(request)
            }
        };
        let doc = Self {
            schema: FORMAT.into(),
            evidence,
        };
        doc.check()?;
        Ok((doc, attachment))
    }
    pub fn study(&self) -> Study {
        match self.evidence {
            Evidence::Rollout(_) => Study::Rollout,
            Evidence::Schedule(_) => Study::Schedule,
            Evidence::Forwarding(_) => Study::Forwarding,
            Evidence::Validity(_) => Study::Validity,
            Evidence::Assets(_) => Study::Assets,
        }
    }
    pub fn check(&self) -> Result<()> {
        ensure!(self.schema == FORMAT, "unsupported local study format");
        case::shape(&serde_json::to_value(self)?, 0)?;
        ensure!(
            serde_json::to_vec(self)?.len() <= case::INPUT_LIMIT,
            "local study exceeds one MiB"
        );
        Ok(())
    }
    pub fn evaluate(&self, attachment: Option<&asset_book::Workbook>) -> Result<Output> {
        self.check()?;
        let analysis = match (&self.evidence, attachment) {
            (Evidence::Rollout(r), None) => Analysis::Rollout(rollout::evaluate(r)?),
            (Evidence::Schedule(s), None) => Analysis::Schedule(schedule::evaluate(s)?),
            (Evidence::Forwarding(f), None) => Analysis::Forwarding(forwarding::evaluate(f)?),
            (Evidence::Validity(w), None) => Analysis::Validity(civil::evaluate(w)?),
            (Evidence::Assets(d), Some(w)) => Analysis::Assets(asset_book::evaluate(d, w)?),
            (Evidence::Assets(_), None) => bail!("the Assets workbook is required"),
            _ => bail!("unexpected workbook for this study"),
        };
        let revision = fingerprint(&(FORMAT, self, &analysis))?;
        let result = Output {
            schema: FORMAT,
            synthetic_only: true,
            external_actions: false,
            revision,
            analysis,
        };
        ensure!(
            serde_json::to_vec(&result)?.len() <= case::RESULT_LIMIT,
            "result exceeds local replay budget"
        );
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_example_reenters_typed_intake_with_the_same_answer() -> Result<()> {
        for study in Study::ALL {
            assert_eq!(Study::parse(study.name())?, study);
            assert!(!study.cases().is_empty());
            for name in study.cases() {
                let (d, bytes) = Document::example(study, name)?;
                assert_eq!(d.study(), study);
                let sheet = bytes.as_deref().map(asset_book::read).transpose()?;
                let output = d.evaluate(sheet.as_ref())?;
                assert!(!output.external_actions && output.synthetic_only);
                let gated =
                    crate::intake::receive(crate::intake::WORKSPACE, &serde_json::to_vec(&d)?)?;
                let typed: Document = serde_json::from_slice(&gated.normal)?;
                assert_eq!(typed.evaluate(sheet.as_ref())?, output);
            }
        }
        Ok(())
    }

    #[test]
    fn attachments_do_not_cross_study_types() -> Result<()> {
        let (assets, bytes) = Document::example(Study::Assets, "site-b")?;
        let sheet = asset_book::read(&bytes.unwrap())?;
        assert!(assets.evaluate(None).is_err());
        let (mut d, _) = Document::example(Study::Rollout, "all")?;
        assert!(d.evaluate(Some(&sheet)).is_err());
        d.schema.push('2');
        assert!(d.evaluate(None).is_err());
        Ok(())
    }
}
