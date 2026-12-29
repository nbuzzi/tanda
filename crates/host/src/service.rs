//! Windows Service Control Manager (`advapi32`) integration with foreground console fallback.
//!
//! When started by the Windows SCM, `StartServiceCtrlDispatcherW` runs on a dedicated thread, registers a control
//! handler for `SERVICE_CONTROL_STOP` and `SERVICE_CONTROL_SHUTDOWN`, reports `SERVICE_RUNNING`, and sets the shared
//! `stop` flag when shutdown is requested. When started from a terminal (`ERROR_FAILED_SERVICE_CONTROLLER_CONNECT`,
//! code 1063) or on non-Windows systems, `begin` returns `Ok(None)` so `service_run` executes in foreground mode.
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tanda_core::Error;

/// Active service guard. Dropping it signals `ServiceMain` to report `SERVICE_STOPPED` and waits for the dispatcher thread.
#[cfg(windows)]
pub struct ServiceGuard {
    #[cfg(windows)]
    done_tx: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(windows)]
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl Drop for ServiceGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.done_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(not(windows))]
pub fn begin(_name: &str, _stop: Arc<AtomicBool>) -> Result<Option<Box<dyn Send>>, Error> {
    Ok(None)
}

#[cfg(windows)]
pub fn begin(name: &str, stop: Arc<AtomicBool>) -> Result<Option<Box<dyn Send>>, Error> {
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;

    const ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: u32 = 1063;
    const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;
    const NO_ERROR: u32 = 0;

    const SERVICE_WIN32_OWN_PROCESS: u32 = 0x0000_0010;
    const SERVICE_STOPPED: u32 = 0x0000_0001;
    const SERVICE_START_PENDING: u32 = 0x0000_0002;
    const SERVICE_STOP_PENDING: u32 = 0x0000_0003;
    const SERVICE_RUNNING: u32 = 0x0000_0004;
    const SERVICE_ACCEPT_STOP: u32 = 0x0000_0001;
    const SERVICE_ACCEPT_SHUTDOWN: u32 = 0x0000_0004;
    const SERVICE_CONTROL_STOP: u32 = 0x0000_0001;
    const SERVICE_CONTROL_INTERROGATE: u32 = 0x0000_0004;
    const SERVICE_CONTROL_SHUTDOWN: u32 = 0x0000_0005;

    type ServiceStatusHandle = *mut c_void;
    type HandlerFn = unsafe extern "system" fn(u32, u32, *mut c_void, *mut c_void) -> u32;
    type ServiceMainFn = unsafe extern "system" fn(u32, *mut *mut u16);

    #[repr(C)]
    struct ServiceTableEntryW {
        lp_service_name: *mut u16,
        lp_service_proc: Option<ServiceMainFn>,
    }

    #[repr(C)]
    struct ServiceStatus {
        dw_service_type: u32,
        dw_current_state: u32,
        dw_controls_accepted: u32,
        dw_win32_exit_code: u32,
        dw_service_specific_exit_code: u32,
        dw_check_point: u32,
        dw_wait_hint: u32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn StartServiceCtrlDispatcherW(lp_service_start_table: *const ServiceTableEntryW) -> i32;
        fn RegisterServiceCtrlHandlerExW(
            lp_service_name: *const u16,
            lp_handler_proc: Option<HandlerFn>,
            lp_context: *mut c_void,
        ) -> ServiceStatusHandle;
        fn SetServiceStatus(h_service_status: ServiceStatusHandle, lp_service_status: *const ServiceStatus) -> i32;
    }

    struct Active {
        name_utf16: Vec<u16>,
        status_handle: usize,
        stop: Arc<AtomicBool>,
        ready_tx: Option<mpsc::Sender<Result<bool, u32>>>,
        done_rx: Option<mpsc::Receiver<()>>,
    }

    static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

    unsafe fn report_status(handle: ServiceStatusHandle, state: u32, accepts: u32, wait_hint: u32) {
        if handle.is_null() {
            return;
        }
        let status = ServiceStatus {
            dw_service_type: SERVICE_WIN32_OWN_PROCESS,
            dw_current_state: state,
            dw_controls_accepted: accepts,
            dw_win32_exit_code: NO_ERROR,
            dw_service_specific_exit_code: 0,
            dw_check_point: 0,
            dw_wait_hint: wait_hint,
        };
        let _ = SetServiceStatus(handle, &status);
    }

    unsafe extern "system" fn handler_ex(control: u32, _event_type: u32, _event_data: *mut c_void, _context: *mut c_void) -> u32 {
        match control {
            SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
                if let Ok(guard) = ACTIVE.lock() {
                    if let Some(active) = guard.as_ref() {
                        active.stop.store(true, Ordering::SeqCst);
                        report_status(active.status_handle as ServiceStatusHandle, SERVICE_STOP_PENDING, 0, 5000);
                    }
                }
                NO_ERROR
            }
            SERVICE_CONTROL_INTERROGATE => NO_ERROR,
            _ => ERROR_CALL_NOT_IMPLEMENTED,
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
        let (name_ptr, done_rx, ready_tx) = {
            let Ok(mut guard) = ACTIVE.lock() else { return };
            let Some(active) = guard.as_mut() else { return };
            (active.name_utf16.as_ptr(), active.done_rx.take(), active.ready_tx.take())
        };

        let handle = RegisterServiceCtrlHandlerExW(name_ptr, Some(handler_ex), std::ptr::null_mut());
        if handle.is_null() {
            let code = windows_sys::Win32::Foundation::GetLastError();
            if let Some(tx) = ready_tx {
                let _ = tx.send(Err(code));
            }
            return;
        }
        if let Ok(mut guard) = ACTIVE.lock() {
            if let Some(active) = guard.as_mut() {
                active.status_handle = handle as usize;
            }
        }
        report_status(handle, SERVICE_START_PENDING, 0, 3000);
        report_status(handle, SERVICE_RUNNING, SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN, 0);
        if let Some(tx) = ready_tx {
            let _ = tx.send(Ok(true));
        }

        if let Some(rx) = done_rx {
            let _ = rx.recv();
        }
        report_status(handle, SERVICE_STOPPED, 0, 0);
    }

    let mut name_utf16: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<bool, u32>>();
    let (done_tx, done_rx) = mpsc::channel::<()>();

    {
        let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return Err(Error::new("R012", "a Windows service dispatcher is already active in this process"));
        }
        *guard = Some(Active {
            name_utf16: name_utf16.clone(),
            status_handle: 0,
            stop,
            ready_tx: Some(ready_tx.clone()),
            done_rx: Some(done_rx),
        });
    }

    let thread = std::thread::Builder::new()
        .name("tanda-scm".into())
        .spawn(move || {
            let table = [
                ServiceTableEntryW { lp_service_name: name_utf16.as_mut_ptr(), lp_service_proc: Some(service_main) },
                ServiceTableEntryW { lp_service_name: std::ptr::null_mut(), lp_service_proc: None },
            ];
            let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
            if ok == 0 {
                let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
                if code == ERROR_FAILED_SERVICE_CONTROLLER_CONNECT {
                    let _ = ready_tx.send(Ok(false));
                } else {
                    let _ = ready_tx.send(Err(code));
                }
            }
            if let Ok(mut guard) = ACTIVE.lock() {
                *guard = None;
            }
        })
        .map_err(|e| Error::new("R012", format!("cannot start Windows service thread: {e}")))?;

    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(true)) => Ok(Some(Box::new(ServiceGuard { done_tx: Some(done_tx), thread: Some(thread) }))),
        Ok(Ok(false)) => {
            let _ = thread.join();
            Ok(None)
        }
        Ok(Err(code)) => {
            let _ = thread.join();
            Err(Error::new("R012", format!("Windows service dispatcher failed with error {code}")))
        }
        Err(_) => {
            // If SCM never called ServiceMain, still allow foreground operation cleanly.
            Ok(None)
        }
    }
}
