//! Draws a `Frame` with DirectX 12, in a window of `win32_surface.rs` or, for tests, into a picture that is read back. Experimental, and
//! only for who asks for it with `TANDA_RENDERER`. docs/decisions/067-own-renderer.md has the reasons and what comes next.
//!
//! It is as simple as it can be: one list of commands, and after each frame it waits until the card is done. So whatever a frame used may
//! be written or freed before the next one. The corners of a frame go through memory for uploads into memory of the card.
//!
//! What goes wrong is an `Error` with the words of the system, and from then on every frame gives the same one: nothing is tried again on
//! a card that is lost.
mod api;
#[cfg(test)]
mod tests;

use crate::gl::{Frame, Mat4};
use crate::mesh::Texture;
use crate::Error;
use api::{
    Adapter, AdapterDesc, Allocator, Barrier, Blend, Bytecode, ClearValue, Com, Constants, CopyPlace, CpuPlace, DepthStencil,
    DescriptorHeap, DescriptorHeapDesc, DescriptorRange, Device, Factory, Fence, FirstSwapchain, FixedSampler, GpuPlace, HeapProperties,
    Input, Inputs, List, Parameter, ParameterKind, Pipeline, PipelineDesc, Queue, QueueDesc, Raster, Resource, ResourceDesc, RootSignature,
    RootSignatureDesc, Rows, Samples, Swapchain, SwapchainDesc, Table, TargetBlend, VertexView, Viewport, HRESULT,
};
use std::mem::{size_of, size_of_val, ManuallyDrop};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// Pictures that a window has: one is shown while the other one is drawn.
const PICTURES: u32 = 2;
/// The longest side of a picture that every card takes
const MAX_TARGET: u32 = 16_384;
/// Rows of a picture begin at multiples of this in memory for uploads.
const PITCH: usize = 256;
/// The least memory for corners
const LEAST: usize = 64 * 1024;
/// How long a frame may take on the card. Windows itself restarts a card that hangs for some seconds; this is for when that does not
/// happen.
const PATIENCE: Duration = Duration::from_secs(30);

/// Which card draws
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Card {
    /// The one that Windows lists first
    First,
    /// WARP, the one in software that is a part of Windows
    Software,
}

/// The compiled shaders of `scene.hlsl`
#[derive(Clone, Copy)]
struct Shaders<'a> {
    color: [&'a [u8]; 2],
    picture: [&'a [u8]; 2],
}

const SHADERS: Shaders = Shaders {
    color: [include_bytes!("dx12/color_vs.cso"), include_bytes!("dx12/color_ps.cso")],
    picture: [include_bytes!("dx12/picture_vs.cso"), include_bytes!("dx12/picture_ps.cso")],
};

/// Behind a matrix for OpenGL, it brings depth from -1 to 1 to depth from 0 to 1.
const HALF_DEPTH: Mat4 = Mat4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5, 1.0]);

/// What a code of Windows means, as far as somebody can do something about it
fn meaning(code: HRESULT) -> String {
    let words = match code {
        api::DEVICE_REMOVED => "the graphics card was taken away, or its driver was changed or restarted",
        api::DEVICE_HUNG => "the graphics card did not come to an end with what it had to draw",
        api::DEVICE_RESET => "the graphics card was reset",
        api::DRIVER_ERROR => "the driver of the graphics card failed",
        api::NOT_SUPPORTED => "the graphics card or its driver cannot do this",
        api::OUT_OF_MEMORY => "there is not enough memory",
        _ => return format!("error 0x{code:08X}"),
    };
    format!("{words} (0x{code:08X})")
}

/// The error while something is made that is needed to draw at all
fn cannot(what: &str) -> impl Fn(HRESULT) -> Error + '_ {
    move |code| Error::NoScreen(format!("DirectX 12 cannot {what}: {}", meaning(code)))
}

fn check(code: HRESULT) -> Result<(), HRESULT> {
    if code < 0 {
        Err(code)
    } else {
        Ok(())
    }
}

/// An event of Windows, on which the thread sleeps until the card is done
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle belongs to `self`.
        unsafe { CloseHandle(self.0) };
    }
}

/// Memory for uploads that the processor sees the whole time
struct Upload {
    memory: Com<Resource>,
    bytes: *mut u8,
    size: usize,
}

impl Upload {
    fn new(device: &Com<Device>, size: usize) -> Result<Upload, HRESULT> {
        let memory = buffer(device, api::HEAP_UPLOAD, size, api::STATE_UPLOAD)?;
        let mut bytes = null_mut();
        // SAFETY: the memory is a buffer for uploads, and the program reads nothing of it. It may stay mapped until it is freed.
        check(unsafe { memory.Map(0, &[0, 0], &mut bytes) })?;
        Ok(Upload { memory, bytes: bytes.cast(), size })
    }

    /// Writes `from` at `at`, which must not be in use by the card.
    fn write<T: Copy>(&self, at: usize, from: &[T]) {
        let long = size_of_val(from);
        assert!(at.checked_add(long).is_some_and(|end| end <= self.size), "more is uploaded than there is memory for");
        // SAFETY: it fits, as was just seen, and memory of the card and of the program do not overlap.
        unsafe { std::ptr::copy_nonoverlapping(from.as_ptr().cast::<u8>(), self.bytes.add(at), long) };
    }
}

/// A picture on the card, for as long as some mesh has it
struct Skin {
    id: u64,
    owner: Weak<Texture>,
    memory: Com<Resource>,
}

/// The place of an array of corners in the memory of the card
#[derive(Clone, Copy)]
struct Part {
    at: usize,
    bytes: usize,
    step: usize,
}

/// The arrays that belong to one call of the card. They have the same length.
struct Draw {
    corners: u32,
    parts: Vec<Part>,
}

/// Collects the arrays of a frame, one behind the other.
#[derive(Default)]
struct Plan<'a> {
    pieces: Vec<(usize, &'a [f32])>,
    size: usize,
}

impl<'a> Plan<'a> {
    /// The first `corners` of an array
    fn add<const N: usize>(&mut self, corners: usize, all: &'a [[f32; N]]) -> Part {
        let floats = all[..corners].as_flattened();
        let part = Part { at: self.size, bytes: size_of_val(floats), step: N * size_of::<f32>() };
        self.pieces.push((part.at, floats));
        self.size += part.bytes;
        part
    }
}

/// Where a frame is seen
enum Goal {
    Window {
        chain: Com<Swapchain>,
        /// Empty only while the size changes
        pictures: Vec<Com<Resource>>,
    },
    /// A picture, and memory from which the program reads it
    #[cfg(test)]
    Picture { picture: Option<Com<Resource>>, copy: Option<Com<Resource>> },
}

struct Inner {
    // Fields are dropped from the top down: first what uses the device, and that last.
    goal: Goal,
    size: (u32, u32),
    depth: Option<Com<Resource>>,
    target_places: Com<DescriptorHeap>,
    depth_places: Com<DescriptorHeap>,
    /// One place for each group of triangles with a picture, written again for every frame, and how many there are
    picture_places: Option<(Com<DescriptorHeap>, usize)>,
    skins: Vec<Skin>,
    /// The corners of a frame: where the program writes them, and where the card reads them
    corners: Option<(Upload, Com<Resource>)>,
    /// What the frame that is drawn now needs until it is done
    until_done: Vec<Upload>,
    signature: Com<RootSignature>,
    colored: Com<Pipeline>,
    pictured: Com<Pipeline>,
    flat: Com<Pipeline>,
    list: Com<List>,
    allocator: Com<Allocator>,
    fence: Com<Fence>,
    fence_value: u64,
    /// `PATIENCE`, and less in a test
    patience: Duration,
    event: Event,
    queue: Com<Queue>,
    device: Com<Device>,
    /// The card may still be busy with what this has, and does not answer. Then nothing is freed.
    stuck: bool,
}

/// DirectX 12 for one window. All of it is used only on the thread that made it.
pub(crate) struct Dx12 {
    inner: ManuallyDrop<Inner>,
    /// Why it does not draw any more
    lost: Option<Error>,
}

/// Whether Windows itself is this card. Where the real one has no driver, the first card of the list is in software too, and then its
/// flags do not say so. These numbers are what its documentation says to look at.
fn is_in_software(desc: &AdapterDesc) -> bool {
    const MICROSOFT: u32 = 0x1414;
    const BASIC_RENDER_DRIVER: u32 = 0x8c;
    desc.flags & api::ADAPTER_SOFTWARE != 0 || desc.numbers[..2] == [MICROSOFT, BASIC_RENDER_DRIVER]
}

/// The adapter for a card. A window never gets another one than was asked for.
fn adapter(factory: &Com<Factory>, card: Card) -> Result<Com<Adapter>, Error> {
    // SAFETY: both write an adapter that belongs to the caller, and the description has the size that is expected.
    unsafe {
        if card == Card::Software {
            return Com::get(|id, out| factory.EnumWarpAdapter(id, out)).map_err(cannot("find the card in software of Windows"));
        }
        let none = "DirectX 12 finds no graphics card with a driver. TANDA_RENDERER=dx12-software draws without one, and slowly";
        let found = Com::<Adapter>::get(|_, out| factory.EnumAdapters1(0, out)).map_err(|code| match code {
            api::NOT_FOUND => Error::NoScreen(none.into()),
            code => cannot("list the graphics cards")(code),
        })?;
        let mut desc: AdapterDesc = std::mem::zeroed();
        check(found.GetDesc1(&mut desc)).map_err(cannot("ask what the graphics card is"))?;
        // Without a card or its driver, Windows lists the one in software. Who wants that says so.
        if is_in_software(&desc) {
            return Err(Error::NoScreen(none.into()));
        }
        Ok(found)
    }
}

fn buffer(device: &Com<Device>, heap: i32, size: usize, state: i32) -> Result<Com<Resource>, HRESULT> {
    let desc = ResourceDesc {
        dimension: api::BUFFER,
        width: size as u64,
        height: 1,
        depth: 1,
        levels: 1,
        samples: Samples { count: 1, quality: 0 },
        layout: api::ROW_MAJOR,
        ..Default::default()
    };
    memory(device, heap, &desc, state, None)
}

fn texture(
    device: &Com<Device>,
    (width, height): (u32, u32),
    format: i32,
    flags: i32,
    state: i32,
    clear: Option<ClearValue>,
) -> Result<Com<Resource>, HRESULT> {
    let desc = ResourceDesc {
        dimension: api::TEXTURE_2D,
        width: width.into(),
        height,
        depth: 1,
        levels: 1,
        format,
        samples: Samples { count: 1, quality: 0 },
        flags,
        ..Default::default()
    };
    memory(device, api::HEAP_DEFAULT, &desc, state, clear)
}

fn memory(device: &Com<Device>, heap: i32, desc: &ResourceDesc, state: i32, clear: Option<ClearValue>) -> Result<Com<Resource>, HRESULT> {
    let heap = HeapProperties { kind: heap, made_on: 1, seen_by: 1, ..Default::default() };
    let clear = clear.as_ref().map_or(null(), |clear| clear as *const ClearValue);
    // SAFETY: the descriptions live until the end of the call, which writes a resource that belongs to the caller.
    unsafe { Com::get(|id, out| device.CreateCommittedResource(&heap, 0, desc, state, clear, id, out)) }
}

fn places(device: &Com<Device>, kind: i32, count: usize, flags: i32) -> Result<Com<DescriptorHeap>, HRESULT> {
    let desc = DescriptorHeapDesc { kind, count: count as u32, flags, node: 0 };
    // SAFETY: as in `memory`.
    unsafe { Com::get(|id, out| device.CreateDescriptorHeap(&desc, id, out)) }
}

/// The place with this number in a heap. The heap has to have so many.
fn place(device: &Com<Device>, heap: &Com<DescriptorHeap>, kind: i32, at: usize) -> CpuPlace {
    let mut first = CpuPlace::default();
    // SAFETY: the first of the heap is written into `first`.
    unsafe {
        heap.GetCPUDescriptorHandleForHeapStart(&mut first);
        CpuPlace(first.0 + at * device.GetDescriptorHandleIncrementSize(kind) as usize)
    }
}

fn change(resource: &Com<Resource>, before: i32, after: i32) -> Barrier {
    const ALL_PARTS: u32 = u32::MAX;
    Barrier { kind: 0, flags: 0, resource: resource.this(), part: ALL_PARTS, before, after }
}

/// What shaders get: a matrix, one picture, and the one way in which it is read
fn signature(api: &api::Api, device: &Com<Device>) -> Result<Com<RootSignature>, HRESULT> {
    const VERTEX: i32 = 1;
    const PIXEL: i32 = 5;
    const CORNERS_FROM_BUFFERS: i32 = 1;
    let ranges = [DescriptorRange { kind: 0, count: 1, register: 0, space: 0, offset: 0 }];
    let parameters = [
        Parameter { kind: 1, what: ParameterKind { constants: Constants { register: 0, space: 0, count: 16 } }, seen_by: VERTEX },
        Parameter { kind: 0, what: ParameterKind { table: Table { count: 1, ranges: ranges.as_ptr() } }, seen_by: PIXEL },
    ];
    let sampler = FixedSampler {
        filter: 0,       // the nearest pixel
        address: [1; 3], // begins again
        bias: 0.0,
        anisotropy: 1,
        compare: 1, // never
        border: 0,
        smallest: 0.0,
        biggest: f32::MAX,
        register: 0,
        space: 0,
        seen_by: PIXEL,
    };
    let desc = RootSignatureDesc {
        count: parameters.len() as u32,
        parameters: parameters.as_ptr(),
        sampler_count: 1,
        samplers: &sampler,
        flags: CORNERS_FROM_BUFFERS,
    };
    // SAFETY: all that the description points to lives until the end of this function, and so do the bytes made from it.
    unsafe {
        let bytes = api.signature(&desc)?;
        Com::get(|id, out| device.CreateRootSignature(0, bytes.GetBufferPointer(), bytes.GetBufferSize(), id, out))
    }
}

/// The way to draw triangles. Each input lies in an array of its own. Nothing is culled, as in OpenGL.
fn pipeline(
    device: &Com<Device>,
    signature: &Com<RootSignature>,
    [vertex, pixel]: [&[u8]; 2],
    inputs: &[(&'static std::ffi::CStr, i32)],
    depth: bool,
) -> Result<Com<Pipeline>, HRESULT> {
    const SOLID: i32 = 3;
    const NO_CULLING: i32 = 1;
    const LESS_EQUAL: i32 = 4;
    const ONLY_TRIANGLES: i32 = 3;
    // Keep, keep, keep, always
    const NO_STENCIL: [i32; 4] = [1, 1, 1, 8];
    let inputs: Vec<Input> = inputs
        .iter()
        .enumerate()
        .map(|(slot, (name, format))| Input {
            name: name.as_ptr().cast(),
            number: 0,
            format: *format,
            slot: slot as u32,
            offset: 0,
            each: 0,
            step: 0,
        })
        .collect();
    // What is drawn replaces what is there: one times the new, none of the old.
    let replace = TargetBlend { enable: 0, logic: 0, color: [2, 1, 1], alpha: [2, 1, 1], logic_kind: 4, mask: 15 };
    let mut targets = [0; 8];
    targets[0] = api::RGBA_8;
    let desc = PipelineDesc {
        signature: signature.this(),
        vertex: Bytecode::of(vertex),
        pixel: Bytecode::of(pixel),
        domain: Bytecode::NONE,
        hull: Bytecode::NONE,
        geometry: Bytecode::NONE,
        stream_out: [0; 4],
        blend: Blend { alpha_to_coverage: 0, independent: 0, targets: [replace; 8] },
        sample_mask: u32::MAX,
        raster: Raster { fill: SOLID, cull: NO_CULLING, clip_depth: 1, ..Default::default() },
        depth: DepthStencil {
            enable: i32::from(depth),
            write: i32::from(depth),
            compare: LESS_EQUAL,
            stencil: 0,
            read_mask: 0,
            write_mask: 0,
            front: NO_STENCIL,
            back: NO_STENCIL,
        },
        inputs: Inputs { all: inputs.as_ptr(), count: inputs.len() as u32 },
        strip_cut: 0,
        topology: ONLY_TRIANGLES,
        target_count: 1,
        targets,
        depth_format: api::DEPTH_FLOAT,
        samples: Samples { count: 1, quality: 0 },
        node: 0,
        cached: Bytecode::NONE,
        flags: 0,
    };
    // SAFETY: all that the description points to lives until the end of this function.
    unsafe { Com::get(|id, out| device.CreateGraphicsPipelineState(&desc, id, out)) }
}

impl Dx12 {
    /// SAFETY: on the thread of `window`, which is a window of this program that lives longer than what this gives.
    pub unsafe fn open(window: HWND, card: Card) -> Result<Dx12, Error> {
        Dx12::new(card, SHADERS, |factory, queue| {
            let desc = SwapchainDesc {
                // 0 by 0 is the size of the window.
                format: api::RGBA_8,
                samples: Samples { count: 1, quality: 0 },
                usage: api::USE_AS_TARGET,
                count: PICTURES,
                effect: api::SWAP_FLIP_DISCARD,
                ..Default::default()
            };
            let first =
                Com::<FirstSwapchain>::get(|_, out| factory.CreateSwapChainForHwnd(queue.this(), window, &desc, null(), null_mut(), out))
                    .map_err(cannot("draw in a window"))?;
            check(factory.MakeWindowAssociation(window, api::LEAVE_WINDOW_ALONE)).map_err(cannot("draw in a window"))?;
            Ok(Goal::Window { chain: first.query().map_err(cannot("draw in a window"))?, pictures: vec![] })
        })
    }

    fn new(card: Card, shaders: Shaders, goal: impl FnOnce(&Com<Factory>, &Com<Queue>) -> Result<Goal, Error>) -> Result<Dx12, Error> {
        let api = api::api()?;
        let factory = api.factory().map_err(cannot("start"))?;
        let adapter = adapter(&factory, card)?;
        // SAFETY: descriptions live until the end of each call, and what is written belongs to the caller.
        unsafe {
            let device = api.device(adapter.this()).map_err(cannot("use the graphics card"))?;
            let queue = QueueDesc { kind: api::DIRECT, ..Default::default() };
            let queue: Com<Queue> =
                Com::get(|id, out| device.CreateCommandQueue(&queue, id, out)).map_err(cannot("give commands to the card"))?;
            let commands = cannot("make a list of commands");
            let allocator: Com<Allocator> = Com::get(|id, out| device.CreateCommandAllocator(api::DIRECT, id, out)).map_err(&commands)?;
            let list: Com<List> =
                Com::get(|id, out| device.CreateCommandList(0, api::DIRECT, allocator.this(), null_mut(), id, out)).map_err(&commands)?;
            // It is made open, and every frame opens it.
            check(list.Close()).map_err(&commands)?;
            let fence: Com<Fence> = Com::get(|id, out| device.CreateFence(0, 0, id, out)).map_err(cannot("wait for the card"))?;
            let event = Event(CreateEventW(null(), 0, 0, null()));
            if event.0.is_null() {
                return Err(Error::NoScreen("DirectX 12 cannot wait for the card: Windows gives no event".into()));
            }
            let signature = signature(api, &device).map_err(cannot("describe what its shaders get"))?;
            let pipe = cannot("make its shaders ready");
            let color = [(c"POSITION", api::RGB_FLOAT), (c"COLOR", api::RGB_FLOAT)];
            let picture = [color[0], color[1], (c"TEXCOORD", api::RG_FLOAT), (c"HAZE", api::RGB_FLOAT)];
            let colored = pipeline(&device, &signature, shaders.color, &color, true).map_err(&pipe)?;
            let pictured = pipeline(&device, &signature, shaders.picture, &picture, true).map_err(&pipe)?;
            let flat = pipeline(&device, &signature, shaders.color, &color, false).map_err(&pipe)?;
            let heap = cannot("make places for its pictures");
            let inner = Inner {
                goal: goal(&factory, &queue)?,
                size: (0, 0),
                depth: None,
                target_places: places(&device, api::FOR_TARGETS, PICTURES as usize, 0).map_err(&heap)?,
                depth_places: places(&device, api::FOR_DEPTH, 1, 0).map_err(&heap)?,
                picture_places: None,
                skins: vec![],
                corners: None,
                until_done: vec![],
                signature,
                colored,
                pictured,
                flat,
                list,
                allocator,
                fence,
                fence_value: 0,
                patience: PATIENCE,
                event,
                queue,
                device,
                stuck: false,
            };
            Ok(Dx12 { inner: ManuallyDrop::new(inner), lost: None })
        }
    }

    /// Draws and shows a frame. Once this gave an error, it gives the same one for every frame.
    /// SAFETY: on the thread that made this.
    pub unsafe fn draw(&mut self, frame: &Frame, size: (u32, u32)) -> Result<(), Error> {
        if let Some(lost) = &self.lost {
            return Err(lost.clone());
        }
        let drawn = self.inner.draw(frame, size);
        drawn.map_err(|code| {
            let lost = self.inner.give_up(code);
            self.lost = Some(lost.clone());
            lost
        })
    }
}

impl Drop for Dx12 {
    fn drop(&mut self) {
        if !self.inner.stuck {
            // SAFETY: it is not used after this. The card is done with every frame, or is gone.
            unsafe { ManuallyDrop::drop(&mut self.inner) };
        }
    }
}

impl Inner {
    unsafe fn draw(&mut self, frame: &Frame, size: (u32, u32)) -> Result<(), HRESULT> {
        self.resize((size.0.clamp(1, MAX_TARGET), size.1.clamp(1, MAX_TARGET)))?;
        // The pictures that the program has no more. The card is done with the frames that had them.
        self.skins.retain(|skin| skin.owner.strong_count() > 0);

        let mut plan = Plan::default();
        let corners = frame.verts.len().min(frame.colors.len());
        let colored = Draw { corners: corners as u32, parts: vec![plan.add(corners, &frame.verts), plan.add(corners, &frame.colors)] };
        let pictured: Vec<Draw> = frame
            .textured
            .iter()
            .map(|batch| {
                let n = batch.verts.len().min(batch.colors.len()).min(batch.uvs.len()).min(batch.haze.len());
                let parts = vec![plan.add(n, &batch.verts), plan.add(n, &batch.colors), plan.add(n, &batch.uvs), plan.add(n, &batch.haze)];
                Draw { corners: n as u32, parts }
            })
            .collect();
        let (at, color): (Vec<[f32; 3]>, Vec<[f32; 3]>) = frame.flat.iter().map(|([x, y], color)| ([*x, *y, 0.0], *color)).unzip();
        let flat = Draw { corners: at.len() as u32, parts: vec![plan.add(at.len(), &at), plan.add(at.len(), &color)] };

        check(self.allocator.Reset())?;
        check(self.list.Reset(self.allocator.this(), null_mut()))?;
        self.pour(&plan)?;
        for batch in &frame.textured {
            self.upload(&batch.texture)?;
        }
        self.lay_out(frame)?;

        let list = &self.list;
        let (target, at, shown) = match &self.goal {
            Goal::Window { chain, pictures } => {
                let at = chain.GetCurrentBackBufferIndex() as usize;
                (&pictures[at], at, api::STATE_COMMON)
            }
            #[cfg(test)]
            Goal::Picture { picture, .. } => (picture.as_ref().ok_or(api::NOT_FOUND)?, 0, api::STATE_COPY_FROM),
        };
        list.ResourceBarrier(1, &change(target, shown, api::STATE_TARGET));
        let target_place = place(&self.device, &self.target_places, api::FOR_TARGETS, at);
        let depth_place = place(&self.device, &self.depth_places, api::FOR_DEPTH, 0);
        list.OMSetRenderTargets(1, &target_place, 0, &depth_place);
        let [red, green, blue] = frame.clear_color;
        list.ClearRenderTargetView(target_place, [red, green, blue, 1.0].as_ptr(), 0, null());
        list.ClearDepthStencilView(depth_place, api::CLEAR_DEPTH, 1.0, 0, 0, null());
        let (width, height) = self.size;
        list.RSSetViewports(1, &Viewport { width: width as f32, height: height as f32, far: 1.0, ..Default::default() });
        list.RSSetScissorRects(1, &[0, 0, width as i32, height as i32]);
        list.IASetPrimitiveTopology(api::TRIANGLES);
        list.SetGraphicsRootSignature(self.signature.this());

        self.look_through(&HALF_DEPTH.multiply(&frame.projection).multiply(&frame.view));
        if colored.corners > 0 {
            list.SetPipelineState(self.colored.this());
            self.triangles(&colored);
        }
        if let (Some((heap, _)), false) = (&self.picture_places, pictured.is_empty()) {
            list.SetDescriptorHeaps(1, &heap.this());
            list.SetPipelineState(self.pictured.this());
            let mut first = GpuPlace::default();
            heap.GetGPUDescriptorHandleForHeapStart(&mut first);
            let step = u64::from(self.device.GetDescriptorHandleIncrementSize(api::FOR_PICTURES));
            for (i, draw) in pictured.iter().enumerate().filter(|(_, draw)| draw.corners > 0) {
                list.SetGraphicsRootDescriptorTable(1, GpuPlace(first.0 + i as u64 * step));
                self.triangles(draw);
            }
        }
        if flat.corners > 0 {
            // Its places are those of the screen already, and nothing hides it.
            self.look_through(&Mat4::identity());
            list.SetPipelineState(self.flat.this());
            self.triangles(&flat);
        }

        list.ResourceBarrier(1, &change(target, api::STATE_TARGET, shown));
        #[cfg(test)]
        if let Goal::Picture { copy: Some(copy), .. } = &self.goal {
            let rows = Rows { offset: 0, format: api::RGBA_8, width, height, depth: 1, pitch: pitch(width) as u32 };
            let to = CopyPlace { resource: copy.this(), kind: 1, rows };
            let from = CopyPlace { resource: target.this(), kind: 0, rows: Rows::default() };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, null());
        }
        check(list.Close())?;
        self.queue.ExecuteCommandLists(1, &list.this());
        match &self.goal {
            // Without waiting for the screen: the pace of the window does that.
            Goal::Window { chain, .. } => check(chain.Present(0, 0))?,
            #[cfg(test)]
            Goal::Picture { .. } => {}
        }
        self.wait()?;
        self.until_done.clear();
        Ok(())
    }

    /// Makes the pictures that are drawn into as big as the window. The card is done with them.
    unsafe fn resize(&mut self, size: (u32, u32)) -> Result<(), HRESULT> {
        if self.size == size {
            return Ok(());
        }
        let (width, height) = size;
        match &mut self.goal {
            Goal::Window { chain, pictures } => {
                pictures.clear();
                check(chain.ResizeBuffers(PICTURES, width, height, api::RGBA_8, 0))?;
                for i in 0..PICTURES {
                    let picture: Com<Resource> = Com::get(|id, out| chain.GetBuffer(i, id, out))?;
                    let at = place(&self.device, &self.target_places, api::FOR_TARGETS, i as usize);
                    self.device.CreateRenderTargetView(picture.this(), null(), at);
                    pictures.push(picture);
                }
            }
            #[cfg(test)]
            Goal::Picture { picture, copy } => {
                let new = texture(&self.device, size, api::RGBA_8, api::ALLOW_TARGET, api::STATE_COPY_FROM, None)?;
                let at = place(&self.device, &self.target_places, api::FOR_TARGETS, 0);
                self.device.CreateRenderTargetView(new.this(), null(), at);
                *picture = Some(new);
                *copy = Some(buffer(&self.device, api::HEAP_READBACK, pitch(width) * height as usize, api::STATE_COPY_TO)?);
            }
        }
        self.depth = None;
        let clear = ClearValue { format: api::DEPTH_FLOAT, value: [1.0, 0.0, 0.0, 0.0] };
        let flags = api::ALLOW_DEPTH | api::NO_SHADER_READS_IT;
        let depth = texture(&self.device, size, api::DEPTH_FLOAT, flags, api::STATE_DEPTH, Some(clear))?;
        self.device.CreateDepthStencilView(depth.this(), null(), place(&self.device, &self.depth_places, api::FOR_DEPTH, 0));
        self.depth = Some(depth);
        self.size = size;
        Ok(())
    }

    /// Brings the corners of a frame to the card, whose memory for them grows when it has to.
    unsafe fn pour(&mut self, plan: &Plan) -> Result<(), HRESULT> {
        if plan.size == 0 {
            return Ok(());
        }
        if self.corners.as_ref().is_none_or(|(upload, _)| upload.size < plan.size) {
            let size = plan.size.max(LEAST).next_power_of_two();
            // The old one goes first, so that both are never there together.
            self.corners = None;
            let on_card = buffer(&self.device, api::HEAP_DEFAULT, size, api::STATE_COMMON)?;
            self.corners = Some((Upload::new(&self.device, size)?, on_card));
        }
        let Some((upload, on_card)) = &self.corners else { return Ok(()) };
        for (at, floats) in &plan.pieces {
            upload.write(*at, floats);
        }
        // A buffer goes from `COMMON` to where it is copied to by itself, and back when the list is done.
        self.list.CopyBufferRegion(on_card.this(), 0, upload.memory.this(), 0, plan.size as u64);
        self.list.ResourceBarrier(1, &change(on_card, api::STATE_COPY_TO, api::STATE_CORNERS));
        Ok(())
    }

    /// Brings a picture to the card, unless it is there.
    unsafe fn upload(&mut self, picture: &Arc<Texture>) -> Result<(), HRESULT> {
        if self.skins.iter().any(|skin| skin.id == picture.id) {
            return Ok(());
        }
        let (width, height) = (picture.width, picture.height);
        let (wide, pitch) = (width as usize, pitch(width));
        // Made in `COMMON`, and not where it is copied to, which would be as right: GPU-based validation on WARP sometimes takes the state
        // in which a picture was made for its present one, for good, and then finds a mistake in every frame with it (decision 067).
        let memory = texture(&self.device, (width, height), api::RGBA_8, 0, api::STATE_COMMON, None)?;
        let upload = Upload::new(&self.device, pitch * height as usize)?;
        let mut row = Vec::with_capacity(wide);
        for (y, rgb) in picture.rgb.chunks_exact(wide * 3).enumerate() {
            row.clear();
            row.extend(rgb.as_chunks::<3>().0.iter().map(|&[r, g, b]| [r, g, b, 255]));
            upload.write(y * pitch, &row);
        }
        let to = CopyPlace { resource: memory.this(), kind: 0, rows: Rows::default() };
        let rows = Rows { offset: 0, format: api::RGBA_8, width, height, depth: 1, pitch: pitch as u32 };
        let from = CopyPlace { resource: upload.memory.this(), kind: 1, rows };
        self.list.ResourceBarrier(1, &change(&memory, api::STATE_COMMON, api::STATE_COPY_TO));
        self.list.CopyTextureRegion(&to, 0, 0, 0, &from, null());
        self.list.ResourceBarrier(1, &change(&memory, api::STATE_COPY_TO, api::STATE_PICTURE));
        self.until_done.push(upload);
        self.skins.push(Skin { id: picture.id, owner: Arc::downgrade(picture), memory });
        Ok(())
    }

    /// Writes where the picture of each group of triangles is. The card is done with the last frame, so the places are free.
    unsafe fn lay_out(&mut self, frame: &Frame) -> Result<(), HRESULT> {
        let count = frame.textured.len();
        if count == 0 {
            return Ok(());
        }
        if self.picture_places.as_ref().is_none_or(|(_, room)| *room < count) {
            let room = count.next_power_of_two();
            self.picture_places = Some((places(&self.device, api::FOR_PICTURES, room, api::SEEN_BY_SHADERS)?, room));
        }
        let Some((heap, _)) = &self.picture_places else { return Ok(()) };
        for (i, batch) in frame.textured.iter().enumerate() {
            let skin = self.skins.iter().find(|skin| skin.id == batch.texture.id).ok_or(api::NOT_FOUND)?;
            let at = place(&self.device, heap, api::FOR_PICTURES, i);
            self.device.CreateShaderResourceView(skin.memory.this(), null(), at);
        }
        Ok(())
    }

    unsafe fn look_through(&self, matrix: &Mat4) {
        self.list.SetGraphicsRoot32BitConstants(0, 16, matrix.0.as_ptr().cast(), 0);
    }

    /// Draws arrays that `pour` brought to the card. There is at least one corner.
    unsafe fn triangles(&self, draw: &Draw) {
        let Some((_, on_card)) = &self.corners else { return };
        let start = on_card.GetGPUVirtualAddress();
        let view = |part: &Part| VertexView { address: start + part.at as u64, bytes: part.bytes as u32, step: part.step as u32 };
        let views: Vec<VertexView> = draw.parts.iter().map(view).collect();
        self.list.IASetVertexBuffers(0, views.len() as u32, views.as_ptr());
        self.list.DrawInstanced(draw.corners, 1, 0, 0);
    }

    /// Sleeps until the card has done all that it was given.
    unsafe fn wait(&mut self) -> Result<(), HRESULT> {
        /// What a fence says when its card is gone
        const GONE: u64 = u64::MAX;
        const LOOK_AGAIN: u32 = 100;
        self.fence_value += 1;
        check(self.queue.Signal(self.fence.this(), self.fence_value))?;
        let end = Instant::now() + self.patience;
        loop {
            check(self.device.GetDeviceRemovedReason())?;
            let done = self.fence.GetCompletedValue();
            if done == GONE {
                return Err(api::DEVICE_REMOVED);
            }
            if done >= self.fence_value {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(api::DEVICE_HUNG);
            }
            check(self.fence.SetEventOnCompletion(self.fence_value, self.event.0))?;
            // It looks again also without the event, so no mistake of a driver makes it wait forever.
            WaitForSingleObject(self.event.0, LOOK_AGAIN);
        }
    }

    /// The error for a frame that did not work, after which the card is done with it, or gone, or `stuck`.
    unsafe fn give_up(&mut self, code: HRESULT) -> Error {
        // Many functions only say that the card is gone, and this one says why.
        let gone = self.device.GetDeviceRemovedReason();
        if gone >= 0 && (code == api::DEVICE_HUNG || self.wait().is_err()) {
            self.stuck = self.device.GetDeviceRemovedReason() >= 0;
        }
        let code = if gone < 0 { gone } else { code };
        Error::Lost(format!("DirectX 12 cannot draw any more: {}", meaning(code)))
    }
}

/// The bytes from one row of a picture to the next in memory for uploads
fn pitch(width: u32) -> usize {
    (width as usize * 4).next_multiple_of(PITCH)
}
