//! Local read-only application sessions. The controller passes current W proof and
//! exact P exports. No journal writer, ticket, repair, export or delivery surface.
//! The writer has an exclusive byte-range lock. Read the physical catalog only
//! while it is stopped. Hold that same file and H0 file throughout the session.
use super::*;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek};

pub(super) struct Reader {
    session: Option<Session>,
}

struct Session {
    who: String,
    origin: State,
    header: Vec<u8>,
    catalog: File,
    blob: File,
    latest: V,
    waiting: Option<Pending>,
    observed_loss: Option<u64>,
    serial: u64,
}

struct View {
    state: State,
    rows: Vec<V>,
    covered: u64,
    auth: Auth,
}

struct Pending {
    view: View,
    id: String,
    mode: String,
}

fn open_fixed(path: &str, catalog: bool) -> Result<File> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(meta.is_file() && !meta.is_symlink(), "READER_FILE");
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        ensure!(meta.file_attributes() & 0x400 == 0, "REPARSE_REFUSED");
        // No replacement while held. Only the existing writer may edit the catalog.
        options.share_mode(if catalog { 3 } else { 1 });
    }
    #[cfg(not(windows))]
    let _ = catalog;
    Ok(options.open(path)?)
}

fn exact(file: &mut File, expected: &[u8]) -> Result<()> {
    ensure!(
        file.metadata()?.len() == expected.len() as u64,
        "READER_LENGTH"
    );
    file.rewind()?;
    let mut buf = vec![0; expected.len()];
    file.read_exact(&mut buf)?;
    ensure!(
        buf == expected && file.metadata()?.len() == expected.len() as u64,
        "READER_BYTES"
    );
    Ok(())
}

impl Reader {
    pub fn new() -> Self {
        Self { session: None }
    }

    pub fn step(&mut self, q: &V) -> Result<V> {
        ensure_time(q)?;
        let op = s(q, "op")?;
        ensure!(
            matches!(
                op,
                "reader_open" | "reader_begin" | "reader_finish" | "reader_compare"
            ),
            "READER_OPERATION"
        );
        fields(
            q,
            &[
                "op",
                "reader",
                "actor",
                "proof",
                "epoch",
                "records",
                "id",
                "mode",
                "serial",
                "tick",
                "grant",
                "control",
                "lease_until",
                "grant_until",
                "fence",
                "clock_ok",
                "cluster",
                "history",
                "branch",
                "tenant",
                "network",
                "run",
            ],
        )?;
        if op == "reader_open" {
            ensure!(self.session.is_none(), "READER_BOUND");
            self.session = Some(Session::open(q)?);
            return Ok(reply("READER_OPEN", json!({})));
        }
        let session = self.session.as_mut().context("READER_NOT_BOUND")?;
        // A failed resume consumes the outstanding read, never a cached answer.
        let pending = if op == "reader_finish" {
            Some(session.waiting.take().context("READER_IDLE")?)
        } else {
            None
        };
        let view = session.current(q)?;
        if op == "reader_compare" {
            let mut image = session.header.clone();
            for row in &view.rows {
                image.extend(bytes(row)?);
                image.push(b'\n');
            }
            exact(&mut session.catalog, &image)?;
            return Ok(reply("READER_IDENTICAL", json!({})));
        }
        let key = id(q, "id")?;
        let mode = s(q, "mode")?;
        let serial = n(q, "serial")?;
        ensure!(matches!(key, "H0" | "H1" | "Hx" | "H2"), "READER_SUBJECT");
        ensure!(
            matches!(mode, "origin" | "snapshot" | "current"),
            "READER_MODE"
        );
        if let Some(mut p) = pending {
            ensure!(
                serial == session.serial && p.id == key && p.mode == mode,
                "READER_BINDING"
            );
            ensure!(view.auth.tick >= p.view.auth.tick, "CLOCK_REGRESSION");
            p.view.auth.tick = view.auth.tick;
            ensure!(view.auth == p.view.auth, "READER_AUTH_CHANGED");
            // The current observer proof and all foreground authorization checks
            // have passed. Resolve now from the selected typed state, never a reply.
            let (state, covered, rows) = match mode {
                "origin" => (&session.origin, BASE, &[][..]),
                "snapshot" => (&p.view.state, p.view.covered, p.view.rows.as_slice()),
                _ => (&view.state, view.covered, view.rows.as_slice()),
            };
            state.auth(&view.auth)?;
            let ask = json!({"op":"read","reader":session.who,"actor":session.who,"id":key});
            let answer = state.read_head(&ask, covered, rows)?;
            // Require today's guarded resolver to agree even for an older pin.
            ensure!(
                covered <= view.covered
                    && answer == view.state.read_head(&ask, covered, &view.rows)?,
                "READER_DIVERGENCE"
            );
            return Ok(answer);
        }
        ensure!(
            op == "reader_begin" && session.waiting.is_none(),
            "READER_BUSY"
        );
        ensure!(
            session.serial.checked_add(1) == Some(serial),
            "READER_SEQUENCE"
        );
        session.serial = serial;
        session.waiting = Some(Pending {
            view,
            id: key.into(),
            mode: mode.into(),
        });
        Ok(reply("READER_WAITING", json!({"serial":serial})))
    }
}

impl Session {
    fn open(q: &V) -> Result<Self> {
        let proof = &q["proof"];
        let scope = Scope::parse(&proof["scope"])?;
        check_proof(&scope, proof, true)?;
        check_epoch(q, proof)?;
        ensure!(
            disk::role()? == P && scope.profile == "team",
            "READER_PROFILE"
        );
        let who = id(q, "reader")?;
        ensure!(
            matches!(who, "U" | "V") && s(q, "actor")? == who,
            "READER_PRINCIPAL"
        );
        ensure!(
            proof["tip"] == BASE && proof["covered"] == BASE && proof["epoch"] == 7,
            "READER_INITIAL"
        );
        // Verify the exact physical order-v1 header, including its bound genesis
        // and padding, before retaining the immutable typed state for that header.
        let mut header = bytes(&seal(
            json!({"type":"order-v1","scope":scope,"role":P,"epoch":7,
                   "genesis":scope.genesis()?,"base":BASE}),
            "stamp",
        )?)?;
        ensure!(header.len() < BASE as usize, "HEADER_LIMIT");
        header.resize(BASE as usize - 1, b' ');
        header.push(b'\n');
        let mut catalog = open_fixed("data/catalog.log", true)?;
        exact(&mut catalog, &header)?;
        let mut session = Self {
            who: who.to_owned(),
            origin: State::new(&scope),
            header,
            catalog,
            blob: open_fixed(&disk::path("H0")?, false)?,
            latest: V::Null,
            waiting: None,
            observed_loss: None,
            serial: 0,
        };
        session.current(q)?;
        Ok(session)
    }

    fn current(&mut self, q: &V) -> Result<View> {
        ensure!(
            s(q, "reader")? == self.who && s(q, "actor")? == self.who,
            "READER_PRINCIPAL"
        );
        let proof = &q["proof"];
        let scope = &self.origin.scope;
        let open = proof["open"].as_bool().context("AUTHORITY_UNAVAILABLE")?;
        check_proof(scope, proof, open)?;
        let position = n(proof, "journal_end")?;
        ensure!(
            position >= BASE && !s(proof, "journal_hash")?.is_empty(),
            "READER_CHECKPOINT"
        );
        if !self.latest.is_null() {
            for key in [
                "journal_end",
                "epoch",
                "max_epoch",
                "tip",
                "covered",
                "frozen",
            ] {
                ensure!(n(proof, key)? >= n(&self.latest, key)?, "READER_STALE");
            }
            if position == n(&self.latest, "journal_end")? {
                ensure!(proof == &self.latest, "READER_CHECKPOINT_CHANGED");
            }
            if self.latest["open"] == false && open {
                ensure!(
                    n(proof, "epoch")? > n(&self.latest, "epoch")?,
                    "READER_STALE"
                );
            }
        }
        // Remember a valid close even when this request cannot release data.
        let prior = std::mem::replace(&mut self.latest, proof.clone());
        ensure!(open, "EPOCH_CLOSED_OR_UNFROZEN");
        check_epoch(q, proof)?;
        ensure!(proof["pending"].is_null(), "UNRESOLVED_INTENT");
        // The session never opens a journal for writing. Remember direct
        // observations across retries and inspect the primary's durable audit.
        let gap = repair::read_only_gap(scope)?;
        if !disk::verify("V5")? {
            self.observed_loss = Some(n(proof, "epoch")?);
        }
        repair::permitted(proof, gap.as_deref())?;
        if let Some(epoch) = self.observed_loss {
            ensure!(
                proof["repair"]["attestation"]["authority_epoch"]
                    .as_u64()
                    .is_some_and(|k| k > epoch),
                "REPAIR_REQUIRED"
            );
        }
        ensure!(proof["missing"] == json!([]), "INVENTORY_INCOMPLETE");
        let auth = Auth::from(q, scope)?;
        let rows = q["records"].as_array().context("READER_RECORDS")?;
        ensure!(rows.len() <= 16, "READER_LIMIT");
        let covered = n(proof, "covered")?;
        let mut state = self.origin.clone();
        let mut end = BASE;
        let mut last = scope.genesis()?;
        let mut epoch = 7;
        let mut previous_coverage = BASE;
        let mut uncovered = 0u64;
        for (i, row) in rows.iter().enumerate() {
            let before = n(row, "covered_before")?;
            let e = n(row, "epoch")?;
            ensure!(
                row["begin"] == end && row["prev"] == last && e >= epoch && e <= auth.epoch,
                "READER_HISTORY"
            );
            ensure!(
                before >= previous_coverage
                    && before <= covered
                    && row["covered_hash"] == prefix_hash(scope, &rows[..i], before)?,
                "INVALID_COVERAGE"
            );
            state.replay(row)?;
            end = n(row, "end")?;
            last = s(row, "marker")?.into();
            if end > covered {
                uncovered += 1;
            }
            epoch = e;
            previous_coverage = before;
        }
        ensure!(
            proof["tip"] == end
                && proof["tip_hash"] == last
                && proof["observed_uncovered"] == uncovered
                && self.catalog.metadata()?.len() == end,
            "READER_TIP"
        );
        for point in [proof, &prior].into_iter().filter(|v| !v.is_null()) {
            for (key, hash) in [
                ("tip", "tip_hash"),
                ("covered", "covered_hash"),
                ("frozen", "frozen_hash"),
            ] {
                ensure!(
                    point[hash] == prefix_hash(scope, rows, n(point, key)?)?,
                    "ANCESTRY_MISMATCH"
                );
            }
        }
        state.auth(&auth)?;
        repair::active(scope, rows, proof, gap.as_deref())?;
        ensure!(state.missing(covered)?.is_empty(), "INVENTORY_INCOMPLETE");
        exact(&mut self.blob, b"H0")?;
        Ok(View {
            state,
            rows: rows.clone(),
            covered,
            auth,
        })
    }
}
