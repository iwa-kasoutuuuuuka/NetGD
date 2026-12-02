//! b6v5: defmt-rtt's up channel kept non-blocking after a probe detaches.
//!
//! defmt-rtt 0.4.1 (`channel.rs`) takes a host as connected when the up
//! channel's mode bits (flags 1:0) are 2 (`BlockIfFull`), and then waits in
//! `write_all` until the host has read enough room. probe-rs sets the mode to
//! 2 at its attach and leaves it there at its detach: with no host reading,
//! the firmware stops for ever at the first log call once the 4 KB buffer is
//! full (HW, B6 runs before 2026-12-02: the service stalled after a
//! `probe-rs attach` ended).
//!
//! `write_all` picks blocking or not once per call, from the flags read at
//! its start, so setting the mode back between log calls is enough:
//! [`nonblock`] runs from the SysTick hook (`b4.rs` `on_tick`, every ms) and
//! before the panic message (interrupts off there). It writes mode 1
//! (`NoBlockTrim`, the crate's own start value) and keeps the other bits.
//!
//! The cost: while a probe is attached the firmware never waits for it
//! either. defmt-rtt's non-blocking write goes round the ring without
//! looking at the read pointer, so a burst of more than 4 KB between two
//! host reads overwrites frames the host has not read (the decoder then
//! shows garbled / missing lines). probe-rs reads every few ms; the B4 / B6
//! logs are far below that rate. A probe attached at any time still sees
//! the log from the next frame on.
//!
//! The control block is defmt-rtt's own `#[no_mangle] static _SEGGER_RTT`
//! (`lib.rs` `Header` / `Channel`, both `repr(C)`); the mirror below must
//! keep its layout (pinned to defmt-rtt 0.4.1 by Cargo.lock).

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// defmt-rtt 0.4.1 `Channel`.
#[allow(dead_code)]
#[repr(C)]
struct Channel {
    name: *const u8,
    buffer: *mut u8,
    size: usize,
    write: AtomicUsize,
    read: AtomicUsize,
    flags: AtomicUsize,
}
/// defmt-rtt 0.4.1 `Header` (one up channel, no down channel).
#[allow(dead_code)]
#[repr(C)]
struct Header {
    id: [u8; 16],
    max_up_channels: usize,
    max_down_channels: usize,
    up_channel: Channel,
}

extern "C" {
    static _SEGGER_RTT: Header;
}

const MODE_MASK: usize = 0b11;
/// defmt-rtt's `MODE_BLOCK_IF_FULL`: "a host is connected".
const MODE_BLOCK_IF_FULL: usize = 2;
/// defmt-rtt's `MODE_NON_BLOCKING_TRIM` (its value at reset).
const MODE_NON_BLOCKING_TRIM: usize = 1;
const _: () = assert!(core::mem::offset_of!(Header, up_channel) + core::mem::offset_of!(Channel, flags)
        == 16 + 7 * core::mem::size_of::<usize>());

/// Up channel 0 back to non-blocking if a host left it blocking. Any
/// context; a single word store when it changes anything.
#[inline(always)]
pub fn nonblock() {
    // SAFETY: `_SEGGER_RTT` is defmt-rtt's static (always linked: main.rs
    // `use defmt_rtt as _`); only its atomic `flags` word is touched, and
    // defmt-rtt itself only loads it.
    let flags = unsafe { &(*core::ptr::addr_of!(_SEGGER_RTT)).up_channel.flags };
    let v = flags.load(Relaxed);
    if v & MODE_MASK == MODE_BLOCK_IF_FULL {
        flags.store((v & !MODE_MASK) | MODE_NON_BLOCKING_TRIM, Relaxed);
    }
}
