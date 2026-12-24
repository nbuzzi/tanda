//! Sound on Windows, with WASAPI in shared mode: Windows mixes the programs, and changes our 48,000 float samples a second to what the
//! device wants. It wakes the thread each time the device has taken some.
//!
//! `api.rs` finds the functions, and only here is `unsafe` code. Three things make it hold: every object lives in a `Com`, which gives it
//! back once and at its end; every pointer that is given lives until the end of the call; and a device is made, used and dropped by one
//! thread, the one that called `CoInitializeEx`, because it is not `Send`.
use crate::mixer::Frame;
use crate::output::{Device, READY};
use crate::{Error, RATE};
use api::{Api, AudioClient, Com, Endpoint, Enumerator, RenderClient};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows_sys::core::HRESULT;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Media::Audio::{
    eConsole, eRender, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, WaitForSingleObject, THREAD_PRIORITY_TIME_CRITICAL,
};

mod api;

const NOT_FOUND: HRESULT = 0x8007_0490_u32 as HRESULT;
const NO_SERVICE: HRESULT = 0x8889_0010_u32 as HRESULT;
const WRONG_APARTMENT: HRESULT = 0x8001_0106_u32 as HRESULT;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const FRAME: usize = size_of::<Frame>();
/// How often it is asked whether the user has chosen another device
const LOOK: Duration = Duration::from_secs(1);

fn cannot(what: &str) -> impl Fn(HRESULT) -> Error + '_ {
    move |code| {
        Error::NoDevice(match code {
            NOT_FOUND => "this computer has no device for sound".into(),
            NO_SERVICE => "the service of Windows for sound does not run".into(),
            _ => format!("Windows cannot play sound: {what} gave error 0x{code:08X}"),
        })
    }
}

fn good(code: HRESULT) -> Result<(), HRESULT> {
    if code < 0 {
        Err(code)
    } else {
        Ok(())
    }
}

fn lost(code: HRESULT) -> Error {
    Error::Lost(format!("the device for sound is gone: error 0x{code:08X}"))
}

/// While it lives, this thread may use COM.
struct Apartment(&'static Api);

impl Apartment {
    fn enter(api: &'static Api) -> Result<Apartment, HRESULT> {
        // SAFETY: no pointer to anything. `drop` is the other half.
        good(unsafe { (api.CoInitializeEx)(null(), COINIT_MULTITHREADED as u32) })?;
        Ok(Apartment(api))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: `enter` had no error, and this is the same thread, because a pointer to it is never sent to another.
        unsafe { (self.0.CoUninitialize)() };
    }
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle belongs to this, and whoever used it was dropped before.
        unsafe { CloseHandle(self.0) };
    }
}

/// The fields are dropped in this order: what plays first, then what it needs.
struct Speaker {
    render: Com<RenderClient>,
    client: Com<AudioClient>,
    event: Event,
    /// The device by the name that Windows gives it
    id: Vec<u16>,
    enumerator: Com<Enumerator>,
    apartment: Apartment,
    /// Samples of one channel that fit into its buffer
    size: u32,
    /// The room that `room` found and `write` has not used
    free: u32,
    started: bool,
    gaps: u64,
    looked: Instant,
}

/// A thread that asks Windows for a device. No call here has a limit of time, and nobody can end such a thread, so a service that hangs
/// gets only a few of them, also in a process that runs many programs.
struct Opening;

static OPENING: AtomicUsize = AtomicUsize::new(0);
const MOST_OPENING: usize = 8;

impl Opening {
    fn begin() -> Option<Opening> {
        let before = OPENING.fetch_add(1, Relaxed);
        // One too many is dropped here, and that counts it back.
        (before < MOST_OPENING).then_some(Opening)
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.fetch_sub(1, Relaxed);
    }
}

pub(crate) fn open() -> Result<Box<dyn Device>, Error> {
    let _opening = Opening::begin().ok_or_else(|| Error::NoDevice("the service of Windows for sound does not answer".into()))?;
    let api = api::load()?;
    let apartment = Apartment::enter(api).map_err(|code| match code {
        WRONG_APARTMENT => Error::NoDevice("Windows cannot play sound: this thread uses COM in another way".into()),
        _ => cannot("CoInitializeEx")(code),
    })?;
    // SAFETY: no pointer to anything. The thread does little, and has to be in time: when it may not have this, there are gaps at worst.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };

    // SAFETY, for each `Com::get`: the documentation says that the function writes an object of this kind, which belongs to the caller.
    let enumerator = unsafe {
        Com::<Enumerator>::get(|to| (api.CoCreateInstance)(&MMDeviceEnumerator, null_mut(), CLSCTX_ALL, &api::IID_ENUMERATOR, to))
    };
    let enumerator = enumerator.map_err(cannot("MMDeviceEnumerator"))?;
    let endpoint = default_device(&enumerator).map_err(cannot("GetDefaultAudioEndpoint"))?;
    let id = name(api, &endpoint).map_err(cannot("GetId"))?;
    // SAFETY: as above
    let client = unsafe {
        Com::<AudioClient>::get(|to| (endpoint.table().Activate)(endpoint.this(), &api::IID_AUDIO_CLIENT, CLSCTX_ALL, null(), to))
    };
    let client = client.map_err(cannot("Activate"))?;

    let format = WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: FORMAT_EXTENSIBLE,
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * FRAME as u32,
            nBlockAlign: FRAME as u16,
            wBitsPerSample: 32,
            cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 },
        // Front left, front right
        dwChannelMask: 3,
        SubFormat: api::FLOAT,
    };
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // In parts of 100 ns
    let ready = (READY.as_nanos() / 100) as i64;
    // SAFETY: `format` lives until the end of the call, and its `cbSize` says how long it is.
    let code = unsafe {
        (client.table().Initialize)(client.this(), AUDCLNT_SHAREMODE_SHARED, flags, ready, 0, (&raw const format).cast(), null())
    };
    good(code).map_err(cannot("Initialize"))?;
    // SAFETY: no name and no rights. An event that goes back by itself and is not set
    let event = Event(unsafe { CreateEventW(null(), 0, 0, null()) });
    // SAFETY: a null handle is an error of the call. The event is closed after the client is gone.
    good(unsafe { (client.table().SetEventHandle)(client.this(), event.0) }).map_err(cannot("SetEventHandle"))?;
    let mut size = 0;
    // SAFETY: `size` lives until the end of the call.
    good(unsafe { (client.table().GetBufferSize)(client.this(), &mut size) }).map_err(cannot("GetBufferSize"))?;
    // SAFETY: as above
    let render = unsafe { Com::<RenderClient>::get(|to| (client.table().GetService)(client.this(), &api::IID_RENDER_CLIENT, to)) };
    let render = render.map_err(cannot("GetService"))?;
    let looked = Instant::now();
    Ok(Box::new(Speaker { render, client, event, id, enumerator, apartment, size, free: 0, started: false, gaps: 0, looked }))
}

fn default_device(enumerator: &Com<Enumerator>) -> Result<Com<Endpoint>, HRESULT> {
    // SAFETY: as in `open`
    unsafe { Com::get(|to| (enumerator.table().GetDefaultAudioEndpoint)(enumerator.this(), eRender, eConsole, to)) }
}

fn name(api: &Api, endpoint: &Com<Endpoint>) -> Result<Vec<u16>, HRESULT> {
    let mut text = null_mut();
    // SAFETY: `text` lives until the end of the call.
    good(unsafe { (endpoint.table().GetId)(endpoint.this(), &mut text) })?;
    if text.is_null() {
        return Ok(vec![]);
    }
    // SAFETY: without an error it is a text that ends in a zero and belongs to us. It is read before it is freed, and once.
    unsafe {
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let copy = std::slice::from_raw_parts(text, len).to_vec();
        (api.CoTaskMemFree)(text.cast());
        Ok(copy)
    }
}

impl Speaker {
    /// What still lies ready
    fn padding(&self) -> Result<u32, Error> {
        let mut padding = 0;
        // SAFETY: `padding` lives until the end of the call.
        good(unsafe { (self.client.table().GetCurrentPadding)(self.client.this(), &mut padding) }).map_err(lost)?;
        Ok(padding)
    }

    /// Windows does not move a sound to a device that was plugged in: the old one goes on.
    fn is_another_default(&self) -> bool {
        // With no device at all, the old one says itself that it is gone.
        default_device(&self.enumerator).and_then(|d| name(self.apartment.0, &d)).is_ok_and(|id| id != self.id)
    }
}

impl Device for Speaker {
    fn room(&mut self) -> Result<usize, Error> {
        if self.free > 0 {
            // It was more than one piece.
        } else if self.started {
            // SAFETY: the event is open as long as `self`.
            let woken = unsafe { WaitForSingleObject(self.event.0, 100) } == WAIT_OBJECT_0;
            if self.looked.elapsed() >= LOOK {
                self.looked = Instant::now();
                if self.is_another_default() {
                    return Err(Error::Lost("the user has chosen another device for sound".into()));
                }
            }
            let padding = self.padding()?;
            // A device that sleeps does not wake us, and that is no gap.
            self.gaps += u64::from(woken && padding == 0);
            self.free = self.size.saturating_sub(padding);
        } else {
            self.free = self.size;
        }
        Ok(self.free as usize)
    }

    fn write(&mut self, samples: &[Frame]) -> Result<(), Error> {
        let samples = &samples[..samples.len().min(self.free as usize)];
        let count = samples.len() as u32;
        let mut to = null_mut();
        // SAFETY: `to` lives until the end of the call.
        good(unsafe { (self.render.table().GetBuffer)(self.render.this(), count, &mut to) }).map_err(lost)?;
        if !to.is_null() {
            // SAFETY: there is room for `count` samples of the format that `open` asked for, until `ReleaseBuffer`.
            unsafe { std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), to, size_of_val(samples)) };
        }
        // SAFETY: as many as were asked for
        good(unsafe { (self.render.table().ReleaseBuffer)(self.render.this(), count, 0) }).map_err(lost)?;
        self.free -= count;
        if !self.started {
            // SAFETY: no pointer but the object.
            good(unsafe { (self.client.table().Start)(self.client.this()) }).map_err(lost)?;
            self.started = true;
        }
        Ok(())
    }

    fn gaps(&mut self) -> u64 {
        std::mem::take(&mut self.gaps)
    }

    fn finish(&mut self) {
        for _ in 0..20 {
            if !self.started || self.padding().is_ok_and(|p| p == 0) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // SAFETY: no pointer but the object. An error means that it does not play, and that is what is wanted.
        unsafe { (self.client.table().Stop)(self.client.this()) };
    }
}
