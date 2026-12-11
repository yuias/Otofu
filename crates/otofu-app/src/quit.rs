//! Quitting from outside the window on macOS: the Dock's Quit, logging out,
//! an Apple Event. These send `terminate:`, which ends the process unless the
//! application delegate answers `applicationShouldTerminate:`; winit's
//! delegate does not, so the unsaved-edits prompt would never be asked.

use eframe::egui;
use objc2::ffi;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static CONTEXT: OnceLock<egui::Context> = OnceLock::new();
static FREE_TO_QUIT: AtomicBool = AtomicBool::new(true);

// NSApplicationTerminateReply.
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

/// Whether the process may end right away, with nothing to ask first.
pub fn set_free_to_quit(free: bool) {
    FREE_TO_QUIT.store(free, Ordering::Relaxed);
}

/// Answers `terminate:` from now on: at once when nothing would be lost,
/// otherwise by cancelling it and asking the window to close, which asks
/// about the unsaved edits and ends the app when it does close.
pub fn attach(ctx: &egui::Context) {
    let _ = CONTEXT.set(ctx.clone());
    let Some(class) = AnyClass::get(c"WinitApplicationDelegate") else {
        eprintln!("otofu-app: no winit application delegate; Dock Quit will not ask to save");
        return;
    };
    // SAFETY: the function matches the selector's signature, written in
    // `types`: it returns an NSUInteger and takes self, _cmd and the sender.
    // class_addMethod refuses, changing nothing, if winit ever implements the
    // method itself.
    let added = unsafe {
        let imp: Imp =
            std::mem::transmute(should_terminate as unsafe extern "C-unwind" fn(_, _, _) -> usize);
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        )
    };
    if !added.as_bool() {
        eprintln!("otofu-app: applicationShouldTerminate: already answered by winit");
    }
}

unsafe extern "C-unwind" fn should_terminate(
    _delegate: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> usize {
    if FREE_TO_QUIT.load(Ordering::Relaxed) {
        return TERMINATE_NOW;
    }
    if let Some(ctx) = CONTEXT.get() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        ctx.request_repaint();
    }
    TERMINATE_CANCEL
}
