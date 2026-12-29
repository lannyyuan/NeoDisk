//! What a tree is made of: the type of each file, and which items meet the
//! user's conditions (name, size, type). No UI here, so it can be tested and
//! run on a background thread.
//!
//! Nodes are only ever appended to a [`Tree`], so a parent always comes before
//! its children: one pass forwards hands facts down (is it alive, is it inside
//! the folder on screen, is it inside a matching folder), one pass backwards
//! adds sizes up.
//!
//! Files the scan folded into a [`Kind::SmallFiles`] item have no name here.
//! They cannot be searched, which [`Found::unsearched_bytes`] reports.

use crate::tree::{Kind, Tree, F_DETACHED, NONE};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Cat {
    Video,
    Image,
    Audio,
    Archive,
    Document,
    Code,
    App,
    Other,
}

pub const CATS: [Cat; 8] = [Cat::Video, Cat::Image, Cat::Audio, Cat::Archive, Cat::Document, Cat::Code, Cat::App, Cat::Other];
/// Bucket of the small files the scan folded together: their type is unknown.
pub const SMALL: usize = 8;
pub const BUCKETS: usize = 9;
/// No single type, or not a file.
pub const MIXED: u8 = 255;
/// A folder takes the colour of a type that fills at least this share of it.
const DOMINANT: f64 = 0.6;
/// Results listed at most, largest first.
pub const MAX_RESULTS: usize = 500;

impl Cat {
    pub fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// Type of a file, from its extension.
pub fn cat_of(name: &str) -> Cat {
    let Some((stem, ext)) = name.rsplit_once('.') else { return Cat::Other };
    if stem.is_empty() || ext.len() > 12 || !ext.is_ascii() {
        return Cat::Other;
    }
    let mut buf = [0u8; 12];
    let low = &mut buf[..ext.len()];
    low.copy_from_slice(ext.as_bytes());
    low.make_ascii_lowercase();
    match &*low {
        b"mov" | b"mp4" | b"m4v" | b"mkv" | b"avi" | b"webm" | b"mts" | b"m2ts" | b"mxf" | b"mpg" | b"mpeg" | b"wmv" | b"flv" | b"braw" | b"r3d" | b"3gp" | b"ogv" => Cat::Video,
        b"jpg" | b"jpeg" | b"png" | b"heic" | b"heif" | b"gif" | b"tif" | b"tiff" | b"webp" | b"bmp" | b"psd" | b"psb" | b"raw" | b"dng" | b"cr2" | b"cr3" | b"nef" | b"arw" | b"raf" | b"orf" | b"rw2" | b"svg" | b"exr" | b"hdr" | b"icns" | b"ai" | b"avif" => Cat::Image,
        b"mp3" | b"wav" | b"flac" | b"aac" | b"m4a" | b"aif" | b"aiff" | b"ogg" | b"opus" | b"caf" | b"wma" | b"alac" => Cat::Audio,
        b"zip" | b"gz" | b"tgz" | b"bz2" | b"xz" | b"zst" | b"7z" | b"rar" | b"tar" | b"dmg" | b"iso" | b"img" | b"xip" | b"pkg" | b"jar" | b"war" | b"lz4" | b"br" | b"cab" | b"deb" | b"rpm" | b"sparseimage" | b"ipsw" | b"qcow2" | b"vmdk" | b"vdi" => Cat::Archive,
        b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"ppt" | b"pptx" | b"key" | b"pages" | b"numbers" | b"txt" | b"rtf" | b"epub" | b"mobi" | b"md" | b"odt" | b"ods" | b"odp" | b"csv" | b"tex" => Cat::Document,
        b"rs" | b"c" | b"h" | b"cc" | b"cpp" | b"hpp" | b"m" | b"mm" | b"swift" | b"go" | b"py" | b"pyc" | b"js" | b"mjs" | b"ts" | b"tsx" | b"jsx" | b"java" | b"kt" | b"class" | b"rb" | b"php" | b"sh" | b"html" | b"css" | b"json" | b"xml" | b"yaml" | b"yml" | b"toml" | b"sql" | b"db" | b"sqlite" | b"sqlite3" | b"parquet" | b"npy" | b"npz" | b"h5" | b"pt" | b"pth" | b"onnx" | b"safetensors" | b"gguf" | b"ckpt" | b"pack" | b"idx" | b"map" | b"wasm" | b"log" | b"lock" | b"ipynb" | b"plist" => Cat::Code,
        b"exe" | b"dll" | b"dylib" | b"so" | b"a" | b"o" | b"rlib" | b"rmeta" | b"bin" | b"node" | b"framework" | b"msi" | b"apk" | b"ipa" | b"car" | b"nib" | b"ttf" | b"otf" | b"ttc" => Cat::App,
        _ => Cat::Other,
    }
}

/// The type of every node, for one version of the tree.
pub struct Types {
    pub version: u64,
    /// `Cat as u8` for files and for folders one type dominates, else [`MIXED`].
    pub cat: Vec<u8>,
}

impl Types {
    pub fn of(&self, id: u32) -> Option<Cat> {
        self.cat.get(id as usize).and_then(|c| CATS.get(*c as usize)).copied()
    }
}

const ALIVE: u8 = 1;
const IN_APP: u8 = 2;

pub fn classify(t: &Tree) -> Types {
    let n = t.nodes.len();
    let mut cat = vec![MIXED; n];
    let mut flags = vec![0u8; n];
    // sums per type, for folders only
    let mut slot = vec![NONE; n];
    let mut sums: Vec<[u64; BUCKETS]> = Vec::new();
    for (i, node) in t.nodes.iter().enumerate() {
        let up = if node.parent == NONE { ALIVE } else { flags[node.parent as usize] };
        if up & ALIVE == 0 || node.flags & F_DETACHED != 0 {
            continue;
        }
        flags[i] = up;
        match node.kind {
            Kind::Dir => {
                // what is inside an application belongs to it, whatever its type
                if node.name.len() > 4 && node.name.is_char_boundary(node.name.len() - 4) && node.name[node.name.len() - 4..].eq_ignore_ascii_case(".app") {
                    flags[i] |= IN_APP;
                }
                slot[i] = sums.len() as u32;
                sums.push([0; BUCKETS]);
            }
            Kind::File => cat[i] = if up & IN_APP != 0 { Cat::App as u8 } else { cat_of(&node.name) as u8 },
            _ => {}
        }
    }
    for i in (0..n).rev() {
        let node = &t.nodes[i];
        if flags[i] & ALIVE == 0 {
            continue;
        }
        let up = if node.parent == NONE { NONE } else { slot[node.parent as usize] };
        match node.kind {
            Kind::File if up != NONE => sums[up as usize][cat[i] as usize] += node.size,
            Kind::SmallFiles if up != NONE => sums[up as usize][SMALL] += node.size,
            Kind::Dir => {
                let own = sums[slot[i] as usize];
                let total: u64 = own.iter().sum();
                if let Some((k, most)) = own[..SMALL].iter().enumerate().max_by_key(|(_, b)| **b) {
                    if total > 0 && *most as f64 >= total as f64 * DOMINANT {
                        cat[i] = k as u8;
                    }
                }
                if up != NONE {
                    for (a, b) in sums[up as usize].iter_mut().zip(own) {
                        *a += b;
                    }
                }
            }
            _ => {}
        }
    }
    Types { version: t.version, cat }
}

/// The user's conditions. Empty: everything matches.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Spec {
    /// Words that must all be in the name; one starting with "." is an extension.
    pub text: String,
    /// Smallest size, in bytes.
    pub min: u64,
    /// Any of these types ([`Cat::bit`]); 0 for all.
    pub cats: u16,
}

impl Spec {
    pub fn is_empty(&self) -> bool {
        self.min == 0 && self.cats == 0 && self.text.trim().is_empty()
    }

    fn terms(&self) -> Vec<String> {
        self.text.split_whitespace().map(|w| w.to_lowercase()).collect()
    }
}

/// Does the ASCII `hay` hold `word`, which is in lower case?
fn holds(hay: &[u8], word: &[u8]) -> bool {
    let Some((first, rest)) = word.split_first() else { return true };
    let upper = first.to_ascii_uppercase();
    hay.len() >= word.len() && (0..=hay.len() - word.len()).any(|i| (hay[i] == *first || hay[i] == upper) && hay[i + 1..i + word.len()].eq_ignore_ascii_case(rest))
}

/// Does `name` hold every term? `buf` is scratch space.
fn name_matches(name: &str, terms: &[String], buf: &mut String) -> bool {
    if name.is_ascii() {
        // the usual case, without a copy; no other word can be in it
        let name = name.as_bytes();
        return terms.iter().all(|w| {
            let w = w.as_bytes();
            if w.len() > 1 && w[0] == b'.' {
                name.len() >= w.len() && name[name.len() - w.len()..].eq_ignore_ascii_case(w)
            } else {
                holds(name, w)
            }
        });
    }
    buf.clear();
    buf.extend(name.chars().flat_map(char::to_lowercase));
    terms.iter().all(|w| if w.len() > 1 && w.starts_with('.') { buf.ends_with(w.as_str()) } else { buf.contains(w.as_str()) })
}

/// What meets the conditions inside one folder.
pub struct Found {
    pub version: u64,
    pub view: u32,
    pub spec: Spec,
    /// Matching bytes in each node's subtree. Empty when there is no condition.
    pub bytes: Vec<u64>,
    /// The largest results, at most [`MAX_RESULTS`].
    pub top: Vec<u32>,
    pub count: usize,
    pub total: u64,
    /// Bytes by type under the name and size conditions, whatever types are
    /// picked: what each type would give.
    pub facets: [u64; BUCKETS],
    /// Folded small files the search could not look into.
    pub unsearched_files: u64,
    pub unsearched_bytes: u64,
}

impl Found {
    pub fn matched(&self, id: u32) -> u64 {
        self.bytes.get(id as usize).copied().unwrap_or(0)
    }
}

const IN_VIEW: u8 = 2;
/// Its name, or that of a folder around it, matches.
const NAMED: u8 = 4;
/// It is a matching folder, or inside one: it counts whole.
const COVERED: u8 = 8;

/// Searches the folder `view`. A folder whose name matches is one result with
/// all it holds, unless types are picked: results are then single files.
pub fn find(t: &Tree, types: &Types, view: u32, spec: &Spec) -> Found {
    let n = t.nodes.len();
    let empty = spec.is_empty();
    let terms = spec.terms();
    let whole_folders = !terms.is_empty() && spec.cats == 0;
    let mut flags = vec![0u8; n];
    let mut bytes = if empty { Vec::new() } else { vec![0u64; n] };
    let mut results: Vec<(u64, u32)> = Vec::new();
    let mut out = Found { version: t.version, view, spec: spec.clone(), bytes: Vec::new(), top: Vec::new(), count: 0, total: 0, facets: [0; BUCKETS], unsearched_files: 0, unsearched_bytes: 0 };
    let mut buf = String::new();
    for (i, node) in t.nodes.iter().enumerate() {
        let up = if node.parent == NONE { ALIVE } else { flags[node.parent as usize] };
        if up & ALIVE == 0 || node.flags & F_DETACHED != 0 {
            continue;
        }
        if i as u32 == view {
            flags[i] = ALIVE | IN_VIEW | if terms.is_empty() { NAMED } else { 0 };
            continue;
        }
        let mut f = up;
        if f & IN_VIEW == 0 {
            flags[i] = f;
            continue;
        }
        let mut result = false;
        if f & NAMED == 0 && matches!(node.kind, Kind::Dir | Kind::File | Kind::Link) && name_matches(&node.name, &terms, &mut buf) {
            f |= NAMED;
            if whole_folders && node.size >= spec.min {
                f |= COVERED;
                result = true;
            }
        }
        match node.kind {
            Kind::File => {
                let c = types.cat.get(i).copied().unwrap_or(Cat::Other as u8).min(Cat::Other as u8);
                if f & NAMED != 0 && node.size >= spec.min {
                    out.facets[c as usize] += node.size;
                    result |= !whole_folders && !empty && (spec.cats == 0 || spec.cats & (1 << c) != 0);
                }
            }
            Kind::SmallFiles => {
                if f & COVERED != 0 || (terms.is_empty() && spec.min == 0) {
                    out.facets[SMALL] += node.size;
                }
                if f & COVERED == 0 && !empty {
                    out.unsearched_files += node.files as u64;
                    out.unsearched_bytes += node.size;
                }
            }
            _ => {}
        }
        flags[i] = f;
        if !empty && (result || f & COVERED != 0) {
            bytes[i] = node.size;
        }
        if result {
            out.total += node.size;
            results.push((node.size, i as u32));
        }
    }
    if !empty {
        for i in (0..n).rev() {
            let up = t.nodes[i].parent;
            if bytes[i] > 0 && i as u32 != view && up != NONE && flags[up as usize] & COVERED == 0 {
                bytes[up as usize] += bytes[i];
            }
        }
    }
    out.count = results.len();
    results.sort_unstable_by(|a, b| b.cmp(a));
    results.truncate(MAX_RESULTS);
    out.top = results.into_iter().map(|(_, id)| id).collect();
    out.bytes = bytes;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Source;

    const MB: u64 = 1_000_000;

    /// /r: Movies{a.mov 300, B.MP4 50, notes.txt 1, …small 7}, web{node_modules{x.js 20, …small 5}, clip.mov 120},
    /// Tool.app{movie.mov 9}
    fn sample() -> (Tree, std::collections::HashMap<&'static str, u32>) {
        let mut t = Tree::new("/r", "r", Source::Local);
        let mut m = std::collections::HashMap::new();
        let movies = t.add_child(0, "Movies", Kind::Dir, 0, 0);
        m.insert("a", t.add_child_sized(movies, "a.mov", Kind::File, 300 * MB, 1));
        m.insert("b", t.add_child_sized(movies, "B.MP4", Kind::File, 50 * MB, 1));
        m.insert("notes", t.add_child_sized(movies, "notes.txt", Kind::File, MB, 1));
        t.add_child_sized(movies, "\u{2026}", Kind::SmallFiles, 7 * MB, 70);
        let web = t.add_child(0, "web", Kind::Dir, 0, 0);
        let nm = t.add_child(web, "node_modules", Kind::Dir, 0, 0);
        t.add_child_sized(nm, "x.js", Kind::File, 20 * MB, 1);
        t.add_child_sized(nm, "\u{2026}", Kind::SmallFiles, 5 * MB, 50);
        m.insert("clip", t.add_child_sized(web, "clip.mov", Kind::File, 120 * MB, 1));
        let app = t.add_child(0, "Tool.app", Kind::Dir, 0, 0);
        m.insert("inapp", t.add_child_sized(app, "movie.mov", Kind::File, 9 * MB, 1));
        m.extend([("movies", movies), ("web", web), ("nm", nm), ("app", app)]);
        (t, m)
    }

    fn spec(text: &str, min: u64, cats: u16) -> Spec {
        Spec { text: text.into(), min, cats }
    }

    #[test]
    fn types_come_from_extensions_and_bundles() {
        assert_eq!(cat_of("A.MOV"), Cat::Video);
        assert_eq!(cat_of("x.tar.gz"), Cat::Archive);
        assert_eq!(cat_of(".zip"), Cat::Other); // a hidden file, not an archive
        assert_eq!(cat_of("no extension"), Cat::Other);
        assert_eq!(cat_of("weird.视频"), Cat::Other);
        let (t, m) = sample();
        let ty = classify(&t);
        assert_eq!(ty.of(m["movies"]), Some(Cat::Video)); // 350 of 358 MB
        assert_eq!(ty.of(m["inapp"]), Some(Cat::App));
        assert_eq!(ty.of(m["app"]), Some(Cat::App));
        assert_eq!(ty.of(m["nm"]), Some(Cat::Code)); // 20 of 25 MB
        assert_eq!(ty.of(m["web"]), Some(Cat::Video)); // 120 of 145 MB
    }

    #[test]
    fn no_condition_gives_the_make_up_of_the_folder() {
        let (t, m) = sample();
        let ty = classify(&t);
        let f = find(&t, &ty, 0, &Spec::default());
        assert!(f.bytes.is_empty() && f.top.is_empty() && f.unsearched_bytes == 0);
        assert_eq!(f.facets.iter().sum::<u64>(), t.get(0).size);
        assert_eq!(f.facets[SMALL], 12 * MB);
        assert_eq!(f.facets[Cat::Video as usize], 470 * MB);
        let f = find(&t, &ty, m["web"], &Spec::default());
        assert_eq!(f.facets.iter().sum::<u64>(), t.get(m["web"]).size);
    }

    #[test]
    fn size_and_type_find_files() {
        let (t, m) = sample();
        let ty = classify(&t);
        let f = find(&t, &ty, 0, &spec("", 100 * MB, Cat::Video.bit()));
        assert_eq!(f.top, [m["a"], m["clip"]]);
        assert_eq!((f.count, f.total), (2, 420 * MB));
        assert_eq!((f.matched(0), f.matched(m["movies"]), f.matched(m["nm"])), (420 * MB, 300 * MB, 0));
        assert_eq!((f.unsearched_files, f.unsearched_bytes), (120, 12 * MB));
        // what other types would give is still there
        let f = find(&t, &ty, 0, &spec("", 0, Cat::Video.bit()));
        assert_eq!(f.facets[Cat::Code as usize], 20 * MB);
    }

    #[test]
    fn a_folder_that_matches_counts_whole() {
        let (t, m) = sample();
        let ty = classify(&t);
        let f = find(&t, &ty, 0, &spec("NODE_mod", 0, 0));
        assert_eq!(f.top, [m["nm"]]);
        assert_eq!((f.total, f.matched(m["nm"]), f.matched(m["web"])), (25 * MB, 25 * MB, 25 * MB));
        assert_eq!(f.unsearched_bytes, 7 * MB); // only what is outside of it
        // with a type, single files again
        let f = find(&t, &ty, 0, &spec("node_mod", 0, Cat::Code.bit()));
        assert_eq!((f.count, f.total), (1, 20 * MB));
        // inside the folder, its own name no longer matches everything
        assert_eq!(find(&t, &ty, m["nm"], &spec("node_mod", 0, 0)).count, 0);
    }

    #[test]
    fn words_extensions_and_scope() {
        let (t, m) = sample();
        let ty = classify(&t);
        assert_eq!(find(&t, &ty, 0, &spec(".mov", 0, 0)).top, [m["a"], m["clip"], m["inapp"]]);
        assert_eq!(find(&t, &ty, 0, &spec("clip .mov", 0, 0)).top, [m["clip"]]);
        assert_eq!(find(&t, &ty, m["movies"], &spec(".mov", 0, 0)).top, [m["a"]]);
        // the name of the scanned folder itself never matches
        assert!(!find(&t, &ty, 0, &spec("r", 0, 0)).top.contains(&0));
    }

    #[test]
    fn names_compare_the_same_with_and_without_a_copy() {
        let mut buf = String::new();
        let names = ["README", "a.MOV", ".mov", "Übung.mov", "archive.tar.GZ", "node_modules", "K", "\u{212a}elvin", "归档.zip", ""];
        for name in names {
            for term in ["readme", ".mov", ".", ".gz", "mod", "modules", "node_modules", "k", "归", "ü", "x", "e", "modulesx"] {
                let low: String = name.chars().flat_map(char::to_lowercase).collect();
                let want = if term.len() > 1 && term.starts_with('.') { low.ends_with(term) } else { low.contains(term) };
                assert_eq!(name_matches(name, &[term.to_string()], &mut buf), want, "{term} in {name}");
            }
        }
        assert!(name_matches("Old Cache.GZ", &["cache".into(), ".gz".into()], &mut buf));
        assert!(!name_matches("Old Cache.GZ", &["cache".into(), ".zip".into()], &mut buf));
    }

    #[test]
    fn removed_items_are_gone() {
        let (mut t, m) = sample();
        t.remove(m["movies"]);
        let ty = classify(&t);
        let f = find(&t, &ty, 0, &spec(".mov", 0, 0));
        assert_eq!(f.top, [m["clip"], m["inapp"]]);
        assert_eq!(f.total, 129 * MB);
    }

    /// The two passes against a plain recursive walk, on a random tree.
    #[test]
    fn agrees_with_a_plain_walk() {
        let t = crate::scan::synthetic::tree(20_000);
        let ty = classify(&t);
        for s in [spec("", 100 * MB, 0), spec("", 0, Cat::Image.bit() | Cat::Audio.bit()), spec("ca", 0, 0), spec("node_modules", MB, 0), spec("a .mov", MB, 0), spec("cache", 0, Cat::Archive.bit())] {
            let f = find(&t, &ty, 0, &s);
            let terms = s.terms();
            let mut want: Vec<(u64, u32)> = Vec::new();
            let mut small = 0;
            // (node, a folder around it is named)
            let mut stack: Vec<(u32, bool)> = t.children(0).map(|c| (c, false)).collect();
            while let Some((id, named)) = stack.pop() {
                let node = t.get(id);
                let named_now = named || terms.is_empty() || (matches!(node.kind, Kind::Dir | Kind::File) && terms.iter().all(|w| if w.starts_with('.') { node.name.to_lowercase().ends_with(w) } else { node.name.to_lowercase().contains(w) }));
                if named_now && !terms.is_empty() && s.cats == 0 && node.size >= s.min {
                    want.push((node.size, id));
                    continue; // whole
                }
                if node.kind == Kind::File && node.size >= s.min && named_now && (s.cats != 0 || terms.is_empty()) && (s.cats == 0 || s.cats & cat_bit(&ty, id) != 0) {
                    want.push((node.size, id));
                }
                if node.kind == Kind::SmallFiles {
                    small += node.size;
                }
                stack.extend(t.children(id).map(|c| (c, named_now)));
            }
            want.sort_unstable_by(|a, b| b.cmp(a));
            assert_eq!((f.count, f.total, f.unsearched_bytes), (want.len(), want.iter().map(|w| w.0).sum(), small), "{s:?}");
            assert_eq!(f.top, want.iter().take(MAX_RESULTS).map(|w| w.1).collect::<Vec<_>>(), "{s:?}");
            assert_eq!(f.matched(0), f.total, "{s:?}");
            assert!(!want.is_empty(), "{s:?} should find something");
        }
    }

    fn cat_bit(ty: &Types, id: u32) -> u16 {
        ty.of(id).map_or(0, Cat::bit)
    }
}
