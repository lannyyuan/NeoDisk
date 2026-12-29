//! `NEODISK_SYNTH=<nodes>`: a made-up tree of about that many items, always
//! the same for a given number, to test and measure the interface. It is built
//! in memory; no file is read or written.

use super::{Progress, ScanHandle};
use crate::tree::{Kind, Source, Tree, F_DONE};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};

/// Children of the folder "Many", to scroll through.
pub const MANY: usize = 10_000;

pub fn nodes() -> Option<usize> {
    std::env::var("NEODISK_SYNTH").ok()?.trim().parse().ok().filter(|n| *n > 0)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// Mostly small, sometimes very large: 40 KB to 4 GB.
    fn size(&mut self) -> u64 {
        let u = self.below(1_000_000) as f64 / 1_000_000.0;
        (40_000.0 * 100_000f64.powf(u.powi(3))) as u64
    }
}

const WORDS: &[&str] = &[
    "assets", "cache", "build", "src", "data", "images", "logs", "archive", "exports", "lib", "resources", "backup", "media", "renders", "samples",
    "models", "packages", "vendor", "node_modules", "shared", "drafts", "thumbnails", "plugins", "照片", "项目",
];
const EXTS: &[&str] = &["mov", "mp4", "zip", "dmg", "psd", "jpg", "png", "heic", "wav", "mp3", "pdf", "docx", "js", "json", "sqlite", "dylib", "bin", "tar.gz", "dat", "txt"];

pub fn tree(nodes: usize) -> Tree {
    let mut t = Tree::new("/Synthetic", "Synthetic", Source::Demo);
    let mut rng = Rng(0x5eed_0f_4e_e0_d1 ^ nodes as u64);
    let mut open: Vec<u32> = ["Users", "Applications", "Library", "System", "opt"].iter().map(|n| dir(&mut t, 0, n)).collect();
    let many = dir(&mut t, 0, "Many");
    // a tenth of a small tree at most
    for i in 0..MANY.min(nodes / 10) {
        let s = rng.size() / 50 + 40_000;
        t.add_child_sized(many, &format!("item-{i:05}.{}", EXTS[rng.below(EXTS.len())]), Kind::File, s, 1);
    }
    while t.nodes.len() < nodes {
        // folders fill in the order they appear, now and then a later one
        let at = if rng.below(4) == 0 { rng.below(open.len()) } else { rng.below(open.len().min(64)) };
        let d = open.swap_remove(at);
        for _ in 0..1 + rng.below(9) {
            let mut name = WORDS[rng.below(WORDS.len())].to_string();
            if t.find_child(d, &name).is_some() {
                name = format!("{name}-{}", t.nodes.len());
            }
            let id = dir(&mut t, d, &name);
            open.push(id);
        }
        for _ in 0..rng.below(30) {
            let name = format!("{}-{}.{}", WORDS[rng.below(WORDS.len())], t.nodes.len(), EXTS[rng.below(EXTS.len())]);
            let s = rng.size();
            t.add_child_sized(d, &name, Kind::File, s, 1);
        }
        let n = 1 + rng.below(400) as u32;
        t.add_child_sized(d, "\u{2026}", Kind::SmallFiles, n as u64 * 9_000, n);
    }
    t
}

fn dir(t: &mut Tree, parent: u32, name: &str) -> u32 {
    let id = t.add_child(parent, name, Kind::Dir, 0, 0);
    t.get_mut(id).flags |= F_DONE;
    id
}

pub fn start(nodes: usize) -> ScanHandle {
    let tree = tree(nodes);
    let progress = Progress::default();
    progress.files.store(tree.get(0).files as u64, Ordering::Relaxed);
    progress.bytes.store(tree.get(0).size, Ordering::Relaxed);
    progress.done.store(true, Ordering::Relaxed);
    ScanHandle { tree: Arc::new(RwLock::new(tree)), progress: Arc::new(progress) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_tree_every_time() {
        let (a, b) = (tree(5_000), tree(5_000));
        assert!(a.nodes.len() >= 5_000 && a.nodes.len() < 5_100);
        assert_eq!((a.nodes.len(), a.get(0).size, a.get(0).files), (b.nodes.len(), b.get(0).size, b.get(0).files));
        assert!(a.nodes.iter().enumerate().skip(1).all(|(i, n)| (n.parent as usize) < i)); // parents first
    }
}
