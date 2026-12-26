//! Emit the public exercise inputs as newline-delimited JSON, without answer keys.
use anyhow::Result;
use serde_json::{Value, json};
use twin_scale::{KINDS, example, examples};
fn main() -> Result<()> {
    for &kind in KINDS {
        for &(slug, name) in examples(kind) {
            let data: Value = serde_json::from_slice(&example(kind, slug)?)?;
            println!(
                "{}",
                json!({"kind":kind,"slug":slug,"title":name,"document":data})
            );
        }
    }
    Ok(())
}
