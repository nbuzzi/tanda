//! The browser inside of the window is several processes. When this one is killed, some of them stay for minutes. A job object ends them with it.
//! What the engine starts has a job of its own, inside of this one.
use std::mem::{size_of, zeroed};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Before anything is started. Without the job the program works all the same.
pub fn bind() {
    // SAFETY: a new object without a name, a structure of the size that is said, and this process. The handle stays open on purpose: the system
    // closes it when the process ends, however it ends, and that ends the others.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        if !job.is_null() && SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) != 0 {
            AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}
