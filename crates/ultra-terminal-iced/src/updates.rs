//! AppKit runs on the main thread. The bridge owns Sparkle and uses its
//! preferences directly, including choices made in Sparkle's permission UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Mode {
    Manual = 0,
    Notify = 1,
    OnQuit = 2,
}

pub const AVAILABLE: bool = cfg!(ultra_sparkle);

#[cfg(ultra_sparkle)]
unsafe extern "C" {
    fn ultra_updates_start(quit: extern "C" fn());
    fn ultra_updates_check();
    fn ultra_updates_mode() -> i32;
    fn ultra_updates_set_mode(mode: i32);
    fn ultra_updates_finish();
}

#[cfg(ultra_sparkle)]
pub fn start(quit: extern "C" fn()) {
    // SAFETY: called on the native menu thread with a static function pointer.
    unsafe { ultra_updates_start(quit) }
}

pub fn check() {
    #[cfg(ultra_sparkle)]
    unsafe {
        ultra_updates_check()
    }
}

pub fn mode() -> Mode {
    #[cfg(ultra_sparkle)]
    match unsafe { ultra_updates_mode() } {
        1 => return Mode::Notify,
        2 => return Mode::OnQuit,
        _ => {}
    }
    Mode::Manual
}

pub fn set_mode(_mode: Mode) {
    #[cfg(ultra_sparkle)]
    unsafe {
        ultra_updates_set_mode(_mode as i32)
    }
}

pub fn finish_quit() {
    #[cfg(ultra_sparkle)]
    unsafe {
        ultra_updates_finish()
    }
}
