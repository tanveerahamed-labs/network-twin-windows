use super::*;
use twin_runtime::recipient_trust::Report;

pub(super) fn recipient(ui: &mut Ui, title: &str, report: &Report) {
    ui.label(headline(title, 16.));
    text(
        ui,
        small(format!("{} · {}", report.audience, report.purpose)),
    );
    if report.signature_valid {
        badge(ui, "Signature valid", BRAND, ICE);
    } else {
        badge(ui, "Signature invalid", RED, WARM);
    }
    if report.signer_recognized {
        badge(ui, "Signer recognized", BRAND, ICE);
    } else {
        badge(ui, "Signer unrecognized", AMBER, WARM);
    }
    ui.separator();
    if report.trusted_handover {
        ui.label(headline("Trusted for this exercise", 16.).color(BRAND));
    } else {
        ui.label(headline("Trust withheld", 16.).color(AMBER));
    }
    digest(ui, "Verified evidence SHA-256", &report.evidence_sha256);
}

pub(super) fn fingerprints(ui: &mut Ui, before: &Report, after: &Report) {
    for (field, a, b) in [
        (
            "Public signer key",
            &before.signer_sha256,
            &after.signer_sha256,
        ),
        (
            "Package signature",
            &before.signature_sha256,
            &after.signature_sha256,
        ),
        ("Manifest", &before.manifest_sha256, &after.manifest_sha256),
        ("Source", &before.source_sha256, &after.source_sha256),
        ("Question", &before.question_sha256, &after.question_sha256),
        (
            "Computed result",
            &before.computed_result_sha256,
            &after.computed_result_sha256,
        ),
    ] {
        if a == b {
            digest(ui, &format!("{field} · same before and after"), a);
        } else {
            digest(ui, &format!("{field} · before"), a);
            digest(ui, &format!("{field} · after"), b);
        }
    }
}

pub(super) fn approval(ui: &mut Ui, side: &str, e: &sites::Evidence) {
    ui.horizontal_wrapped(|ui| {
        ui.label(headline(side, 16.));
        text(ui, mono(e.record_version));
    });
    ui.label(mono("covered_sites").color(INK));
    match e.covered_sites.as_deref() {
        None => {
            badge(ui, "Field missing", AMBER, WARM);
            ui.label(body("This approval says nothing about site coverage."));
        }
        Some([]) => {
            badge(ui, "Explicitly empty", INK, PAPER);
            text(ui, mono("[]").color(INK));
        }
        Some(sites) => {
            badge(ui, "Field present", BRAND, ICE);
            text(ui, mono(format!("[{}]", sites.join(", "))).color(INK));
        }
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for (label, verdict) in [("Review", e.decision), ("Approval", e.approval)] {
            let (fg, bg) = match verdict {
                Verdict::Clear => (BRAND, ICE),
                Verdict::Hold => (AMBER, WARM),
                Verdict::Block => (RED, WARM),
            };
            badge(ui, &format!("{label} · {}", verdict.label()), fg, bg);
        }
    });
    text(
        ui,
        small(format!(
            "{} counted votes · {} stale · {} rejected · {} waivers",
            e.counted_votes.len(),
            e.stale.len(),
            e.rejected.len(),
            e.waivers.len()
        )),
    );
    text(
        ui,
        small(format!(
            "Review evidence · ticks {} through {}",
            e.current.now_from, e.current.now_through
        )),
    );
    digest(ui, "Reviewed record", &e.record);
    ui.collapsing("Votes and dependency evidence", |ui| {
        for vote in &e.counted_votes {
            text(
                ui,
                small(format!(
                    "Counted · {} · {} · from {} until {}",
                    vote.reviewer, vote.id, vote.at, vote.until
                )),
            );
        }
        for (label, ids) in [
            ("Stale", &e.stale),
            ("Rejected", &e.rejected),
            ("Waived", &e.waivers),
            ("Revoked", &e.current.revoked),
        ] {
            if !ids.is_empty() {
                text(
                    ui,
                    small(format!("{label} · {}", ids.join(", "))).color(AMBER),
                );
            }
        }
        let current = &e.current;
        text(
            ui,
            body(format!(
                "Generation {} · ticks {} through {}",
                current.generation, current.now_from, current.now_through
            )),
        );
        for read in &current.reads {
            text(
                ui,
                small(format!(
                    "{} · revision {} · {} · observed {} · known {} · expires {}",
                    read.dependency,
                    read.revision,
                    read.evidence,
                    read.at,
                    read.known,
                    read.expires
                )),
            );
        }
    });
}
