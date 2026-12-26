//! Offline replay and scoped handover for the prepared Windows training profile.
#![forbid(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]
mod actor;
mod compiler;
mod grant;
mod journal;
mod lineage;
mod order;
mod planner;
mod probe;
mod reads;
mod server;
use anyhow::{Result, ensure};
use std::io::{self, BufRead, Read, Write};
fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args == ["--version"] {
        println!("Network Twin Replay 0.6.2 • local qualification");
        return Ok(());
    }
    if args != ["--cell"] {
        println!(
            "Network Twin Replay • local training only\nUse the packaged reader or run controls in the C-drive qualification folder.\nThe --cell service is for the isolated controller. It accepts no filesystem paths."
        );
        return Ok(());
    }
    probe::required().map_err(anyhow::Error::msg)?;
    let mut i = io::stdin().lock();
    let mut o = io::stdout().lock();
    let mut text = String::new();
    i.by_ref().take(128).read_line(&mut text)?;
    ensure!(text.ends_with('\n') && text.is_ascii(), "role header");
    match text.trim_end() {
        "probe" => probe::controls().map_err(anyhow::Error::msg)?,
        "order" => order::serve(&mut i, &mut o)?,
        "grant" => grant::serve(&mut i, &mut o)?,
        "actor" => actor::serve(&mut i, &mut o)?,
        "lineage" => lineage::serve(&mut i, &mut o)?,
        "planning" => planner::serve(&mut i, &mut o)?,
        other => server::run(other, &mut i, &mut o)?,
    }
    o.flush()?;
    Ok(())
}
