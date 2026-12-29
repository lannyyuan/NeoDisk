//! Wakes the window when work done in the background is ready to be shown.
//! The window draws only when something changes; whoever changes something
//! off the UI thread calls [`ui`]. Without a window (command line, remote
//! agent) nothing is registered and it does nothing.

use std::sync::OnceLock;

static HOOK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Called once, by the window.
pub fn hook(f: impl Fn() + Send + Sync + 'static) {
    let _ = HOOK.set(Box::new(f));
}

pub fn ui() {
    if let Some(f) = HOOK.get() {
        f()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_registered_window_is_woken() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static WOKEN: AtomicUsize = AtomicUsize::new(0);
        super::ui(); // nothing registered yet, or another test's: never a panic
        super::hook(|| {
            WOKEN.fetch_add(1, Ordering::SeqCst);
        });
        std::thread::spawn(super::ui).join().unwrap();
        assert!(WOKEN.load(Ordering::SeqCst) >= 1);
    }
}
