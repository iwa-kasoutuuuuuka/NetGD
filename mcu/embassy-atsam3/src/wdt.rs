
use pac::WDT;

use crate::pac;

#[inline]
const fn wdt() -> &'static pac::wdt::RegisterBlock {
    unsafe { &*WDT::ptr() }
}

/// Turn the watchdog off, for good.
///
/// `WDT_MR` is "read-write once": only a processor reset lets it be written
/// again (datasheet 14.3). This is that one write -- WDDIS, every other field
/// at its reset value. The resident boot region never writes `WDT_MR`, in a
/// development build or a release one (docs/design/resident-app-contract.md
/// W1): the watchdog it inherits is the reset-state one, running with a
/// ~16 s period, which the resident keeps fed while it works, and this write
/// is the application's to make.
///
/// Later SAM datasheets say a `WDT_MR` write within three slow-clock periods
/// of a `WDT_CR` restart may be lost. The resident restarts the counter as the
/// first step of its hand-off and then waits
/// `bootcore::boot::WDT_RESTART_TO_JUMP_US` (2 ms; three periods are 92 us at
/// 32.768 kHz, about 150 us with a 20 kHz slow RC) before it jumps here (LOG
/// R211, Fable F1). This function cannot check its own effect (the register
/// is write-once); b4 reads WDDIS back at boot and, if it did not take, keeps
/// the watchdog rewound from its SysTick hook.
pub fn disable() {
    wdt().mr.write(|w| {
        w.wddis().set_bit()
    });
}