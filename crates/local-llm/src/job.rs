//! Ends the model server with the app on Windows, even when the app is killed:
//! the server joins a job object only this process holds, which Windows closes,
//! and with it the server, when the process goes.

use std::sync::OnceLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

struct Job(HANDLE);

// SAFETY: a kernel handle may be used from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

/// One job for every server of this process; its handle is never closed.
fn job() -> Option<&'static Job> {
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    JOB.get_or_init(|| {
        create()
            .inspect_err(|error| tracing::warn!(%error, "llama_server_job_failed"))
            .ok()
    })
    .as_ref()
}

fn create() -> windows::core::Result<Job> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` is the structure this information class takes, with
    // its size, and outlives the call.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        Ok(Job(job))
    }
}

/// Without the job the server still sleeps when idle and the next launch
/// reaps it, as on macOS.
pub(crate) fn end_with_app(child: &tokio::process::Child) {
    let (Some(job), Some(handle)) = (job(), child.raw_handle()) else {
        return;
    };
    // SAFETY: both handles are open; `child` owns the process handle.
    if let Err(error) = unsafe { AssignProcessToJobObject(job.0, HANDLE(handle)) } {
        tracing::warn!(%error, "llama_server_job_failed");
    }
}
