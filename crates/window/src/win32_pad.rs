//! XInput, which is a part of Windows. It is loaded when a program asks for a gamepad, and not before.
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub(crate) struct Raw {
    pub buttons: u16,
    pub triggers: [u8; 2],
    /// Left x and y, right x and y. Up is positive.
    pub sticks: [i16; 4],
}

/// XINPUT_STATE
#[repr(C)]
#[derive(Default)]
struct State {
    packet: u32,
    buttons: u16,
    triggers: [u8; 2],
    sticks: [i16; 4],
}

const _: () = assert!(size_of::<State>() == 16);

type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;

fn get_state() -> Option<GetState> {
    static FOUND: OnceLock<Option<GetState>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        ["xinput1_4.dll", "xinput9_1_0.dll"].into_iter().find_map(|name| {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: `name` ends with a zero and lives for the call. Only System32 is searched, and the library is never given back.
            unsafe {
                let library = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if library.is_null() {
                    return None;
                }
                let found = GetProcAddress(library, c"XInputGetState".as_ptr().cast())?;
                // SAFETY: the signature of Microsoft's documentation.
                Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(found))
            }
        })
    })
}

/// None when there is no such gamepad
pub(crate) fn state(index: u32) -> Option<Raw> {
    let ask = get_state()?;
    let mut state = State::default();
    // SAFETY: `state` has the size and the order of XINPUT_STATE.
    let said = unsafe { ask(index, &mut state) };
    (said == 0).then_some(Raw { buttons: state.buttons, triggers: state.triggers, sticks: state.sticks })
}
