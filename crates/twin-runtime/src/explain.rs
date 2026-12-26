//! Local S2 evidence intake and reproducible, unsigned review directories.
//! No operational systems are contacted. No trust is inherited from S1.
use crate::input::{self, Dir};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use twin_core::digest;
use twin_explain::{
    assessment,
    case::{self, Document, Limited, Output, Settings, Study},
    flow::Subject,
};
#[derive(Clone)]
pub struct Review {
    pub document: Arc<Document>,
    pub output: Arc<Output>,
    pub selection: Option<Subject>,
    pub budget: usize,
    raw: Arc<Vec<u8>>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    study: Study,
    only: Option<Subject>,
    budget: usize,
    input: String,
    answer: String,
    commitment: String,
    synthetic_only: bool,
}
fn parse<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    prefix: &[u8],
    cancel: &AtomicBool,
) -> Result<T> {
    ensure!(
        !cancel.load(Ordering::Acquire) && (1..=case::BOUND).contains(&bytes.len()),
        "input not available or exceeds 512 KiB"
    );
    let mut packet = Vec::with_capacity(prefix.len() + bytes.len());
    packet.extend_from_slice(prefix);
    packet.extend_from_slice(bytes);
    let response = crate::worker_exchange(packet, cancel)?;
    ensure!(
        response.len() <= case::BOUND + 4096,
        "unbounded reader output"
    );
    let (result, tail) =
        postcard::take_from_bytes::<std::result::Result<twin_explain::Intake, String>>(&response)
            .map_err(|_| anyhow::anyhow!("unknown study response"))?;
    ensure!(tail.is_empty(), "invalid response end");
    let intake = result.map_err(anyhow::Error::msg)?;
    ensure!(
        intake.source == digest(bytes) && intake.data.len() <= case::BOUND,
        "study reader identity mismatch"
    );
    let data = serde_json::from_slice(&intake.data)?;
    ensure!(
        !cancel.load(Ordering::Acquire),
        "cancelled during validation"
    );
    Ok(data)
}
fn read_json(path: &Path) -> Result<Vec<u8>> {
    let (dir, name) = input::safe_file_location(path)?;
    ensure!(name.ends_with(".json"), "use an S2 .json document");
    input::read_pinned(&dir.open_file(&name)?, case::BOUND)
}
pub fn write_json<T: Serialize>(path: &Path, item: &T) -> Result<()> {
    let (dir, name) = input::output_location(path)?;
    ensure!(name.ends_with(".json"), "select a new .json path");
    let data = serde_json::to_vec_pretty(item)?;
    ensure!(data.len() <= case::BOUND, "document too large");
    write(&dir, &name, &data)
}
fn write(dir: &Dir, name: &str, data: &[u8]) -> Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.path.join(name))?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    ensure!(
        input::read_pinned(&dir.open_file(name)?, data.len())? == data,
        "review readback differs"
    );
    Ok(())
}
pub fn load(study: Study, name: &str, path: Option<&Path>, stop: &AtomicBool) -> Result<Document> {
    if let Some(path) = path {
        let doc: Document = parse(&read_json(path)?, twin_explain::S2_PROTOCOL, stop)?;
        ensure!(
            doc.study() == study,
            "document does not match the selected question"
        );
        doc.bounds()?;
        Ok(doc)
    } else {
        Document::example(study, name)
    }
}
impl Review {
    pub fn start(
        study: Study,
        name: &str,
        path: Option<&Path>,
        settings: Settings,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let raw = match path {
            Some(file) => read_json(file)?,
            None => serde_json::to_vec(&Document::example(study, name)?)?,
        };
        Self::from_raw(raw, Some(study), settings, stop)
    }
    pub fn from_file(path: &Path, settings: Settings, stop: &AtomicBool) -> Result<Self> {
        Self::from_raw(read_json(path)?, None, settings, stop)
    }
    fn from_raw(
        raw: Vec<u8>,
        expected: Option<Study>,
        settings: Settings,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let input: Document = parse(&raw, twin_explain::S2_PROTOCOL, stop)?;
        ensure!(
            expected.is_none_or(|kind| kind == input.study()),
            "unexpected study"
        );
        let output = case::evaluate(&input, settings, stop)?;
        Ok(Self {
            document: Arc::new(input),
            output: Arc::new(output),
            raw: Arc::new(raw),
            selection: settings.only,
            budget: settings.options.budget,
        })
    }
    pub fn repeat(&self, settings: Settings, stop: &AtomicBool) -> Result<Self> {
        Self::from_raw(
            self.raw.to_vec(),
            Some(self.document.study()),
            settings,
            stop,
        )
    }
    pub fn limited_file(path: &Path, stop: &AtomicBool) -> Result<Limited> {
        let input: Document = parse(&read_json(path)?, twin_explain::S2_PROTOCOL, stop)?;
        case::restricted(&input)
    }
    pub fn restricted(&self) -> Result<Limited> {
        case::restricted(&self.document)
    }
    pub fn source_hash(&self) -> String {
        digest(&self.raw)
    }
    fn manifest(&self, answer: &[u8]) -> Result<Manifest> {
        Ok(Manifest {
            format: "local-explanation/1".into(),
            study: self.document.study(),
            only: self.selection,
            budget: self.budget,
            input: self.source_hash(),
            answer: digest(answer),
            commitment: self
                .output
                .result_digest
                .clone()
                .context("cannot save a partial review")?,
            synthetic_only: true,
        })
    }
    pub fn save(&self, to: &Path, stop: &AtomicBool) -> Result<()> {
        ensure!(
            self.output.complete && !stop.load(Ordering::Acquire),
            "only completed exercises may be archived"
        );
        if let case::Evidence::Capacity(input) = &self.document.evidence {
            ensure!(
                input.aggregate_authorized,
                "aggregate archival requires authority"
            );
        }
        let answer = serde_json::to_vec(&*self.output)?;
        ensure!(
            answer.len() <= 16 * 1024 * 1024,
            "output too large for local review"
        );
        let manifest = serde_json::to_vec(&self.manifest(&answer)?)?;
        let (parent, name) = input::output_location(to)?;
        let target = parent.path.join(name);
        ensure!(!target.try_exists()?, "use a new review directory");
        let stage = parent.path.join(format!(
            ".explain-{}-{}.part",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&stage)?;
        let stage_dir = Dir::open(&stage)?;
        for (name, bytes) in [
            ("question.json", self.raw.as_slice()),
            ("answer.json", answer.as_slice()),
            ("receipt.json", manifest.as_slice()),
        ] {
            ensure!(
                !stop.load(Ordering::Acquire),
                "cancelled before publication"
            );
            write(&stage_dir, name, bytes)?;
        }
        let replay = Self::reopen(&stage, 1, stop)?;
        ensure!(
            replay.output == self.output && replay.raw == self.raw,
            "review diverged on independent readback"
        );
        drop(stage_dir);
        ensure!(
            !target.try_exists()? && !stop.load(Ordering::Acquire),
            "review target changed or operation cancelled"
        );
        std::fs::rename(stage, target)?;
        Ok(())
    }
    pub fn reopen(folder: &Path, workers: usize, stop: &AtomicBool) -> Result<Self> {
        let dir = Dir::open(folder)?;
        let names = ["answer.json", "question.json", "receipt.json"];
        ensure!(dir.names(3)? == names, "local review inventory differs");
        let input = dir.open_file("question.json")?;
        let answer = dir.open_file("answer.json")?;
        let receipt = dir.open_file("receipt.json")?;
        let meta = input::read_pinned(&receipt, 2048)?;
        let manifest: Manifest = serde_json::from_slice(&meta)?;
        let raw = input::read_pinned(&input, case::BOUND)?;
        let result = input::read_pinned(&answer, 16 * 1024 * 1024)?;
        ensure!(
            manifest.synthetic_only
                && manifest.format == "local-explanation/1"
                && manifest.input == digest(&raw)
                && manifest.answer == digest(&result),
            "review identity differs"
        );
        let replay = Self::from_raw(
            raw,
            Some(manifest.study),
            Settings {
                only: manifest.only,
                options: twin_explain::schedule::Options {
                    workers,
                    budget: manifest.budget,
                    ..Default::default()
                },
            },
            stop,
        )?;
        ensure!(
            replay.output.complete
                && serde_json::to_vec(&*replay.output)? == result
                && serde_json::to_vec(&replay.manifest(&result)?)? == meta
                && dir.names(3)? == names,
            "recomputed explanation differs"
        );
        Ok(replay)
    }
    pub fn assess(&self, path: &Path, cancel: &AtomicBool) -> Result<assessment::Report> {
        let records = parse(&read_json(path)?, twin_explain::OBS_PROTOCOL, cancel)?;
        assessment::examine(&self.output, &records)
    }
}

#[test]
fn saved_scale_refuses_explanation_before_staging() -> Result<()> {
    let stop = AtomicBool::new(false);
    let document = Document::example(Study::Flow, "separate-sockets")?;
    let settings = Settings::default();
    let review = Review {
        raw: Arc::new(serde_json::to_vec(&document)?),
        output: Arc::new(case::evaluate(&document, settings, &stop)?),
        document: Arc::new(document),
        selection: settings.only,
        budget: settings.options.budget,
    };
    crate::scale_io::tests::refuses_saved_scale(|dir| review.save(&dir.join("review"), &stop))
}
