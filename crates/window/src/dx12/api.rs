//! The functions, interfaces, structs and numbers of DirectX 12 and DXGI that are needed, and no others. `windows-sys` has none of them.
//!
//! An interface of COM is a table of functions, and each function has its place in it, which is written before its name here. The places
//! are those of `d3d12.h` and `dxgi*.h`. **A wrong one is a crash that no compiler sees**, so every function is called by a test.
//! Functions that give back a struct get a hidden pointer to it after the object: it is an argument here.
//!
//! Nothing is loaded before the first window that asks for DirectX 12.
#![allow(non_snake_case, clippy::too_many_arguments)]
use crate::win32_surface::{load_system, system_fns};
use crate::Error;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::{offset_of, size_of};
use std::ptr::{null, null_mut, NonNull};
use std::sync::OnceLock;
pub(super) use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{BOOL, HANDLE, HWND};

pub(super) type This = *mut c_void;

/// An interface: the number by which Windows is asked for it
pub(super) trait Interface {
    const ID: GUID;
}

/// An object of Windows that is given back when it is dropped
pub(super) struct Com<T>(NonNull<*const *const c_void>, PhantomData<T>);

impl<T: Interface> Com<T> {
    /// Asks Windows for an object: `make` gets the number of the interface and writes the object where the pointer says.
    ///
    /// # Safety
    /// When `make` gives no error, it has written an object with the interface `T` that belongs to the caller now.
    pub unsafe fn get(make: impl FnOnce(*const GUID, *mut This) -> HRESULT) -> Result<Com<T>, HRESULT> {
        const NO_POINTER: HRESULT = 0x8000_4003_u32 as HRESULT;
        let mut object = null_mut();
        let code = make(&T::ID, &mut object);
        if code < 0 {
            return Err(code);
        }
        NonNull::new(object.cast()).map(|object| Com(object, PhantomData)).ok_or(NO_POINTER)
    }

    /// The same object with another interface, when it has that
    pub fn query<U: Interface>(&self) -> Result<Com<U>, HRESULT> {
        type Query = unsafe extern "system" fn(This, *const GUID, *mut This) -> HRESULT;
        // SAFETY: `QueryInterface` is the first function of every interface, and what it writes belongs to the caller.
        unsafe { Com::get(|id, out| std::mem::transmute::<*const c_void, Query>(self.function(0))(self.this(), id, out)) }
    }
}

impl<T> Com<T> {
    pub fn this(&self) -> This {
        self.0.as_ptr().cast()
    }

    /// SAFETY: the table of `T` has a place with this number.
    unsafe fn function(&self, at: usize) -> *const c_void {
        *(*self.0.as_ptr()).add(at)
    }
}

impl<T> Drop for Com<T> {
    fn drop(&mut self) {
        // SAFETY: `Release` is the third function of every interface. The object belongs to `self` and is not used after this.
        unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn(This) -> u32>(self.function(2))(self.this()) };
    }
}

macro_rules! interfaces {
    ($($(#[$note:meta])* $name:ident $id:literal { $($(#[$only:meta])* $at:literal $function:ident($($arg:ident: $kind:ty),*) $(-> $ret:ty)?;)* })*) => {$(
        $(#[$note])*
        pub(super) enum $name {}

        $(#[$note])*
        impl Interface for $name {
            const ID: GUID = GUID::from_u128($id);
        }

        $(#[$note])*
        impl Com<$name> {
            $(
                $(#[$only])*
                /// SAFETY: as the documentation of Windows says for this function.
                pub unsafe fn $function(&self, $($arg: $kind),*) $(-> $ret)? {
                    type Function = unsafe extern "system" fn(This, $($kind),*) $(-> $ret)?;
                    std::mem::transmute::<*const c_void, Function>(self.function($at))(self.this(), $($arg),*)
                }
            )*
        }
    )*};
}

interfaces! {
    Device 0x189819f1_1db6_4b57_be54_1821339b85f7 {
        8 CreateCommandQueue(desc: *const QueueDesc, id: *const GUID, out: *mut This) -> HRESULT;
        9 CreateCommandAllocator(kind: i32, id: *const GUID, out: *mut This) -> HRESULT;
        10 CreateGraphicsPipelineState(desc: *const PipelineDesc, id: *const GUID, out: *mut This) -> HRESULT;
        12 CreateCommandList(node: u32, kind: i32, allocator: This, pipeline: This, id: *const GUID, out: *mut This) -> HRESULT;
        14 CreateDescriptorHeap(desc: *const DescriptorHeapDesc, id: *const GUID, out: *mut This) -> HRESULT;
        15 GetDescriptorHandleIncrementSize(kind: i32) -> u32;
        16 CreateRootSignature(node: u32, bytes: *const c_void, size: usize, id: *const GUID, out: *mut This) -> HRESULT;
        18 CreateShaderResourceView(resource: This, desc: *const c_void, at: CpuPlace);
        20 CreateRenderTargetView(resource: This, desc: *const c_void, at: CpuPlace);
        21 CreateDepthStencilView(resource: This, desc: *const c_void, at: CpuPlace);
        27 CreateCommittedResource(heap: *const HeapProperties, flags: i32, desc: *const ResourceDesc, state: i32, clear: *const ClearValue, id: *const GUID, out: *mut This) -> HRESULT;
        36 CreateFence(value: u64, flags: i32, id: *const GUID, out: *mut This) -> HRESULT;
        37 GetDeviceRemovedReason() -> HRESULT;
    }
    /// The only interface that can take a card away, to see what happens then
    #[cfg(test)]
    Device5 0x8b4f173b_2fea_4b80_8f58_4307191ab95d {
        58 RemoveDevice();
    }
    Queue 0x0ec870a6_5d7e_4c22_8cfc_5baae07616ed {
        10 ExecuteCommandLists(count: u32, lists: *const This);
        14 Signal(fence: This, value: u64) -> HRESULT;
        #[cfg(test)]
        15 Wait(fence: This, value: u64) -> HRESULT;
    }
    Allocator 0x6102dee4_af59_4b09_b999_b44d73f09b24 {
        8 Reset() -> HRESULT;
    }
    List 0x5b160d0f_ac1b_4185_8ba8_b3ae42a5a455 {
        9 Close() -> HRESULT;
        10 Reset(allocator: This, pipeline: This) -> HRESULT;
        12 DrawInstanced(corners: u32, times: u32, first: u32, first_time: u32);
        15 CopyBufferRegion(to: This, to_offset: u64, from: This, from_offset: u64, bytes: u64);
        16 CopyTextureRegion(to: *const CopyPlace, x: u32, y: u32, z: u32, from: *const CopyPlace, part: *const c_void);
        20 IASetPrimitiveTopology(kind: i32);
        21 RSSetViewports(count: u32, all: *const Viewport);
        22 RSSetScissorRects(count: u32, all: *const [i32; 4]);
        25 SetPipelineState(pipeline: This);
        26 ResourceBarrier(count: u32, all: *const Barrier);
        28 SetDescriptorHeaps(count: u32, all: *const This);
        30 SetGraphicsRootSignature(signature: This);
        32 SetGraphicsRootDescriptorTable(parameter: u32, first: GpuPlace);
        36 SetGraphicsRoot32BitConstants(parameter: u32, count: u32, values: *const c_void, from: u32);
        44 IASetVertexBuffers(first: u32, count: u32, views: *const VertexView);
        46 OMSetRenderTargets(count: u32, targets: *const CpuPlace, together: BOOL, depth: *const CpuPlace);
        47 ClearDepthStencilView(at: CpuPlace, flags: i32, depth: f32, stencil: u8, count: u32, parts: *const [i32; 4]);
        48 ClearRenderTargetView(at: CpuPlace, color: *const f32, count: u32, parts: *const [i32; 4]);
    }
    DescriptorHeap 0x8efb471d_616c_4f49_90f7_127bb763fa51 {
        9 GetCPUDescriptorHandleForHeapStart(out: *mut CpuPlace) -> *mut CpuPlace;
        10 GetGPUDescriptorHandleForHeapStart(out: *mut GpuPlace) -> *mut GpuPlace;
    }
    Resource 0x696442be_a72e_4059_bc79_5b5c98040fad {
        8 Map(part: u32, read: *const [usize; 2], out: *mut This) -> HRESULT;
        11 GetGPUVirtualAddress() -> u64;
    }
    Fence 0x0a753dcf_c4d8_4b91_adf6_be5a60d95a76 {
        8 GetCompletedValue() -> u64;
        9 SetEventOnCompletion(value: u64, event: HANDLE) -> HRESULT;
        #[cfg(test)]
        10 Signal(value: u64) -> HRESULT;
    }
    Pipeline 0x765a30f3_f624_4c6f_a828_ace948622445 {}
    RootSignature 0xc54a6b66_72df_4ee8_8be5_a946a1429214 {}
    Blob 0x8ba5fb08_5195_40e2_ac58_0d989c3a0102 {
        3 GetBufferPointer() -> *const c_void;
        4 GetBufferSize() -> usize;
    }
    Factory 0x1bc6ea02_ef36_464f_bf0c_21ca39e5168a {
        8 MakeWindowAssociation(window: HWND, flags: u32) -> HRESULT;
        12 EnumAdapters1(at: u32, out: *mut This) -> HRESULT;
        15 CreateSwapChainForHwnd(queue: This, window: HWND, desc: *const SwapchainDesc, full: *const c_void, only: This, out: *mut This) -> HRESULT;
        27 EnumWarpAdapter(id: *const GUID, out: *mut This) -> HRESULT;
    }
    Adapter 0x29038f61_3839_4626_91fd_086879011a05 {
        10 GetDesc1(out: *mut AdapterDesc) -> HRESULT;
    }
    /// What a swapchain is when it is made
    FirstSwapchain 0x790a45f7_0d42_4876_983a_0a55cfe6f4aa {}
    Swapchain 0x94d99bdb_f1f8_4ab0_b236_7da0170edab1 {
        8 Present(wait: u32, flags: u32) -> HRESULT;
        9 GetBuffer(at: u32, id: *const GUID, out: *mut This) -> HRESULT;
        13 ResizeBuffers(count: u32, width: u32, height: u32, format: i32, flags: u32) -> HRESULT;
        36 GetCurrentBackBufferIndex() -> u32;
    }
    #[cfg(test)]
    Debug 0x344488b7_6846_474b_b989_f027448245e0 {
        3 EnableDebugLayer();
    }
    /// It also looks at what the card itself does, which is where a barrier that was forgotten is found.
    #[cfg(test)]
    Debug1 0xaffaa4ca_63fe_4d8e_b8ad_159000af4304 {
        4 SetEnableGPUBasedValidation(on: BOOL);
    }
    #[cfg(test)]
    InfoQueue 0x0742a90b_c387_483f_b946_30a7e4e61458 {
        4 ClearStoredMessages();
        5 GetMessage(at: u64, out: *mut Message, size: *mut usize) -> HRESULT;
        8 GetNumStoredMessages() -> u64;
    }
}

pub(super) const FEATURE_LEVEL_11_0: i32 = 0xb000;
pub(super) const DIRECT: i32 = 0;

pub(super) const FOR_PICTURES: i32 = 0;
pub(super) const FOR_TARGETS: i32 = 2;
pub(super) const FOR_DEPTH: i32 = 3;
pub(super) const SEEN_BY_SHADERS: i32 = 1;

pub(super) const HEAP_DEFAULT: i32 = 1;
pub(super) const HEAP_UPLOAD: i32 = 2;
#[cfg(test)]
pub(super) const HEAP_READBACK: i32 = 3;

pub(super) const BUFFER: i32 = 1;
pub(super) const TEXTURE_2D: i32 = 3;
pub(super) const ROW_MAJOR: i32 = 1;
#[cfg(test)]
pub(super) const ALLOW_TARGET: i32 = 1;
pub(super) const ALLOW_DEPTH: i32 = 2;
pub(super) const NO_SHADER_READS_IT: i32 = 8;

pub(super) const RGB_FLOAT: i32 = 6;
pub(super) const RG_FLOAT: i32 = 16;
pub(super) const RGBA_8: i32 = 28;
pub(super) const DEPTH_FLOAT: i32 = 40;

/// Also `PRESENT`
pub(super) const STATE_COMMON: i32 = 0;
pub(super) const STATE_CORNERS: i32 = 0x1;
pub(super) const STATE_TARGET: i32 = 0x4;
pub(super) const STATE_DEPTH: i32 = 0x10;
pub(super) const STATE_PICTURE: i32 = 0x80;
pub(super) const STATE_COPY_TO: i32 = 0x400;
#[cfg(test)]
pub(super) const STATE_COPY_FROM: i32 = 0x800;
/// What memory for uploads always is
pub(super) const STATE_UPLOAD: i32 = 0xac3;

pub(super) const CLEAR_DEPTH: i32 = 1;
pub(super) const TRIANGLES: i32 = 4;

pub(super) const SWAP_FLIP_DISCARD: i32 = 4;
pub(super) const USE_AS_TARGET: u32 = 0x20;
/// DXGI neither watches the window nor changes it when Alt and Enter are pressed.
pub(super) const LEAVE_WINDOW_ALONE: u32 = 1 | 2;
pub(super) const ADAPTER_SOFTWARE: u32 = 2;

pub(super) const DEVICE_REMOVED: HRESULT = 0x887a_0005_u32 as HRESULT;
pub(super) const DEVICE_HUNG: HRESULT = 0x887a_0006_u32 as HRESULT;
pub(super) const DEVICE_RESET: HRESULT = 0x887a_0007_u32 as HRESULT;
pub(super) const DRIVER_ERROR: HRESULT = 0x887a_0020_u32 as HRESULT;
pub(super) const NOT_FOUND: HRESULT = 0x887a_0002_u32 as HRESULT;
pub(super) const NOT_SUPPORTED: HRESULT = 0x887a_0004_u32 as HRESULT;
pub(super) const OUT_OF_MEMORY: HRESULT = 0x8007_000e_u32 as HRESULT;

/// A place in a heap of descriptors, for the processor
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct CpuPlace(pub usize);

/// The same, for the card
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct GpuPlace(pub u64);

#[repr(C)]
#[derive(Default)]
pub(super) struct QueueDesc {
    pub kind: i32,
    pub priority: i32,
    pub flags: i32,
    pub node: u32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct DescriptorHeapDesc {
    pub kind: i32,
    pub count: u32,
    pub flags: i32,
    pub node: u32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct HeapProperties {
    pub kind: i32,
    pub page: i32,
    pub pool: i32,
    pub made_on: u32,
    pub seen_by: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Samples {
    pub count: u32,
    pub quality: u32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct ResourceDesc {
    pub dimension: i32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth: u16,
    pub levels: u16,
    pub format: i32,
    pub samples: Samples,
    pub layout: i32,
    pub flags: i32,
}

/// For depth: the first of the four numbers, and no stencil
#[repr(C)]
#[derive(Default)]
pub(super) struct ClearValue {
    pub format: i32,
    pub value: [f32; 4],
}

/// From one state to another, which is the only kind that is used
#[repr(C)]
pub(super) struct Barrier {
    pub kind: i32,
    pub flags: i32,
    pub resource: This,
    pub part: u32,
    pub before: i32,
    pub after: i32,
}

/// Rows of pixels in a buffer
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Rows {
    pub offset: u64,
    pub format: i32,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub pitch: u32,
}

/// Either a texture (`kind` 0, and all of `rows` is 0, which is its first part), or rows in a buffer (`kind` 1)
#[repr(C)]
pub(super) struct CopyPlace {
    pub resource: This,
    pub kind: i32,
    pub rows: Rows,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct VertexView {
    pub address: u64,
    pub bytes: u32,
    pub step: u32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Viewport {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub near: f32,
    pub far: f32,
}

#[repr(C)]
pub(super) struct DescriptorRange {
    pub kind: i32,
    pub count: u32,
    pub register: u32,
    pub space: u32,
    pub offset: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Table {
    pub count: u32,
    pub ranges: *const DescriptorRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Constants {
    pub register: u32,
    pub space: u32,
    pub count: u32,
}

#[repr(C)]
pub(super) union ParameterKind {
    pub table: Table,
    pub constants: Constants,
}

/// `kind` says which of the two it is: 0 a table, 1 constants.
#[repr(C)]
pub(super) struct Parameter {
    pub kind: i32,
    pub what: ParameterKind,
    pub seen_by: i32,
}

#[repr(C)]
pub(super) struct FixedSampler {
    pub filter: i32,
    pub address: [i32; 3],
    pub bias: f32,
    pub anisotropy: u32,
    pub compare: i32,
    pub border: i32,
    pub smallest: f32,
    pub biggest: f32,
    pub register: u32,
    pub space: u32,
    pub seen_by: i32,
}

#[repr(C)]
pub(super) struct RootSignatureDesc {
    pub count: u32,
    pub parameters: *const Parameter,
    pub sampler_count: u32,
    pub samplers: *const FixedSampler,
    pub flags: i32,
}

#[repr(C)]
pub(super) struct Bytecode {
    pub bytes: *const c_void,
    pub size: usize,
}

impl Bytecode {
    pub const NONE: Bytecode = Bytecode { bytes: null(), size: 0 };

    pub fn of(bytes: &[u8]) -> Bytecode {
        Bytecode { bytes: bytes.as_ptr().cast(), size: bytes.len() }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct TargetBlend {
    pub enable: BOOL,
    pub logic: BOOL,
    pub color: [i32; 3],
    pub alpha: [i32; 3],
    pub logic_kind: i32,
    pub mask: u8,
}

#[repr(C)]
pub(super) struct Blend {
    pub alpha_to_coverage: BOOL,
    pub independent: BOOL,
    pub targets: [TargetBlend; 8],
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Raster {
    pub fill: i32,
    pub cull: i32,
    pub front_against_clock: BOOL,
    pub bias: i32,
    pub bias_clamp: f32,
    pub bias_slope: f32,
    pub clip_depth: BOOL,
    pub samples: BOOL,
    pub smooth_lines: BOOL,
    pub forced_samples: u32,
    pub conservative: i32,
}

#[repr(C)]
pub(super) struct DepthStencil {
    pub enable: BOOL,
    pub write: i32,
    pub compare: i32,
    pub stencil: BOOL,
    pub read_mask: u8,
    pub write_mask: u8,
    pub front: [i32; 4],
    pub back: [i32; 4],
}

#[repr(C)]
pub(super) struct Input {
    pub name: *const u8,
    pub number: u32,
    pub format: i32,
    pub slot: u32,
    pub offset: u32,
    pub each: i32,
    pub step: u32,
}

/// A struct of its own, because it is filled to 16 bytes
#[repr(C)]
pub(super) struct Inputs {
    pub all: *const Input,
    pub count: u32,
}

#[repr(C)]
pub(super) struct PipelineDesc {
    pub signature: This,
    pub vertex: Bytecode,
    pub pixel: Bytecode,
    pub domain: Bytecode,
    pub hull: Bytecode,
    pub geometry: Bytecode,
    pub stream_out: [usize; 4],
    pub blend: Blend,
    pub sample_mask: u32,
    pub raster: Raster,
    pub depth: DepthStencil,
    pub inputs: Inputs,
    pub strip_cut: i32,
    pub topology: i32,
    pub target_count: u32,
    pub targets: [i32; 8],
    pub depth_format: i32,
    pub samples: Samples,
    pub node: u32,
    pub cached: Bytecode,
    pub flags: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct SwapchainDesc {
    pub width: u32,
    pub height: u32,
    pub format: i32,
    pub stereo: BOOL,
    pub samples: Samples,
    pub usage: u32,
    pub count: u32,
    pub scaling: i32,
    pub effect: i32,
    pub alpha: i32,
    pub flags: u32,
}

#[repr(C)]
pub(super) struct AdapterDesc {
    pub name: [u16; 128],
    /// Of the maker, of the card, of the board, and its revision
    pub numbers: [u32; 4],
    pub memory: [usize; 3],
    pub local: [u32; 2],
    pub flags: u32,
}

#[cfg(test)]
#[repr(C)]
pub(super) struct Message {
    pub category: i32,
    /// 0 corruption, 1 error, 2 warning, 3 info, 4 message
    pub severity: i32,
    pub id: i32,
    pub text: *const u8,
    pub length: usize,
}

// The sizes and places are those that a program in C++ prints for a processor of 64 bits.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<QueueDesc>() == 16 && size_of::<DescriptorHeapDesc>() == 16 && size_of::<HeapProperties>() == 20);
    assert!(size_of::<ResourceDesc>() == 56 && offset_of!(ResourceDesc, format) == 32);
    assert!(size_of::<ClearValue>() == 20 && size_of::<VertexView>() == 16 && size_of::<Viewport>() == 24);
    assert!(size_of::<Barrier>() == 32 && offset_of!(Barrier, resource) == 8);
    assert!(size_of::<CopyPlace>() == 48 && offset_of!(CopyPlace, rows) == 16);
    assert!(size_of::<RootSignatureDesc>() == 40 && size_of::<Parameter>() == 32 && size_of::<DescriptorRange>() == 20);
    assert!(size_of::<FixedSampler>() == 52 && size_of::<Input>() == 32 && size_of::<Blend>() == 328);
    assert!(size_of::<Raster>() == 44 && size_of::<DepthStencil>() == 52 && size_of::<PipelineDesc>() == 656);
    assert!(offset_of!(PipelineDesc, blend) == 120 && offset_of!(PipelineDesc, sample_mask) == 448);
    assert!(offset_of!(PipelineDesc, inputs) == 552 && offset_of!(PipelineDesc, target_count) == 576);
    assert!(offset_of!(PipelineDesc, depth_format) == 612 && offset_of!(PipelineDesc, samples) == 616);
    assert!(offset_of!(PipelineDesc, cached) == 632 && offset_of!(PipelineDesc, flags) == 648);
    assert!(size_of::<SwapchainDesc>() == 48 && size_of::<AdapterDesc>() == 312 && offset_of!(AdapterDesc, flags) == 304);
};
#[cfg(all(test, target_pointer_width = "64"))]
const _: () = assert!(size_of::<Message>() == 32 && offset_of!(Message, text) == 16);

system_fns!(D3d12 {
    D3D12CreateDevice(This, i32, *const GUID, *mut This) -> HRESULT;
    D3D12SerializeRootSignature(*const RootSignatureDesc, i32, *mut This, *mut This) -> HRESULT;
});

#[cfg(test)]
system_fns!(Debugging {
    D3D12GetDebugInterface(*const GUID, *mut This) -> HRESULT;
});

system_fns!(Dxgi {
    CreateDXGIFactory2(u32, *const GUID, *mut This) -> HRESULT;
});

pub(super) struct Api {
    d3d12: D3d12,
    dxgi: Dxgi,
}

impl Api {
    pub fn load(d3d12: &str, dxgi: &str) -> Result<Api, Error> {
        let missing = |name: &str| {
            Error::NoScreen(format!(
                "DirectX 12 is not on this computer: {name} is missing or too old, and it needs Windows 10 or 11. Without TANDA_RENDERER, OpenGL draws"
            ))
        };
        Ok(Api {
            d3d12: load_system(d3d12).and_then(D3d12::load).ok_or_else(|| missing(d3d12))?,
            dxgi: load_system(dxgi).and_then(Dxgi::load).ok_or_else(|| missing(dxgi))?,
        })
    }

    /// SAFETY: `adapter` is an adapter.
    pub unsafe fn device(&self, adapter: This) -> Result<Com<Device>, HRESULT> {
        Com::get(|id, out| (self.d3d12.D3D12CreateDevice)(adapter, FEATURE_LEVEL_11_0, id, out))
    }

    pub fn factory(&self) -> Result<Com<Factory>, HRESULT> {
        // SAFETY: it writes a factory that belongs to the caller.
        unsafe { Com::get(|id, out| (self.dxgi.CreateDXGIFactory2)(0, id, out)) }
    }

    /// The bytes from which a root signature is made. SAFETY: what `desc` points to is there.
    pub unsafe fn signature(&self, desc: &RootSignatureDesc) -> Result<Com<Blob>, HRESULT> {
        const VERSION_1_0: i32 = 1;
        // The text of a mistake is not asked for: this description is always the same one.
        Com::get(|_, out| (self.d3d12.D3D12SerializeRootSignature)(desc, VERSION_1_0, out, null_mut()))
    }
}

/// The layer that looks for mistakes, or None where this part of Windows ("Graphics Tools") is not installed
#[cfg(test)]
pub(super) fn debug() -> Option<Com<Debug>> {
    let api = load_system("d3d12.dll").and_then(Debugging::load)?;
    // SAFETY: it writes an object that belongs to the caller.
    unsafe { Com::get(|id, out| (api.D3D12GetDebugInterface)(id, out)) }.ok()
}

pub(super) fn api() -> Result<&'static Api, Error> {
    static API: OnceLock<Result<Api, Error>> = OnceLock::new();
    API.get_or_init(|| Api::load("d3d12.dll", "dxgi.dll")).as_ref().map_err(Clone::clone)
}
