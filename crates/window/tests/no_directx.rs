//! Who does not ask for DirectX 12 pays nothing for it: its library is not even loaded. This is a program of its own, because the other
//! tests of windows do ask for it.
#![cfg(windows)]
use tanda_window::{Error, GlWindow, Renderer};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

fn is_loaded(name: &str) -> bool {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends in a zero and lives until the end of the call.
    !unsafe { GetModuleHandleW(name.as_ptr()) }.is_null()
}

#[test]
fn an_opengl_window_loads_no_directx_12() {
    // Another way to have it would be a driver that draws OpenGL with DirectX 12, and that is not ours to say.
    let mut window = match GlWindow::open("Tanda without DirectX", 64, 64) {
        Ok(window) => window,
        Err(Error::NoScreen(_)) => return,
        Err(e) => panic!("{e}"),
    };
    window.show().unwrap();
    assert!(is_loaded("opengl32.dll"));
    assert!(!is_loaded("d3d12.dll"), "d3d12.dll is loaded, though nobody asked for it");
    window.close();

    // And the other way round, the question can be answered with yes.
    if let Ok(mut window) = GlWindow::open_with("Tanda with DirectX", 64, 64, Renderer::DirectX12Software) {
        assert!(is_loaded("d3d12.dll"));
        window.close();
    }
}
