//! Display only diagnostics that can be rebuilt from the file schema.
//! Rejected text can cross a process boundary. Never treat a generic error,
//! a filesystem path, or an arbitrary reader message as a UI instruction.

use super::{MAX_INPUT, Rejected};

pub(crate) const RULE_CHANGE: &str = "This saved record uses different rules. Reopen it in its original app. To assess the input here, open input.json and save a separate case.";
pub(crate) const ADDRESS_RULE: &str =
    "must be a unicast IP address. Use null for a missing observation.";
pub(crate) const NAME_RULE: &str =
    "Use an ASCII identifier of 1 to 48 letters, digits, dots, underscores or hyphens";

fn bounded(s: &str, end: usize) -> Option<usize> {
    let n = s.parse::<usize>().ok()?;
    (n < end && n.to_string() == s).then_some(n)
}

fn token_path(path: &str) -> Option<String> {
    let fields = path.split('/').collect::<Vec<_>>();
    match fields.as_slice() {
        [
            "",
            "input",
            "checks",
            n,
            field @ ("id" | "site" | "tenant" | "service"),
        ] => Some(format!("/input/checks/{}/{field}", bounded(n, 128)?)),
        ["", "input", "checks", n, "missed", m, "id"] => Some(format!(
            "/input/checks/{}/missed/{}/id",
            bounded(n, 128)?,
            bounded(m, 8)?
        )),
        ["", "input", "policy", lane @ ("sites" | "tenants"), n, "id"] => {
            Some(format!("/input/policy/{lane}/{}/id", bounded(n, 128)?))
        }
        ["", "input", "demand", "point"] => Some("/input/demand/point".into()),
        [
            "",
            "input",
            "demand",
            "counts",
            n,
            field @ ("site" | "tenant" | "service"),
        ] => Some(format!("/input/demand/counts/{}/{field}", bounded(n, 256)?)),
        _ => None,
    }
}

impl Rejected {
    /// A safe, bounded hint for a refused file. None means the caller
    /// should use its standard message for that operation.
    pub fn file_guidance(&self) -> Option<String> {
        let text = self.0.as_str();
        if text.len() > 300 || !text.is_ascii() {
            return None;
        }
        if text == RULE_CHANGE {
            return Some("Open this saved record in its original app. To assess it here, open input.json and save a separate case.".into());
        }
        if let Some(prefix) = text
            .strip_suffix(ADDRESS_RULE)
            .and_then(|s| s.strip_suffix(' '))
        {
            let parts = prefix.split('/').collect::<Vec<_>>();
            if let [
                "",
                "input",
                "study",
                "workload",
                "slices",
                slice,
                "endpoints",
                row,
                "address",
            ] = parts.as_slice()
            {
                return Some(format!(
                    "/input/study/workload/slices/{}/endpoints/{}/address {ADDRESS_RULE}",
                    bounded(slice, 24)?,
                    bounded(row, 48)?
                ));
            }
            return None;
        }
        let head = text.strip_suffix(NAME_RULE)?.strip_suffix(" bytes. ")?;
        let (path, length) = head.split_once(" contains ")?;
        let path = token_path(path)?;
        let length = bounded(length, MAX_INPUT + 1)?;
        let unit = if length == 1 { "byte" } else { "bytes" };
        Some(format!(
            "{path} contains {length} {unit}. Use 1 to 48 ASCII letters, digits, dots, underscores or hyphens."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_bounded_field_diagnostics_can_reach_the_status_strip() {
        let hint = |s: &str| Rejected(s.into()).file_guidance();
        assert!(hint(RULE_CHANGE).is_some_and(|t| t.contains("input.json")));
        for path in [
            "/input/checks/127/service",
            "/input/checks/0/id",
            "/input/checks/2/site",
            "/input/checks/4/tenant",
            "/input/checks/11/missed/7/id",
            "/input/policy/tenants/1/id",
            "/input/policy/sites/127/id",
            "/input/demand/point",
            "/input/demand/counts/255/site",
            "/input/demand/counts/2/tenant",
            "/input/demand/counts/23/service",
        ] {
            let raw = format!("{path} contains 52 bytes. {NAME_RULE}");
            let shown = hint(&raw).expect("supported field");
            assert_eq!(
                shown,
                format!(
                    "{path} contains 52 bytes. Use 1 to 48 ASCII letters, digits, dots, underscores or hyphens."
                )
            );
            assert!(hint(&format!("prefix{raw}")).is_none());
            assert!(hint(&format!("{raw}\nextra")).is_none());
        }
        let good = format!("/input/study/workload/slices/23/endpoints/47/address {ADDRESS_RULE}");
        assert_eq!(hint(&good).as_ref(), Some(&good));
        for altered in [
            good.replace("/23/", "/24/"),
            good.replace("/47/", "/48/"),
            good.replace("address", "unknown"),
            good.replace("/23/", "/023/"),
            format!("{good} "),
        ] {
            assert_eq!(hint(&altered), None);
        }
        for field in [
            r"C:\private\case.json",
            "/input/checks/01/site",
            "/input/checks/128/service",
            "/input/private",
            "/input/checks/-1/id",
            "/input/checks/0/id/extra",
            "/input/checks/0/missed/8/id",
            "/input/demand/counts/256/site",
            "/input/demand/point\n",
        ] {
            assert!(hint(&format!("{field} contains 52 bytes. {NAME_RULE}")).is_none());
        }
        for n in [
            "+1",
            "0002",
            "-1",
            "1048577",
            "18446744073709551616",
            "52 private",
            "2\n",
        ] {
            assert!(
                hint(&format!(
                    "/input/checks/0/service contains {n} bytes. {NAME_RULE}"
                ))
                .is_none()
            );
        }
    }
}
