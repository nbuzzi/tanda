//! What JavaScript calls. A text goes in and out as an address and a length in the memory of the module.
use std::panic;

#[link(wasm_import_module = "tanda")]
extern "C" {
    /// The text of an error inside of this module, right before it ends.
    fn broke(text: *const u8, len: usize);
}

/// Room for a request of this many bytes.
#[no_mangle]
pub extern "C" fn tanda_room(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Takes the request in this room, and gives the address of the answer: its length in four bytes, the lowest first, and then its text.
/// The page reads it before it calls anything else, and gives it back with `tanda_free`.
///
/// # Safety
/// `request` comes from `tanda_room` with the same length, was filled, and is used once.
#[no_mangle]
pub unsafe extern "C" fn tanda_answer(request: *mut u8, len: usize) -> *mut u8 {
    panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        // SAFETY: the page reads the text before this returns.
        unsafe { broke(text.as_ptr(), text.len()) }
    }));
    // SAFETY: as the caller promises.
    let request = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(request, len)) };
    let answer = crate::answer(&String::from_utf8_lossy(&request));
    let bytes = [&(answer.len() as u32).to_le_bytes(), answer.as_bytes()].concat();
    Box::into_raw(bytes.into_boxed_slice()).cast()
}

/// # Safety
/// `answer` comes from `tanda_answer`, and is given back once.
#[no_mangle]
pub unsafe extern "C" fn tanda_free(answer: *mut u8) {
    // SAFETY: as the caller promises, and the first four bytes are the length that `tanda_answer` wrote.
    unsafe {
        let len = u32::from_le_bytes(*answer.cast::<[u8; 4]>()) as usize;
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(answer, len + 4)));
    }
}
