//! Pictures that DirectX 12 draws without a window, on the card in software of Windows (WARP), and what happens when things go wrong.
//!
//! The debug layer looks at every call, and each of its messages is a failure. It is an optional part of Windows: where it is not
//! installed, a line says so, and only the pictures are compared.
#![allow(non_snake_case)]
use super::api::{self, Com, Device5, InfoQueue, Message, This, HRESULT};
use super::{adapter, buffer, cannot, is_in_software, Card, Dx12, Goal, Shaders, LEAST, SHADERS};
use crate::mesh::Texture;
use crate::scenes::{self, SIDE};
use crate::win32_surface::{load_system, system_fns};
use crate::{Error, GlWindow, Image, Renderer};
use std::ffi::{c_void, CStr};
use std::io::Write;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetWindowPos, ShowWindow, SWP_NOMOVE, SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE, WM_CLOSE,
};

/// Says something also when the test passes, which `eprintln` does not.
fn say(text: &str) {
    let _ = writeln!(std::io::stderr(), "\n{text}");
}

/// Windows gives all of a process the same device for the same card, with the same messages, and a card that is taken away is so for all:
/// one test at a time. The debug layer has to be on before the first device.
fn alone() -> (MutexGuard<'static, ()>, bool) {
    static ONE: Mutex<()> = Mutex::new(());
    static DEBUG: OnceLock<bool> = OnceLock::new();
    let guard = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let debug = *DEBUG.get_or_init(|| match api::debug() {
        Some(debug) => {
            // SAFETY: no device exists yet.
            unsafe {
                debug.EnableDebugLayer();
                debug.query::<api::Debug1>().expect("it is there since Windows 10").SetEnableGPUBasedValidation(1);
            }
            true
        }
        None => {
            say(
                "NOT CHECKED: the debug layer of DirectX 12 is not installed, so nobody looks at the calls (\"Graphics Tools\" of Windows)",
            );
            false
        }
    });
    (guard, debug)
}

/// DirectX 12 that draws into a picture, with a window without a screen that makes its frames
struct Studio {
    dx12: Dx12,
    window: GlWindow,
    messages: Option<Com<InfoQueue>>,
    _alone: MutexGuard<'static, ()>,
}

impl Studio {
    fn open(card: Card, shaders: Shaders) -> Result<Studio, Error> {
        let (alone, debug) = alone();
        let dx12 = Dx12::new(card, shaders, |_, _| Ok(Goal::Picture { picture: None, copy: None }))?;
        let messages = debug.then(|| dx12.inner.device.query::<InfoQueue>().expect("a device with the debug layer has messages"));
        Ok(Studio { dx12, window: GlWindow::without_screen("studio", SIDE, SIDE).unwrap(), messages, _alone: alone })
    }

    fn software() -> Studio {
        Studio::open(Card::Software, SHADERS).unwrap()
    }

    /// Draws what is in the window now.
    fn draw(&mut self, size: (u32, u32)) -> Result<(), Error> {
        let frame = self.window.frame();
        // SAFETY: on the thread of this test, which made it.
        unsafe { self.dx12.draw(&frame, size) }
    }

    /// The pixel at a place of the last frame, as 0xRRGGBB
    fn pixel(&self, (x, y): (i32, i32)) -> u32 {
        let Goal::Picture { copy: Some(copy), .. } = &self.dx12.inner.goal else { panic!("no picture") };
        let mut bytes = null_mut();
        let at = y as usize * super::pitch(self.dx12.inner.size.0) + x as usize * 4;
        // SAFETY: the card is done with it, and the place is inside of the picture.
        unsafe {
            assert!(copy.Map(0, null(), &mut bytes) >= 0);
            let [r, g, b, _] = bytes.cast::<u8>().add(at).cast::<[u8; 4]>().read();
            u32::from_be_bytes([0, r, g, b])
        }
    }

    /// Fails when the debug layer has something to say.
    fn silent(&self, what: &str) {
        if let Some(messages) = &self.messages {
            silent(messages, what);
        }
    }

    fn all_scenes(&mut self) {
        for scene in scenes::all() {
            scene.put(&mut self.window);
            self.draw((SIDE, SIDE)).unwrap();
            let seen: Vec<u32> = scene.places.iter().map(|at| self.pixel(*at)).collect();
            scene.compare(&seen).unwrap();
            self.silent(scene.what);
        }
    }
}

fn silent(messages: &Com<InfoQueue>, what: &str) {
    const WARNING: i32 = 2;
    // The color of the sky is another one in each frame, and the debug layer finds that slow for a picture that was made without one.
    const OTHER_CLEAR_COLOR: i32 = 820;
    let mut said = vec![];
    // SAFETY: the first call asks for the size of a message, and the second one writes one into so much memory.
    unsafe {
        for i in 0..messages.GetNumStoredMessages() {
            let mut size = 0;
            messages.GetMessage(i, null_mut(), &mut size);
            let mut room = vec![0u64; size.div_ceil(8)];
            assert!(messages.GetMessage(i, room.as_mut_ptr().cast(), &mut size) >= 0);
            let message = &*room.as_ptr().cast::<Message>();
            if message.severity <= WARNING && message.id != OTHER_CLEAR_COLOR {
                said.push(CStr::from_ptr(message.text.cast()).to_string_lossy().into_owned());
            }
        }
        messages.ClearStoredMessages();
    }
    assert!(said.is_empty(), "{what}: the debug layer says {said:#?}");
}

#[test]
fn the_scenes_are_seen_on_the_card_in_software() {
    Studio::software().all_scenes();
}

#[test]
fn the_scenes_are_seen_on_a_real_card() {
    match Studio::open(Card::First, SHADERS) {
        Ok(mut studio) => studio.all_scenes(),
        Err(Error::NoScreen(text)) if text.contains("finds no graphics card") => say(&format!("NOT CHECKED on a real card: {text}")),
        Err(e) => panic!("{e}"),
    }
}

/// The debug layer has to be one that speaks, or its silence means nothing.
#[test]
fn a_mistake_is_heard() {
    let studio = Studio::software();
    let Some(messages) = &studio.messages else { return };
    // A buffer of no bytes
    assert!(buffer(&studio.dx12.inner.device, api::HEAP_DEFAULT, 0, api::STATE_COMMON).is_err());
    // SAFETY: only a number is asked for.
    assert!(unsafe { messages.GetNumStoredMessages() } > 0);
    let heard = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| studio.silent("a buffer of no bytes")));
    assert!(heard.is_err());
}

#[test]
fn frames_grow_shrink_and_change_their_size() {
    let mut studio = Studio::software();
    let room = |studio: &Studio| studio.dx12.inner.corners.as_ref().map(|(upload, _)| upload.size);
    let green = |studio: &mut Studio, times: usize| {
        studio.window.clear(0.0, 0.0, 1.0).unwrap();
        studio.window.camera(0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 90.0).unwrap();
        for _ in 0..times {
            let points = [[-1.0, -1.0, 0.0], [3.0, -1.0, 0.0], [-1.0, 3.0, 0.0]];
            studio.window.triangles(&points, &[[0.0, 1.0, 0.0]; 3]).unwrap();
        }
    };

    // Nothing in it, before there is any memory for corners
    green(&mut studio, 0);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!((studio.pixel((10, 10)), room(&studio)), (0x0000FF, None));
    green(&mut studio, 1);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!((studio.pixel((10, 10)), room(&studio)), (0x00FF00, Some(LEAST)));
    // Much more, of which every triangle fills the window
    green(&mut studio, 3000);
    studio.draw((SIDE, SIDE)).unwrap();
    let big = room(&studio);
    assert!(big >= Some(3000 * 3 * 24), "{big:?}");
    assert_eq!(studio.pixel((10, 10)), 0x00FF00);
    // Less again, and the memory is kept.
    green(&mut studio, 1);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!((studio.pixel((10, 10)), room(&studio)), (0x00FF00, big));
    green(&mut studio, 0);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!(studio.pixel((10, 10)), 0x0000FF);
    studio.silent("frames of all sizes");

    for size in [(300, 7), (1, 1), (129, 500)] {
        green(&mut studio, 1);
        studio.draw(size).unwrap();
        assert_eq!(studio.pixel((size.0 as i32 - 1, size.1 as i32 - 1)), 0x00FF00, "{size:?}");
    }
    studio.silent("windows of all sizes");
}

#[test]
fn a_picture_is_kept_as_long_as_a_mesh_has_it() {
    let mut studio = Studio::software();
    let kept = |studio: &Studio| studio.dx12.inner.skins.len();
    let begin = |studio: &mut Studio| {
        studio.window.clear(0.0, 0.0, 1.0).unwrap();
        studio.window.camera(0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 90.0).unwrap();
    };
    let draw = |studio: &mut Studio, mesh: &crate::Mesh, size| studio.window.draw(mesh, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, size).unwrap();
    let one = scenes::square(&scenes::four_colors(), 1.0);
    // Wider than the rows of an upload are filled to, and with another color in its last pixel
    let mut rgba = [255, 0, 0, 255].repeat(128 * 2);
    rgba[127 * 4..128 * 4].copy_from_slice(&[0, 255, 0, 255]);
    let wide = scenes::square(&Image::from_rgba(128, 2, rgba).unwrap(), 1.0);

    begin(&mut studio);
    draw(&mut studio, &one, 1.0);
    // The other one lies behind and fills nothing of the middle.
    draw(&mut studio, &wide, 0.5);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!(kept(&studio), 2);
    // Its mesh is gone, but the picture is still in a frame.
    begin(&mut studio);
    draw(&mut studio, &one, 1.0);
    drop(one);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!((studio.pixel((16, 16)), kept(&studio)), (0xFF0000, 2));
    begin(&mut studio);
    draw(&mut studio, &wide, 1.0);
    studio.draw((256, 256)).unwrap();
    assert_eq!([(253, 10), (255, 10), (255, 200)].map(|at| studio.pixel(at)), [0xFF0000, 0x00FF00, 0xFF0000]);
    assert_eq!(kept(&studio), 1);
    drop(wide);
    begin(&mut studio);
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!((studio.pixel((16, 16)), kept(&studio)), (0x0000FF, 0));

    // More of them in one frame than before
    let many: Vec<_> = (0..40u8).map(|i| scenes::square(&Image::from_rgba(1, 1, vec![i, 0, 0, 255]).unwrap(), 1.0)).collect();
    begin(&mut studio);
    many.iter().for_each(|mesh| draw(&mut studio, mesh, 1.0));
    studio.draw((SIDE, SIDE)).unwrap();
    assert_eq!((studio.pixel((40, 20)), kept(&studio)), (0x270000, 40));
    studio.silent("pictures that come and go");
}

/// A forgotten barrier is heard only by GPU-based validation, so that has to speak too.
#[test]
fn a_picture_without_its_barrier_is_heard() {
    let mut studio = Studio::software();
    let scenes = scenes::all();
    scenes[1].put(&mut studio.window);
    studio.draw((SIDE, SIDE)).unwrap();
    studio.silent("with its barrier");
    if studio.messages.is_none() {
        return;
    }
    // SAFETY: on the thread that made it. The card is done with the last frame, and this waits until it is done with this list.
    unsafe {
        let inner = &mut studio.dx12.inner;
        assert!(inner.allocator.Reset() >= 0 && inner.list.Reset(inner.allocator.this(), null_mut()) >= 0);
        inner.list.ResourceBarrier(1, &super::change(&inner.skins[0].memory, api::STATE_PICTURE, api::STATE_COPY_TO));
        assert!(inner.list.Close() >= 0);
        inner.queue.ExecuteCommandLists(1, &inner.list.this());
        inner.wait().unwrap();
    }
    studio.silent("back to where it is copied to");
    // It is drawn as if it were ready to be seen.
    scenes[1].put(&mut studio.window);
    studio.draw((SIDE, SIDE)).unwrap();
    let heard = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| studio.silent("a picture without its barrier")));
    let text = *heard.expect_err("nobody hears it").downcast::<String>().unwrap();
    assert!(text.contains("Incompatible texture barrier layout") || text.contains("Incompatible resource state"), "{text}");
}

/// The debug layer sometimes kept the wrong state in mind for one of some hundred pictures: see `Inner::upload`.
#[test]
fn many_pictures_that_stay_are_all_ready() {
    let mut studio = Studio::software();
    let mut kept = vec![];
    for round in 0..10 {
        let new: Vec<_> = (0..40u8).map(|i| scenes::square(&Image::from_rgba(1, 1, vec![i, 0, 0, 255]).unwrap(), 1.0)).collect();
        studio.window.clear(0.0, 0.0, 1.0).unwrap();
        studio.window.camera(0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 90.0).unwrap();
        for mesh in &new {
            studio.window.draw(mesh, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).unwrap();
        }
        kept.push(new);
        studio.draw((SIDE, SIDE)).unwrap();
        assert_eq!(studio.pixel((40, 20)), 0x270000);
        studio.silent(&format!("round {round}"));
    }
    assert_eq!(studio.dx12.inner.skins.len(), 400);
}

#[test]
fn a_card_that_is_taken_away_is_an_error_and_not_a_crash() {
    let mut studio = Studio::software();
    let scenes = scenes::all();
    scenes[1].put(&mut studio.window);
    studio.draw((SIDE, SIDE)).unwrap();
    let device: Com<Device5> = studio.dx12.inner.device.query().unwrap();
    // SAFETY: only this test has the device now.
    unsafe { device.RemoveDevice() };
    drop(device);
    let start = Instant::now();
    scenes[1].put(&mut studio.window);
    let Err(Error::Lost(text)) = studio.draw((SIDE, SIDE)) else { panic!("it draws without a card") };
    assert!(text.starts_with("DirectX 12 cannot draw any more: the graphics card was taken away") && text.contains("0x887A0005"), "{text}");
    // Another frame, and another size, say the same.
    assert_eq!(studio.draw((SIDE * 2, SIDE)), Err(Error::Lost(text)));
    drop(studio);
    assert!(start.elapsed() < Duration::from_secs(10));
    // The next window gets a card again.
    Studio::software().all_scenes();
}

/// The card answers again at the end, or the next test would wait for it.
#[test]
fn a_card_that_does_not_answer_is_an_error_and_keeps_what_it_may_still_read() {
    let mut studio = Studio::software();
    let scenes = scenes::all();
    scenes[1].put(&mut studio.window);
    studio.draw((SIDE, SIDE)).unwrap();
    // SAFETY: descriptions as in `Dx12::new`. The queue waits for a number that nobody has written yet.
    let gate: Com<api::Fence> = unsafe {
        let gate = Com::get(|id, out| studio.dx12.inner.device.CreateFence(0, 0, id, out)).unwrap();
        assert!(studio.dx12.inner.queue.Wait(gate.this(), 1) >= 0);
        gate
    };
    studio.dx12.inner.patience = Duration::from_millis(300);
    let start = Instant::now();
    scenes[1].put(&mut studio.window);
    let Err(Error::Lost(text)) = studio.draw((SIDE, SIDE)) else { panic!("it draws on a card that does nothing") };
    assert!(text.contains("did not come to an end"), "{text}");
    assert!(studio.dx12.inner.stuck, "what the card may still read would be freed");
    assert_eq!(studio.draw((SIDE, SIDE)), Err(Error::Lost(text)));
    assert!(start.elapsed() < Duration::from_secs(10));
    // SAFETY: the card goes on, and once it is done, all may be freed.
    unsafe {
        assert!(gate.Signal(1) >= 0);
        let inner = &mut studio.dx12.inner;
        inner.patience = super::PATIENCE;
        inner.wait().unwrap();
        inner.stuck = false;
    }
}

/// OpenGL draws nothing for them or something, but goes on, and so does this.
#[test]
fn places_that_are_no_numbers_or_endless_do_no_harm() {
    let mut studio = Studio::software();
    let scenes = scenes::all();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN_POSITIVE] {
        scenes[1].put(&mut studio.window);
        studio.window.triangles(&[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]], &[[1.0; 3]; 3]).unwrap();
        studio.window.text(1e300, -1e300, 20.0, "far", crate::Color::parse("#ffffff").unwrap()).unwrap();
        let mut frame = studio.window.frame();
        frame.verts[0] = [bad; 3];
        frame.colors[1] = [bad; 3];
        for batch in &mut frame.textured {
            batch.verts[0][2] = bad;
            batch.uvs[1] = [bad; 2];
            batch.colors[2] = [bad; 3];
            batch.haze[0] = [bad; 3];
        }
        frame.flat.push(([bad; 2], [bad; 3]));
        // SAFETY: on the thread of this test, which made it.
        unsafe { studio.dx12.draw(&frame, (SIDE, SIDE)) }.unwrap();
        frame.view.0 = [bad; 16];
        // SAFETY: as above.
        unsafe { studio.dx12.draw(&frame, (SIDE, SIDE)) }.unwrap();
    }
    studio.silent("no numbers");
    studio.all_scenes();
}

/// Windows without a driver for its card draws in software under the same name, and does not say that it does.
#[test]
fn a_card_in_software_is_known_also_when_it_does_not_say_so() {
    // SAFETY: numbers only, for which 0 is a value.
    let mut desc: api::AdapterDesc = unsafe { std::mem::zeroed() };
    desc.numbers = [0x10de, 0x8c, 0, 0];
    assert!(!is_in_software(&desc));
    desc.numbers = [0x1414, 0x8c, 0, 0];
    assert!(is_in_software(&desc));
    desc.numbers = [0; 4];
    desc.flags = api::ADAPTER_SOFTWARE;
    assert!(is_in_software(&desc));
}

#[test]
fn a_window_that_the_user_closes_lets_its_card_go() {
    let (_alone, debug) = alone();
    let mut window = match GlWindow::open_with("Tanda DirectX 12 closed", 200, 200, Renderer::DirectX12Software) {
        Ok(window) => window,
        Err(Error::NoScreen(text)) if text.contains("interactive desktop") => return say(&format!("NOT CHECKED in a window: {text}")),
        Err(e) => panic!("{e}"),
    };
    let api = api::api().unwrap();
    let card = adapter(&api.factory().unwrap(), Card::Software).unwrap();
    // SAFETY: the adapter is one.
    let device = unsafe { api.device(card.this()) }.unwrap();
    let messages = debug.then(|| device.query::<InfoQueue>().unwrap());
    // SAFETY: the window of this test, whose own thread hears of this.
    unsafe { PostMessageW(window.number() as *mut c_void, WM_CLOSE, 0, 0) };
    let end = Instant::now() + Duration::from_secs(30);
    while window.is_open() {
        assert!(Instant::now() < end, "it does not close");
        scenes::all()[1].put(&mut window);
        window.show().unwrap();
    }
    // Frames after that are for nobody, and no error.
    window.show().unwrap();
    window.close();
    if let Some(messages) = &messages {
        silent(messages, "a window that the user closes");
    }
}

#[test]
fn a_computer_without_directx_12_says_so() {
    for (d3d12, dxgi, missing) in [("tanda-none.dll", "dxgi.dll", "tanda-none.dll"), ("d3d12.dll", "user32.dll", "user32.dll")] {
        let Err(Error::NoScreen(text)) = api::Api::load(d3d12, dxgi) else { panic!("{missing} is found") };
        assert!(text.contains("DirectX 12 is not on this computer") && text.contains(missing) && text.contains("OpenGL"), "{text}");
    }
    assert!(cannot("start")(-1).to_string().ends_with("DirectX 12 cannot start: error 0xFFFFFFFF"));
}

#[test]
fn a_window_shows_frames_and_changes_its_size() {
    let (_alone, debug) = alone();
    let mut window = match GlWindow::open_with("Tanda DirectX 12", 320, 240, Renderer::DirectX12Software) {
        Ok(window) => window,
        Err(Error::NoScreen(text)) if text.contains("interactive desktop") => return say(&format!("NOT CHECKED in a window: {text}")),
        Err(e) => panic!("{e}"),
    };
    // The window has the only device for this card, so this is the same one, with its messages.
    let api = api::api().unwrap();
    let card = adapter(&api.factory().unwrap(), Card::Software).unwrap();
    // SAFETY: the adapter is one.
    let device = unsafe { api.device(card.this()) }.unwrap();
    let messages = debug.then(|| device.query::<InfoQueue>().unwrap());
    let scenes = scenes::all();
    let handle = window.number() as *mut c_void;
    let show = |window: &mut GlWindow| {
        for scene in &scenes[..3] {
            scene.put(window);
            window.show().unwrap();
        }
        assert_eq!(window.last_error(), 0);
    };
    show(&mut window);
    // SAFETY: the window of this test, whose own thread hears of this.
    unsafe {
        for (width, height) in [(500, 400), (200, 300)] {
            SetWindowPos(handle, null_mut(), 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER);
            show(&mut window);
        }
        ShowWindow(handle, SW_MINIMIZE);
        show(&mut window);
        ShowWindow(handle, SW_RESTORE);
        show(&mut window);
    }
    // Two at once, and one of them goes on alone
    let mut other = GlWindow::open_with("Tanda DirectX 12, too", 200, 200, Renderer::DirectX12Software).unwrap();
    show(&mut other);
    window.close();
    assert!(!window.is_open());
    show(&mut other);
    other.close();
    if let Some(messages) = &messages {
        silent(messages, "a window");
    }
}

#[test]
fn a_window_whose_card_is_taken_away_gives_the_error_and_closes() {
    let (_alone, _) = alone();
    let mut window = match GlWindow::open_with("Tanda DirectX 12 lost", 200, 200, Renderer::DirectX12Software) {
        Ok(window) => window,
        Err(Error::NoScreen(text)) if text.contains("interactive desktop") => return say(&format!("NOT CHECKED in a window: {text}")),
        Err(e) => panic!("{e}"),
    };
    window.show().unwrap();
    let api = api::api().unwrap();
    let card = adapter(&api.factory().unwrap(), Card::Software).unwrap();
    // SAFETY: the adapter is one, and only this test has the device now.
    unsafe { api.device(card.this()).unwrap().query::<Device5>().unwrap().RemoveDevice() };
    for _ in 0..2 {
        assert!(matches!(window.show(), Err(Error::Lost(text)) if text.contains("taken away")));
    }
    let start = Instant::now();
    window.close();
    assert!(!window.is_open() && start.elapsed() < Duration::from_secs(2));
}

system_fns!(Compiler {
    D3DCompile(*const c_void, usize, *const u8, *const c_void, *const c_void, *const u8, *const u8, u32, u32, *mut This, *mut This) -> HRESULT;
});

fn compiled(text: &str, name: &CStr, kind: &CStr) -> Vec<u8> {
    const STRICT: u32 = 1 << 11;
    const BEST: u32 = 1 << 15;
    const WARNINGS_ARE_ERRORS: u32 = 1 << 18;
    let compiler = load_system("d3dcompiler_47.dll").and_then(Compiler::load).expect("the compiler for shaders is a part of Windows");
    let mut said = null_mut();
    // SAFETY: the text and the names live until the end of the call, and what is written belongs to the caller.
    unsafe {
        let made = Com::<api::Blob>::get(|_, out| {
            let (text, size) = (text.as_ptr().cast(), text.len());
            let (name, kind) = (name.as_ptr().cast(), kind.as_ptr().cast());
            let how = STRICT | BEST | WARNINGS_ARE_ERRORS;
            (compiler.D3DCompile)(text, size, c"scene.hlsl".as_ptr().cast(), null(), null(), name, kind, how, 0, out, &mut said)
        });
        let bytes = |blob: &Com<api::Blob>| std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec();
        let said = Com::<api::Blob>::get(|_, out| {
            *out = said;
            0
        });
        let said = said.map(|said| String::from_utf8_lossy(&bytes(&said)).into_owned()).unwrap_or_default();
        bytes(&made.unwrap_or_else(|code| panic!("{name:?}: 0x{code:08X} {said}")))
    }
}

/// A number for a text, which is another one for nearly every other text (FNV-1a)
fn number(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}\n")
}

/// The bytes are not compared with those of the compiler here: another version of Windows may write others for the same text.
#[test]
fn the_shaders_are_those_of_the_text() {
    let text = include_str!("scene.hlsl").replace("\r\n", "\n");
    let names = [(c"color_vs", c"vs_5_1"), (c"color_ps", c"ps_5_1"), (c"picture_vs", c"vs_5_1"), (c"picture_ps", c"ps_5_1")];
    let [a, b, c, d] = names.map(|(name, kind)| compiled(&text, name, kind));
    Studio::open(Card::Software, Shaders { color: [&a, &b], picture: [&c, &d] }).unwrap().all_scenes();

    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/dx12");
    if std::env::var_os("TANDA_BLESS").is_some() {
        for ((name, _), bytes) in names.iter().zip([a, b, c, d]) {
            std::fs::write(folder.join(format!("{}.cso", name.to_str().unwrap())), bytes).unwrap();
        }
        std::fs::write(folder.join("scene.number"), number(&text)).unwrap();
    }
    let made_from = std::fs::read_to_string(folder.join("scene.number")).unwrap_or_default();
    assert_eq!(
        made_from.trim(),
        number(&text).trim(),
        "scene.hlsl is not what the .cso files were made from: run this test with TANDA_BLESS=1"
    );
}

#[test]
fn the_same_picture_is_uploaded_once() {
    let mut studio = Studio::software();
    let texture = Texture::new(&scenes::four_colors()).unwrap();
    for _ in 0..3 {
        // SAFETY: on the thread that made it, with an open list, which nothing but this test runs.
        unsafe {
            let inner = &mut studio.dx12.inner;
            assert!(inner.allocator.Reset() >= 0 && inner.list.Reset(inner.allocator.this(), null_mut()) >= 0);
            inner.upload(&texture).unwrap();
            assert!(inner.list.Close() >= 0);
        }
    }
    assert_eq!((studio.dx12.inner.skins.len(), studio.dx12.inner.until_done.len()), (1, 1));
}
