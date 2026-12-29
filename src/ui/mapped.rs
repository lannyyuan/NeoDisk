//! Is the window mapped? winit reports a covered X11 window, but not an
//! unmapped one (another workspace, minimised by the window manager), so the
//! X server is asked.

#[derive(Default)]
pub struct Mapped {
    #[cfg(target_os = "linux")]
    x: Option<Option<(x11_dl::xlib::Xlib, *mut x11_dl::xlib::Display)>>,
}

impl Mapped {
    /// `None` where it can't be asked (Wayland, other systems).
    #[cfg(target_os = "linux")]
    pub fn get(&mut self, frame: &eframe::Frame) -> Option<bool> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let window = match frame.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(h) => h.window,
            RawWindowHandle::Xcb(h) => std::ffi::c_ulong::from(h.window.get()),
            _ => return None,
        };
        // a connection of its own, opened once
        let (xlib, display) = self
            .x
            .get_or_insert_with(|| {
                let xlib = x11_dl::xlib::Xlib::open().ok()?;
                let display = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
                (!display.is_null()).then_some((xlib, display))
            })
            .as_ref()?;
        let mut a: x11_dl::xlib::XWindowAttributes = unsafe { std::mem::zeroed() };
        let ok = unsafe { (xlib.XGetWindowAttributes)(*display, window, &mut a) };
        (ok != 0).then_some(a.map_state == x11_dl::xlib::IsViewable)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn get(&mut self, _frame: &eframe::Frame) -> Option<bool> {
        None
    }
}
