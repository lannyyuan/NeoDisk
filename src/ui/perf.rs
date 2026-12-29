//! Time spent in named parts of a frame, for scripted runs (see
//! [`super::drive`]). Off otherwise: a span then costs one atomic read.
//! Spans count processor time, so other programs don't show up in them.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
thread_local!(static SPANS: RefCell<Vec<(&'static str, u32)>> = const { RefCell::new(Vec::new()) });

pub fn enable() {
    ON.store(true, Ordering::Relaxed);
}

/// Processor time this thread has used, in microseconds: unlike a clock on the
/// wall, it stands still while the system runs something else.
pub fn cpu_us() -> u64 {
    #[cfg(unix)]
    {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
        t.tv_sec as u64 * 1_000_000 + t.tv_nsec as u64 / 1000
    }
    #[cfg(not(unix))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
    }
}

pub struct Span(&'static str, Option<u64>);

/// Measures until the returned value is dropped.
pub fn span(name: &'static str) -> Span {
    Span(name, ON.load(Ordering::Relaxed).then(cpu_us))
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(t) = self.1 {
            let us = (cpu_us() - t) as u32;
            SPANS.with_borrow_mut(|v| match v.iter_mut().find(|s| s.0 == self.0) {
                Some(s) => s.1 += us,
                None => v.push((self.0, us)),
            });
        }
    }
}

/// What this thread measured since the last call, in microseconds.
pub fn take() -> Vec<(&'static str, u32)> {
    SPANS.with_borrow_mut(std::mem::take)
}
