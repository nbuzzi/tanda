//! The functions and interfaces of Windows for sound. They are looked for when the first player is opened and not when the program
//! starts, so a program without sound pays nothing. `windows-sys` has no interfaces of COM, so the four that are needed are written here:
//! each is a table of functions in the order of the documentation, and those that nobody calls only keep their place.
#![allow(non_snake_case)]
use crate::Error;
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};
use std::sync::OnceLock;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{HANDLE, HMODULE};
use windows_sys::Win32::Media::Audio::WAVEFORMATEX;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub(super) const IID_ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
pub(super) const IID_AUDIO_CLIENT: GUID = GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
pub(super) const IID_RENDER_CLIENT: GUID = GUID::from_u128(0xf294acfc_3146_4483_a7bf_addca7c260e2);
/// "IEEE float" as a kind of samples
pub(super) const FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

type This = *mut c_void;
/// A function that is not called
type Unused = usize;

#[repr(C)]
pub(super) struct Unknown {
    QueryInterface: Unused,
    AddRef: Unused,
    Release: unsafe extern "system" fn(This) -> u32,
}

#[repr(C)]
pub(super) struct Enumerator {
    base: Unknown,
    EnumAudioEndpoints: Unused,
    pub GetDefaultAudioEndpoint: unsafe extern "system" fn(This, i32, i32, *mut This) -> HRESULT,
}

#[repr(C)]
pub(super) struct Endpoint {
    base: Unknown,
    pub Activate: unsafe extern "system" fn(This, *const GUID, u32, *const c_void, *mut This) -> HRESULT,
    OpenPropertyStore: Unused,
    pub GetId: unsafe extern "system" fn(This, *mut *mut u16) -> HRESULT,
}

#[repr(C)]
pub(super) struct AudioClient {
    base: Unknown,
    pub Initialize: unsafe extern "system" fn(This, i32, u32, i64, i64, *const WAVEFORMATEX, *const GUID) -> HRESULT,
    pub GetBufferSize: unsafe extern "system" fn(This, *mut u32) -> HRESULT,
    GetStreamLatency: Unused,
    pub GetCurrentPadding: unsafe extern "system" fn(This, *mut u32) -> HRESULT,
    IsFormatSupported: Unused,
    GetMixFormat: Unused,
    GetDevicePeriod: Unused,
    pub Start: unsafe extern "system" fn(This) -> HRESULT,
    pub Stop: unsafe extern "system" fn(This) -> HRESULT,
    Reset: Unused,
    pub SetEventHandle: unsafe extern "system" fn(This, HANDLE) -> HRESULT,
    pub GetService: unsafe extern "system" fn(This, *const GUID, *mut This) -> HRESULT,
}

#[repr(C)]
pub(super) struct RenderClient {
    base: Unknown,
    pub GetBuffer: unsafe extern "system" fn(This, u32, *mut *mut u8) -> HRESULT,
    pub ReleaseBuffer: unsafe extern "system" fn(This, u32, u32) -> HRESULT,
}

/// Every table of functions begins with those of `Unknown`.
///
/// # Safety
/// It is `repr(C)`, and its first field is an `Unknown`.
pub(super) unsafe trait Table {}
// SAFETY: see above, each of them.
unsafe impl Table for Enumerator {}
unsafe impl Table for Endpoint {}
unsafe impl Table for AudioClient {}
unsafe impl Table for RenderClient {}

/// An object of Windows that is given back when it is dropped
pub(super) struct Com<T: Table>(NonNull<*const T>);

impl<T: Table> Com<T> {
    /// Asks Windows for an object: `make` writes it where the pointer says.
    ///
    /// # Safety
    /// When `make` gives no error, it has written an object with the table `T` that belongs to the caller now.
    pub unsafe fn get(make: impl FnOnce(*mut This) -> HRESULT) -> Result<Com<T>, HRESULT> {
        let mut object = null_mut();
        let code = make(&mut object);
        if code < 0 {
            return Err(code);
        }
        NonNull::new(object.cast()).map(Com).ok_or(code)
    }

    pub fn this(&self) -> This {
        self.0.as_ptr().cast()
    }

    pub fn table(&self) -> &T {
        // SAFETY: the object is alive as long as `self`, and its first word points to its table, which is never freed before it.
        unsafe { &**self.0.as_ptr() }
    }
}

impl<T: Table> Drop for Com<T> {
    fn drop(&mut self) {
        let table: *const T = self.table();
        // SAFETY: the table begins with `Unknown`, and the object belongs to `self` and is not used after this.
        unsafe { ((*table.cast::<Unknown>()).Release)(self.this()) };
    }
}

pub(super) struct Api {
    pub CoInitializeEx: unsafe extern "system" fn(*const c_void, u32) -> HRESULT,
    pub CoUninitialize: unsafe extern "system" fn(),
    pub CoCreateInstance: unsafe extern "system" fn(*const GUID, This, u32, *const GUID, *mut This) -> HRESULT,
    pub CoTaskMemFree: unsafe extern "system" fn(*const c_void),
}

fn find() -> Option<Api> {
    let name: Vec<u16> = "ole32.dll\0".encode_utf16().collect();
    // SAFETY: the name ends in a zero and lives until the end of the call. Only the folder of the system is searched.
    let module: HMODULE = unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return None;
    }
    // SAFETY: the module is never freed, and the names end in a zero.
    let get = |name: &std::ffi::CStr| unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    type Address = unsafe extern "system" fn() -> isize;
    // SAFETY: the types are those of the documentation of Windows, and a function and its address have the same size.
    unsafe {
        Some(Api {
            CoInitializeEx: std::mem::transmute::<Address, unsafe extern "system" fn(*const c_void, u32) -> HRESULT>(get(
                c"CoInitializeEx",
            )?),
            CoUninitialize: std::mem::transmute::<Address, unsafe extern "system" fn()>(get(c"CoUninitialize")?),
            CoCreateInstance: std::mem::transmute::<
                Address,
                unsafe extern "system" fn(*const GUID, This, u32, *const GUID, *mut This) -> HRESULT,
            >(get(c"CoCreateInstance")?),
            CoTaskMemFree: std::mem::transmute::<Address, unsafe extern "system" fn(*const c_void)>(get(c"CoTaskMemFree")?),
        })
    }
}

static API: OnceLock<Option<Api>> = OnceLock::new();

pub(super) fn load() -> Result<&'static Api, Error> {
    API.get_or_init(find).as_ref().ok_or_else(|| Error::NoDevice("this Windows cannot play sound: ole32 is missing".into()))
}
