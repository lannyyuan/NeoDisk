//! macOS window chrome helpers.

/// Vertical center (points from the top of the window) and right edge of the
/// traffic-light buttons, read from AppKit so the custom top bar lines up
/// exactly on every macOS version. `Some(None)` in full screen: the buttons
/// then live in a separate title-bar window that slides in from the top, and
/// their position says nothing about ours.
pub fn traffic_lights(frame: &eframe::Frame) -> Option<Option<(f32, f32)>> {
    use objc2_app_kit::{NSView, NSWindowButton};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = frame.window_handle().ok()?;
    let RawWindowHandle::AppKit(h) = handle.as_raw() else { return None };
    // SAFETY: winit hands out a valid NSView for the lifetime of the window,
    // and eframe calls us on the main thread.
    let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
    let window = view.window()?;
    let content = window.contentView()?;
    let height = content.frame().size.height;
    let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
    let zoom = window.standardWindowButton(NSWindowButton::ZoomButton)?;
    if close.window().as_deref().map(std::ptr::from_ref) != Some(std::ptr::from_ref(&*window)) {
        return Some(None);
    }
    let c = close.convertRect_toView(close.bounds(), None);
    let z = zoom.convertRect_toView(zoom.bounds(), None);
    let center_from_top = height - (c.origin.y + c.size.height / 2.0);
    Some(Some((center_from_top as f32, (z.origin.x + z.size.width) as f32)))
}

/// Replaces the Dock tile image (PNG bytes). Must run on the main thread.
pub fn set_dock_icon(png: &[u8]) {
    use objc2::MainThreadMarker;
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let data = NSData::with_bytes(png);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else { return };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

/// Whether the app has Full Disk Access. macOS has no API to ask for it or
/// to check it: reading a file that only Full Disk Access opens is the usual
/// test, and it never brings up a prompt.
pub fn has_full_disk_access() -> bool {
    std::fs::File::open("/Library/Application Support/com.apple.TCC/TCC.db").is_ok()
}

/// Opens System Settings on Privacy & Security → Full Disk Access.
pub fn open_full_disk_access_settings() {
    let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").spawn();
}

/// Names the items of the application menu. winit makes it in English, with
/// the name of the process; called again when the language changes.
pub fn name_app_menu() {
    use crate::i18n::{tr, trf};
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let Some(menu) = app.mainMenu().and_then(|m| m.itemAtIndex(0)).and_then(|i| i.submenu()) else { return };
    let named = |key| trf(key, &[("name", &crate::brand::NAME)]);
    for item in (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i)) {
        let action = item.action();
        let title = if action == Some(sel!(orderFrontStandardAboutPanel:)) {
            named("About {name}")
        } else if action == Some(sel!(hide:)) {
            named("Hide {name}")
        } else if action == Some(sel!(terminate:)) {
            named("Quit {name}")
        } else if action == Some(sel!(hideOtherApplications:)) {
            tr("Hide Others").to_string()
        } else if action == Some(sel!(unhideAllApplications:)) {
            tr("Show All").to_string()
        } else if item.submenu().is_some() {
            tr("Services").to_string()
        } else {
            continue;
        };
        item.setTitle(&NSString::from_str(&title));
    }
}

/// For scripted checks (see [`super::drive`]): the names the system has for
/// this program, its menu, and what the window behind "About" says. The
/// window draws itself into `png`: no screen recording is involved.
pub fn about_check(png: &str) -> serde_json::Value {
    use objc2::runtime::NSObjectProtocol;
    use objc2::{class, msg_send, rc::Retained, sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSBitmapImageFileType, NSView};
    use objc2_foundation::{NSBundle, NSDictionary, NSProcessInfo, NSString};

    fn texts(view: &NSView, out: &mut Vec<String>) {
        for v in view.subviews().iter() {
            let text: Option<Retained<NSString>> = if v.isKindOfClass(class!(NSTextField)) {
                // SAFETY: just checked to be a text field
                unsafe { msg_send![&*v, stringValue] }
            } else if v.isKindOfClass(class!(NSTextView)) {
                // SAFETY: just checked to be a text view
                unsafe { msg_send![&*v, string] }
            } else {
                None
            };
            out.extend(text.map(|t| t.to_string()).filter(|t| !t.is_empty()));
            texts(&v, out);
        }
    }

    let Some(mtm) = MainThreadMarker::new() else { return serde_json::Value::Null };
    let app = NSApplication::sharedApplication(mtm);
    let Some(menu) = app.mainMenu().and_then(|m| m.itemAtIndex(0)).and_then(|i| i.submenu()) else { return serde_json::Value::Null };
    let items: Vec<_> = (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i)).collect();
    let before = app.windows().to_vec();
    let Some(about) = items.iter().position(|i| i.action() == Some(sel!(orderFrontStandardAboutPanel:))) else { return serde_json::Value::Null };
    menu.performActionForItemAtIndex(about as isize);
    let panel = app.windows().to_vec().into_iter().find(|w| w.isVisible() && !before.iter().any(|b| std::ptr::eq(&**b, &**w)));
    let mut said = Vec::new();
    if let Some(view) = panel.as_ref().and_then(|p| p.contentView()) {
        texts(&view, &mut said);
        let all = view.bounds();
        if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(all) {
            view.cacheDisplayInRect_toBitmapImageRep(all, &rep);
            // SAFETY: no properties, so none of a wrong type
            let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
            let _ = data.map(|d| std::fs::write(png, d.to_vec()));
        }
    }
    serde_json::json!({
        "process": NSProcessInfo::processInfo().processName().to_string(),
        "bundle": NSBundle::mainBundle().bundleIdentifier().map(|b| b.to_string()),
        "windows": before.iter().map(|w| w.title().to_string()).collect::<Vec<_>>(),
        "menu": menu.title().to_string(),
        "items": items.iter().map(|i| i.title().to_string()).filter(|t| !t.is_empty()).collect::<Vec<_>>(),
        "about_opened": panel.is_some(),
        "about": said,
    })
}
