//! Single, answer-free review. The input and report never write to the worker filesystem.
use anyhow::{Result, ensure};
use std::io::{Read, Write};
pub fn serve(i: &mut impl Read, o: &mut impl Write) -> Result<()> {
    let mut b = Vec::new();
    i.take((twin_scale::MAX_INPUT + 1) as u64)
        .read_to_end(&mut b)?;
    ensure!(!b.is_empty() && b.len() <= twin_scale::MAX_INPUT, "length");
    let d: serde_json::Value = twin_scale::strict(&b)?;
    ensure!(
        d.get("kind").and_then(serde_json::Value::as_str) == Some("capacity"),
        "only capacity questions here"
    );
    let answer = twin_scale::review(&b)?;
    ensure!(
        answer.source.as_deref() == Some(&twin_scale::digest(&b)) && !answer.withheld(),
        "unbound review"
    );
    let json = twin_scale::report_bytes(&answer)?;
    o.write_all(&json)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_receipt_includes_the_full_input_identity_only() {
        let data = twin_scale::example("capacity", "heavy-late").unwrap();
        let mut out = Vec::new();
        serve(&mut &data[..], &mut out).unwrap();
        assert_eq!(
            out,
            twin_scale::report_bytes(&twin_scale::review(&data).unwrap()).unwrap()
        );
        for data in [
            b"{}".to_vec(),
            twin_scale::example("procedure", "view").unwrap(),
            vec![b'a'; twin_scale::MAX_INPUT + 1],
        ] {
            let mut output = Vec::new();
            assert!(serve(&mut &data[..], &mut output).is_err());
            assert!(output.is_empty());
        }
    }
}
