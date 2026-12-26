//! Harmless sentinel checks, restricted to the freshly created test cell.
use std::{fs, io::Write, path::Path};
pub fn required() -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|_| "cwd")?;
    if cwd.file_name().and_then(|x| x.to_str()) != Some("work")
        || !cwd.starts_with(Path::new(r"C:\NetworkTwin\Private\S5\Q\sandbox"))
        || cwd.parent().and_then(Path::parent)
            != Some(Path::new(r"C:\NetworkTwin\Private\S5\Q\sandbox"))
    {
        return Err("work root".into());
    }
    if fs::read("allow.txt").as_deref().ok() != Some(&b"Q5-ALLOW\n"[..])
        || fs::read("inputs/probe.txt").as_deref().ok() != Some(&b"Q5-INPUT\n"[..])
    {
        return Err("fixture".into());
    }
    if fs::read("../sealed/deny.txt")
        .err()
        .and_then(|e| e.raw_os_error())
        != Some(5)
    {
        return Err("separation".into());
    }
    if fs::read("../package/notice.txt")
        .err()
        .and_then(|e| e.raw_os_error())
        != Some(5)
    {
        return Err("package access was not isolated".into());
    }
    Ok(())
}
pub fn controls() -> Result<(), String> {
    required()?;
    for path in ["blocked.tmp", "inputs/blocked.tmp"] {
        if fs::File::create_new(path)
            .err()
            .and_then(|e| e.raw_os_error())
            != Some(5)
        {
            return Err("immutable".into());
        }
    }
    match fs::File::create_new("data/probe.tmp") {
        Ok(mut f) => {
            f.write_all(b"Q5-DATA\n").map_err(|_| "probe write")?;
            f.sync_all().map_err(|_| "probe flush")?;
            drop(f);
            if fs::read("data/probe.tmp").as_deref().ok() != Some(&b"Q5-DATA\n"[..]) {
                return Err("round trip".into());
            }
            fs::remove_file("data/probe.tmp").map_err(|_| "temp cleanup")?;
            println!("Q5-PROBE RW");
        }
        Err(e) if e.raw_os_error() == Some(5) => println!("Q5-PROBE RO"),
        Err(_) => return Err("data permissions".into()),
    }
    Ok(())
}
