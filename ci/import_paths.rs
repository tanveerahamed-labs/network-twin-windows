//! CI-only adapter. Keep Rust's private temporary folder but avoid putting its
//! random path in GNU import-library symbol names. No executable is postprocessed.
#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

fn main() {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    let tool = env::current_exe().expect("adapter location");
    let mut child = if args.first().is_some_and(|a| a == "-d") {
        // rustc invokes its configured dlltool once per generated definition.
        let out = args.iter().position(|a| a == "-l").expect("output library") + 1;
        let temp = args.iter().position(|a| a == "--temp-prefix").expect("temporary prefix") + 1;
        let lib = PathBuf::from(&args[out]);
        let dir = lib.parent().expect("import directory");
        let root = tool.parent().expect("job directory").canonicalize().unwrap();
        assert!(lib.is_absolute() && dir.canonicalize().unwrap().starts_with(&root));
        assert!(Path::new(&args[1]).is_file() && !lib.exists());
        for i in [out, temp, 1] {
            let p = PathBuf::from(&args[i]);
            if p.is_absolute() {
                assert_eq!(p.parent(), Some(dir));
            } else {
                assert_eq!(p.components().count(), 1);
            }
            args[i] = p.file_name().expect("import file name").to_owned();
        }
        // The library name is part of GNU's generated COFF symbol namespace.
        // Keep separate namespaces for two crates importing the same Windows DLL.
        let unit = env::var("NTW_IMPORT_UNIT").expect("Cargo unit identity");
        assert!(!unit.is_empty() && unit.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_'));
        let stable = format!("{}_{}", unit, args[out].to_str().unwrap());
        let path = dir.join(&stable);
        assert!(path.parent() == Some(dir) && !path.exists());
        args[out] = stable.into();
        let dlltool = PathBuf::from(env::var_os("NTW_GNU_DLLTOOL").expect("pinned GNU tool"));
        assert!(dlltool.is_absolute() && dlltool.is_file());
        let mut log = OpenOptions::new()
            .create(true).append(true).open(root.join("import-count")).unwrap();
        log.write_all(b"1").expect("record import call");
        let result = Command::new(dlltool).current_dir(dir).args(args)
            .status().expect("run GNU dlltool");
        if !result.success() {
            process::exit(result.code().unwrap_or(1));
        }
        assert!(path.is_file() && !path.is_symlink() && !lib.exists());
        std::fs::rename(path, lib).expect("provide import library to rustc");
        return;
    } else {
        // Cargo passes the real compiler followed by its original arguments.
        let mut c = Command::new(&args[0]);
        c.args(&args[1..]);
        if args.iter().any(|s| s == "--crate-name") && !args.iter().any(|s| s == "--target") {
            let name = args.windows(2).find(|a| a[0] == "--crate-name").unwrap()[1]
                .to_str().unwrap();
            let id = args.iter().filter_map(|s| s.to_str())
                .find_map(|s| s.strip_prefix("metadata=")).unwrap_or("probe");
            c.env("NTW_IMPORT_UNIT", format!("{name}_{id}"));
            c.arg("-C").arg(format!("dlltool={}", tool.display()));
        }
        c
    };
    process::exit(child.status().expect("run selected tool").code().unwrap_or(1));
}
