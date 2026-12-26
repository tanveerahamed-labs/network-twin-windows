use super::*;
use p256::ecdsa::{SigningKey, signature::Signer};
use serde_json::json;
use std::io::Cursor;
use std::time::Duration;

// Only the test controller holds ephemeral signing keys. Test transcripts
// construct the literal wire message separately from the verifier.
struct Lab {
    authority: SigningKey,
    reader: SigningKey,
    engineer: SigningKey,
    owner: SigningKey,
}

impl Lab {
    fn new() -> Self {
        Self {
            authority: SigningKey::random(&mut OsRng),
            reader: SigningKey::random(&mut OsRng),
            engineer: SigningKey::random(&mut OsRng),
            owner: SigningKey::random(&mut OsRng),
        }
    }

    fn enrollment(&self) -> Value {
        let point =
            |key: &SigningKey| hex::encode(key.verifying_key().to_encoded_point(false).as_bytes());
        json!({
            "NTWIN_Q_AUTHORITY":point(&self.authority),
            "NTWIN_Q_READER":point(&self.reader),
            "NTWIN_Q_ENGINEER":point(&self.engineer),
            "NTWIN_Q_OWNER":point(&self.owner)
        })
    }

    fn keys(&self) -> Keys {
        Keys::parse(&serde_json::to_vec(&self.enrollment()).unwrap()).unwrap()
    }

    fn issue(&self, mut claim: Value, phase: usize, procedure: &[u8]) -> Value {
        let actor = match claim["grant"]["principal"].as_str().unwrap() {
            "reader" => &self.reader,
            "second_engineer" => &self.engineer,
            "change_owner" => &self.owner,
            _ => unreachable!(),
        };
        claim["grant"]["source"] = json!(twin_scale::digest(procedure));
        let body = serde_json::to_string(&claim).unwrap();
        let challenge = test_random(phase, 0);
        let sign = |key: &SigningKey, role: &str| {
            let text = [
                "ntwin-q-grant/1",
                role,
                ["open", "resume", "disclosure"][phase],
                &hex::encode(&challenge[..32]),
                &hex::encode(&challenge[32..]),
                &body,
            ]
            .join("\n");
            let signature: Signature = key.sign(text.as_bytes());
            hex::encode(signature.to_bytes())
        };
        json!({
            "claim":body,
            "authority":sign(&self.authority, "authority"),
            "recipient":sign(actor, "recipient"),
            "procedure":if phase == 0 { hex::encode(procedure) } else { String::new() }
        })
    }

    fn replies(&self, name: &str, procedure: &[u8]) -> [Value; 3] {
        std::array::from_fn(|i| self.issue(claim(name, i), i, procedure))
    }
}

fn test_random(phase: usize, variant: u8) -> [u8; 64] {
    let mut random = [10 + phase as u8; 64];
    random[32..].fill(20 + phase as u8);
    random[if variant < 128 { 0 } else { 32 }] ^= variant;
    random
}

fn claim(name: &str, i: usize) -> Value {
    let (principal, action) = match name {
        "view" => ("reader", "view"),
        "approve" => ("change_owner", "approve"),
        _ => ("second_engineer", "run"),
    };
    let step = if name == "guest-violation" {
        "guest"
    } else {
        "b"
    };
    let t = [5000, 5030, 5040][i];
    json!({
        "grant":{
            "principal":principal, "action":action, "tenant":1, "group":"west",
            "group_revision":4, "case_revision":7, "procedure_version":1,
            "selected_step":step, "policy_version":3, "issuer_version":2,
            "generation":6, "epoch":9, "scope":"orders-ingress/local-review/study",
            "source":"00".repeat(32), "start_s":5000, "end_s":5100,
            "last_trusted_s":5000, "max_offline_s":60
        },
        "now":{
            "earliest_s":t, "latest_s":t+1, "epoch":9, "generation":6,
            "issuer_valid":true, "continuous":true, "revoked":false, "erased":false,
            "immediate_revocation":false, "view_allowed":true, "action_allowed":true
        }
    })
}

fn interact(keys: Option<&Keys>, replies: &[Value; 3], variant: u8) -> Vec<u8> {
    let mut input = Vec::new();
    for reply in replies {
        serde_json::to_writer(&mut input, reply).unwrap();
        input.push(b'\n');
    }
    let mut output = Vec::new();
    let mut nonces = (0..3).map(|i| test_random(i, variant));
    exchange(&mut Cursor::new(input), &mut output, keys, || nonces.next()).unwrap();
    let mut lines = output.split_inclusive(|b| *b == b'\n');
    for (phase, expected) in PHASES.iter().enumerate() {
        let challenge: Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
        let random = test_random(phase, variant);
        assert_eq!(
            challenge,
            json!({
                "phase":expected,
                "authority_nonce":hex::encode(&random[..32]),
                "recipient_nonce":hex::encode(&random[32..])
            })
        );
    }
    let result = lines.next().unwrap().to_vec();
    assert!(lines.next().is_none());
    result
}

#[test]
fn recipient_gets_only_the_reevaluated_scoped_study() {
    let lab = Lab::new();
    let keys = lab.keys();
    for name in [
        "view",
        "missing-b",
        "restored-b",
        "contradiction",
        "guest-violation",
        "timer-only",
        "approve",
    ] {
        let bytes = twin_scale::example("procedure", name).unwrap();
        let result = interact(Some(&keys), &lab.replies(name, &bytes), 0);
        let actual: Value = serde_json::from_slice(&result).unwrap();
        let review = twin_scale::review(&bytes).unwrap();
        assert_eq!(
            actual,
            json!({
                "status":"released", "action":claim(name, 0)["grant"]["action"],
                "source":twin_scale::digest(&bytes), "digest":review.digest, "study":review.study
            }),
            "{name}"
        );
    }
}

#[test]
fn both_signatures_and_both_nonces_are_required_at_every_phase() {
    let lab = Lab::new();
    let keys = lab.keys();
    let bytes = twin_scale::example("procedure", "missing-b").unwrap();
    let original = lab.replies("missing-b", &bytes);
    assert_eq!(interact(None, &original, 0), WITHHELD);
    for changed in [1, 128] {
        assert_eq!(interact(Some(&keys), &original, changed), WITHHELD);
    }
    for i in 0..3 {
        let mut replay = original.clone();
        replay[i] = original[(i + 1) % 3].clone();
        assert_eq!(interact(Some(&keys), &replay, 0), WITHHELD);
        for signer in ["authority", "recipient"] {
            let mut forged = original.clone();
            forged[i][signer] = json!("00".repeat(64));
            assert_eq!(interact(Some(&keys), &forged, 0), WITHHELD);
        }
        let mut changed = original.clone();
        changed[i]["claim"] = json!(format!("{} ", original[i]["claim"].as_str().unwrap()));
        assert_eq!(interact(Some(&keys), &changed, 0), WITHHELD);
    }
    let mut enrollment = lab.enrollment();
    let reader = enrollment["NTWIN_Q_READER"].take();
    let engineer = enrollment["NTWIN_Q_ENGINEER"].take();
    enrollment["NTWIN_Q_ENGINEER"] = reader;
    enrollment["NTWIN_Q_READER"] = engineer;
    let swapped = Keys::parse(&serde_json::to_vec(&enrollment).unwrap()).unwrap();
    assert_eq!(interact(Some(&swapped), &original, 0), WITHHELD);
}

#[test]
fn signed_denials_cannot_be_repaired_by_later_success() {
    let lab = Lab::new();
    let keys = lab.keys();
    let bytes = twin_scale::example("procedure", "restored-b").unwrap();
    let original = lab.replies("restored-b", &bytes);
    for i in 0..3 {
        for (field, value) in [
            ("revoked", json!(true)),
            ("epoch", json!(8)),
            ("generation", json!(7)),
            ("view_allowed", json!(false)),
            ("action_allowed", json!(false)),
            ("issuer_valid", json!(false)),
            ("continuous", json!(false)),
            ("erased", json!(true)),
            ("immediate_revocation", json!(true)),
        ] {
            let mut denied = claim("restored-b", i);
            denied["now"][field] = value;
            let mut replies = original.clone();
            replies[i] = lab.issue(denied, i, &bytes);
            assert_eq!(interact(Some(&keys), &replies, 0), WITHHELD, "{i} {field}");
        }
    }
}

#[test]
fn every_role_has_one_operation_and_one_current_scope() {
    for (name, allowed) in [
        ("view", "view"),
        ("missing-b", "run"),
        ("approve", "approve"),
    ] {
        for action in ["view", "run", "approve"] {
            let mut delegated = claim(name, 1);
            delegated["grant"]["action"] = json!(action);
            assert_eq!(decode(&delegated).admits(Duration::ZERO), action == allowed);
        }
    }
    for (field, value) in [
        ("tenant", json!(2)),
        ("group", json!("east")),
        ("group_revision", json!(5)),
        ("case_revision", json!(8)),
        ("procedure_version", json!(2)),
        ("selected_step", json!("a")),
        ("policy_version", json!(2)),
        ("issuer_version", json!(3)),
        ("generation", json!(5)),
        ("epoch", json!(8)),
        ("scope", json!("orders-ingress/export/raw")),
    ] {
        let mut changed = claim("missing-b", 0);
        if matches!(field, "epoch" | "generation") {
            changed["now"][field] = value.clone();
        }
        changed["grant"][field] = value;
        assert!(!decode(&changed).admits(Duration::ZERO), "{field}");
    }
}

fn decode(value: &Value) -> Claim {
    object(&serde_json::to_vec(value).unwrap()).unwrap()
}

#[test]
fn trusted_interval_is_checked_at_both_ends_and_never_extended() {
    for (earliest, latest, end, age, elapsed, expected) in [
        (4999, 5000, 5100, 60, 0, false),
        (5000, 5000, 5100, 60, 0, true),
        (5002, 5001, 5100, 60, 0, false),
        (5000, 5059, 5100, 60, 0, true),
        (5000, 5059, 5100, 60, 1, false),
        (5000, 5060, 5100, 60, 0, false),
        (5000, 5019, 5020, 60, 0, true),
        (5000, 5020, 5020, 60, 0, false),
        (5000, 5000, 5100, 61, 0, false),
        (5000, 5000, 5100, 0, 0, false),
        (5000, 5000, 5100, 60, 30, false),
        (5000, u64::MAX, u64::MAX, 60, 1, false),
    ] {
        let mut test = claim("view", 0);
        test["now"]["earliest_s"] = json!(earliest);
        test["now"]["latest_s"] = json!(latest);
        test["grant"]["end_s"] = json!(end);
        test["grant"]["max_offline_s"] = json!(age);
        assert_eq!(decode(&test).admits(Duration::from_secs(elapsed)), expected);
    }
    let mut before_anchor = claim("view", 0);
    before_anchor["grant"]["last_trusted_s"] = json!(5001);
    assert!(!decode(&before_anchor).admits(Duration::ZERO));
    let mut interval = claim("view", 1);
    interval["now"]["latest_s"] = json!(5050);
    let previous = decode(&interval);
    for (earliest, latest) in [(5029, 5051), (5031, 5049)] {
        let mut later = claim("view", 2);
        later["now"]["earliest_s"] = json!(earliest);
        later["now"]["latest_s"] = json!(latest);
        assert!(!decode(&later).follows(&previous));
    }
}

#[test]
fn signed_replacement_cannot_change_evidence_action_or_refresh_age() {
    let lab = Lab::new();
    let keys = lab.keys();
    let first = twin_scale::example("procedure", "missing-b").unwrap();
    let next = twin_scale::example("procedure", "restored-b").unwrap();
    let original = lab.replies("missing-b", &first);
    let mut swapped = original.clone();
    swapped[0]["procedure"] = json!(hex::encode(&next));
    assert_eq!(interact(Some(&keys), &swapped, 0), WITHHELD);
    for i in 1..=2 {
        let mut altered = original.clone();
        altered[i] = lab.issue(claim("restored-b", i), i, &next);
        assert_eq!(interact(Some(&keys), &altered, 0), WITHHELD);
        altered[i] = original[i].clone();
        altered[i]["procedure"] = json!(hex::encode(&first));
        assert_eq!(interact(Some(&keys), &altered, 0), WITHHELD);
        let mut renewed = claim("missing-b", i);
        renewed["grant"]["last_trusted_s"] = json!(5010);
        altered[i] = lab.issue(renewed, i, &first);
        assert_eq!(interact(Some(&keys), &altered, 0), WITHHELD);
    }
    for name in [
        "view",
        "approve",
        "export",
        "revoked",
        "changed-step",
        "expired",
    ] {
        let other = twin_scale::example("procedure", name).unwrap();
        let replies = lab.replies("missing-b", &other);
        assert_eq!(interact(Some(&keys), &replies, 0), WITHHELD, "{name}");
    }
    let mut private: Value = serde_json::from_slice(&first).unwrap();
    private["input"]["handover"]["saved"]["progress"]["b"] = json!("pass");
    let offered = serde_json::to_vec(&private).unwrap();
    for invalid in [offered.as_slice(), b"UNKNOWN_SENTINEL".as_slice()] {
        assert_eq!(
            interact(Some(&keys), &lab.replies("missing-b", invalid), 0),
            WITHHELD
        );
    }
}

#[test]
fn unexpected_key_directory_and_request_shapes_fail_closed() {
    let lab = Lab::new();
    for replacement in [
        lab.enrollment()["NTWIN_Q_ENGINEER"].clone(),
        json!("04".to_owned() + &"00".repeat(64)),
        json!("03".to_owned() + &"00".repeat(32)),
        json!("04".to_owned() + &"FF".repeat(64)),
    ] {
        let mut enrollment = lab.enrollment();
        enrollment["NTWIN_Q_AUTHORITY"] = replacement;
        assert!(Keys::parse(&serde_json::to_vec(&enrollment).unwrap()).is_none());
    }
    assert!(Keys::parse(&vec![b' '; MAX_KEYS + 1]).is_none());
    assert!(object::<Reply>(br#"["claim","authority","recipient","procedure"]"#).is_none());
    assert!(
        object::<Reply>(
            br#"{"claim":"","cl\u0061im":"","authority":"","recipient":"","procedure":""}"#
        )
        .is_none()
    );
    assert!(
        object::<Reply>(br#"{"claim":"","authority":"","recipient":"","procedure":"","key":""}"#)
            .is_none()
    );
    let mut bad = claim("view", 0);
    bad["now"]["private"] = json!("UNKNOWN_SENTINEL");
    assert!(object::<Claim>(&serde_json::to_vec(&bad).unwrap()).is_none());
}

#[test]
fn framing_and_entropy_errors_disclose_nothing() {
    let mut overlong = vec![b' '; MAX_FRAME as usize];
    overlong.push(b'\n');
    for bytes in [Vec::new(), b"truncated".to_vec(), overlong] {
        let mut out = Vec::new();
        let mut input = Cursor::new(bytes);
        exchange(&mut input, &mut out, None, || Some(test_random(0, 0))).unwrap();
        assert!(input.position() <= MAX_FRAME);
        assert!(out.ends_with(WITHHELD));
        assert_eq!(out.iter().filter(|b| **b == b'\n').count(), 2);
    }
    let mut out = Vec::new();
    exchange(&mut Cursor::new(Vec::<u8>::new()), &mut out, None, || None).unwrap();
    assert_eq!(out, WITHHELD);
}
