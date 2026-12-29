//! When the window draws again on its own. Input, and [`crate::wake::ui`]
//! from background work, draw it at any time; these are only the timed
//! frames, and there are none while nothing changes or nothing can be seen.

use std::time::{Duration, Instant};

/// The stripes of collected items move for this long after the last input.
pub const STRIPES_FOR: Duration = Duration::from_secs(3);

pub struct Moving {
    /// Something is in motion: draw at once.
    pub animating: bool,
    /// Striped items are on screen, in a focused window.
    pub stripes: bool,
    /// A scan or removal is running and its counters change.
    pub working: bool,
    /// Upstream behaviour (`NEODISK_ISOLATED=0`): its watcher, sponsors and
    /// command-line socket are still looked at by a slow tick.
    pub slow_tick: bool,
}

/// `None`: no timed frame at all.
pub fn next_frame(m: &Moving, last_input: Option<Instant>, now: Instant) -> Option<Duration> {
    if m.animating {
        Some(Duration::ZERO)
    } else if m.stripes && last_input.is_some_and(|t| now.saturating_duration_since(t) < STRIPES_FOR) {
        Some(Duration::from_millis(33))
    } else if m.working {
        Some(Duration::from_millis(80))
    } else if m.slow_tick {
        Some(Duration::from_millis(500))
    } else {
        None
    }
}

/// Can anybody see the window?
#[derive(Default)]
pub struct Shown {
    /// It has been on screen once: before that it is still being opened, and
    /// its first frames must be drawn.
    mapped_once: bool,
}

impl Shown {
    /// `mapped`: what the display server says, `None` if it can't be asked.
    pub fn update(&mut self, mapped: Option<bool>, covered: bool) -> bool {
        if !self.mapped_once {
            self.mapped_once = mapped == Some(true);
            return true;
        }
        mapped != Some(false) && !covered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still() -> Moving {
        Moving { animating: false, stripes: false, working: false, slow_tick: false }
    }

    #[test]
    fn nothing_moving_means_no_frames() {
        let now = Instant::now();
        assert_eq!(next_frame(&still(), Some(now), now), None);
        assert_eq!(next_frame(&still(), None, now), None);
    }

    #[test]
    fn motion_and_work_keep_drawing() {
        let now = Instant::now();
        assert_eq!(next_frame(&Moving { animating: true, ..still() }, None, now), Some(Duration::ZERO));
        assert_eq!(next_frame(&Moving { working: true, ..still() }, None, now), Some(Duration::from_millis(80)));
    }

    #[test]
    fn stripes_stop_when_nobody_touches_the_window() {
        let t = Instant::now();
        let m = Moving { stripes: true, ..still() };
        assert_eq!(next_frame(&m, Some(t), t + Duration::from_secs(1)), Some(Duration::from_millis(33)));
        assert_eq!(next_frame(&m, Some(t), t + STRIPES_FOR), None);
        assert_eq!(next_frame(&m, None, t), None);
    }

    #[test]
    fn hidden_only_after_it_has_been_shown() {
        let mut s = Shown::default();
        assert!(s.update(Some(false), false), "still opening");
        assert!(s.update(Some(true), false));
        assert!(s.update(Some(true), false));
        assert!(!s.update(Some(false), false), "unmapped");
        assert!(!s.update(Some(true), true), "covered");
        assert!(s.update(Some(true), false), "back");
        assert!(s.update(None, false), "unknown counts as visible");
    }
}
