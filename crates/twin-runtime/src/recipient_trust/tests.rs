use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use twin_core::{Role, digest};

struct Example {
    bundle: PathBuf,
    authority: PathBuf,
    profile: PathBuf,
}

impl Example {
    fn limited() -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .join("examples/t1/x10-limited");
        let profile = crate::input::private_temp().join(format!(
            "t1-recipient-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        #[cfg(windows)]
        assert!(
            profile
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(r"c:\")
        );
        fs::create_dir(&profile).unwrap();
        Self {
            bundle: base.join("bundle"),
            authority: base.join("authority"),
            profile,
        }
    }

    fn request(&self) -> replay::Request<'_> {
        replay::Request {
            bundle: &self.bundle,
            authority: &self.authority,
            profile: &self.profile,
            scope: Audience::Limited,
            form: Form::Derived,
            workers: 1,
        }
    }

    fn contents(&self) -> [Vec<u8>; 9] {
        [
            self.bundle.join("manifest.cbor"),
            self.bundle.join("manifest.sig"),
            self.bundle.join("projection/result.cbor"),
            self.bundle.join("roles/i1.cbor"),
            self.bundle.join("roles/l1.cbor"),
            self.authority.join("source.json"),
            self.authority.join("source.sig"),
            self.authority.join("grant.json"),
            self.authority.join("grant.sig"),
        ]
        .map(|file| fs::read(file).unwrap())
    }
}

#[test]
fn one_verified_snapshot_changes_only_recognition_and_verdict() {
    let example = Example::limited();
    let before = example.contents();
    let stop = AtomicBool::new(false);
    let req = example.request();
    let pair = compare(req, &stop).unwrap();
    let yes = pair.recognized;
    let no = pair.unrecognized;
    assert!(yes.training_only && yes.signature_valid && no.signature_valid);
    assert!(yes.signer_recognized && yes.trusted_handover);
    assert!(!no.signer_recognized && !no.trusted_handover);
    assert_eq!(yes.signer_sha256, T1_PACKAGE_SIGNER_SHA256);
    assert_eq!(yes.manifest_sha256, digest(&before[0]));
    assert_eq!(yes.signature_sha256, digest(&before[1]));
    assert_eq!(yes.computed_result_sha256, digest(&before[2]));
    assert_eq!(yes.source_sha256, digest(&before[5]));
    assert_eq!(yes.audience, "limited");
    assert_eq!(yes.purpose, "derived");

    let review = replay::verify(req, &stop).unwrap();
    let checked = review.disclose().unwrap();
    assert!(checked.view.sources.keys().copied().eq(Role::LIMITED));
    assert_eq!(
        checked.work.completed_digest.as_ref(),
        Some(&yes.evidence_sha256)
    );
    assert_eq!(checked.question_sha256, yes.question_sha256);
    assert_eq!(
        no,
        Report {
            signer_recognized: false,
            trusted_handover: false,
            ..yes
        }
    );
    assert_eq!(example.contents(), before);
}

#[test]
fn independent_policy_assessments_do_not_enroll_the_observed_signer() {
    let example = Example::limited();
    let req = example.request();
    let stop = AtomicBool::new(false);
    let known = RecipientPolicy::recognize_sha256(T1_PACKAGE_SIGNER_SHA256).unwrap();
    let roots: serde_json::Value = serde_json::from_str(include_str!("../t1-roots.json")).unwrap();
    let grant_id = digest(&hex::decode(roots["grant"].as_str().unwrap()).unwrap());
    let grant_only = RecipientPolicy::recognize_sha256(&grant_id).unwrap();
    let pair = compare(req, &stop).unwrap();
    assert_eq!(assess(req, &known, &stop).unwrap(), pair.recognized);
    for policy in [
        RecipientPolicy::none(),
        grant_only,
        RecipientPolicy::default(),
    ] {
        let report = assess(req, &policy, &stop).unwrap();
        assert_eq!(report, pair.unrecognized);
        let json = serde_json::to_value(report).unwrap();
        let fields = json.as_object().unwrap();
        assert_eq!(fields.len(), 14);
        assert!(fields.values().all(|v| v.is_string() || v.is_boolean()));
    }
}

#[test]
fn a_pin_cannot_override_scope_authority_or_cancellation() {
    let example = Example::limited();
    let req = example.request();
    let known = RecipientPolicy::recognize_sha256(T1_PACKAGE_SIGNER_SHA256).unwrap();
    let stop = AtomicBool::new(false);
    for unavailable in [
        replay::Request {
            scope: Audience::Full,
            ..req
        },
        replay::Request {
            form: Form::Original,
            ..req
        },
        replay::Request {
            authority: req.bundle,
            ..req
        },
    ] {
        assert!(assess(unavailable, &known, &stop).is_err());
        assert!(compare(unavailable, &stop).is_err());
    }
    stop.store(true, Ordering::Release);
    assert!(assess(req, &known, &stop).is_err());
    assert!(compare(req, &stop).is_err());
}

#[test]
fn malformed_fingerprints_never_become_policies() {
    for value in [
        String::new(),
        "package".to_owned(),
        "0".repeat(63),
        "0".repeat(65),
        "z".repeat(64),
        T1_PACKAGE_SIGNER_SHA256.to_uppercase(),
    ] {
        assert!(RecipientPolicy::recognize_sha256(&value).is_err());
    }
}
