//! Limit depth and value count before deserializing the study-specific shape.
use anyhow::{Result, ensure};
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use std::{collections::BTreeSet, fmt};

pub(super) fn check(raw: &[u8]) -> Result<()> {
    let mut remaining = 65536_u32;
    let mut parser = serde_json::Deserializer::from_slice(raw);
    let seed = Check {
        left: &mut remaining,
        depth: 0,
    };
    ensure!(
        seed.deserialize(&mut parser).is_ok() && parser.end().is_ok(),
        "Use a single, bounded JSON object with unique fields, whole numbers and valid UTF-8."
    );
    Ok(())
}
struct Check<'a> {
    left: &'a mut u32,
    depth: u8,
}
impl<'de> DeserializeSeed<'de> for Check<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        if *self.left == 0 || self.depth > 40 {
            return Err(D::Error::custom("profile structure limit"));
        }
        *self.left -= 1;
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Check<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded structured input")
    }
    fn visit_unit<E: Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E: Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut keys = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if key.len() > 128 || !keys.insert(key) {
                return Err(M::Error::custom("invalid field"));
            }
            map.next_value_seed(Check {
                left: self.left,
                depth: self.depth + 1,
            })?;
        }
        Ok(())
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        if self.depth == 0 {
            return Err(S::Error::custom("a named object is required"));
        }
        while seq
            .next_element_seed(Check {
                left: self.left,
                depth: self.depth + 1,
            })?
            .is_some()
        {}
        Ok(())
    }
}
