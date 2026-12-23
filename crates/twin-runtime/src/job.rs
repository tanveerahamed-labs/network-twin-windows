//! Per-attempt Windows isolation for the pinned, import-free Wasm reader.
//! No profile is reused and no ACL on an existing object is changed.
//! Container assignment, the exact handle list and a kill-on-close job
//! take effect at process creation, before the primary thread can run.
#![cfg(windows)]
use crate::input::Dir;
use anyhow::{Context, Result, ensure};
use std::{
    env,
    fs::File,
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::ExitStatus,
    ptr::{null, null_mut},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile},
        *,
    },
    System::{JobObjects::*, Pipes::CreatePipe, Threading::*},
};
fn require(success: i32, what: &'static str) -> Result<()> {
    if success == 0 {
        Err(io::Error::last_os_error()).context(what)
    } else {
        Ok(())
    }
}
fn wide(value: &str) -> Result<Vec<u16>> {
    ensure!(!value.contains('\0'), "embedded NUL");
    Ok(value.encode_utf16().chain([0]).collect())
}
fn local(name: &str) -> Result<PathBuf> {
    let p = PathBuf::from(env::var_os(name).context("missing local environment")?);
    ensure!(
        p.is_absolute() && p.starts_with(r"C:\"),
        "unexpected local environment"
    );
    Ok(p)
}
struct Profile {
    name: Vec<u16>,
    folder: PathBuf,
    packages: Dir,
    sid: PSID,
    active: bool,
}
impl Profile {
    fn new() -> Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let packages = Dir::open(&local("LOCALAPPDATA")?.join("Packages"))?;
        let label = format!(
            "networktwin.s1.reader.{}.{}.{:x}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        ensure!(label.len() <= 64, "unexpected reader identifier");
        let folder = packages.path.join(&label);
        ensure!(!folder.try_exists()?, "unexpected existing profile");
        let name = wide(&label)?;
        let mut sid = null_mut();
        // SAFETY: each input is a valid, nonempty terminated string. No
        // capabilities are requested. Only S_OK gives this guard ownership.
        let status = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        ensure!(status == 0, "new reader profile unavailable ({status:#x})");
        let owned = Self {
            name,
            folder,
            packages,
            sid,
            active: true,
        };
        ensure!(!owned.sid.is_null(), "missing reader SID");
        Ok(owned)
    }
    fn clear(&mut self) -> Result<()> {
        if !self.active {
            return Ok(());
        }
        ensure!(
            self.folder.parent() == Some(self.packages.path.as_path()),
            "unexpected profile location"
        );
        if self.folder.try_exists()? {
            let actual = self.folder.canonicalize()?;
            ensure!(
                actual.parent() == Some(self.packages.path.canonicalize()?.as_path())
                    && actual.file_name() == self.folder.file_name(),
                "profile redirection"
            );
        }
        // SAFETY: the unique name belongs to this successful creation only.
        // No open worker or profile data handle is needed at this point.
        let hr = unsafe { DeleteAppContainerProfile(self.name.as_ptr()) };
        ensure!(
            hr == 0 && !self.folder.try_exists()?,
            "temporary reader cleanup incomplete ({hr:#x})"
        );
        self.active = false;
        Ok(())
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = self.clear();
        if !self.sid.is_null() {
            // SAFETY: profile creation returned ownership of this one SID.
            unsafe { FreeSid(self.sid) };
        }
    }
}
struct Attributes {
    _storage: Vec<usize>,
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
}
impl Attributes {
    fn new() -> Result<Self> {
        let mut len = 0;
        // SAFETY: the first call requests only the byte count. The backing
        // words are aligned and stay in place until Delete is called.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 3, 0, &mut len) };
        ensure!(len > 0 && len <= 65536, "invalid attribute list size");
        let mut storage = vec![0usize; len.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        // SAFETY: storage has the capacity returned by Windows.
        require(
            unsafe { InitializeProcThreadAttributeList(list, 3, 0, &mut len) },
            "worker attribute list",
        )?;
        Ok(Self {
            _storage: storage,
            list,
        })
    }
    /// SAFETY: data pointer must be appropriate for key, and the underlying
    /// value(s) must outlive the attribute list.
    unsafe fn add<T>(&mut self, key: u32, values: &[T]) -> Result<()> {
        require(
            unsafe {
                UpdateProcThreadAttribute(
                    self.list,
                    0,
                    key as usize,
                    values.as_ptr().cast(),
                    std::mem::size_of_val(values),
                    null_mut(),
                    null(),
                )
            },
            "worker launch restrictions",
        )
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: Only initialized lists reach this guard. Storage is still live.
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}

fn job() -> Result<OwnedHandle> {
    // SAFETY: unnamed job with a non-inheritable, uniquely owned handle.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error()).context("create reader job");
    }
    let owned = unsafe { OwnedHandle::from_raw_handle(raw) };
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            ActiveProcessLimit: 1,
            ..Default::default()
        },
        ProcessMemoryLimit: 768 * 1024 * 1024,
        ..Default::default()
    };
    // SAFETY: supplied class, structure and byte length agree.
    require(
        unsafe {
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        },
        "reader job limits",
    )?;
    Ok(owned)
}
fn pipe(child_reads: bool) -> Result<(File, File)> {
    let mut reader = null_mut();
    let mut writer = null_mut();
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: both outputs are initialized to independent handles on success.
    require(
        unsafe { CreatePipe(&mut reader, &mut writer, &sa, 65536) },
        "private reader pipe",
    )?;
    let rd: File = unsafe { OwnedHandle::from_raw_handle(reader) }.into();
    let wr: File = unsafe { OwnedHandle::from_raw_handle(writer) }.into();
    let (parent, child) = if child_reads { (wr, rd) } else { (rd, wr) };
    // SAFETY: this end remains owned by the parent. Only the other end
    // will be in the explicit child handle list.
    require(
        unsafe { SetHandleInformation(parent.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) },
        "protect parent pipe",
    )?;
    Ok((parent, child))
}
fn check_boundary(process: HANDLE, sid: PSID, job: HANDLE) -> Result<()> {
    let mut inside = 0;
    let mut h = null_mut();
    // SAFETY: query only our paused child and its newly created job.
    require(
        unsafe { IsProcessInJob(process, job, &mut inside) },
        "verify reader job",
    )?;
    ensure!(inside != 0, "reader outside job");
    // SAFETY: the output owns a new query-only token handle.
    require(
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut h) },
        "verify reader identity",
    )?;
    let token = unsafe { OwnedHandle::from_raw_handle(h) };
    let mut buf = [0usize; 128];
    let mut n = 0;
    // SAFETY: Windows writes up to the indicated size. This aligned buffer
    // holds all data while reading each token property including SID pointers.
    for class in [TokenIsAppContainer, TokenCapabilities, TokenAppContainerSid] {
        require(
            unsafe {
                GetTokenInformation(
                    token.as_raw_handle(),
                    class,
                    buf.as_mut_ptr().cast(),
                    size_of::<[usize; 128]>() as u32,
                    &mut n,
                )
            },
            "read isolation flags",
        )?;
        ensure!(n >= 4, "short isolation response");
        if class == TokenIsAppContainer {
            ensure!(
                unsafe { buf.as_ptr().cast::<u32>().read() } == 1,
                "not isolated"
            )
        } else if class == TokenCapabilities {
            ensure!(
                unsafe { buf.as_ptr().cast::<u32>().read() } == 0,
                "unexpected capabilities"
            )
        } else {
            ensure!(
                n as usize >= size_of::<TOKEN_APPCONTAINER_INFORMATION>(),
                "missing isolation identity"
            );
            let info = unsafe { buf.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>().read() };
            ensure!(
                !info.TokenAppContainer.is_null()
                    && unsafe { EqualSid(info.TokenAppContainer, sid) } != 0,
                "unexpected reader identity"
            );
        }
    }
    Ok(())
}
pub(super) struct Reader {
    pub stdin: Option<File>,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
    process: OwnedHandle,
    _job: OwnedHandle,
    profile: Profile,
    ended: bool,
}
impl Reader {
    pub fn start(binary: &Path, pin: &str) -> Result<Self> {
        let path: Vec<u16> = binary.as_os_str().encode_wide().chain([0]).collect();
        let label = binary.to_str().context("unrecognized binary name")?;
        ensure!(
            binary.starts_with(r"C:\")
                && !label.contains(['"', '\0'])
                && pin.len() == 64
                && pin.bytes().all(|c| c.is_ascii_hexdigit()),
            "reader name or pin"
        );
        let mut args = wide(&format!("\"{label}\" {pin}"))?;
        let cwd = wide(r"C:\Windows\System32")?;
        let mut env = Vec::<u16>::new();
        for key in [
            "APPDATA",
            "LOCALAPPDATA",
            "SystemRoot",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "windir",
        ] {
            if key == "SystemRoot" {
                env.extend(wide("SystemDrive=C:")?);
            }
            let val = local(key)?;
            env.extend(wide(&format!("{}={}", key, val.display()))?);
        }
        env.push(0);
        let profile = Profile::new()?;
        let job = job()?;
        let (stdin, read) = pipe(true)?;
        let (stdout, write) = pipe(false)?;
        let (stderr, diagnostics) = pipe(false)?;
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: profile.sid,
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        let allowed = [
            read.as_raw_handle(),
            write.as_raw_handle(),
            diagnostics.as_raw_handle(),
        ];
        let jobs = [job.as_raw_handle()];
        let mut list = Attributes::new()?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [
            startup.StartupInfo.hStdInput,
            startup.StartupInfo.hStdOutput,
            startup.StartupInfo.hStdError,
        ] = allowed;
        startup.lpAttributeList = list.list;
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: all attribute buffers, the job, SID, pipe handles, environment,
        // path and writable command line outlive creation. No caller-provided
        // paths, switches or executable code enter the child through the data.
        unsafe {
            list.add(
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                std::slice::from_ref(&caps),
            )?;
            list.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &allowed)?;
            list.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
            require(
                CreateProcessW(
                    path.as_ptr(),
                    args.as_mut_ptr(),
                    null(),
                    null(),
                    1,
                    EXTENDED_STARTUPINFO_PRESENT
                        | CREATE_SUSPENDED
                        | CREATE_UNICODE_ENVIRONMENT
                        | CREATE_NO_WINDOW
                        | BELOW_NORMAL_PRIORITY_CLASS,
                    env.as_ptr().cast(),
                    cwd.as_ptr(),
                    &startup.StartupInfo,
                    &mut pi,
                ),
                "start sandboxed reader",
            )?;
        }
        // SAFETY: successful creation transfers one process and one primary
        // thread handle. If a check fails the owning job closes and kills it.
        let process = unsafe { OwnedHandle::from_raw_handle(pi.hProcess) };
        let primary = unsafe { OwnedHandle::from_raw_handle(pi.hThread) };
        drop(list);
        let mut reader = Self {
            stdin: Some(stdin),
            stdout: Some(stdout),
            stderr: Some(stderr),
            process,
            _job: job,
            profile,
            ended: false,
        };
        check_boundary(
            reader.process.as_raw_handle(),
            reader.profile.sid,
            reader._job.as_raw_handle(),
        )?;
        // The child needs only anonymous pipes and the pinned image. Release
        // the temporary per-attempt storage before any evidence is sent. Its
        // already-created token must remain confined to the same SID and job.
        reader.profile.clear()?;
        check_boundary(
            reader.process.as_raw_handle(),
            reader.profile.sid,
            reader._job.as_raw_handle(),
        )?;
        // SAFETY: the suspended primary thread is still exclusively owned.
        ensure!(
            unsafe { ResumeThread(primary.as_raw_handle()) } == 1,
            "reader resume"
        );
        Ok(reader)
    }
    pub fn kill(&self) -> io::Result<()> {
        // SAFETY: only this newly created child's live process handle.
        if unsafe { TerminateProcess(self.process.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    /// Wake immediately on child exit. Keep cancellation checks at most one
    /// short wait apart when the interpreter is still running.
    pub fn wait_for_completion(&mut self) -> Result<Option<ExitStatus>> {
        let mut code = 0u32;
        // SAFETY: handle and exit-code output remain valid for both calls.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 8) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                self.ended = true;
                require(
                    unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) },
                    "read worker completion",
                )?;
                self.profile.clear()?;
                Ok(Some(ExitStatus::from_raw(code)))
            }
            _ => Err(io::Error::last_os_error()).context("wait for reader"),
        }
    }
    pub fn wait(&mut self) -> Result<()> {
        // SAFETY: bounded wait only for the owned worker.
        ensure!(
            unsafe { WaitForSingleObject(self.process.as_raw_handle(), 5000) } == WAIT_OBJECT_0,
            "reader termination pending"
        );
        self.ended = true;
        self.profile.clear()
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.kill();
            let _ = self.wait();
        }
    }
}

/// A scheduling hint for this host process only. A group ambiguity, failed
/// read or inconsistent mask keeps the ordinary per-ordinal transport.
pub(crate) fn one_logical_processor() -> bool {
    let (mut process, mut system) = (0usize, 0usize);
    // SAFETY: the pseudo-handle is for this process and both writable masks
    // live through the call. Neither the process nor the system is modified.
    unsafe {
        GetActiveProcessorGroupCount() == 1
            && GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) != 0
            && process.is_power_of_two()
            && process & system == process
    }
}
