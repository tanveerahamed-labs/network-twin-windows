//! Windows boundary for NTFS stream checks and no-replace archive publication.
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

/// The parent is pinned by Dir. Keep the verified source file exclusive
/// through the same-directory rename. A collision never replaces the winner.
/// The caller must reopen and verify the final name in either case.
pub(super) fn publish_new(
    scratch: &Path,
    target: &Path,
    prepare: impl FnOnce(&std::fs::File) -> Result<()>,
) -> Result<()> {
    publish_exclusive(scratch, target, prepare).map(|_| ())
}
/// Distinguish a new file from a collision. A losing writer owns no final path.
pub(super) fn publish_exclusive(
    scratch: &Path,
    target: &Path,
    prepare: impl FnOnce(&std::fs::File) -> Result<()>,
) -> Result<bool> {
    use std::{
        fs::OpenOptions,
        mem::{offset_of, size_of, size_of_val},
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION},
        Storage::FileSystem::{
            DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
            FILE_GENERIC_WRITE, FILE_RENAME_INFO, FileDispositionInfo, FileRenameInfo,
            SetFileInformationByHandle,
        },
    };

    ensure!(
        target.is_absolute() && target.parent() == scratch.parent() && target != scratch,
        "expected a sibling archive"
    );
    let name: Vec<u16> = target.as_os_str().encode_wide().collect();
    ensure!(
        name.len() < 32767 && !name.contains(&0),
        "invalid archive name"
    );
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .create_new(true)
        .open(scratch)?;
    let result = prepare(&file).and_then(|()| {
        let stat = winapi_util::file::information(&file)?;
        ensure!(
            stat.file_attributes() & 0x441400 == 0 && stat.number_of_links() == 1,
            "invalid archive draft"
        );
        single_stream(scratch)?;

        let len = size_of_val(name.as_slice());
        let bytes = size_of::<FILE_RENAME_INFO>() + len;
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: FILE_RENAME_INFO has pointer alignment. The zeroed storage
        // covers its header, all UTF-16 bytes and a trailing NUL. Flags
        // (including ReplaceIfExists) and RootDirectory stay zero. Both
        // the allocation and the exclusively owned handle outlive the call.
        let ok = unsafe {
            (*info).FileNameLength = len as u32;
            info.cast::<u8>()
                .add(offset_of!(FILE_RENAME_INFO, FileName))
                .cast::<u16>()
                .copy_from_nonoverlapping(name.as_ptr(), name.len());
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileRenameInfo,
                info.cast(),
                bytes as u32,
            )
        };
        if ok != 0 {
            return Ok(true);
        }
        let e = io::Error::last_os_error();
        // A competing publisher may already hold the final name open.
        // Accept no bytes here. The caller pins and checks the winner.
        let busy = matches!(
            e.raw_os_error().map(|n| n as u32),
            Some(ERROR_SHARING_VIOLATION | ERROR_ACCESS_DENIED)
        );
        if e.kind() == io::ErrorKind::AlreadyExists || (busy && target.symlink_metadata().is_ok()) {
            return Ok(false);
        }
        Err(e.into())
    });
    if matches!(result, Ok(true)) {
        return Ok(true);
    }
    // SAFETY: only the still-exclusive, freshly created, unpublished file
    // is marked for deletion. Never unlink a path discovered by name.
    let remove = FILE_DISPOSITION_INFO { DeleteFile: true };
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const remove).cast(),
            size_of_val(&remove) as u32,
        )
    };
    if ok == 0 {
        let cleanup = io::Error::last_os_error();
        return match result {
            Err(primary) => {
                Err(primary.context(format!("archive draft cleanup failed ({cleanup})")))
            }
            Ok(_) => Err(cleanup.into()),
        };
    }
    result
}
