//! NeoDisk is a local development build of a fork. By default it keeps to
//! itself: no update checks (upstream's updater would replace this program
//! with SquirrelDisk), no sponsor catalog or counts, no `squirreldisk`
//! command, no folder menu entry, no rclone or ssh look-ups, no command-line
//! socket, no watching of the file system, and settings in a folder of its
//! own. `NEODISK_ISOLATED=0` brings upstream's behaviour back.

use std::sync::OnceLock;

fn parse(v: Option<&str>) -> bool {
    v.map(str::trim) != Some("0")
}

pub fn isolated() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // On Linux (ANA's package) there is no switch: upstream's updater and sponsors must never come on.
    *ON.get_or_init(|| cfg!(target_os = "linux") || parse(std::env::var("NEODISK_ISOLATED").ok().as_deref()))
}

/// Settings rows by the number the settings card gives them: an isolated build
/// shows only those that do something there (sound, shader, cleanup stripes).
pub fn setting_shown(row: u8, isolated: bool) -> bool {
    !isolated || matches!(row, 0 | 1 | 7)
}

#[cfg(test)]
mod tests {
    use super::{parse, setting_shown};

    #[test]
    fn online_settings_are_hidden_when_isolated() {
        let shown: Vec<u8> = (0..8).filter(|k| setting_shown(*k, true)).collect();
        assert_eq!(shown, [0, 1, 7]); // not: watch 2, updates 3 and 6, sponsors 4 and 5
        assert!((0..8).all(|k| setting_shown(k, false)));
    }

    #[test]
    fn on_unless_switched_off() {
        assert!(parse(None) && parse(Some("")) && parse(Some("1")) && parse(Some("no")));
        assert!(!parse(Some("0")) && !parse(Some(" 0 ")));
    }
}
