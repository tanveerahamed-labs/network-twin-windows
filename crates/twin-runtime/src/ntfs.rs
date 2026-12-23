//! Small Windows boundary for NTFS alternate stream rejection.
use anyhow::{Result, ensure};
use std::{io, os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::{
    Foundation::{ERROR_HANDLE_EOF, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{
        FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
        WIN32_FIND_STREAM_DATA,
    },
};
pub fn single_stream(path: &Path) -> Result<()> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    ensure!(!name[..name.len() - 1].contains(&0), "NUL path");
    let mut entry = WIN32_FIND_STREAM_DATA::default();
    // SAFETY: name is NUL-terminated, entry has the required full size and the
    // search handle is checked before use, then closed once on all return paths.
    let handle = unsafe {
        FindFirstStreamW(
            name.as_ptr(),
            FindStreamInfoStandard,
            (&raw mut entry).cast(),
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let default = entry
        .cStreamName
        .iter()
        .take_while(|x| **x != 0)
        .copied()
        .eq("::$DATA".encode_utf16());
    // SAFETY: The enumeration handle and output buffer are live and exclusively owned.
    let next = unsafe { FindNextStreamW(handle, (&raw mut entry).cast()) };
    let code = io::Error::last_os_error().raw_os_error();
    // SAFETY: successful FindFirstStreamW above, no other owner.
    unsafe { FindClose(handle) };
    ensure!(
        default && next == 0 && code == Some(ERROR_HANDLE_EOF as i32),
        "additional or unavailable data stream"
    );
    Ok(())
}
