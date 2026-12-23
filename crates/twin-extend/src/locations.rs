//! JSON source locations are collected in the import-free reader, before serde
//! could collapse duplicate object keys. No interpolation or general JSONPath.
use crate::MAX_INPUT;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

pub(crate) type Positions = BTreeMap<String, (u32, u32)>;
const MAX_DEPTH: usize = 32;
const MAX_VALUES: usize = 65_536;
const MAX_POINTER_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn scan(bytes: &[u8]) -> Result<Positions> {
    ensure!((1..=MAX_INPUT).contains(&bytes.len()), "input byte limit");
    std::str::from_utf8(bytes).context("expected UTF-8")?;
    let mut cursor = Cursor {
        bytes,
        at: 0,
        nodes: 0,
        pointer_bytes: 0,
        spans: BTreeMap::new(),
    };
    cursor.value(String::new(), 0)?;
    cursor.space();
    ensure!(cursor.at == bytes.len(), "unexpected trailing data");
    Ok(cursor.spans)
}
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
    nodes: usize,
    pointer_bytes: usize,
    spans: Positions,
}
impl Cursor<'_> {
    fn space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }
    fn take(&mut self, b: u8) -> bool {
        if self.bytes.get(self.at) == Some(&b) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Result<()> {
        ensure!(self.take(b'"'), "expected string");
        while let Some(&b) = self.bytes.get(self.at) {
            self.at += 1;
            match b {
                b'"' => return Ok(()),
                b'\\' => {
                    ensure!(self.at < self.bytes.len(), "truncated escape");
                    self.at += 1;
                }
                0..=31 => anyhow::bail!("control byte in JSON string"),
                _ => {}
            }
        }
        anyhow::bail!("truncated string")
    }
    fn value(&mut self, pointer: String, depth: usize) -> Result<()> {
        self.nodes += 1;
        self.pointer_bytes += pointer.len();
        ensure!(
            depth <= MAX_DEPTH
                && self.nodes <= MAX_VALUES
                && self.pointer_bytes <= MAX_POINTER_BYTES
                && pointer.len() <= 768,
            "input nesting or field limit"
        );
        self.space();
        let start = self.at;
        if self.take(b'{') {
            self.space();
            if !self.take(b'}') {
                loop {
                    self.space();
                    let begin = self.at;
                    self.string()?;
                    ensure!(self.at - begin <= 512, "field name too long");
                    let key: String = serde_json::from_slice(&self.bytes[begin..self.at])?;
                    ensure!(!key.chars().any(char::is_control), "control in field name");
                    let escaped = key.replace('~', "~0").replace('/', "~1");
                    self.space();
                    ensure!(self.take(b':'), "missing field separator");
                    self.value(format!("{pointer}/{escaped}"), depth + 1)?;
                    self.space();
                    if self.take(b'}') {
                        break;
                    }
                    ensure!(self.take(b','), "expected field or end");
                }
            }
        } else if self.take(b'[') {
            self.space();
            if !self.take(b']') {
                let mut ordinal = 0;
                loop {
                    self.value(format!("{pointer}/{ordinal}"), depth + 1)?;
                    ordinal += 1;
                    self.space();
                    if self.take(b']') {
                        break;
                    }
                    ensure!(self.take(b','), "expected item or end");
                }
            }
        } else if self.bytes.get(start) == Some(&b'"') {
            self.string()?;
        } else {
            // Full literal and numeric grammar are subsequently checked by serde_json.
            while let Some(b) = self.bytes.get(self.at) {
                if matches!(*b, b' ' | b'\n' | b'\r' | b'\t' | b']' | b'}' | b',') {
                    break;
                }
                self.at += 1;
            }
            ensure!(
                self.at > start && self.at - start <= 24,
                "invalid or oversized scalar"
            );
        }
        ensure!(
            self.spans
                .insert(pointer, (start as u32, self.at as u32))
                .is_none(),
            "duplicate JSON member"
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_positions_include_encoded_spelling() {
        let source = br#" { "a/b~" : [ 1 , "a\"b"  ], "empty" : {} } "#;
        let span = scan(source).unwrap();
        let (start, end) = span["/a~1b~0/1"];
        assert_eq!(&source[start as usize..end as usize], br#""a\"b""#);
    }
    #[test]
    fn ambiguous_trailing_and_too_deep_are_held() {
        for s in [
            r#"{"x":1,"\u0078":0}"#,
            r#"[1]true"#,
            r#"{"x":"abc\"}"#,
            r#"[5,]"#,
            r#"{"a":{"k":[],"k":{}}}"#,
        ] {
            assert!(scan(s.as_bytes()).is_err(), "{s}");
        }
        assert!(scan(format!("{}0{}", "[".repeat(33), "]".repeat(33)).as_bytes()).is_err());
        assert!(scan(&vec![b'!'; MAX_INPUT + 1]).is_err());
    }
}
