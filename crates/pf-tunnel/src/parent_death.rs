//! Ties the `cloudflared` child to this process, so it dies however photofinder ends.
//!
//! `kill_on_drop` only covers a clean exit. Closing the console window, ending the task or a
//! crash runs no destructors; without this, cloudflared keeps running and keeps the old public
//! link pointed at the guest port, which the next photofinder start listens on again.
//!
//! - Windows: every child goes into one Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
//!   The job handle is never closed by us; Windows closes it when this process ends, however it
//!   ends, and that kills everything in the job.
//! - Linux: `PR_SET_PDEATHSIG(SIGKILL)` in the child. The signal fires when the thread that
//!   spawned the child exits; tokio worker threads live as long as the runtime.
//! - Elsewhere: nothing beyond `kill_on_drop`.

use tokio::process::{Child, Command};

/// Call on the command before spawning.
pub(crate) fn prepare(cmd: &mut Command) {
    #[cfg(target_os = "linux")]
    linux::kill_when_parent_dies(cmd);
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}

/// Call right after spawning.
pub(crate) fn adopt(child: &Child) {
    #[cfg(windows)]
    windows::assign_to_job(child);
    #[cfg(not(windows))]
    let _ = child;
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::ptr::null;
    use std::sync::OnceLock;

    use tokio::process::Child;

    type Handle = *mut c_void;

    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    /// `JOBOBJECTINFOCLASS::JobObjectExtendedLimitInformation`.
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;

    /// `JOBOBJECT_BASIC_LIMIT_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    struct BasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` (`IO_COUNTERS` is six `u64`s).
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimitInformation {
        basic: BasicLimitInformation,
        io_info: [u64; 6],
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<ExtendedLimitInformation>() == 144);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    /// The job handle, open until this process ends.
    struct Job(Handle);
    // SAFETY: a job handle is a plain kernel handle, usable from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    static JOB: OnceLock<Option<Job>> = OnceLock::new();

    fn job() -> Option<&'static Job> {
        JOB.get_or_init(|| {
            // SAFETY: plain Win32 calls; `info` outlives the call that reads it, and the handle
            // is closed on the failure path only.
            unsafe {
                // Null attributes: the handle is not inheritable, so no child keeps the job open.
                let handle = CreateJobObjectW(null(), null());
                if handle.is_null() {
                    tracing::warn!(error = %std::io::Error::last_os_error(), "cannot create a job object for cloudflared");
                    return None;
                }
                let mut info = ExtendedLimitInformation::default();
                info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                    (&raw const info).cast(),
                    size_of::<ExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    tracing::warn!(error = %std::io::Error::last_os_error(), "cannot configure the cloudflared job object");
                    CloseHandle(handle);
                    return None;
                }
                Some(Job(handle))
            }
        })
        .as_ref()
    }

    pub(super) fn assign_to_job(child: &Child) {
        let (Some(job), Some(process)) = (job(), child.raw_handle()) else {
            return;
        };
        // SAFETY: both handles are open: the job for the life of the process, the child's while
        // `child` is borrowed.
        if unsafe { AssignProcessToJobObject(job.0, process.cast()) } == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "cannot tie cloudflared to photofinder; it may outlive an unclean exit"
            );
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{c_int, c_ulong};

    use tokio::process::Command;

    const PR_SET_PDEATHSIG: c_int = 1;
    const SIGKILL: c_ulong = 9;

    unsafe extern "C" {
        fn prctl(option: c_int, ...) -> c_int;
        fn getppid() -> c_int;
    }

    pub(super) fn kill_when_parent_dies(cmd: &mut Command) {
        let parent = std::process::id() as c_int;
        // SAFETY: the closure runs in the forked child before exec and only makes two
        // async-signal-safe system calls.
        unsafe {
            cmd.pre_exec(move || {
                if prctl(PR_SET_PDEATHSIG, SIGKILL) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                // The parent died between fork and prctl: the signal will never come.
                if getppid() != parent {
                    return Err(std::io::Error::other("parent exited"));
                }
                Ok(())
            });
        }
    }
}
