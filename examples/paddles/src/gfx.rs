//! The picture, through the console's Direct3D 12.
//!
//! There are no shaders here. Every shape is a rectangle, and a rectangle is a
//! clear of part of the target: the fewest moving parts that still go through
//! device, queue, list, target, fence, present and frame pacing.
//!
//! The call offsets are those of the newer list and queue layouts, which the
//! layer uses for a device created as `ID3D12Device11`.

use std::ptr::{null, null_mut};

use crate::com::{Com, Failed, Guid, Hresult, This, check, method};

#[link(name = "d3d12_xs", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D12CreateDevice(
        adapter: This,
        minimum_level: u32,
        iid: *const Guid,
        out: *mut This,
    ) -> Hresult;
}

/// The picture's size.
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

/// Frames that can be on their way at once, each with a target of its own.
const FRAMES: usize = 3;
/// 60 frames a second, in microseconds.
const INTERVAL_US: u32 = 16_667;
/// The longest wait for a frame to begin, in milliseconds.
const FRAME_TIMEOUT_MS: u32 = 1000;

/// Feature level 12_0.
const FEATURE_LEVEL: u32 = 0xc000;
/// Lists and queues that draw.
const DIRECT: u32 = 0;
/// Descriptor heaps that hold render target views.
const TARGET_VIEWS: u32 = 2;
/// Memory the GPU reads and writes fastest.
const DEFAULT_HEAP: u32 = 1;
/// The target can be shown on the display.
const ALLOW_DISPLAY: u32 = 0x8;
/// A two-dimensional texture.
const TEXTURE_2D: u32 = 3;
/// Eight bits each of red, green, blue and alpha.
const RGBA8: u32 = 28;
/// The texture can be drawn to.
const ALLOW_RENDER_TARGET: u32 = 0x1;
/// Resource states: shown, and drawn to.
const STATE_PRESENT: u32 = 0x0;
const STATE_TARGET: u32 = 0x4;
/// Every part of a resource.
const ALL_PARTS: u32 = u32::MAX;

// The interface ids, as published in the Windows SDK's d3d12.h.
const DEVICE_11: Guid =
    Guid(0x5405c344, 0xd457, 0x444e, [0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39]);
const QUEUE: Guid =
    Guid(0x0ec870a6, 0x5d7e, 0x4c22, [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed]);
const ALLOCATOR: Guid =
    Guid(0x6102dee4, 0xaf59, 0x4b09, [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24]);
const LIST: Guid =
    Guid(0x5b160d0f, 0xac1b, 0x4185, [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55]);
const DESCRIPTOR_HEAP: Guid =
    Guid(0x8efb471d, 0x616c, 0x4f49, [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51]);
const RESOURCE: Guid =
    Guid(0x696442be, 0xa72e, 0x4059, [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad]);
const FENCE: Guid =
    Guid(0x0a753dcf, 0xc4d8, 0x4b91, [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76]);

#[repr(C)]
struct QueueDesc {
    kind: u32,
    priority: i32,
    flags: u32,
    nodes: u32,
}

/// The heap description, then where the title keeps the descriptors: a null
/// address has the heap allocate them.
#[repr(C)]
struct DescriptorHeapDesc {
    kind: u32,
    count: u32,
    flags: u32,
    nodes: u32,
    address: u64,
    size: u64,
}

#[repr(C)]
struct HeapProperties {
    kind: u32,
    cpu_pages: u32,
    pool: u32,
    creation_nodes: u32,
    visible_nodes: u32,
}

#[repr(C)]
struct ResourceDesc {
    dimension: u32,
    alignment: u64,
    width: u64,
    height: u32,
    depth_or_array_size: u16,
    mip_levels: u16,
    format: u32,
    sample_count: u32,
    sample_quality: u32,
    layout: u32,
    flags: u32,
}

/// A transition of one resource from a state to another.
#[repr(C)]
struct Barrier {
    kind: u32,
    flags: u32,
    resource: This,
    part: u32,
    before: u32,
    after: u32,
    /// Fills the union's last word, so that no byte of it is left unset.
    reserved: u32,
}
const _: () = assert!(size_of::<Barrier>() == 32);

/// One picture handed to the display: the frame it belongs to, the targets it
/// is in, and where of them and to where (null: all of it).
#[repr(C)]
struct Plane {
    token: u64,
    count: u32,
    resources: *const This,
    source: *const Rect,
    destination: *const f32,
    color_space: u32,
    options: [u32; 7],
}
const _: () = assert!(size_of::<Plane>() == 72);

impl Plane {
    /// A plane with nothing in it.
    const EMPTY: Plane = Plane {
        token: 0,
        count: 0,
        resources: null(),
        source: null(),
        destination: null(),
        color_space: 0,
        options: [0; 7],
    };
}

/// A rectangle in pixels, as Direct3D has it: right and bottom are outside.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Rectangles of one colour.
pub struct Layer {
    pub color: [f32; 4],
    pub rects: Vec<Rect>,
}

/// What one frame in flight needs for itself.
struct Frame {
    allocator: Com,
    list: Com,
    target: Com,
    /// Where the target's view is.
    view: u64,
    /// The fence value that says the GPU is done with this frame.
    done_at: u64,
}

/// The device and all that is made from it. Fields drop in this order, so
/// the device goes last.
pub struct Gfx {
    frames: Vec<Frame>,
    _views: Com,
    fence: Com,
    queue: Com,
    device: Com,
    /// The last fence value asked for.
    signalled: u64,
    /// The frame to draw next, as an index into `frames`.
    next: usize,
    /// The name of the frame being made.
    token: u64,
}

impl Gfx {
    /// Makes the device, the queue and everything the frames need.
    pub fn new() -> Result<Gfx, Failed> {
        // The device. This interface is what selects the newer call layouts.
        let mut out = null_mut();
        // SAFETY: a constant id and room for one pointer.
        let code =
            unsafe { D3D12CreateDevice(null_mut(), FEATURE_LEVEL, &DEVICE_11, &mut out) };
        let device = Com::taken("D3D12CreateDevice", code, out)?;

        let queue = create_queue(&device)?;
        let fence = create_fence(&device)?;
        let views = create_views(&device)?;

        // The first view's address, and the distance from one to the next.
        // SAFETY: live objects and the two methods' own types.
        let (first, step) = unsafe {
            // GetCPUDescriptorHandleForHeapStart, 0x48: the layer answers
            // with the address itself.
            let start: unsafe extern "system" fn(This) -> u64 = method(views.get(), 0x48);
            // GetDescriptorHandleIncrementSize, 0x78.
            let size: unsafe extern "system" fn(This, u32) -> u32 = method(device.get(), 0x78);
            (start(views.get()), u64::from(size(device.get(), TARGET_VIEWS)))
        };
        if first == 0 || step == 0 {
            return Err(Failed { what: "GetCPUDescriptorHandleForHeapStart", code: 0 });
        }

        let mut frames = Vec::with_capacity(FRAMES);
        for index in 0..FRAMES as u64 {
            frames.push(create_frame(&device, first + index * step)?);
        }

        // SetFrameIntervalX, 0x270: from here on frames begin 60 times a second.
        // SAFETY: a live device; no output means the default one.
        let code = unsafe {
            let set: unsafe extern "system" fn(This, This, u32, u32, u32) -> Hresult =
                method(device.get(), 0x270);
            set(device.get(), null_mut(), INTERVAL_US, 1, 0)
        };
        check("SetFrameIntervalX", code)?;

        Ok(Gfx { frames, _views: views, fence, queue, device, signalled: 0, next: 0, token: 0 })
    }

    /// Waits until it is time to begin a frame.
    pub fn wait(&mut self) -> Result<(), Failed> {
        /// The event that begins a frame and names it.
        const ORIGIN: u32 = 0;

        // WaitFrameEventX, 0x280. Running out of time is no failure: the frame
        // is drawn anyway, under the name of the one before.
        // SAFETY: a live device and room for the frame's name.
        let code = unsafe {
            let wait: unsafe extern "system" fn(This, u32, u32, *const u8, u32, *mut u64) -> Hresult =
                method(self.device.get(), 0x280);
            wait(self.device.get(), ORIGIN, FRAME_TIMEOUT_MS, null(), 0, &mut self.token)
        };
        check("WaitFrameEventX", code)
    }

    /// Draws `layers` over `background`, in order, and shows the result.
    pub fn draw(&mut self, background: [f32; 4], layers: &[Layer]) -> Result<(), Failed> {
        // This frame's memory is reused, so the GPU must be done with it.
        let done_at = self.frames[self.next].done_at;
        self.wait_for(done_at)?;

        let frame = &self.frames[self.next];
        record(frame, background, layers)?;

        // ExecuteCommandLists, 0x50.
        let lists = [frame.list.get()];
        // SAFETY: a live queue and one closed list.
        unsafe {
            let execute: unsafe extern "system" fn(This, u32, *const This) =
                method(self.queue.get(), 0x50);
            execute(self.queue.get(), lists.len() as u32, lists.as_ptr());
        }

        // PresentX, 0x100. One plane is shown; the empty one behind it is for
        // a reader that looks one further before it trusts the count.
        let targets = [frame.target.get()];
        let planes = [
            Plane { token: self.token, count: 1, resources: targets.as_ptr(), ..Plane::EMPTY },
            Plane::EMPTY,
        ];
        // SAFETY: a live queue; the planes and the target outlive the call.
        let code = unsafe {
            let present: unsafe extern "system" fn(This, u32, *const Plane, *const u8) -> Hresult =
                method(self.queue.get(), 0x100);
            present(self.queue.get(), 1, planes.as_ptr(), null())
        };
        check("PresentX", code)?;

        // Signal, 0x80: after the present, so that a frame counts as done only
        // when it has been shown as well.
        let value = self.signalled + 1;
        // SAFETY: a live queue and a live fence.
        let code = unsafe {
            let signal: unsafe extern "system" fn(This, This, u64) -> Hresult =
                method(self.queue.get(), 0x80);
            signal(self.queue.get(), self.fence.get(), value)
        };
        check("Signal", code)?;

        self.signalled = value;
        self.frames[self.next].done_at = value;
        self.next = (self.next + 1) % self.frames.len();
        Ok(())
    }

    /// Waits until the GPU has passed `value`.
    fn wait_for(&self, value: u64) -> Result<(), Failed> {
        // GetCompletedValue, 0x40.
        // SAFETY: a live fence.
        let reached = unsafe {
            let completed: unsafe extern "system" fn(This) -> u64 = method(self.fence.get(), 0x40);
            completed(self.fence.get())
        };
        if reached >= value {
            return Ok(());
        }

        // SetEventOnCompletion, 0x48: without an event it waits by itself.
        // SAFETY: a live fence; no event is allowed.
        let code = unsafe {
            let wait: unsafe extern "system" fn(This, u64, This) -> Hresult =
                method(self.fence.get(), 0x48);
            wait(self.fence.get(), value, null_mut())
        };
        check("SetEventOnCompletion", code)
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        // Nothing may be freed under the GPU. There is nobody left to tell if
        // this fails, and the process is ending.
        let _ = self.wait_for(self.signalled);
    }
}

/// CreateCommandQueue, 0x40.
fn create_queue(device: &Com) -> Result<Com, Failed> {
    let desc = QueueDesc { kind: DIRECT, priority: 0, flags: 0, nodes: 0 };
    let mut out = null_mut();
    // SAFETY: a live device, a whole description and room for one pointer.
    let code = unsafe {
        let create: unsafe extern "system" fn(This, *const QueueDesc, *const Guid, *mut This) -> Hresult =
            method(device.get(), 0x40);
        create(device.get(), &desc, &QUEUE, &mut out)
    };
    Com::taken("CreateCommandQueue", code, out)
}

/// CreateFence, 0x120: it starts at 0, which no frame waits for.
fn create_fence(device: &Com) -> Result<Com, Failed> {
    let mut out = null_mut();
    // SAFETY: a live device and room for one pointer.
    let code = unsafe {
        let create: unsafe extern "system" fn(This, u64, u32, *const Guid, *mut This) -> Hresult =
            method(device.get(), 0x120);
        create(device.get(), 0, 0, &FENCE, &mut out)
    };
    Com::taken("CreateFence", code, out)
}

/// CreateDescriptorHeap, 0x70: a target view for every frame.
fn create_views(device: &Com) -> Result<Com, Failed> {
    let desc = DescriptorHeapDesc {
        kind: TARGET_VIEWS,
        count: FRAMES as u32,
        flags: 0,
        nodes: 0,
        address: 0,
        size: 0,
    };
    let mut out = null_mut();
    // SAFETY: a live device, a whole description and room for one pointer.
    let code = unsafe {
        let create: unsafe extern "system" fn(
            This,
            *const DescriptorHeapDesc,
            *const Guid,
            *mut This,
        ) -> Hresult = method(device.get(), 0x70);
        create(device.get(), &desc, &DESCRIPTOR_HEAP, &mut out)
    };
    Com::taken("CreateDescriptorHeap", code, out)
}

/// A frame's allocator, list and target, with the target's view at `view`.
fn create_frame(device: &Com, view: u64) -> Result<Frame, Failed> {
    // CreateCommandAllocator, 0x48.
    let mut out = null_mut();
    // SAFETY: a live device and room for one pointer.
    let code = unsafe {
        let create: unsafe extern "system" fn(This, u32, *const Guid, *mut This) -> Hresult =
            method(device.get(), 0x48);
        create(device.get(), DIRECT, &ALLOCATOR, &mut out)
    };
    let allocator = Com::taken("CreateCommandAllocator", code, out)?;

    // CreateCommandList, 0x60: no pipeline, as nothing is drawn with one.
    let mut out = null_mut();
    // SAFETY: a live device and allocator, and room for one pointer.
    let code = unsafe {
        let create: unsafe extern "system" fn(
            This,
            u32,
            u32,
            This,
            This,
            *const Guid,
            *mut This,
        ) -> Hresult = method(device.get(), 0x60);
        create(device.get(), 0, DIRECT, allocator.get(), null_mut(), &LIST, &mut out)
    };
    let list = Com::taken("CreateCommandList", code, out)?;

    // Lists are born open, and every frame begins by opening its list.
    close(&list)?;

    let target = create_target(device)?;

    // CreateRenderTargetView, 0xa0: no description means the target as it is.
    // SAFETY: a live device and target, and a slot of our own heap.
    unsafe {
        let create: unsafe extern "system" fn(This, This, *const u32, u64) =
            method(device.get(), 0xa0);
        create(device.get(), target.get(), null(), view);
    }

    Ok(Frame { allocator, list, target, view, done_at: 0 })
}

/// CreateCommittedResource, 0xd8: a texture to draw to and to show.
fn create_target(device: &Com) -> Result<Com, Failed> {
    let heap = HeapProperties {
        kind: DEFAULT_HEAP,
        cpu_pages: 0,
        pool: 0,
        creation_nodes: 1,
        visible_nodes: 1,
    };
    let desc = ResourceDesc {
        dimension: TEXTURE_2D,
        alignment: 0,
        width: u64::from(WIDTH),
        height: HEIGHT,
        depth_or_array_size: 1,
        mip_levels: 1,
        format: RGBA8,
        sample_count: 1,
        sample_quality: 0,
        layout: 0,
        flags: ALLOW_RENDER_TARGET,
    };
    let mut out = null_mut();
    // SAFETY: a live device, whole descriptions and room for one pointer.
    let code = unsafe {
        let create: unsafe extern "system" fn(
            This,
            *const HeapProperties,
            u32,
            *const ResourceDesc,
            u32,
            *const u8,
            *const Guid,
            *mut This,
        ) -> Hresult = method(device.get(), 0xd8);
        create(
            device.get(),
            &heap,
            ALLOW_DISPLAY,
            &desc,
            STATE_PRESENT,
            null(),
            &RESOURCE,
            &mut out,
        )
    };
    Com::taken("CreateCommittedResource", code, out)
}

/// Writes one frame's commands into its list.
fn record(frame: &Frame, background: [f32; 4], layers: &[Layer]) -> Result<(), Failed> {
    let list = frame.list.get();

    // The allocator's Reset is at 0x40, the list's at 0x50.
    // SAFETY: the GPU is done with both (the caller waited).
    unsafe {
        let reset: unsafe extern "system" fn(This) -> Hresult =
            method(frame.allocator.get(), 0x40);
        check("allocator Reset", reset(frame.allocator.get()))?;
        let reset: unsafe extern "system" fn(This, This, This) -> Hresult = method(list, 0x50);
        check("list Reset", reset(list, frame.allocator.get(), null_mut()))?;
    }

    transition(frame, STATE_PRESENT, STATE_TARGET);

    // The background first, over the whole target.
    clear(frame, background, None);

    // Then each layer. One without rectangles is left out: to Direct3D, no
    // rectangles means the whole target.
    for layer in layers {
        if !layer.rects.is_empty() {
            clear(frame, layer.color, Some(&layer.rects));
        }
    }

    transition(frame, STATE_TARGET, STATE_PRESENT);
    close(&frame.list)
}

/// ClearRenderTargetView, 0x1a0: all of the target, or some rectangles of it.
fn clear(frame: &Frame, color: [f32; 4], rects: Option<&[Rect]>) {
    let (count, rects) = rects.map_or((0, null()), |r| (r.len() as u32, r.as_ptr()));
    // SAFETY: an open list, a view of a live target, and `count` rectangles.
    unsafe {
        let clear: unsafe extern "system" fn(This, u64, *const [f32; 4], u32, *const Rect) =
            method(frame.list.get(), 0x1a0);
        clear(frame.list.get(), frame.view, &color, count, rects);
    }
}

/// ResourceBarrier, 0xd0: the target from one state to another.
fn transition(frame: &Frame, before: u32, after: u32) {
    let barrier = Barrier {
        kind: 0,
        flags: 0,
        resource: frame.target.get(),
        part: ALL_PARTS,
        before,
        after,
        reserved: 0,
    };
    // SAFETY: an open list and one whole barrier on a live target. The
    // console's call answers with a number this game has no use for.
    unsafe {
        let barriers: unsafe extern "system" fn(This, u32, *const Barrier) -> u32 =
            method(frame.list.get(), 0xd0);
        barriers(frame.list.get(), 1, &barrier);
    }
}

/// Close, 0x48.
fn close(list: &Com) -> Result<(), Failed> {
    // SAFETY: a live, open list.
    let code = unsafe {
        let close: unsafe extern "system" fn(This) -> Hresult = method(list.get(), 0x48);
        close(list.get())
    };
    check("Close", code)
}
