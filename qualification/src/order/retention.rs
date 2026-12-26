//! The ledger suppresses access and records synthetic reclamation. It never deletes bytes.
use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct Custody {
    deleted: Option<u64>,
    retired: BTreeMap<String, u64>,
    reclaimed: BTreeSet<String>,
    blocks: BTreeMap<String, BTreeSet<String>>,
    pins: BTreeMap<String, u64>,
    replaced: Option<u64>,
    gap: bool,
}
impl Custody {
    pub fn new(profile: &str) -> Self {
        let mut c = Self::default();
        if profile == "retention" {
            c.blocks
                .entry("F@1".into())
                .or_default()
                .insert("hold".into());
        }
        c
    }
    fn latest(&self) -> &'static str {
        if self.replaced.is_some() {
            "R21"
        } else {
            "R20"
        }
    }
    fn blocked(&self, key: &str) -> bool {
        self.blocks.get(key).is_some_and(|items| !items.is_empty()) || self.pins.contains_key(key)
    }
    pub fn retired(&self, key: &str, covered: u64) -> bool {
        self.retired.get(key).is_some_and(|end| *end <= covered)
    }
    fn blockers(&self, key: &str) -> Vec<String> {
        let mut names = self.blocks.get(key).cloned().unwrap_or_default();
        if self.pins.contains_key(key) {
            names.insert("pin".into());
        }
        names.into_iter().collect()
    }
    pub fn apply(
        &mut self,
        cmd: &V,
        auth: &Auth,
        end: u64,
        covered: u64,
        profile: &str,
    ) -> Result<()> {
        let key = id(cmd, "id")?;
        let kind = s(cmd, "kind")?;
        let team = matches!(profile, "team" | "local");
        ensure!(profile == "retention" || team, "RETENTION_PROFILE");
        match (kind, key) {
            ("delete", "Z") => {
                fields(cmd, &["kind", "id"])?;
                ensure!(self.deleted.is_none(), "ALREADY_DELETED");
                self.deleted = Some(end);
            }
            ("hold", "V6") | ("pin", "V5") if team => {
                fields(cmd, &["kind", "id"])?;
                ensure!(
                    self.blocks
                        .entry(key.into())
                        .or_default()
                        .insert(kind.into()),
                    "DUPLICATE_HOLD"
                );
            }
            _ if team => bail!("RETENTION_PROFILE"),
            ("manifest_gap", "Healthy") => {
                fields(cmd, &["kind", "id"])?;
                self.gap = true;
            }
            ("block", "O@1" | "V20" | "V21") => {
                fields(cmd, &["kind", "id", "what", "active"])?;
                let what = s(cmd, "what")?;
                ensure!(
                    matches!(
                        what,
                        "pin"
                            | "hold"
                            | "outbound"
                            | "recovery"
                            | "reference"
                            | "scratch"
                            | "lease"
                    ),
                    "BLOCKER_TYPE"
                );
                ensure!(!self.retired.contains_key(key), "DELETION_CLAIM");
                let entry = self.blocks.entry(key.into()).or_default();
                let changed = if cmd["active"].as_bool().context("BLOCKER_VALUE")? {
                    entry.insert(what.into())
                } else {
                    entry.remove(what)
                };
                ensure!(changed, "BLOCKER_UNCHANGED");
            }
            ("retire", "O@1") => {
                ensure!(
                    self.deleted.is_some_and(|p| p <= covered),
                    "DELETE_UNCOVERED"
                );
                ensure!(!self.blocked(key), "RETENTION_BLOCKED");
                ensure!(
                    cmd == &json!({"kind":"retire","id":"O@1","reason":"expiry","roots":["Z","Z.history"],
                    "supersedes":"O@1","retained":["Held/F@1","Next/O@2"],"policy":"p6","decision":"del7"}),
                    "RETIREMENT_BINDING"
                );
                ensure!(!self.retired.contains_key(key), "DELETION_CLAIM");
                self.retired.insert(key.into(), end);
            }
            ("retire", "V20") => {
                fields(cmd, &["kind", "id"])?;
                ensure!(!self.blocked(key), "RETENTION_BLOCKED");
                ensure!(self.replaced.is_some(), "ACTIVE_SELECTION");
                ensure!(!self.retired.contains_key(key), "DELETION_CLAIM");
                self.retired.insert(key.into(), end);
            }
            ("reclaim", "O@1" | "V20") => {
                fields(cmd, &["kind", "id"])?;
                ensure!(
                    self.retired(key, covered) && !self.blocked(key),
                    "RETIREMENT_UNCOVERED"
                );
                ensure!(self.reclaimed.insert(key.into()), "ALREADY_RECLAIMED");
            }
            ("pin" | "renew" | "expire", "V20" | "V21") => {
                fields(cmd, &["kind", "id"])?;
                ensure!(!self.retired.contains_key(key), "DELETION_CLAIM");
                let until = auth.tick.checked_add(10).context("CLOCK_RANGE")?;
                match kind {
                    "pin" => {
                        ensure!(!self.pins.contains_key(key), "PIN_EXISTS");
                        ensure!(
                            if key == "V20" {
                                self.replaced.is_none()
                            } else {
                                self.replaced.is_some_and(|p| p <= covered)
                            },
                            "SELECTION_CHANGED"
                        );
                        self.pins.insert(key.into(), until);
                    }
                    "renew" => {
                        let old = self.pins.get_mut(key).context("NO_ACTIVE_PIN")?;
                        ensure!(auth.tick < *old && until > *old, "PIN_EXPIRED_OR_STALE");
                        *old = until;
                    }
                    _ => {
                        ensure!(
                            self.pins.get(key).is_some_and(|p| auth.tick >= *p),
                            "PIN_NOT_EXPIRED"
                        );
                        self.pins.remove(key);
                    }
                }
            }
            ("replace", "R21") => {
                fields(cmd, &["kind", "id"])?;
                ensure!(self.replaced.is_none(), "ALREADY_REPLACED");
                self.replaced = Some(end);
            }
            ("retire" | "reclaim", _) if self.blocked(key) => bail!("RETENTION_BLOCKED"),
            _ => bail!("RETENTION_BINDING"),
        }
        Ok(())
    }
    pub fn inventory(&self, versions: &BTreeSet<String>, covered: u64) -> Result<V> {
        let mut rows = Vec::new();
        for key in versions {
            let mut row = disk::descriptor(key)?;
            let verified = disk::verify(key)?;
            let present = std::path::Path::new(&disk::path(key)?).try_exists()?;
            let retired = self.retired(key, covered);
            row["verified"] = json!(verified);
            row["present"] = json!(present);
            row["required"] = json!(!retired);
            row["retired"] = json!(retired);
            row["blockers"] = json!(self.blockers(key));
            row["owner"] = json!("T1");
            row["purpose"] = json!("synthetic-replay");
            row["class"] = json!("p6");
            row["expiry"] = json!("covered-retirement");
            row["lineage"] = json!(format!("L1/{key}"));
            row["custody"] = json!("role-local");
            rows.push(row);
        }
        Ok(V::Array(rows))
    }
    pub fn status(&self, missing: &BTreeSet<String>) -> V {
        let mut quarantine = BTreeSet::<&str>::new();
        if missing.contains("D@1") {
            quarantine.insert("Lost");
        }
        if self.gap {
            quarantine.insert("Healthy");
        }
        let deleted = if self.deleted.is_some() {
            vec!["Z"]
        } else {
            vec![]
        };
        let incomplete = if self.gap { vec!["Healthy"] } else { vec![] };
        json!({"deleted":deleted,"retired":self.retired,"reclaimed":self.reclaimed,
            "blocks":self.blocks,"pins":self.pins,"latest":self.latest(),"incomplete":incomplete,
            "missing":missing,"quarantine":quarantine})
    }
    pub fn export(&self, auth: &Auth, key: &str, covered: &Self) -> Result<V> {
        let until = *self.pins.get(key).context("NO_ACTIVE_PIN")?;
        ensure!(
            covered.pins.get(key) == Some(&until)
                && auth.tick < until
                && !self.retired.contains_key(key),
            "PIN_EXPIRED_OR_PENDING"
        );
        ensure!(disk::verify(key)?, "MISSING_OBJECT");
        Ok(reply(
            "PINNED_EXPORT",
            json!({"id":key,"root":if key=="V20" {"R20"} else {"R21"},
            "until":until,"sha256":disk::descriptor(key)?["sha256"]}),
        ))
    }
    pub fn read(
        &self,
        q: &V,
        missing: &BTreeSet<String>,
        covered: u64,
        profile: &str,
    ) -> Result<V> {
        ensure!(opt(q, "reader", "U")? == "U", "READER_DENIED");
        let key = id(q, "id")?;
        let surface = opt(q, "surface", "read")?;
        ensure!(
            matches!(
                surface,
                "read" | "history" | "export" | "index" | "replay" | "search"
            ),
            "READ_SURFACE"
        );
        if key == "Z" || key == "Z.history" || key == "O@1" || key == "F@1" {
            ensure!(self.deleted.is_none(), "DELETED_OR_RESTRICTED");
        }
        // Team recovery has one separate named case, distinct from the
        // publication and from the shared retention exercise. The normal
        // current proof, time, grant and actor checks precede this view.
        if profile == "team" {
            ensure!(
                key == "Z" && q["reader"] == "U" && q["actor"] == "operator" && surface == "read",
                "NO_CASE_GRANT"
            );
            ensure!(
                !missing.contains("Z") && disk::verify("Z")?,
                "MISSING_OBJECT"
            );
            return Ok(reply(
                "READ",
                json!({"id":key,"root":"Z","versions":["Z"],"surface":surface}),
            ));
        }
        ensure!(profile == "retention", "NO_CASE_GRANT");
        let (root, versions) = match key {
            "Z" | "Z.history" => ("Z", vec!["F@1", "O@1"]),
            "Held" => bail!("HELD_RESTRICTED"),
            "F@1" | "O@1" => ("Z", vec![key]),
            "Next" | "O@2" => ("Next", vec!["O@2"]),
            "Healthy" | "Q@1" => {
                ensure!(!self.gap, "MANIFEST_INCOMPLETE");
                ("Healthy", vec!["Q@1"])
            }
            "Lost" | "D@1" => ("Lost", vec!["D@1"]),
            "R20" | "V20" => ("R20", vec!["V20"]),
            "R21" | "V21" => {
                ensure!(
                    self.replaced.is_some_and(|pos| pos <= covered),
                    "SELECTION_PENDING"
                );
                ("R21", vec!["V21"])
            }
            _ => bail!("NO_CASE_GRANT"),
        };
        for name in &versions {
            ensure!(!self.retired.contains_key(*name), "RETIRED_VERSION");
            ensure!(
                !missing.contains(*name) && disk::verify(name)?,
                "MISSING_OBJECT"
            );
        }
        Ok(reply(
            "READ",
            json!({"id":key,"root":root,"versions":versions,"surface":surface}),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn team_view_is_explicit_and_never_exposes_a_deleted_case_or_physical_version() {
        let mut c = Custody::new("team");
        let missing = BTreeSet::from(["Z".to_owned()]);
        let named = json!({"id":"Z","actor":"operator","reader":"U"});
        for q in [
            json!({"id":"Z","actor":"operator","reader":"V"}),
            json!({"id":"Z","actor":"operator"}),
            json!({"id":"Z","actor":"other","reader":"U"}),
            json!({"id":"V5","actor":"operator","reader":"U"}),
            json!({"id":"O@1","actor":"operator","reader":"U"}),
            json!({"id":"Z","actor":"operator","reader":"U","surface":"export"}),
        ] {
            assert!(c.read(&q, &missing, 1000, "team").is_err());
        }
        assert!(c.read(&named, &missing, 1000, "local").is_err());
        assert!(c.read(&named, &missing, 1000, "team").is_err());
        c.deleted = Some(1011);
        assert_eq!(
            c.read(&named, &BTreeSet::new(), 1000, "team")
                .unwrap_err()
                .to_string(),
            "DELETED_OR_RESTRICTED"
        );
    }
}
