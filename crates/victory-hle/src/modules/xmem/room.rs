//! Room in the address window of the title's memory ([4 GiB, 2^37)): held for
//! the title's big reservation before Streamline loads, and watched across
//! that load. Runs that ask for Streamline only.
//!
//! With DLSS about 64 GB of that window was taken, by whom is not known, when
//! the title asked for 6.2 GB of it, about two seconds into the start: no gap
//! was long enough and the title stopped itself (#15).

use super::*;

/// The room held when `VICTORY_TITLE_ROOM_MB` does not say: the title asks
/// for 6,236 MB (#15's log).
const ROOM_MB: usize = 6400;

/// The room held: its address and bytes, a placeholder nothing else knows of.
pub(super) static ROOM: Mutex<Option<(usize, usize)>> = Mutex::new(None);

/// What the window held at the last [`step`]: allocation base and bytes.
/// `None`: no lines are asked for ([`hold_title_room`]).
static STEPS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

/// The bytes of room `VICTORY_TITLE_ROOM_MB` asks for (0: none), no more
/// than the window has.
pub(super) fn bytes(raw: Option<&str>) -> usize {
    let mb = raw.and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(ROOM_MB);
    mb.min(1 << (TITLE_TOP_BITS - 20)) * MIB
}

/// Reserves a placeholder of `len` bytes at the top of the window, where it
/// leaves the title's first reservations (from the bottom up) as they were.
pub(super) fn reserve(len: usize) -> io::Result<usize> {
    const MEM_TOP_DOWN: u32 = 0x10_0000;
    let (lowest, highest) = address_range(0);
    let mut requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        // (Not the directory's last page, which is never filled.)
        HighestEndingAddress: (highest - PAGE) as *mut c_void,
        // What the title's flags ask for at most.
        Alignment: 2 * MIB,
    };
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    // SAFETY: address space of our own; the parameter points at
    // `requirements`, which outlives the call.
    let at = unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null(),
            len,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER | MEM_TOP_DOWN,
            PAGE_NOACCESS,
            &mut parameter,
            1,
        )
    };
    if at.is_null() { Err(io::Error::last_os_error()) } else { Ok(at as usize) }
}

/// Holds room for the title's big reservation below 2^37 and begins the lines
/// of [`step`]. Called on the main thread before Streamline is loaded.
///
/// `VICTORY_TITLE_ROOM_MB` is how much (6,400 by default, 0 for none). It is
/// address space only: no memory is committed and no bytes move. The window
/// is too full for all of it, so what comes after it is placed elsewhere.
pub fn hold_title_room() {
    victory_gpu::use_title_window(victory_gpu::TitleWindow { step, give_room: release });
    *STEPS.lock().unwrap_or_else(|e| e.into_inner()) = Some(HashMap::new());
    step("before Streamline is loaded");
    let len = bytes(std::env::var("VICTORY_TITLE_ROOM_MB").ok().as_deref());
    if len == 0 {
        return;
    }
    match reserve(len) {
        Ok(at) => {
            *ROOM.lock().unwrap_or_else(|e| e.into_inner()) = Some((at, len));
            tracing::info!(
                at = format_args!("{at:#x}"),
                mb = len >> 20,
                "room held below 2^37 for the title's big reservation (VICTORY_TITLE_ROOM_MB)"
            );
        }
        Err(error) => tracing::warn!(
            mb = len >> 20,
            %error,
            "no room could be held below 2^37 for the title's big reservation (VICTORY_TITLE_ROOM_MB)"
        ),
    }
}

/// Streamline's start returned. Where it gave nothing (`loaded` false: no
/// files, or not this card) the room is given back.
pub fn streamline_loaded(loaded: bool) {
    step("Streamline is initialised (slInit)");
    if !loaded {
        release();
    }
}

/// Whether a reservation of `size` is the one `room` bytes are held for: it
/// fits and takes more than half. (A smaller one does not use the room up; a
/// length off the 64 KiB granularity would leave a rest that does not begin
/// on it.)
pub(super) fn is_for(size: usize, room: usize) -> bool {
    size <= room && size > room / 2 && size.is_multiple_of(PAGE)
}

/// The room as the title's placeholder of `size` bytes, if it is for it. The
/// placeholder is cut to length, never released first: no other thread can
/// take the addresses in between.
pub(super) fn take(size: usize) -> Option<usize> {
    let mut room = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    let (at, len) = (*room).filter(|&(_, len)| is_for(size, len))?;
    if size < len {
        // SAFETY: a placeholder of ours, split in two.
        if unsafe { VirtualFree(at as *mut c_void, size, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) } == 0 {
            let error = io::Error::last_os_error();
            tracing::warn!(size, %error, "the room held for the title could not be cut to its reservation");
            return None;
        }
        // SAFETY: the second piece, which nothing uses.
        unsafe { VirtualFree((at + size) as *mut c_void, 0, MEM_RELEASE) };
    }
    *room = None;
    Some(at)
}

/// Gives the room back; whether there was any. For any request the window
/// refused: the room is never why one fails.
pub(super) fn release() -> bool {
    let Some((at, len)) = ROOM.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return false;
    };
    // SAFETY: a placeholder of ours that nothing uses.
    let freed = unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) } != 0;
    tracing::info!(
        at = format_args!("{at:#x}"),
        mb = len >> 20,
        freed,
        "the room held below 2^37 for the title's big reservation is given back"
    );
    freed
}

/// The holdings of `now` (as [`WindowSummary::biggest`]) that are new or grew
/// by `least` bytes or more since `before`.
pub(super) fn appeared(
    before: &HashMap<usize, usize>,
    now: &[(usize, usize, u32, u32)],
    least: usize,
) -> Vec<(usize, usize, u32, u32)> {
    now.iter()
        .copied()
        .filter(|&(base, size, ..)| size.saturating_sub(before.get(&base).copied().unwrap_or(0)) >= least)
        .collect()
}

/// Says which allocations of 64 MiB or more appeared in the window since the
/// last step, so that a log shows when the blocks that crowd the title out
/// come (#15). On whichever thread loads Streamline or makes the host device:
/// a few walks at the start, each with its time in the line. Other threads'
/// allocations of that moment are among what it finds.
pub(super) fn step(step: &'static str) {
    let mut steps = STEPS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(before) = steps.as_mut() else {
        return;
    };
    let started = std::time::Instant::now();
    let (low, high) = address_range(0);
    let summary = window_summary(&walk_window(low, high), usize::MAX);
    let new: Vec<String> = appeared(before, &summary.biggest, 64 * MIB).iter().map(holder).collect();
    *before = summary.biggest.iter().map(|&(base, size, ..)| (base, size)).collect();
    drop(steps);
    tracing::info!(
        step,
        largest_free_gap_mb = summary.largest_gap >> 20,
        free_mb = summary.free_total >> 20,
        us = started.elapsed().as_micros() as u64,
        ?new,
        "the address window of the title's memory: what appeared since the last step"
    );
}
