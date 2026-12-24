//! Messages of Windows, sent only to the window of the test, and what comes out of them. Nothing is typed for the whole system. They open
//! real windows for a moment, so they run only when they are asked for, one after the other:
//! `cargo test -p tanda-window win32 -- --ignored --test-threads=1`
#![allow(unsafe_code)]
use crate::*;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SHIFT: usize = 0x10;
const PRINT: usize = 0x2C;
const DPI_CHANGED: u32 = 0x02E0;

fn open(size: Size) -> (Window, HWND) {
    let mut window = Window::open(Options { size, ..Options::new("A test", 200, 100) }).unwrap();
    window.pump().unwrap();
    let handle = window.handle().unwrap() as HWND;
    (window, handle)
}

/// Waits until the window has handled it.
fn send(window: HWND, message: u32, w: usize, l: isize) {
    // SAFETY: the window is one of this test and open, and where `l` is a pointer it lives until the end of the call.
    unsafe { SendMessageW(window, message, w, l) };
}

/// The key with this code, at this place of the keyboard
fn down(window: HWND, code: usize, place: isize) {
    send(window, WM_KEYDOWN, code, place << 16 | 1);
}

fn up(window: HWND, code: usize, place: isize) {
    send(window, WM_KEYUP, code, place << 16 | 0xC000_0001);
}

#[test]
#[ignore = "opens a window"]
fn both_shifts_go_up_with_the_last_one() {
    let (mut window, handle) = open(Size::Fixed);
    down(handle, SHIFT, 0x2A);
    down(handle, SHIFT, 0x36);
    // The left one goes up first, and Windows does not tell it. Then the right one goes up.
    up(handle, SHIFT, 0x36);
    window.pump().unwrap();
    for key in [Key::ShiftLeft, Key::ShiftRight] {
        let input = window.input();
        assert_eq!((input.pressed(key), input.released(key), input.held(key)), (true, true, false), "{key:?}");
    }
}

#[test]
#[ignore = "opens a window"]
fn the_print_key_is_pressed_when_it_goes_up() {
    let (mut window, handle) = open(Size::Fixed);
    up(handle, PRINT, 0x137);
    window.pump().unwrap();
    let input = window.input();
    assert!(input.pressed(Key::PrintScreen) && input.released(Key::PrintScreen) && !input.held(Key::PrintScreen));
    window.pump().unwrap();
    assert!(!window.input().pressed(Key::PrintScreen));
}

#[test]
#[ignore = "opens a window"]
fn a_screen_with_another_density() {
    let (mut window, handle) = open(Size::Follow);
    let mut place = RECT { left: 40, top: 50, right: 640, bottom: 450 };
    for (dpi, scale) in [(144, 1.5), (96, 1.0)] {
        place.right += 10;
        send(handle, DPI_CHANGED, dpi | dpi << 16, &place as *const RECT as isize);
        window.pump().unwrap();
        assert_eq!(window.scale(), scale);
        let (mut outside, mut inside) = (RECT { left: 0, top: 0, right: 0, bottom: 0 }, RECT { left: 0, top: 0, right: 0, bottom: 0 });
        // SAFETY: both places live until the end of the calls, and the window is open.
        unsafe {
            GetWindowRect(handle, &mut outside);
            GetClientRect(handle, &mut inside);
        }
        // This thread opened the window, so it gets real pixels as a library would.
        assert_eq!((outside.left, outside.top, outside.right, outside.bottom), (place.left, place.top, place.right, place.bottom));
        let canvas = window.canvas();
        assert_eq!((canvas.width() as i32, canvas.height() as i32), (inside.right, inside.bottom));
    }
}

#[test]
#[ignore = "opens a window"]
fn windows_come_and_go_and_come_again() {
    let (first, _) = open(Size::Fixed);
    let (second, _) = open(Size::Fixed);
    drop(first);
    let (third, _) = open(Size::Fixed);
    assert!(second.is_open() && third.is_open());
    drop((second, third));
    // The class is gone with the last one, and is made again.
    let (mut last, _) = open(Size::Fixed);
    last.show().unwrap();
}
