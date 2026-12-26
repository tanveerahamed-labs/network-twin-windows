use super::{EXAMPLES, Input, Study, cloud, evaluate, example, multicast, workload};
use crate::{Assessment, Decision};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};

use Decision::{Block, Clear, Hold};

fn reason(report: &Assessment, id: &str) -> Result<Decision> {
    Ok(report
        .findings
        .iter()
        .find(|f| f.id == id)
        .context("Missing platform reason")?
        .decision)
}

fn metric<'a>(report: &'a Assessment, label: &str) -> Result<&'a str> {
    Ok(&report
        .metrics
        .iter()
        .find(|m| m.label == label)
        .context("Missing platform metric")?
        .value)
}

fn check_pointers(report: &Assessment, file: &Value) {
    let mut ids = BTreeSet::new();
    assert!(!report.findings.is_empty() && report.findings.len() <= 512);
    assert!(report.metrics.len() <= 20);
    for finding in &report.findings {
        assert!(ids.insert(&finding.id), "Repeated reason ID");
        assert!((1..=64).contains(&finding.witnesses.len()));
        let mut seen = BTreeSet::new();
        for path in &finding.witnesses {
            assert!(
                path.starts_with("/input/") && file.pointer(path).is_some(),
                "{path}"
            );
            assert!(seen.insert(path), "Repeated witness {path}");
        }
    }
    assert_eq!(
        Some(report.decision),
        report.findings.iter().map(|f| f.decision).max()
    );
}

fn checked(study: Study) -> Result<Assessment> {
    let input = Input { study };
    let report = evaluate(&input)?;
    check_pointers(&report, &json!({"input":input}));
    Ok(report)
}

fn tree(case: &multicast::Multicast) -> Result<Assessment> {
    checked(Study::Multicast(Box::new(case.clone())))
}

fn paths(case: &cloud::Cloud) -> Result<Assessment> {
    checked(Study::Cloud(Box::new(case.clone())))
}

fn service(case: &workload::Workload) -> Result<Assessment> {
    checked(Study::Workload(Box::new(case.clone())))
}

fn facts(mut report: Assessment) -> Assessment {
    for finding in &mut report.findings {
        finding.witnesses.clear();
    }
    report
}

fn wire(file: &Value) -> Result<Box<crate::Reading>> {
    let raw = serde_json::to_vec(file)?;
    let packet = crate::request(&raw, crate::Mode::Inspect, &[])?;
    let crate::Product::Review(reading) = crate::unpack(&crate::receive(&packet)?)? else {
        anyhow::bail!("Expected a platform review");
    };
    reading.validate(&raw)?;
    Ok(reading)
}

#[test]
fn expanded_ipv6_is_equivalent_but_anchors_commit_to_the_original_text() -> Result<()> {
    let mut file: Value =
        serde_json::from_slice(&crate::make_example("platform", "receiver-at-minimum")?)?;
    let target = "/input/study/multicast/target";
    let scopes = [
        target,
        "/input/study/multicast/control/scope",
        "/input/study/multicast/samples/0/scope",
    ];
    for path in scopes {
        let scope = file.pointer_mut(path).context("scope")?;
        scope["source"] = json!("2001:db8::9");
        scope["group"] = json!("ff3e::1");
    }
    let canonical = wire(&file)?;
    assert_eq!(canonical.assessment.decision, Clear);
    for path in scopes {
        let scope = file.pointer_mut(path).context("scope")?;
        scope["source"] = json!("2001:0DB8:0000:0000:0000:0000:0000:0009");
        scope["group"] = json!("FF3E:0000:0000:0000:0000:0000:0000:0001");
    }
    let expanded = wire(&file)?;
    assert_eq!(canonical.assessment, expanded.assessment);
    assert_ne!(canonical.source, expanded.source);
    let raw_target = serde_json::to_vec(file.pointer(target).context("target")?)?;
    assert!(
        expanded.anchors.iter().any(|anchor| {
            anchor.pointer == target && anchor.sha256 == crate::digest(&raw_target)
        })
    );
    for invalid in [
        json!("2001:db8:::9"),
        json!("2001:db8::9%zone"),
        json!([192, 0, 2, 9]),
        json!({"V6":"2001:db8::9"}),
    ] {
        let mut bad = file.clone();
        bad.pointer_mut(target).context("target")?["source"] = invalid;
        assert!(matches!(wire(&bad), Err(e) if e.is::<crate::Rejected>()));
    }
    *file.pointer_mut(target).context("target")? =
        json!(["2001:db8::9", "ff3e::1", "red", "studio-4", 100, 160]);
    assert!(matches!(wire(&file), Err(e) if e.is::<crate::Rejected>()));
    Ok(())
}

#[test]
fn workload_wire_normalizes_address_text_only_and_preserves_uid_spelling() -> Result<()> {
    let mut file: Value =
        serde_json::from_slice(&crate::make_example("platform", "repeated-endpoint")?)?;
    let slices = &mut file["input"]["study"]["workload"]["slices"];
    slices[0]["endpoints"][0]["uid"] = json!("2001:0DB8:0:0:0:0:0:1");
    slices[1]["endpoints"][0]["uid"] = json!("2001:db8::1");
    slices[1]["endpoints"][0]["address"] = json!("2001:0DB8:0:0:0:0:0:2");
    let supported = wire(&file)?;
    assert_eq!(supported.assessment.decision, Clear);
    assert_eq!(metric(&supported.assessment, "Eligible incarnations")?, "2");
    file["input"]["study"]["workload"]["slices"][1]["endpoints"][0]["address"] =
        json!("0000:0000:0000:0000:0000:FFFF:C000:0201");
    let collision = wire(&file)?;
    assert_eq!(reason(&collision.assessment, "workload-conflict")?, Hold);
    assert_eq!(metric(&collision.assessment, "Eligible incarnations")?, "0");
    Ok(())
}

#[test]
fn mapped_ipv4_multicast_uses_one_family_for_validation_and_scope_matching() -> Result<()> {
    let mut case = multicast::example("receiver-at-minimum");
    let native = tree(&case)?;
    case.target.source = "::ffff:192.0.2.9".parse()?;
    case.control.as_mut().context("tree")?.scope.group = "::ffff:239.10.0.1".parse()?;
    case.samples[0].scope.source = "::ffff:c000:209".parse()?;
    assert_eq!(tree(&case)?, native);
    for field in 0..3 {
        let mut mixed = case.clone();
        let scope = match field {
            0 => &mut mixed.target,
            1 => &mut mixed.control.as_mut().context("tree")?.scope,
            _ => &mut mixed.samples[0].scope,
        };
        scope.source = "::ffff:192.0.2.9".parse()?;
        scope.group = "ff3e::1".parse()?;
        assert!(tree(&mixed).is_err());
    }
    case.target.source = "2001:db8::9".parse()?;
    case.target.group = "::ffff:239.10.0.1".parse()?;
    assert!(tree(&case).is_err());
    Ok(())
}

#[test]
fn example_documents_round_trip_and_explain_their_decisions() -> Result<()> {
    let mut slugs = BTreeSet::new();
    for &(slug, _) in EXAMPLES {
        assert!(slugs.insert(slug));
        let input = example(slug)?;
        let file = json!({"format":"ntwin-extend/1","kind":"platform","input":input});
        let parsed: Input = serde_json::from_value(file["input"].clone())?;
        let report = evaluate(&parsed)?;
        let expected = match slug {
            "receiver-at-minimum" | "separate-paths" | "draining-replacement" => Clear,
            "receiver-shortfall" | "shared-tunnel" | "repeated-endpoint" => Block,
            _ => Hold,
        };
        assert_eq!(report.decision, expected, "{slug}");
        assert_eq!(report, evaluate(&input)?);
        check_pointers(&report, &file);
    }
    assert!(example("unknown").is_err());
    Ok(())
}

#[test]
fn unknown_fields_and_ambiguous_studies_are_shape_errors() -> Result<()> {
    let mut doc = serde_json::to_value(example("receiver-at-minimum")?)?;
    doc["study"]["multicast"]["samples"][0]["unexpected"] = json!(true);
    assert!(serde_json::from_value::<Input>(doc).is_err());
    let mut doc = serde_json::to_value(example("missing-slice")?)?;
    doc["study"]["workload"]["slices"][0]["scope"]["extra"] = json!(1);
    assert!(serde_json::from_value::<Input>(doc).is_err());
    let mut doc = serde_json::to_value(example("shared-tunnel")?)?;
    doc["study"]["cloud"]["observations"][0]["observer"] = json!("untyped");
    assert!(serde_json::from_value::<Input>(doc).is_err());
    let mut doc = serde_json::to_value(example("shared-tunnel")?)?;
    doc["study"]["workload"] = serde_json::to_value(workload::example("missing-slice"))?;
    assert!(serde_json::from_value::<Input>(doc).is_err());
    Ok(())
}

#[test]
fn absent_fields_cite_existing_parent_objects() -> Result<()> {
    for (slug, key, omitted) in [
        (
            "receiver-at-minimum",
            "multicast",
            vec!["control", "criterion"],
        ),
        (
            "draining-replacement",
            "workload",
            vec!["inventory_complete"],
        ),
    ] {
        let mut file = json!({"input":example(slug)?});
        let object = file["input"]["study"][key]
            .as_object_mut()
            .context("Object expected")?;
        for field in omitted {
            object.remove(field);
        }
        let report = evaluate(&serde_json::from_value(file["input"].clone())?)?;
        assert_eq!(report.decision, Hold);
        check_pointers(&report, &file);
    }
    Ok(())
}

#[test]
fn r43_preserves_the_tree_when_delivery_is_unknown() -> Result<()> {
    let case = multicast::example("joined-no-receiver");
    let report = tree(&case)?;
    assert_eq!(reason(&report, "multicast-control")?, Clear);
    assert_eq!(reason(&report, "multicast-owner")?, Clear);
    assert_eq!(reason(&report, "multicast-receiver")?, Hold);
    assert_eq!(reason(&report, "multicast-criterion")?, Hold);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.detail.contains("Joined yes")
                && f.detail.contains("edge-a")
                && f.detail.contains("link-3"))
    );
    Ok(())
}

#[test]
fn receiver_identity_interval_source_group_and_instance_must_all_match() -> Result<()> {
    let base = multicast::example("receiver-at-minimum");
    for field in 0..9 {
        let mut case = base.clone();
        let sample = &mut case.samples[0];
        match field {
            0 => sample.observer = Some("nearby-probe".into()),
            1 => sample.scope.receiver = Some("studio-8".into()),
            2 => sample.scope.start += 1,
            3 => sample.scope.end += 1,
            4 => sample.scope.instance = "other".into(),
            5 => sample.scope.source = [192, 0, 2, 88].into(),
            6 => sample.scope.group = [239, 0, 0, 8].into(),
            7 => sample.packets = None,
            _ => sample.complete = Some(false),
        }
        let report = tree(&case)?;
        assert_eq!(reason(&report, "multicast-receiver")?, Hold, "{field}");
        assert_eq!(report.decision, Hold, "{field}");
    }
    Ok(())
}

#[test]
fn no_owner_or_named_receiver_means_no_criterion() -> Result<()> {
    for field in 0..4 {
        let mut case = multicast::example("receiver-shortfall");
        match field {
            0 => case.criterion = None,
            1 => case.criterion.as_mut().context("criterion")?.owner = None,
            2 => {
                case.criterion
                    .as_mut()
                    .context("criterion")?
                    .minimum_packets = None
            }
            _ => {
                case.target.receiver = None;
                case.samples[0].scope.receiver = None;
                case.samples[0].observer = None;
            }
        }
        let report = tree(&case)?;
        assert_eq!(report.decision, Hold);
        assert_eq!(reason(&report, "multicast-criterion")?, Hold);
    }
    Ok(())
}

#[test]
fn positive_delivery_cannot_fill_a_control_gap() -> Result<()> {
    for field in 0..5 {
        let mut case = multicast::example("receiver-at-minimum");
        let control = case.control.as_mut().context("tree")?;
        match field {
            0 => control.upstream = None,
            1 => control.rpf = Some(false),
            2 => control.joined = None,
            3 => control.outgoing = Some(vec![]),
            _ => control.scope.instance = "blue".into(),
        }
        let report = tree(&case)?;
        assert_eq!(reason(&report, "multicast-control")?, Hold);
        assert_eq!(reason(&report, "multicast-criterion")?, Clear);
        assert_eq!(report.decision, Hold);
    }
    Ok(())
}

#[test]
fn observed_zero_survives_missing_control_and_contradictory_totals() -> Result<()> {
    let mut case = multicast::example("receiver-at-minimum");
    case.control = None;
    let mut failed = case.samples[0].clone();
    failed.id = "loss".into();
    failed.packets = Some(0);
    case.samples.push(failed);
    let report = tree(&case)?;
    assert_eq!(report.decision, Block);
    assert_eq!(reason(&report, "multicast-control")?, Hold);
    assert_eq!(reason(&report, "multicast-conflict")?, Hold);
    assert_eq!(reason(&report, "multicast-criterion")?, Block);
    case.samples.reverse();
    assert_eq!(facts(report), facts(tree(&case)?));
    Ok(())
}

#[test]
fn complete_receiver_totals_are_never_added_or_averaged() -> Result<()> {
    let mut case = multicast::example("receiver-shortfall");
    let mut repeat = case.samples[0].clone();
    repeat.id = "copy".into();
    case.samples.push(repeat);
    assert_eq!(tree(&case)?.decision, Block);
    case.samples[0].packets = Some(600);
    case.samples[1].packets = Some(610);
    assert_eq!(tree(&case)?.decision, Hold);
    case.samples[1].complete = Some(false);
    assert_eq!(tree(&case)?.decision, Hold);
    case.samples[1].scope.instance = "irrelevant".into();
    assert_eq!(tree(&case)?.decision, Clear);
    Ok(())
}

#[test]
fn ipv6_maximum_count_and_last_possible_second_are_supported() -> Result<()> {
    let mut case = multicast::example("receiver-at-minimum");
    case.target.start = u64::MAX - 1;
    case.target.end = u64::MAX;
    case.target.source = "2001:db8::8".parse()?;
    case.target.group = "ff3e::8".parse()?;
    case.samples[0].scope.clone_from(&case.target);
    case.control
        .as_mut()
        .context("tree")?
        .scope
        .clone_from(&case.target);
    case.criterion
        .as_mut()
        .context("criterion")?
        .minimum_packets = Some(u64::MAX);
    case.samples[0].packets = Some(u64::MAX);
    assert_eq!(tree(&case)?.decision, Clear);
    Ok(())
}

#[test]
fn multicast_rejects_invalid_individual_sources_including_mapped_ipv4() -> Result<()> {
    for source in [
        "0.0.0.0",
        "239.10.0.1",
        "255.255.255.255",
        "::",
        "ff3e::2",
        "::ffff:0.0.0.0",
        "::ffff:239.10.0.1",
        "::ffff:255.255.255.255",
    ] {
        let mut case = multicast::example("receiver-at-minimum");
        case.target.source = source.parse()?;
        if case.target.source.is_ipv6() {
            case.target.group = "ff3e::1".parse()?;
        }
        case.samples[0].scope.clone_from(&case.target);
        case.control
            .as_mut()
            .context("tree")?
            .scope
            .clone_from(&case.target);
        assert!(tree(&case).is_err(), "{source}");
    }
    Ok(())
}

#[test]
fn invalid_intervals_addresses_identifiers_and_limits_are_errors() -> Result<()> {
    for field in 0..10 {
        let mut case = multicast::example("receiver-at-minimum");
        match field {
            0 => case.target.end = case.target.start,
            1 => case.target.source = case.target.group,
            2 => case.target.group = case.target.source,
            3 => case.target.source = IpAddr::V6(Ipv6Addr::LOCALHOST),
            4 => {
                case.criterion
                    .as_mut()
                    .context("criterion")?
                    .minimum_packets = Some(0)
            }
            5 => case.samples[0].id = "bad id".into(),
            6 => case.samples.push(case.samples[0].clone()),
            7 => {
                case.control.as_mut().context("tree")?.outgoing =
                    Some(vec!["one".into(), "one".into()])
            }
            8 => case.samples[0].observer = Some("a".repeat(65)),
            _ => case.samples = vec![case.samples[0].clone(); 49],
        }
        assert!(tree(&case).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn every_declared_device_field_is_material() -> Result<()> {
    for field in 0..18 {
        let mut case = cloud::example("separate-paths");
        let row = &mut case.observations[1];
        match field {
            0 => row.scope.provider = None,
            1 => row.scope.account = None,
            2 => row.scope.region = None,
            3 => row.scope.zone = None,
            4 => row.scope.network = None,
            5 => row.scope.resource = None,
            6 => row.scope.incarnation = None,
            7 => row.scope.nic = None,
            8 => row.scope.attachment = None,
            9 => row.scope.revision = None,
            10 => row.complete = Some(false),
            11 => row.permitted = Some(false),
            12 => row.effective_route = None,
            13 => row.route_policy = None,
            14 => row.interface_security = None,
            15 => row.overlay = None,
            16 => row.tunnel = None,
            _ => row.underlay = None,
        }
        let report = paths(&case)?;
        assert_eq!(reason(&report, "cloud-fallback")?, Hold, "{field}");
        assert_eq!(reason(&report, "cloud-diversity")?, Hold, "{field}");
        assert_eq!(report.decision, Hold);
    }
    Ok(())
}

#[test]
fn unreadable_device_claims_do_not_establish_denials_or_shared_dependencies() -> Result<()> {
    for permitted in [None, Some(false)] {
        for claim in 0..5 {
            let mut case = cloud::example("separate-paths");
            let primary = case.observations[0].clone();
            let row = &mut case.observations[1];
            row.permitted = permitted;
            row.effective_route = Some("unverified-route".into());
            match claim {
                0 => row.route_policy = Some(false),
                1 => row.interface_security = Some(false),
                2 => row.overlay = primary.overlay,
                3 => row.tunnel = primary.tunnel,
                _ => row.underlay = primary.underlay,
            }
            let report = paths(&case)?;
            assert_eq!(report.decision, Hold);
            assert_eq!(reason(&report, "cloud-fallback")?, Hold);
            assert_eq!(reason(&report, "cloud-diversity")?, Hold);
            assert_eq!(metric(&report, "Fallback device matches")?, "0");
            assert_eq!(metric(&report, "Shared dependencies")?, "0");
            assert!(report.next.contains("read authority"));
            assert!(!report.summary.contains("denies"));
            assert!(
                report
                    .findings
                    .iter()
                    .all(|f| !f.detail.contains("unverified-route"))
            );
        }
    }
    Ok(())
}

#[test]
fn read_authority_precedes_conflict_comparison_for_device_and_controller() -> Result<()> {
    for observer in [cloud::Observer::Device, cloud::Observer::Controller] {
        let mut case = cloud::example("separate-paths");
        let mut extra = case.observations[1].clone();
        extra.id = "uncertain".into();
        extra.observer = observer;
        extra.permitted = None;
        extra.route_policy = Some(false);
        extra.tunnel.clone_from(&case.observations[0].tunnel);
        case.observations.push(extra);
        let report = paths(&case)?;
        assert_eq!(report.decision, Hold);
        assert_eq!(metric(&report, "Fallback device matches")?, "1");
        assert_eq!(metric(&report, "Shared dependencies")?, "0");
        assert!(report.findings.iter().all(|f| f.id != "cloud-conflict"));
        case.observations.reverse();
        assert_eq!(facts(report), facts(paths(&case)?));
        case.observations[0].permitted = Some(true);
        let readable = paths(&case)?;
        assert_eq!(reason(&readable, "cloud-conflict")?, Hold);
        // The policy disagreement is not a proven deny. A device observation
        // of the same tunnel on both legs separately defeats diversity.
        assert!(!readable.summary.contains("denies"));
        if observer == cloud::Observer::Device {
            assert_eq!(reason(&readable, "cloud-fallback")?, Hold);
            assert_eq!(reason(&readable, "cloud-diversity")?, Block);
        }
        assert_eq!(
            readable.decision,
            if observer == cloud::Observer::Device {
                Block
            } else {
                Hold
            }
        );
    }
    Ok(())
}

#[test]
fn authorized_partial_evidence_can_block_independently_of_missing_authority() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    let mut partial = case.observations[1].clone();
    partial.id = "partial".into();
    partial.complete = None;
    partial.effective_route = None;
    partial.interface_security = None;
    partial.route_policy = Some(false);
    partial.tunnel = None;
    case.observations[1].permitted = Some(false);
    case.observations[1].tunnel = Some("t1".into());
    case.observations.push(partial);
    let denial = paths(&case)?;
    assert_eq!(denial.decision, Block);
    assert_eq!(reason(&denial, "cloud-fallback")?, Block);
    assert_eq!(reason(&denial, "cloud-diversity")?, Hold);
    assert_eq!(metric(&denial, "Shared dependencies")?, "0");
    assert!(denial.findings.iter().any(|f| f.id == "cloud-fallback"
        && f.detail.contains("read authority")
        && f.detail.contains("partial")));
    case.observations[2].route_policy = None;
    case.observations[2].tunnel = Some("t1".into());
    let overlap = paths(&case)?;
    assert_eq!(overlap.decision, Block);
    assert_eq!(reason(&overlap, "cloud-fallback")?, Hold);
    assert_eq!(reason(&overlap, "cloud-diversity")?, Block);
    let proof = overlap
        .findings
        .iter()
        .find(|f| f.id == "cloud-diversity")
        .context("diversity")?;
    assert!(
        proof
            .witnesses
            .iter()
            .any(|p| p.ends_with("/observations/0"))
    );
    assert!(
        proof
            .witnesses
            .iter()
            .any(|p| p.ends_with("/observations/2"))
    );
    assert!(
        proof
            .witnesses
            .iter()
            .all(|p| !p.ends_with("/observations/1"))
    );
    case.observations.reverse();
    assert_eq!(facts(overlap), facts(paths(&case)?));
    Ok(())
}

#[test]
fn current_failure_and_authority_gaps_remain_separate_across_lanes() -> Result<()> {
    let mut case = cloud::example("shared-tunnel");
    case.observations[0].permitted = None;
    case.observations[1].complete = Some(false);
    case.observations[1].interface_security = Some(false);
    let report = paths(&case)?;
    assert_eq!(report.decision, Block);
    assert_eq!(reason(&report, "cloud-primary")?, Hold);
    assert_eq!(reason(&report, "cloud-fallback")?, Block);
    assert_eq!(reason(&report, "cloud-diversity")?, Hold);
    assert_eq!(metric(&report, "Shared dependencies")?, "0");
    Ok(())
}

#[test]
fn stale_scope_ignores_authority_and_an_ambiguous_scope_cannot_prove_failure() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    let mut other = case.observations[1].clone();
    other.id = "old".into();
    other.permitted = Some(false);
    other.scope.revision = Some("v6".into());
    other.route_policy = Some(false);
    other.tunnel.clone_from(&case.observations[0].tunnel);
    case.observations.push(other);
    assert_eq!(paths(&case)?.decision, Clear);
    case.observations[2].scope.revision = None;
    for permitted in [Some(false), None, Some(true)] {
        case.observations[2].permitted = permitted;
        let report = paths(&case)?;
        assert_eq!(report.decision, Hold);
        assert_eq!(reason(&report, "cloud-fallback")?, Hold);
        assert_eq!(metric(&report, "Shared dependencies")?, "0");
        assert!(report.findings.iter().all(|f| f.id != "cloud-conflict"));
    }
    Ok(())
}

#[test]
fn a_shared_failure_dependency_survives_unrelated_gaps() -> Result<()> {
    for layer in 0..3 {
        let mut case = cloud::example("separate-paths");
        let first = case.observations[0].clone();
        let fallback = &mut case.observations[1];
        match layer {
            0 => fallback.overlay = first.overlay,
            1 => fallback.tunnel = first.tunnel,
            _ => fallback.underlay = first.underlay,
        }
        fallback.complete = Some(false);
        let report = paths(&case)?;
        assert_eq!(reason(&report, "cloud-fallback")?, Hold);
        assert_eq!(reason(&report, "cloud-diversity")?, Block);
        assert_eq!(report.decision, Block);
    }
    Ok(())
}

#[test]
fn identical_fully_named_targets_block_even_without_device_evidence() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    case.primary.clone_from(&case.fallback);
    case.observations.clear();
    let report = paths(&case)?;
    assert_eq!(reason(&report, "cloud-primary")?, Hold);
    assert_eq!(reason(&report, "cloud-diversity")?, Block);
    case.primary.account = None;
    case.fallback.account = None;
    assert_eq!(paths(&case)?.decision, Hold);
    Ok(())
}

#[test]
fn distinct_attachments_can_have_local_revisions_but_one_attachment_is_not_two_paths() -> Result<()>
{
    for (slug, expected) in [("separate-paths", Clear), ("shared-tunnel", Block)] {
        let mut case = cloud::example(slug);
        case.fallback.revision = Some("v8".into());
        case.observations[1].scope.clone_from(&case.fallback);
        let distinct = paths(&case)?;
        assert_eq!(reason(&distinct, "cloud-diversity")?, expected);
        assert_eq!(distinct.decision, expected);

        case.fallback.clone_from(&case.primary);
        case.fallback.revision = Some("v8".into());
        case.observations[1].scope.clone_from(&case.fallback);
        let versions = paths(&case)?;
        assert_eq!(versions.decision, Hold);
        assert_eq!(reason(&versions, "cloud-primary")?, Clear);
        assert_eq!(reason(&versions, "cloud-fallback")?, Clear);
        assert_eq!(reason(&versions, "cloud-diversity")?, Hold);
        assert_eq!(metric(&versions, "Shared dependencies")?, "unverified");
        assert!(versions.summary.contains("same attachment"));
        assert!(versions.findings.iter().all(|f| f.id != "cloud-conflict"));
        case.observations.reverse();
        assert_eq!(facts(versions), facts(paths(&case)?));
        case.observations[0].route_policy = Some(false);
        let denied = paths(&case)?;
        assert_eq!(denied.decision, Block);
        assert_eq!(reason(&denied, "cloud-fallback")?, Block);
        assert_eq!(reason(&denied, "cloud-diversity")?, Hold);
        assert!(denied.findings.iter().all(|f| f.id != "cloud-conflict"));
    }
    Ok(())
}

#[test]
fn same_revision_conflicts_cross_lanes_only_for_exact_authorized_claims() -> Result<()> {
    for observer in [cloud::Observer::Device, cloud::Observer::Controller] {
        let mut case = cloud::example("separate-paths");
        case.fallback.clone_from(&case.primary);
        let mut second = case.observations[0].clone();
        second.id = "peer".into();
        second.observer = observer;
        second.lane = cloud::Lane::Fallback;
        case.observations[1] = second;
        let aligned = paths(&case)?;
        assert_eq!(reason(&aligned, "cloud-diversity")?, Block);
        assert!(aligned.findings.iter().all(|f| f.id != "cloud-conflict"));
        case.observations[1].route_policy = Some(false);
        case.observations[1].complete = None;
        for permitted in [Some(false), None] {
            case.observations[1].permitted = permitted;
            let unreadable = paths(&case)?;
            assert!(unreadable.findings.iter().all(|f| f.id != "cloud-conflict"));
            assert_eq!(reason(&unreadable, "cloud-fallback")?, Hold);
        }
        case.observations[1].permitted = Some(true);
        case.observations[1].scope.revision = Some("old".into());
        let old = paths(&case)?;
        assert!(old.findings.iter().all(|f| f.id != "cloud-conflict"));
        let mut stale = case.observations[1].clone();
        stale.id = "stale".into();
        case.observations.push(stale);
        case.observations[1].scope.clone_from(&case.fallback);
        let conflict = paths(&case)?;
        assert_eq!(reason(&conflict, "cloud-diversity")?, Block);
        assert_eq!(reason(&conflict, "cloud-conflict")?, Hold);
        assert_eq!(reason(&conflict, "cloud-fallback")?, Hold);
        assert_eq!(conflict.decision, Block);
        assert!(!conflict.summary.contains("denies"));
        if observer == cloud::Observer::Device {
            for id in ["cloud-primary", "cloud-fallback"] {
                let lane = conflict
                    .findings
                    .iter()
                    .find(|f| f.id == id)
                    .context("lane")?;
                assert_eq!(lane.decision, Hold);
                for index in [0, 1] {
                    assert!(
                        lane.witnesses
                            .iter()
                            .any(|p| p.ends_with(&format!("/observations/{index}")))
                    );
                }
                // The fallback still explains its own stale observation.
                // The primary must never cite that row as a contradiction.
                assert_eq!(
                    lane.witnesses
                        .iter()
                        .any(|p| p.ends_with("/observations/2")),
                    id == "cloud-fallback"
                );
            }
        }
        let proof = conflict
            .findings
            .iter()
            .find(|f| f.id == "cloud-conflict")
            .context("conflict")?;
        assert_eq!(proof.witnesses.len(), 4);
        assert!(
            proof
                .witnesses
                .iter()
                .any(|p| p.ends_with("/observations/0"))
        );
        assert!(
            proof
                .witnesses
                .iter()
                .any(|p| p.ends_with("/observations/1"))
        );
        assert!(
            !proof
                .witnesses
                .iter()
                .any(|p| p.ends_with("/observations/2"))
        );
        case.observations.reverse();
        assert_eq!(facts(conflict), facts(paths(&case)?));
        // Keep the identical target and make the denial uncontested.
        case.observations[2].route_policy = None;
        let denied = paths(&case)?;
        assert_eq!(reason(&denied, "cloud-diversity")?, Block);
        assert_eq!(
            reason(&denied, "cloud-fallback")?,
            if observer == cloud::Observer::Device {
                Block
            } else {
                Hold
            }
        );
    }
    Ok(())
}

#[test]
fn controller_intent_alone_cannot_prove_or_disprove_installed_paths() -> Result<()> {
    let mut case = cloud::example("shared-tunnel");
    case.observations[0].observer = cloud::Observer::Controller;
    case.observations[0].interface_security = Some(false);
    let report = paths(&case)?;
    assert_eq!(reason(&report, "cloud-primary")?, Hold);
    assert_eq!(report.decision, Hold);
    assert_eq!(metric(&report, "Controller records")?, "1");
    assert_eq!(metric(&report, "Shared dependencies")?, "0");
    Ok(())
}

#[test]
fn device_conflict_holds_but_measured_denial_wins() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    let mut extra = case.observations[0].clone();
    extra.id = "intent".into();
    extra.observer = cloud::Observer::Controller;
    extra.tunnel = Some("different".into());
    case.observations.push(extra);
    let conflict = paths(&case)?;
    assert_eq!(reason(&conflict, "cloud-conflict")?, Hold);
    assert_eq!(conflict.decision, Hold);
    case.observations[2].observer = cloud::Observer::Device;
    assert_eq!(paths(&case)?.decision, Hold);
    case.observations[2].interface_security = Some(false);
    case.observations[1].scope.account = None;
    let disputed = paths(&case)?;
    assert_eq!(reason(&disputed, "cloud-primary")?, Hold);
    assert_eq!(reason(&disputed, "cloud-fallback")?, Hold);
    assert_eq!(reason(&disputed, "cloud-conflict")?, Hold);
    assert_eq!(disputed.decision, Hold);
    assert!(!disputed.summary.contains("denies"));
    let proof = disputed
        .findings
        .iter()
        .find(|f| f.id == "cloud-conflict")
        .unwrap();
    for i in [0, 2] {
        assert!(
            proof
                .witnesses
                .iter()
                .any(|p| p.ends_with(&format!("/observations/{i}")))
        );
    }
    case.observations.reverse();
    assert_eq!(facts(disputed), facts(paths(&case)?));
    // Both devices now agree that the route is denied. Their dispute on
    // interface security and the missing account remain in the same case.
    for index in [0, 2] {
        case.observations[index].route_policy = Some(false);
    }
    let report = paths(&case)?;
    assert_eq!(reason(&report, "cloud-primary")?, Block);
    assert_eq!(reason(&report, "cloud-fallback")?, Hold);
    assert_eq!(reason(&report, "cloud-conflict")?, Hold);
    assert_eq!(report.decision, Block);
    assert!(report.summary.contains("denies"));
    case.observations.reverse();
    assert_eq!(facts(report), facts(paths(&case)?));
    Ok(())
}

#[test]
fn an_intent_allow_does_not_cancel_an_effective_deny() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    let mut plan = case.observations[0].clone();
    plan.id = "planned".into();
    plan.observer = cloud::Observer::Controller;
    case.observations.push(plan);
    case.observations[0].route_policy = Some(false);
    let denied = paths(&case)?;
    assert_eq!(reason(&denied, "cloud-conflict")?, Hold);
    assert_eq!(reason(&denied, "cloud-primary")?, Block);
    assert_eq!(denied.decision, Block);
    case.observations.reverse();
    assert_eq!(facts(denied), facts(paths(&case)?));
    Ok(())
}

#[test]
fn repeated_device_votes_do_not_override_equal_authority_or_hide_another_denial() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    for n in 2..48 {
        let mut row = case.observations[0].clone();
        row.id = format!("copy-{n}");
        row.route_policy = Some(false);
        case.observations.push(row);
    }
    let disputed = paths(&case)?;
    assert_eq!(reason(&disputed, "cloud-primary")?, Hold);
    assert_eq!(disputed.decision, Hold);
    assert_eq!(
        disputed
            .findings
            .iter()
            .find(|f| f.id == "cloud-conflict")
            .unwrap()
            .witnesses
            .len(),
        49
    );
    case.observations.reverse();
    assert_eq!(facts(disputed), facts(paths(&case)?));
    for row in &mut case.observations {
        if row.lane == cloud::Lane::Primary {
            row.interface_security = None;
        }
    }
    case.observations[0].interface_security = Some(false);
    let denied = paths(&case)?;
    assert_eq!(reason(&denied, "cloud-conflict")?, Hold);
    assert_eq!(reason(&denied, "cloud-primary")?, Block);
    assert_eq!(denied.decision, Block);
    case.observations.reverse();
    assert_eq!(facts(denied), facts(paths(&case)?));
    Ok(())
}

#[test]
fn stale_and_other_account_records_do_not_override_the_requested_cut() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    let mut old = case.observations[1].clone();
    old.id = "old".into();
    old.route_policy = Some(false);
    old.scope.revision = Some("v6".into());
    old.tunnel.clone_from(&case.observations[0].tunnel);
    case.observations.push(old);
    assert_eq!(paths(&case)?.decision, Clear);
    case.observations[2].scope.revision = Some("v7".into());
    case.observations[2].scope.account = Some("other".into());
    assert_eq!(paths(&case)?.decision, Clear);
    case.observations.remove(1);
    assert_eq!(paths(&case)?.decision, Hold);
    Ok(())
}

#[test]
fn foreign_cloud_scope_precedes_gaps_and_cannot_substitute_for_an_expected_leg() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    let mut other = case.observations[1].clone();
    other.id = "foreign".into();
    other.scope.account = Some("different".into());
    other.scope.zone = None;
    other.route_policy = Some(false);
    other.tunnel.clone_from(&case.observations[0].tunnel);
    case.observations.push(other);
    for permitted in [None, Some(false), Some(true)] {
        case.observations[2].permitted = permitted;
        let report = paths(&case)?;
        assert_eq!(report.decision, Clear);
        assert_eq!(metric(&report, "Other scope or revision")?, "1");
        assert_eq!(metric(&report, "Shared dependencies")?, "0");
    }
    case.observations[2].scope.account = None;
    assert_eq!(paths(&case)?.decision, Hold);
    case.observations[2].scope.revision = Some("earlier".into());
    assert_eq!(paths(&case)?.decision, Clear);
    case.observations.remove(1);
    let missing = paths(&case)?;
    assert_eq!(missing.decision, Hold);
    assert_eq!(metric(&missing, "Fallback device matches")?, "0");
    Ok(())
}

#[test]
fn observation_bounds_and_malformed_ignored_data_are_checked() -> Result<()> {
    let mut case = cloud::example("separate-paths");
    for n in 2..48 {
        let mut extra = case.observations[0].clone();
        extra.id = format!("extra-{n}");
        case.observations.push(extra);
    }
    assert_eq!(paths(&case)?.decision, Clear);
    let mut extra = case.observations[0].clone();
    extra.id = "overflow".into();
    case.observations.push(extra);
    assert!(paths(&case).is_err());
    case.observations.pop();
    case.observations[0].scope.account = None;
    case.observations[0].scope.revision = Some("".into());
    assert!(paths(&case).is_err());
    Ok(())
}

#[test]
fn distinct_incarnations_count_once_even_across_addresses() -> Result<()> {
    let mut case = workload::example("repeated-endpoint");
    let report = service(&case)?;
    assert_eq!(metric(&report, "Eligible incarnations")?, "1");
    assert_eq!(metric(&report, "Repeated sightings")?, "1");
    assert_eq!(report.decision, Block);
    case.slices[1].endpoints[0].address = Some("2001:db8::1".parse()?);
    assert_eq!(service(&case)?.decision, Block);
    case.slices[1].endpoints[0].uid = Some("other".into());
    assert_eq!(service(&case)?.decision, Clear);
    Ok(())
}

#[test]
fn address_reuse_by_a_replacement_differs_from_active_aliasing() -> Result<()> {
    let mut case = workload::example("draining-replacement");
    let report = service(&case)?;
    assert_eq!(report.decision, Clear);
    assert_eq!(metric(&report, "Eligible incarnations")?, "1");
    assert_eq!(metric(&report, "Draining incarnations")?, "1");
    assert_eq!(metric(&report, "Repeated sightings")?, "0");
    case.slices[0].endpoints[0].terminating = Some(false);
    let collision = service(&case)?;
    assert_eq!(reason(&collision, "workload-conflict")?, Hold);
    assert_eq!(metric(&collision, "Eligible incarnations")?, "0");
    case.slices[0].endpoints[0].address = Some("::ffff:192.0.2.1".parse()?);
    assert_eq!(service(&case)?.decision, Hold);
    Ok(())
}

#[test]
fn a_partial_address_sighting_still_belongs_to_its_active_uid() -> Result<()> {
    let mut case = workload::example("repeated-endpoint");
    case.slices[1].endpoints[0].uid = Some("u2".into());
    case.slices[1].endpoints[0].address = Some([192, 0, 2, 2].into());
    assert_eq!(service(&case)?.decision, Clear);
    let mut partial = case.slices[1].endpoints[0].clone();
    partial.terminating = None;
    partial.address = Some([192, 0, 2, 3].into());
    case.slices[0].endpoints.push(partial);
    let unrelated = service(&case)?;
    assert_eq!(unrelated.decision, Hold);
    assert_eq!(metric(&unrelated, "Eligible incarnations")?, "1");
    assert!(
        unrelated
            .findings
            .iter()
            .all(|f| f.id != "workload-conflict")
    );

    for address in ["192.0.2.1", "::ffff:192.0.2.1"] {
        case.slices[0].endpoints[1].address = Some(address.parse()?);
        let disputed = service(&case)?;
        assert_eq!(reason(&disputed, "workload-conflict")?, Hold);
        assert_eq!(reason(&disputed, "workload-minimum")?, Hold);
        assert_eq!(metric(&disputed, "Eligible incarnations")?, "0");
        assert_eq!(metric(&disputed, "Incomplete sightings")?, "1");
        let mut reversed = case.clone();
        reversed.slices[0].endpoints.reverse();
        reversed.slices.reverse();
        assert_eq!(facts(disputed), facts(service(&reversed)?));
    }
    case.slices[1].endpoints[0].terminating = Some(true);
    let draining = service(&case)?;
    assert_eq!(draining.decision, Hold);
    assert_eq!(metric(&draining, "Eligible incarnations")?, "1");
    assert!(
        draining
            .findings
            .iter()
            .all(|f| f.id != "workload-conflict")
    );
    case.slices[0].endpoints[1].terminating = Some(true);
    case.minimum_ready = 1;
    assert_eq!(service(&case)?.decision, Clear);
    Ok(())
}

#[test]
fn conflicting_uid_states_are_quarantined_without_last_writer_wins() -> Result<()> {
    let mut case = workload::example("repeated-endpoint");
    case.slices[0].endpoints[0].terminating = Some(true);
    let report = service(&case)?;
    assert_eq!(report.decision, Hold);
    assert_eq!(reason(&report, "workload-conflict")?, Hold);
    assert_eq!(metric(&report, "Eligible incarnations")?, "0");
    assert_eq!(metric(&report, "Draining incarnations")?, "1");
    case.slices.reverse();
    case.expected_slices.reverse();
    assert_eq!(facts(report), facts(service(&case)?));
    Ok(())
}

#[test]
fn explicit_ineligibility_differs_from_incomplete_state() -> Result<()> {
    for field in 0..7 {
        let mut case = workload::example("draining-replacement");
        let row = &mut case.slices[1].endpoints[0];
        match field {
            0 => row.uid = None,
            1 => row.address = None,
            2 => row.selected = None,
            3 => row.ready = None,
            4 => row.terminating = None,
            5 => row.sidecar_ready = None,
            _ => row.policy_allows = None,
        }
        let report = service(&case)?;
        assert_eq!(report.decision, Hold);
        assert_eq!(metric(&report, "Eligible incarnations")?, "0");
        let mut case = workload::example("draining-replacement");
        let row = &mut case.slices[1].endpoints[0];
        match field {
            2 => row.selected = Some(false),
            3 => row.ready = Some(false),
            4 => row.terminating = Some(true),
            5 => row.sidecar_ready = Some(false),
            6 => row.policy_allows = Some(false),
            _ => continue,
        }
        assert_eq!(service(&case)?.decision, Block);
    }
    Ok(())
}

#[test]
fn incomplete_inventories_are_neither_positive_nor_negative_proof() -> Result<()> {
    for field in 0..10 {
        let mut case = workload::example("draining-replacement");
        let slice = &mut case.slices[0];
        match field {
            0 => slice.scope.cluster = Some("other".into()),
            1 => slice.scope.namespace = Some("other".into()),
            2 => slice.scope.service = Some("other".into()),
            3 => slice.scope.selector = Some("app=other".into()),
            4 => slice.scope.revision = Some("old".into()),
            5 => slice.scope.policy_generation = Some("old".into()),
            6 => slice.complete = Some(false),
            7 => case.inventory_complete = None,
            8 => case.target.cluster = None,
            _ => {
                case.expected_slices.remove(0);
            }
        }
        let report = service(&case)?;
        assert_eq!(reason(&report, "workload-coverage")?, Hold);
        assert_eq!(reason(&report, "workload-minimum")?, Hold);
        case.minimum_ready = 48;
        assert_eq!(service(&case)?.decision, Hold);
    }
    Ok(())
}

#[test]
fn unrelated_namespace_cannot_contribute_or_conflict() -> Result<()> {
    let mut case = workload::example("draining-replacement");
    let mut other = case.slices[1].clone();
    other.scope.namespace = Some("other".into());
    other.endpoints[0].ready = Some(false);
    case.slices.push(other);
    let report = service(&case)?;
    assert_eq!(report.decision, Clear);
    assert_eq!(metric(&report, "Eligible incarnations")?, "1");
    assert_eq!(metric(&report, "Other scopes")?, "1");
    Ok(())
}

#[test]
fn invalid_addresses_hold_without_adding_workload_capacity_or_false_aliases() -> Result<()> {
    for address in [
        "0.0.0.0",
        "239.10.0.1",
        "255.255.255.255",
        "::",
        "ff3e::1",
        "::ffff:0.0.0.0",
        "::ffff:239.10.0.1",
        "::ffff:255.255.255.255",
    ] {
        let mut case = workload::example("draining-replacement");
        let invalid: IpAddr = address.parse()?;
        case.slices[1].endpoints[0].address = Some(invalid);
        let report = service(&case)?;
        assert_eq!(report.decision, Hold, "{address}");
        assert_eq!(reason(&report, "workload-incarnations")?, Hold);
        assert_eq!(metric(&report, "Eligible incarnations")?, "0");
        assert_eq!(metric(&report, "Incomplete sightings")?, "1");
        assert!(report.next.contains("individual address"));
        case.slices[0].endpoints[0].terminating = Some(false);
        let mixed = service(&case)?;
        assert_eq!(mixed.decision, Hold);
        assert_eq!(metric(&mixed, "Eligible incarnations")?, "1");
        case.slices[0].endpoints[0].address = Some(invalid);
        let invalid_pair = service(&case)?;
        assert_eq!(invalid_pair.decision, Hold);
        assert_eq!(metric(&invalid_pair, "Eligible incarnations")?, "0");
        assert!(
            invalid_pair
                .findings
                .iter()
                .all(|f| f.id != "workload-conflict")
        );
    }
    Ok(())
}

#[test]
fn known_foreign_namespace_excludes_a_partial_slice_before_address_checks() -> Result<()> {
    let mut case = workload::example("draining-replacement");
    let mut other = case.slices[1].clone();
    other.scope.namespace = Some("foreign".into());
    other.scope.policy_generation = None;
    other.complete = Some(false);
    other.endpoints[0].address = Some("::ffff:239.10.0.1".parse()?);
    other.endpoints[0].ready = Some(false);
    case.slices.push(other);
    let report = service(&case)?;
    assert_eq!(report.decision, Clear);
    assert_eq!(metric(&report, "Other scopes")?, "1");
    assert_eq!(metric(&report, "Eligible incarnations")?, "1");
    assert_eq!(metric(&report, "Incomplete sightings")?, "0");
    case.slices[2].scope.namespace = None;
    assert_eq!(service(&case)?.decision, Hold);
    case.slices[2].scope.cluster = Some("foreign".into());
    assert_eq!(service(&case)?.decision, Clear);
    case.slices.remove(1);
    let missing = service(&case)?;
    assert_eq!(missing.decision, Hold);
    assert_eq!(metric(&missing, "Eligible incarnations")?, "0");
    Ok(())
}

#[test]
fn explicitly_empty_inventory_differs_from_an_absent_slice() -> Result<()> {
    let mut case = workload::example("missing-slice");
    case.slices.clear();
    assert_eq!(service(&case)?.decision, Hold);
    case.expected_slices.clear();
    let empty = service(&case)?;
    assert_eq!(empty.decision, Block);
    assert_eq!(metric(&empty, "Eligible incarnations")?, "0");
    case.inventory_complete = None;
    assert_eq!(service(&case)?.decision, Hold);
    Ok(())
}

#[test]
fn workload_bounds_and_duplicate_ids_fail_closed() -> Result<()> {
    for field in 0..6 {
        let mut case = workload::example("repeated-endpoint");
        match field {
            0 => case.minimum_ready = 0,
            1 => case.minimum_ready = 49,
            2 => case.slices.push(case.slices[0].clone()),
            3 => case.expected_slices.push("s1".into()),
            4 => case.slices[0].endpoints = vec![case.slices[0].endpoints[0].clone(); 48],
            _ => case.expected_slices = (0..25).map(|n| format!("s{n}")).collect(),
        }
        assert!(service(&case).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn intent_free_controller_rows_cannot_erase_independent_complete_device_paths() -> Result<()> {
    let mut example = cloud::example("separate-paths");
    let mut row = example.observations[0].clone();
    row.id = "empty-intent".into();
    row.observer = cloud::Observer::Controller;
    row.complete = None;
    row.effective_route = None;
    row.route_policy = None;
    row.interface_security = None;
    row.overlay = None;
    row.tunnel = None;
    row.underlay = None;
    for permitted in [None, Some(false), Some(true)] {
        row.permitted = permitted;
        example.observations.push(row.clone());
        let supported = paths(&example)?;
        assert_eq!(supported.decision, Clear);
        assert_eq!(metric(&supported, "Controller records")?, "1");
        assert_eq!(reason(&supported, "cloud-primary")?, Clear);
        assert_eq!(reason(&supported, "cloud-diversity")?, Clear);
        example.observations.pop();
    }
    let mut partial = row.clone();
    partial.scope.account = None;
    example.observations.push(partial);
    assert_eq!(paths(&example)?.decision, Hold);
    example.observations.pop();
    row.observer = cloud::Observer::Device;
    example.observations.push(row);
    assert_eq!(paths(&example)?.decision, Hold);
    Ok(())
}

// File validation must reject impossible address claims. Directly built
// domain objects still have the conservative exclusion checks above.
#[test]
fn an_explicit_endpoint_address_is_checked_at_ingress_before_any_scope_filter() -> Result<()> {
    let mut case = workload::example("draining-replacement");
    let mut other = case.slices[1].clone();
    other.scope.namespace = Some("foreign".into());
    case.slices.push(other);
    let mut file = json!({"format":crate::FORMAT,"kind":"platform","input":Input{study:Study::Workload(Box::new(case))}});
    for index in [1, 2] {
        let endpoint = format!("/input/study/workload/slices/{index}/endpoints/0/address");
        let saved = file.pointer(&endpoint).unwrap().clone();
        for value in [
            "",
            "example",
            "192.0.2.1/32",
            "0.0.0.0",
            "239.10.0.1",
            "255.255.255.255",
            "::",
            "ff02::1",
            "::ffff:0.0.0.0",
            "::ffff:239.10.0.1",
            "::ffff:255.255.255.255",
            "0000:0000:0000:0000:0000:FFFF:EF0A:0001",
            "::FFFF:FFFF:FFFF",
        ] {
            *file.pointer_mut(&endpoint).unwrap() = json!(value);
            let err = wire(&file).unwrap_err();
            assert!(err.is::<crate::Rejected>() && err.to_string().contains(&endpoint));
            assert!(err.to_string().contains("unicast IP address"));
        }
        *file.pointer_mut(&endpoint).unwrap() = saved;
        assert_eq!(wire(&file)?.assessment.decision, Clear);
    }
    Ok(())
}

#[test]
fn missing_endpoint_addresses_do_not_invent_identity_or_an_empty_service() -> Result<()> {
    let mut f: Value =
        serde_json::from_slice(&crate::make_example("platform", "draining-replacement")?)?;
    for omit in [false, true] {
        let row = f
            .pointer_mut("/input/study/workload/slices/1/endpoints/0")
            .unwrap()
            .as_object_mut()
            .unwrap();
        if omit {
            row.remove("address");
        } else {
            row.insert("address".into(), Value::Null);
        }
        let report = wire(&f)?.assessment;
        assert_eq!(report.decision, Hold);
        assert_eq!(reason(&report, "workload-minimum")?, Hold);
        assert_eq!(metric(&report, "Incomplete sightings")?, "1");
        assert_eq!(metric(&report, "Eligible incarnations")?, "0");
    }
    Ok(())
}
