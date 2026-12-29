//! Browsing: one selection shared by the list, the charts, the inspector and
//! the keyboard, and one set of conditions that all of them follow.
//! The behaviour is specified in docs/neodisk/INTERACTIONS.md; the codes in
//! the comments (S-01, F-04…) refer to it.

use super::app::{App, CtxMenu, Session, Target};
use super::lens::{cat_color, cat_label, Lens};
use super::sunburst::{Anim, SegKind, View};
use super::theme::{lerp_color, with_alpha};
use super::view::{node_label, truncate_middle};
use super::widgets::{self, bold, cr, display, font, BtnStyle, Icon, Seg};
use crate::analysis::{self, Cat, Found, Spec, Types, CATS, MAX_RESULTS, SMALL};
use crate::i18n::{tr, trf};
use crate::scan::SharedTree;
use crate::sound::Sfx;
use crate::tree::{fmt_count, fmt_count_compact, fmt_size, Kind, Tree, NONE};
use eframe::egui::{self, Align2, Color32, Id, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const ROW_H: f32 = 28.0;
/// The size steps offered, in bytes.
pub const SIZES: [u64; 4] = [0, 10_000_000, 100_000_000, 1_000_000_000];
/// Two clicks on the same item within this many seconds open it.
const DOUBLE_CLICK: f64 = 0.4;
/// Clicks that follow the one that entered a folder within this many seconds,
/// and this close to it, belong to it: they enter nothing more.
const ENTERING: f64 = 0.5;
const ENTERING_REACH: f32 = 12.0;
/// While a scan runs, results are refreshed no more often than this.
const SCAN_PAUSE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sort {
    #[default]
    Size,
    Name,
}

/// A place in the history: going back restores all of it.
#[derive(Clone, Debug)]
pub struct Place {
    pub view: View,
    pub sel: Option<u32>,
    pub spec: Spec,
}

/// What a list of children depends on: the tree, the folder, and the result
/// (0: none) that sizes follow.
type KidsKey = (u64, View, u64);
/// The same for the rows: the result they are taken from, and their order.
type RowsKey = (u64, View, u64, Sort, bool, &'static str);
/// Children in order, and what they add up to.
type Kids = Rc<(Vec<u32>, u64)>;

/// Sorting the folder on screen at every frame shows with thousands of items:
/// kept until something they depend on changes.
#[derive(Default)]
struct Kept {
    /// The whole folder, and what matches in it.
    kids: [RefCell<Option<(KidsKey, Kids)>>; 2],
    rows: RefCell<Option<(RowsKey, Rc<Vec<u32>>)>>,
}

#[derive(Default)]
pub struct Explore {
    kept: Kept,
    pub sel: Option<u32>,
    pub spec: Spec,
    pub sort: Sort,
    /// The other way round: smallest first, or Z to A.
    pub flip: bool,
    pub scroll: f32,
    /// Bring the selected row into view at the next frame.
    pub reveal: bool,
    /// The chart item under the pointer.
    pub chart_hover: Option<u32>,
    /// The search field had the focus at the last frame.
    pub typing: bool,
    pub types: Option<Arc<Types>>,
    pub found: Option<Arc<Found>>,
    /// Bumped when `types`, `found` change: the charts are laid out again.
    types_round: u64,
    found_round: u64,
    slot: Arc<Mutex<Option<(Arc<Types>, Arc<Found>)>>>,
    running: Arc<AtomicBool>,
    asked: Option<Instant>,
    /// Rows that fit, for Page Up and Page Down.
    page: usize,
}

impl Explore {
    pub fn active(&self) -> bool {
        !self.spec.is_empty()
    }

    /// The matches on screen; those of the previous conditions until the new
    /// ones are known.
    pub fn result(&self) -> Option<&Found> {
        self.found.as_deref().filter(|f| self.active() && !f.spec.is_empty())
    }

    /// Is what is shown up to date with the tree, the folder and the conditions?
    pub fn fresh(&self, version: u64, view: u32) -> bool {
        self.found.as_ref().is_some_and(|f| f.version == version && f.view == view && f.spec == self.spec)
    }

    /// Every frame: takes a finished search and starts the next one needed.
    fn poll(&mut self, tree: &SharedTree, view: u32, scanning: bool, ctx: &egui::Context) {
        if let Some((types, found)) = self.slot.lock().unwrap().take() {
            if self.types.as_ref().is_none_or(|t| !Arc::ptr_eq(t, &types)) {
                self.types_round += 1;
            }
            self.types = Some(types);
            self.found = Some(found);
            self.found_round += 1;
        }
        let version = tree.read().unwrap().version;
        if self.fresh(version, view) || self.running.load(Ordering::Relaxed) {
            return;
        }
        let only_grew = self.found.as_ref().is_some_and(|f| f.view == view && f.spec == self.spec);
        if scanning && only_grew && self.asked.is_some_and(|a| a.elapsed() < SCAN_PAUSE) {
            return; // the scan keeps the window repainting
        }
        self.asked = Some(Instant::now());
        self.running.store(true, Ordering::Relaxed);
        let (tree, slot, running, ctx) = (tree.clone(), self.slot.clone(), self.running.clone(), ctx.clone());
        let (types, spec) = (self.types.clone(), self.spec.clone());
        std::thread::spawn(move || {
            let r = {
                let t = tree.read().unwrap();
                let types = types.filter(|x| x.version == t.version).unwrap_or_else(|| Arc::new(analysis::classify(&t)));
                let found = Arc::new(analysis::find(&t, &types, view, &spec));
                (types, found)
            };
            *slot.lock().unwrap() = Some(r);
            running.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }
}

/// `part` of `whole` as a percentage: `32%`, `4.1%`, `<0.1%`.
pub fn percent(part: u64, whole: u64) -> String {
    if part == 0 || whole == 0 {
        return "0%".into();
    }
    let p = part as f64 / whole as f64 * 100.0;
    if p < 0.1 {
        "<0.1%".into()
    } else if p < 9.95 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

/// The child of `anc` that is `node` or leads to it.
pub fn child_towards(t: &Tree, anc: u32, node: u32) -> Option<u32> {
    let mut cur = node;
    while cur != NONE {
        let up = t.get(cur).parent;
        if up == anc {
            return Some(cur);
        }
        cur = up;
    }
    None
}

impl Session {
    pub fn lens<'a>(&'a self, t: &'a Tree, only: bool, by_type: bool) -> Lens<'a> {
        Lens { t, found: self.ex.result(), only, types: self.ex.types.as_deref().filter(|_| by_type) }
    }

    /// Changes whenever the charts must be laid out again for the lens.
    pub fn lens_sig(&self, only: bool, by_type: bool) -> u64 {
        let found = if self.ex.result().is_some() { (self.ex.found_round << 2) | 2 | only as u64 } else { 0 };
        let types = if by_type { self.ex.types_round + 1 } else { 0 };
        (found << 24) | (types & 0xff_ffff)
    }

    /// The children of the folder on screen as `lens` sees them.
    pub fn kids(&self, lens: &Lens) -> Kids {
        let cut = lens.cut().is_some();
        let key = (lens.t.version, self.view, if cut { self.ex.found_round } else { 0 });
        let mut kept = self.ex.kept.kids[cut as usize].borrow_mut();
        if let Some((_, v)) = kept.as_ref().filter(|(k, _)| *k == key) {
            return v.clone();
        }
        let v = Rc::new(lens.view_children(self.view));
        *kept = Some((key, v.clone()));
        v
    }

    /// Total size of what is on screen, as `lens` sees it.
    pub fn shown_size(&self, lens: &Lens) -> u64 {
        self.kids(lens).1
    }

    /// The rows of the list, in order: the matches, or the folder's children.
    pub fn items(&self, lens: &Lens) -> Rc<Vec<u32>> {
        let round = if self.ex.result().is_some() { self.ex.found_round } else { 0 };
        let key = (lens.t.version, self.view, round, self.ex.sort, self.ex.flip, crate::i18n::current());
        let mut kept = self.ex.kept.rows.borrow_mut();
        if let Some((_, v)) = kept.as_ref().filter(|(k, _)| *k == key) {
            return v.clone();
        }
        let v = Rc::new(self.sort_items(lens));
        *kept = Some((key, v.clone()));
        v
    }

    fn sort_items(&self, lens: &Lens) -> Vec<u32> {
        let mut v: Vec<u32> = match self.ex.result() {
            Some(f) => f.top.iter().copied().filter(|n| lens.t.is_alive(*n)).collect(),
            None => self.kids(lens).0.clone(),
        };
        if self.ex.sort == Sort::Name {
            v.sort_by_cached_key(|n| node_label(lens.t, *n).to_lowercase());
        }
        if self.ex.flip {
            v.reverse();
        }
        v
    }

    /// The row that stands for `node`: itself, or the one it is in.
    fn row_of(&self, t: &Tree, items: &[u32], node: u32) -> Option<usize> {
        if let Some(i) = items.iter().position(|n| *n == node) {
            return Some(i);
        }
        if self.ex.result().is_some() {
            return items.iter().position(|n| t.is_ancestor(*n, node));
        }
        let c = child_towards(t, self.view.node, node)?;
        items.iter().position(|n| *n == c)
    }

    /// The chart item that shows `node`: its own, or the closest around it.
    pub fn chart_key(&self, t: &Tree, node: u32, treemap: bool) -> Option<u64> {
        let mut cur = node;
        while cur != NONE && cur != self.view.node {
            let key = cur as u64;
            let shown = if treemap { self.treemap.shows(key) } else { self.anim.anims.get(&key).is_some_and(|a| a.alive) };
            if shown {
                return Some(key);
            }
            cur = t.get(cur).parent;
        }
        None
    }

    /// S-07: a selection that is gone moves to what is left around it.
    pub fn mend_selection(&mut self) {
        let Some(mut n) = self.ex.sel else { return };
        let t = self.tree.read().unwrap();
        if t.is_alive(n) {
            return;
        }
        while n != NONE && !t.is_alive(n) {
            n = t.nodes.get(n as usize).map_or(NONE, |x| x.parent);
        }
        self.ex.sel = Some(n).filter(|n| *n != NONE && *n != self.view.node && *n != t.root);
    }

    pub fn set_spec(&mut self, spec: Spec) {
        if spec == self.ex.spec {
            return;
        }
        if spec.is_empty() != self.ex.spec.is_empty() {
            self.ex.reveal = true;
        }
        self.ex.spec = spec;
        self.ex.scroll = 0.0;
        // a group of "smaller items" is counted in the order of the whole folder
        self.view.skip = 0;
    }
}

impl App {
    pub fn find_id(si: usize) -> Id {
        Id::new(("find", si))
    }

    /// Before the session is drawn: background results, selection upkeep, keys.
    pub fn explore_begin(&mut self, ctx: &egui::Context, si: usize) {
        let s = &mut self.sessions[si];
        s.mend_selection();
        self.explore_keys(ctx, si);
        let s = &mut self.sessions[si];
        let scanning = s.is_scanning();
        let (tree, view) = (s.tree.clone(), s.view.node);
        s.ex.poll(&tree, view, scanning, ctx);
    }

    fn select(&mut self, si: usize, node: Option<u32>) {
        let ex = &mut self.sessions[si].ex;
        ex.sel = node;
        ex.reveal = true;
    }

    /// Notes a click on `target`; is it the second one of a double click?
    /// egui counts clicks wherever they land, so entering two folders in quick
    /// succession would be a "triple click" to it.
    pub fn clicked_twice(&mut self, ctx: &egui::Context, target: u64) -> bool {
        let now = ctx.input(|i| i.time);
        let twice = self.last_click.take().is_some_and(|(what, at)| what == target && now - at < DOUBLE_CLICK);
        if !twice {
            self.last_click = Some((target, now));
        }
        twice
    }

    /// S-02: is this click the rest of the one that entered a folder? The
    /// chart is moving, so it would go to whatever came under the pointer.
    /// Each such click extends the wait, however many there are.
    pub fn still_entering(&mut self, ctx: &egui::Context, at: Pos2) -> bool {
        let now = ctx.input(|i| i.time);
        self.entered = self.entered.filter(|(spot, last)| now - last < ENTERING && spot.distance(at) < ENTERING_REACH).map(|(spot, _)| (spot, now));
        self.entered.is_some()
    }

    /// S-01, S-02: a click on a slice of the sunburst. A plain click on a
    /// folder does at once what two do in the treemap; the rest is the same.
    pub fn sunburst_click(&mut self, ctx: &egui::Context, si: usize, a: &Anim, at: Pos2) {
        let (now, plain) = ctx.input(|i| (i.time, i.modifiers.is_none()));
        let view = self.sessions[si].view;
        let folder = plain && matches!(a.kind, SegKind::Node(_)) && self.sessions[si].can_enter(a.node);
        let open = folder || self.clicked_twice(ctx, a.key);
        if folder || !open {
            self.chart_pick(si, a.node, a.kind);
        }
        if open {
            self.chart_open(si, a.node, a.kind);
        }
        if self.sessions[si].view != view {
            (self.last_click, self.entered) = (None, Some((at, now)));
        }
    }

    /// S-01, S-06: a click on the chart.
    pub fn chart_pick(&mut self, si: usize, node: u32, kind: SegKind) {
        match kind {
            SegKind::Free => self.select(si, None),
            SegKind::Node(_) => self.select(si, Some(node)),
            SegKind::Group { parent, skip, .. } => {
                let s = &self.sessions[si];
                let first = if parent == s.view.node {
                    let t = s.tree.read().unwrap();
                    s.lens(&t, self.settings.match_only, false).children(parent).get(skip).copied()
                } else {
                    Some(parent)
                };
                self.select(si, first);
            }
        }
    }

    /// S-02: a double click on the chart, or a click on a folder's slice.
    pub fn chart_open(&mut self, si: usize, node: u32, kind: SegKind) {
        match kind {
            SegKind::Group { parent, skip, .. } => {
                self.sessions[si].navigate(View { node: parent, skip });
                self.sfx(Sfx::Blip);
            }
            SegKind::Node(_) => self.open_node(si, node, true),
            SegKind::Free => {}
        }
    }

    /// Enters a folder, shows a result where it is, lists small files.
    /// `files`: a file is opened with its app (double click, not Enter).
    pub fn open_node(&mut self, si: usize, node: u32, files: bool) {
        let s = &mut self.sessions[si];
        let (kind, enter, parent, result) = {
            let t = s.tree.read().unwrap();
            if !t.is_alive(node) {
                return;
            }
            (t.get(node).kind, t.can_enter(node), t.get(node).parent, s.ex.result().is_some_and(|f| f.top.contains(&node)))
        };
        if result {
            // F-08: the conditions go; the way back brings them again
            let target = if enter { node } else { parent };
            s.leave_mark();
            s.ex.spec = Spec::default();
            s.set_view(View::node(target), if enter { None } else { Some(node) });
            self.sfx(Sfx::Blip);
        } else if enter {
            s.navigate(View::node(node));
            self.sfx(Sfx::Blip);
        } else if kind == Kind::SmallFiles {
            self.expand(si, node);
        } else if kind == Kind::File && files {
            self.open_item(si, node, false);
        }
    }

    /// Can `node` be opened or shown by the system?
    fn on_disk(&self, si: usize, node: u32) -> bool {
        let t = self.sessions[si].tree.read().unwrap();
        t.source.is_local() && t.is_alive(node) && !matches!(t.get(node).kind, Kind::SmallFiles | Kind::Hidden)
    }

    /// I-02: opens an item, or shows it in the Finder.
    pub fn open_item(&mut self, si: usize, node: u32, reveal: bool) {
        if !self.on_disk(si, node) {
            return;
        }
        let path = self.sessions[si].tree.read().unwrap().path(node);
        self.open_path(&path, reveal);
    }

    /// Every "open" of the browsing screen goes through here: a scripted run
    /// records it instead.
    pub fn open_path(&mut self, path: &str, reveal: bool) {
        match self.drive.as_mut() {
            Some(d) => d.note(if reveal { "reveal" } else { "open" }, path),
            None => super::app::os_open(path, reveal),
        }
    }

    pub fn copy_path(&mut self, ctx: &egui::Context, si: usize, node: u32) {
        let path = {
            let t = self.sessions[si].tree.read().unwrap();
            if !t.is_alive(node) || t.get(node).kind == Kind::Hidden {
                return;
            }
            // folded small files have no path of their own
            t.path(if t.get(node).kind == Kind::SmallFiles { t.get(node).parent } else { node })
        };
        match self.drive.as_mut() {
            Some(d) => d.note("copy", &path),
            None => ctx.copy_text(path),
        }
        self.toasts.push(tr("Path copied").into(), self.theme.accent);
    }

    /// C-01: into the collector, or out of it.
    pub fn toggle_collect(&mut self, si: usize, node: u32) {
        let s = &mut self.sessions[si];
        if s.collector.contains(&node) {
            s.collector.retain(|c| *c != node);
            self.sfx(Sfx::BlipDown);
        } else if s.collect(node) {
            self.collected(si, node);
        }
    }

    /// Feedback for an item just collected. C-03: with conditions, a folder
    /// goes in whole, so what the results leave out is said.
    pub fn collected(&mut self, si: usize, node: u32) {
        self.sfx(Sfx::Plop);
        self.bin_bounce = 1.0;
        let s = &self.sessions[si];
        let Some(f) = s.ex.result() else { return };
        let (name, left) = {
            let t = s.tree.read().unwrap();
            (node_label(&t, node), t.get(node).size.saturating_sub(f.matched(node)))
        };
        if left > 0 {
            self.toasts.push(trf("{name} is collected whole: {size} of it is not in the results", &[("name", &name), ("size", &fmt_size(left))]), self.theme.warn);
        }
    }

    pub fn clear_spec(&mut self, si: usize) {
        self.sessions[si].set_spec(Spec::default());
    }

    /// N-05, the browsing part of Esc: conditions, then the search field.
    pub fn explore_escape(&mut self, si: usize) -> bool {
        let ex = &self.sessions[si].ex;
        if !ex.active() {
            return ex.typing;
        }
        self.clear_spec(si);
        true
    }

    fn explore_keys(&mut self, ctx: &egui::Context, si: usize) {
        if self.modal.is_some() || self.ctx_menu.is_some() || self.drag.is_some() {
            return;
        }
        let find = Self::find_id(si);
        let typing = ctx.memory(|m| m.has_focus(find));
        let (keys, mods, copy) = ctx.input(|i| {
            let keys: Vec<Key> = i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None }).collect();
            (keys, i.modifiers, i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
        });
        let sel = self.sessions[si].ex.sel;
        if copy && !typing {
            let n = sel.unwrap_or(self.sessions[si].view.node);
            self.copy_path(ctx, si, n);
        }
        for key in keys {
            let sel = self.sessions[si].ex.sel;
            if mods.command {
                match key {
                    Key::F => ctx.memory_mut(|m| m.request_focus(find)),
                    Key::Num1 => self.set_chart(false),
                    Key::Num2 => self.set_chart(true),
                    Key::OpenBracket => self.step_history(si, false),
                    Key::CloseBracket => self.step_history(si, true),
                    Key::O => sel.into_iter().for_each(|n| self.open_item(si, n, false)),
                    Key::R if mods.shift => sel.into_iter().for_each(|n| self.open_item(si, n, true)),
                    Key::ArrowUp if !typing => self.up(si),
                    Key::Backspace if !typing => sel.into_iter().for_each(|n| self.toggle_collect(si, n)),
                    _ => {}
                }
                continue;
            }
            if typing {
                if matches!(key, Key::ArrowDown | Key::Enter) {
                    ctx.memory_mut(|m| m.surrender_focus(find));
                    self.sessions[si].ex.sel = None;
                    self.move_selection(si, key);
                }
                continue;
            }
            match key {
                Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End | Key::PageUp | Key::PageDown => self.move_selection(si, key),
                Key::ArrowRight => {
                    let enter = sel.filter(|n| self.sessions[si].can_enter(*n));
                    enter.into_iter().for_each(|n| self.open_node(si, n, false));
                }
                Key::Enter => sel.into_iter().for_each(|n| self.open_node(si, n, false)),
                Key::ArrowLeft | Key::Backspace => self.up(si),
                Key::Delete => sel.into_iter().for_each(|n| self.toggle_collect(si, n)),
                _ => {}
            }
        }
    }

    fn up(&mut self, si: usize) {
        if self.sessions[si].go_up() {
            self.sfx(Sfx::BlipDown);
        }
    }

    fn step_history(&mut self, si: usize, forward: bool) {
        let s = &mut self.sessions[si];
        if if forward { s.go_forward() } else { s.go_back() } {
            self.sfx(if forward { Sfx::Blip } else { Sfx::BlipDown });
        }
    }

    /// V-01.
    pub fn set_chart(&mut self, treemap: bool) {
        let style = if treemap { "treemap" } else { "sunburst" };
        if self.settings.chart_style != style {
            self.settings.chart_style = style.into();
            self.settings.save();
            self.sfx(Sfx::Blip);
        }
    }

    /// N-03. Enter stands for "the first one" (from the search field).
    fn move_selection(&mut self, si: usize, key: Key) {
        let s = &self.sessions[si];
        let next = {
            let t = s.tree.read().unwrap();
            let items = s.items(&s.lens(&t, self.settings.match_only, false));
            if items.is_empty() {
                return;
            }
            let last = items.len() - 1;
            let at = s.ex.sel.and_then(|n| s.row_of(&t, &items, n));
            let page = s.ex.page.max(1);
            let to = match (key, at) {
                (Key::ArrowUp, None) | (Key::End, _) => last,
                (Key::ArrowUp, Some(i)) => i.saturating_sub(1),
                (Key::ArrowDown, Some(i)) => (i + 1).min(last),
                (Key::PageUp, Some(i)) => i.saturating_sub(page),
                (Key::PageDown, Some(i)) => (i + page).min(last),
                _ => 0,
            };
            items[to]
        };
        self.select(si, Some(next));
    }

    // -----------------------------------------------------------------------
    // The list

    pub fn list_ui(&mut self, ui: &mut Ui, panel: Rect, si: usize) {
        let theme = self.theme.clone();
        {
            let p = ui.painter();
            widgets::shadow(p, panel, 18.0, 0.5, &theme);
            p.rect_filled(panel, cr(12.0), with_alpha(theme.surface, if theme.dark { 0.72 } else { 0.9 }));
            p.rect_stroke(panel, cr(12.0), Stroke::new(1.0, with_alpha(theme.stroke, 0.6)), egui::StrokeKind::Inside);
        }
        let inner = panel.shrink2(Vec2::new(16.0, 14.0));
        let treemap = self.settings.chart_style == "treemap";
        let (only, by_type) = (self.settings.match_only, self.settings.color_by_type);

        // everything read from the tree, in one go
        struct Row {
            node: u32,
            label: String,
            place: String,
            size: u64,
            color: Color32,
            kind: Kind,
            enter: bool,
            denied: bool,
            collected: bool,
        }
        let find = Self::find_id(si);
        let list_top = inner.top() + 146.0;
        let s = &self.sessions[si];
        let t = s.tree.read().unwrap();
        let lens = s.lens(&t, only, by_type);
        let whole = s.shown_size(&Lens { found: None, ..lens });
        let result = s.ex.result().map(|f| (f.count, f.total, f.unsearched_files, f.unsearched_bytes));
        let folder = if s.view == View::node(t.root) { s.title.clone() } else { super::view::view_label(&t, s.view) };
        let hidden = t.get(s.view.node).kind == Kind::Hidden;
        let is_volume = s.view == View::node(t.root) && matches!(s.target, Target::Volume(_));
        let scanning = s.is_scanning();
        let items = s.items(&lens);
        let files = t.get(s.view.node).files;
        let footer_h = if is_volume { 50.0 } else { 0.0 };
        let list = Rect::from_min_max(Pos2::new(inner.left() - 8.0, list_top), Pos2::new(inner.right() + 8.0, inner.bottom() - footer_h));
        // what the search could not see, or did not list, after the last row
        let mut notes: Vec<String> = Vec::new();
        if let Some((count, _, skipped, bytes)) = result {
            if count > MAX_RESULTS {
                notes.push(trf("Showing the {count} largest", &[("count", &MAX_RESULTS)]));
            }
            if skipped > 0 {
                notes.push(trf("Not searched: {count} small files, {size}. The scan groups them without their names.", &[("count", &fmt_count(skipped)), ("size", &fmt_size(bytes))]));
            }
        }
        let content_h = items.len() as f32 * ROW_H + if notes.is_empty() { 0.0 } else { notes.len() as f32 * 34.0 + 8.0 };
        let max_scroll = (content_h - list.height()).max(0.0);
        let mut scroll = s.ex.scroll;
        let sel_row = s.ex.sel.and_then(|n| s.row_of(&t, &items, n));
        if s.ex.reveal {
            if let Some(i) = sel_row {
                let y = i as f32 * ROW_H;
                scroll = scroll.min(y).max(y + ROW_H - list.height());
            }
        }
        let pointer = ui.ctx().input(|i| i.pointer.latest_pos());
        let free_pointer = self.modal.is_none() && self.ctx_menu.is_none() && self.drag.is_none();
        if free_pointer && pointer.is_some_and(|p| list.contains(p)) {
            scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        scroll = scroll.clamp(0.0, max_scroll);
        let hover_row = s.ex.chart_hover.and_then(|n| s.row_of(&t, &items, n));
        let base = result.map_or(whole, |r| r.1).max(1);
        let first = (scroll / ROW_H) as usize;
        let last = (((scroll + list.height()) / ROW_H).ceil() as usize).min(items.len());
        let rows: Vec<Row> = items[first.min(last)..last]
            .iter()
            .map(|&c| {
                let n = t.get(c);
                let size = if result.is_some() { t.get(c).size } else { lens.size(c) };
                let shown = if treemap { s.treemap.color_of(c as u64) } else { s.anim.anims.get(&(c as u64)).map(|a| a.color) };
                let color = shown.unwrap_or_else(|| lens.color(&theme, c, 0.0, 1));
                let place = if result.is_some() && n.parent != s.view.node { node_label(&t, n.parent) } else { String::new() };
                Row { node: c, label: node_label(&t, c), place, size, color, kind: n.kind, enter: t.can_enter(c), denied: n.denied(), collected: s.is_collected(&t, c) }
            })
            .collect();
        drop(t);

        // --- header
        let p = ui.painter().clone();
        let (title, size) = match result {
            Some((1, total, ..)) => (tr("1 match").to_string(), total),
            Some((count, total, ..)) => (trf("{count} matches", &[("count", &fmt_count(count as u64))]), total),
            None => (folder.clone(), whole),
        };
        let sg = p.layout_no_wrap(fmt_size(size), display(18.0), theme.text);
        let tt = widgets::truncate(&p, &title, &display(18.0), inner.width() - sg.size().x - 14.0);
        p.text(inner.left_top(), Align2::LEFT_TOP, tt, display(18.0), theme.text);
        p.galley(Pos2::new(inner.right() - sg.size().x, inner.top()), sg, theme.text);
        let sub_y = inner.top() + 36.0;
        let mut sub_w = inner.width();
        if self.sessions[si].ex.active() {
            let label = tr("Clear");
            let w = p.layout_no_wrap(label.into(), bold(12.0), theme.accent).size().x;
            let r = Rect::from_min_max(Pos2::new(inner.right() - w - 8.0, sub_y - 10.0), Pos2::new(inner.right() + 6.0, sub_y + 10.0));
            let resp = ui.interact(r, find.with("clear"), Sense::click());
            self.mark("clear", r);
            let h = ui.ctx().animate_bool_with_time(find.with("clear-h"), resp.hovered(), 0.1);
            ui.painter().rect_filled(r, cr(6.0), with_alpha(theme.surface_hi, h));
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, bold(12.0), lerp_color(theme.text_dim, theme.text, h));
            if resp.clicked() {
                self.clear_spec(si);
            }
            sub_w -= w + 18.0;
        }
        let sub = match result {
            Some(_) if scanning => trf("of {size} so far · the scan is still running", &[("size", &fmt_size(whole))]),
            Some(_) => trf("of {size} in {name}", &[("size", &fmt_size(whole)), ("name", &folder)]),
            None => {
                let count = |n: u64| if scanning { fmt_count_compact(n) } else { fmt_count(n) };
                trf("{files} files · {items} items", &[("files", &count(files as u64)), ("items", &count(items.len() as u64))])
            }
        };
        let sub = widgets::truncate(&p, &sub, &font(12.0), sub_w);
        p.text(Pos2::new(inner.left(), sub_y), Align2::LEFT_CENTER, sub, font(12.0), if result.is_some() { theme.text_dim } else { theme.text_faint });

        // --- conditions: name, then size, then what the chart does with them
        let mut spec = self.sessions[si].ex.spec.clone();
        let field = Rect::from_min_size(Pos2::new(inner.left(), inner.top() + 52.0), Vec2::new(inner.width(), 30.0));
        self.mark("find", field);
        widgets::text_input_from(ui, field, find, &mut spec.text, tr("Name or .extension"), &theme, 32.0);
        widgets::draw_icon(ui.painter(), Icon::Search, Rect::from_center_size(Pos2::new(field.left() + 17.0, field.center().y), Vec2::splat(13.0)), theme.text_dim);
        self.sessions[si].ex.typing = ui.memory(|m| m.has_focus(find));
        let seg_y = inner.top() + 90.0;
        let labels = [tr("Any size"), "10 MB", "100 MB", "1 GB"];
        let cells: Vec<Seg> = labels.iter().map(|l| Seg { label: l, icon: None, tip: tr("Smallest size to show") }).collect();
        let at = SIZES.iter().position(|m| *m == spec.min).unwrap_or(0);
        let (rects, pick) = widgets::segmented(ui, Pos2::new(inner.left(), seg_y), false, find.with("size"), &cells, at, &theme);
        for (k, r) in rects.iter().enumerate() {
            self.mark(format!("size:{k}"), *r);
        }
        if let Some(k) = pick {
            spec.min = SIZES[k];
        }
        self.sessions[si].set_spec(spec);

        // --- column titles
        let head_y = inner.top() + 132.0;
        for (key, label, x, right) in [(Sort::Name, tr("Name"), inner.left() + 20.0, false), (Sort::Size, tr("Size"), inner.right() - 10.0, true)] {
            let on = self.sessions[si].ex.sort == key;
            let g = p.layout_no_wrap(label.into(), if on { bold(11.0) } else { font(11.0) }, theme.text_faint);
            let w = g.size().x + 14.0;
            let r = Rect::from_min_size(Pos2::new(if right { x - w } else { x }, head_y - 9.0), Vec2::new(w, 18.0));
            self.mark(if right { "sort:size" } else { "sort:name" }, r);
            let resp = ui.interact(r.expand2(Vec2::new(4.0, 2.0)), find.with(("sort", right)), Sense::click());
            let col = if on || resp.hovered() { theme.text_dim } else { theme.text_faint };
            let gx = if right { r.right() - g.size().x } else { r.left() };
            p.galley_with_override_text_color(Pos2::new(gx, head_y - g.size().y / 2.0), g.clone(), col);
            if on {
                // points the way the values go: down for largest or A first
                let up = self.sessions[si].ex.flip;
                let c = Pos2::new(if right { gx - 8.0 } else { gx + g.size().x + 8.0 }, head_y);
                let d = if up { -2.0 } else { 2.0 };
                p.line(vec![c + Vec2::new(-3.0, -d), c + Vec2::new(0.0, d), c + Vec2::new(3.0, -d)], Stroke::new(1.3, col));
            }
            if resp.clicked() {
                let ex = &mut self.sessions[si].ex;
                if on {
                    ex.flip = !ex.flip;
                } else {
                    (ex.sort, ex.flip) = (key, false);
                }
                ex.reveal = true;
            }
        }
        p.line_segment([Pos2::new(inner.left(), list.top() - 3.0), Pos2::new(inner.right(), list.top() - 3.0)], Stroke::new(1.0, with_alpha(theme.stroke, 0.5)));

        // --- rows
        let bars = list.width() > 330.0;
        let mut new_hover = None;
        enum Act {
            Select,
            Open,
            Menu,
        }
        let mut action: Option<(u32, Act)> = None;
        let clip = ui.painter().with_clip_rect(list.intersect(ui.clip_rect()));
        for (k, r) in rows.iter().enumerate() {
            let row = first + k;
            let rr = Rect::from_min_size(Pos2::new(list.left(), list.top() + row as f32 * ROW_H - scroll), Vec2::new(list.width(), ROW_H - 2.0));
            let hit = rr.intersect(list);
            if hit.height() < 1.0 {
                continue;
            }
            let id = Id::new(("row", si, r.node));
            let resp = ui.interact(hit, id, Sense::click_and_drag());
            let go = Rect::from_min_max(Pos2::new(hit.right() - 24.0, hit.top()), hit.max);
            let go_resp = r.enter.then(|| ui.interact(go, id.with("go"), Sense::click()));
            let over = resp.hovered() || go_resp.as_ref().is_some_and(|g| g.hovered());
            if self.marking() {
                self.mark(format!("row:{row}"), Rect::from_min_max(hit.min, Pos2::new(hit.right() - 26.0, hit.bottom())));
                self.mark(format!("go:{row}"), go);
            }
            if over {
                new_hover = Some(r.node);
            }
            let selected = sel_row == Some(row);
            let exact = self.sessions[si].ex.sel == Some(r.node);
            let h = ui.ctx().animate_bool_with_time(id.with("h"), over || hover_row == Some(row), 0.08);
            if selected {
                clip.rect_filled(rr, cr(7.0), with_alpha(theme.accent, if exact { 0.42 } else { 0.2 }));
            }
            if h > 0.0 {
                clip.rect_filled(rr, cr(7.0), with_alpha(theme.surface_hi, h * if selected { 0.35 } else { 1.0 }));
            }
            let cy = rr.center().y;
            let dot = Pos2::new(rr.left() + 14.0, cy);
            match r.kind {
                Kind::Dir => {
                    clip.circle_filled(dot, 5.0, r.color);
                }
                Kind::File => {
                    clip.rect_filled(Rect::from_center_size(dot, Vec2::splat(9.0)), cr(2.5), r.color);
                }
                _ => {
                    clip.circle_stroke(dot, 4.5, Stroke::new(1.8, r.color));
                }
            }
            // right to left: chevron, size, share, bar
            if r.enter {
                let c = if go_resp.as_ref().is_some_and(|g| g.hovered()) { theme.text } else { theme.text_faint };
                widgets::draw_icon(&clip, Icon::Forward, Rect::from_center_size(Pos2::new(rr.right() - 13.0, cy), Vec2::splat(11.0)), c);
            }
            widgets::label(&clip, Pos2::new(rr.right() - 26.0, cy), Align2::RIGHT_CENTER, fmt_size(r.size), bold(12.5), if selected { theme.text } else { lerp_color(theme.text_dim, theme.text, h) });
            clip.text(Pos2::new(rr.right() - 94.0, cy), Align2::RIGHT_CENTER, percent(r.size, base), font(11.5), theme.text_dim);
            let mut right = rr.right() - 138.0;
            if bars {
                let bar = Rect::from_min_size(Pos2::new(right - 46.0, cy - 2.5), Vec2::new(46.0, 5.0));
                clip.rect_filled(bar, cr(2.5), with_alpha(theme.bg_bottom, 0.55));
                let w = (bar.width() * (r.size as f64 / base as f64) as f32).clamp(1.5, bar.width());
                clip.rect_filled(Rect::from_min_size(bar.min, Vec2::new(w, bar.height())), cr(2.5), r.color);
                right = bar.left() - 8.0;
            }
            if r.collected {
                widgets::draw_icon(&clip, Icon::Acorn, Rect::from_center_size(Pos2::new(right - 8.0, cy), Vec2::splat(12.0)), theme.warn);
                right -= 20.0;
            }
            if r.denied {
                let g = clip.layout_no_wrap(tr("no access").into(), font(11.0), theme.warn);
                right -= g.size().x + 6.0;
                clip.galley(Pos2::new(right, cy - g.size().y / 2.0), g, theme.warn);
            }
            let left = rr.left() + 28.0;
            let tc = if r.collected { if selected { theme.text_dim } else { theme.text_faint } } else if matches!(r.kind, Kind::SmallFiles | Kind::Hidden | Kind::Mount) { theme.text_dim } else { theme.text };
            let label = widgets::truncate(&clip, &r.label, &font(13.0), right - left);
            let g = clip.layout_no_wrap(label, font(13.0), Color32::PLACEHOLDER);
            let used = g.size().x;
            clip.galley(Pos2::new(left, cy - g.size().y / 2.0), g, tc);
            // where a result is
            if !r.place.is_empty() && right - left - used > 50.0 {
                let place = widgets::truncate(&clip, &r.place, &font(11.0), right - left - used - 8.0);
                clip.text(Pos2::new(left + used + 8.0, cy + 0.5), Align2::LEFT_CENTER, place, font(11.0), theme.text_faint);
            }
            if go_resp.as_ref().is_some_and(|g| g.clicked()) {
                action = Some((r.node, Act::Open));
            } else if resp.drag_started() && !matches!(r.kind, Kind::Hidden | Kind::Mount) {
                let at = resp.interact_pointer_pos().unwrap_or(rr.center());
                self.begin_drag(si, r.node, r.color, at);
            } else if resp.clicked() {
                action = Some((r.node, Act::Select));
            } else if resp.secondary_clicked() {
                action = Some((r.node, Act::Menu));
            }
        }
        if !notes.is_empty() {
            // without any row, below the button that clears the conditions
            let above = if items.is_empty() { 104.0 } else { items.len() as f32 * ROW_H };
            let mut y = list.top() + above - scroll + 8.0;
            for n in &notes {
                let g = clip.layout(n.clone(), font(11.5), theme.text_faint, list.width() - 24.0);
                clip.galley(Pos2::new(list.left() + 10.0, y), g, theme.text_faint);
                y += 34.0;
            }
        }
        if items.is_empty() {
            self.empty_list(ui, list, si, hidden, scanning, result.is_some());
        }

        // --- scrollbar
        if max_scroll > 0.0 {
            let track = Rect::from_min_max(Pos2::new(panel.right() - 7.0, list.top()), Pos2::new(panel.right() - 3.0, list.bottom()));
            let thumb_h = (track.height() * list.height() / content_h).max(28.0);
            let thumb = Rect::from_min_size(Pos2::new(track.left(), track.top() + (track.height() - thumb_h) * scroll / max_scroll), Vec2::new(4.0, thumb_h));
            self.mark("scrollbar", thumb);
            let resp = ui.interact(thumb.expand2(Vec2::new(4.0, 0.0)), find.with("bar"), Sense::drag());
            if resp.dragged() {
                scroll = (scroll + resp.drag_delta().y * max_scroll / (track.height() - thumb_h).max(1.0)).clamp(0.0, max_scroll);
            }
            let h = ui.ctx().animate_bool_with_time(find.with("bar-h"), resp.hovered() || resp.dragged(), 0.12);
            ui.painter().rect_filled(thumb, cr(2.0), with_alpha(theme.text_faint, 0.45 + 0.4 * h));
        }

        // --- free space, at the top of a disk
        if is_volume {
            let p = ui.painter();
            let fy = inner.bottom() - footer_h + 6.0;
            let free = self.sessions[si].free_space;
            let collected = self.sessions[si].collected_size();
            p.line_segment([Pos2::new(inner.left(), fy), Pos2::new(inner.right(), fy)], Stroke::new(1.0, with_alpha(theme.stroke, 0.7)));
            for (y, label, size, col) in [(14.0, tr("Free space"), free, theme.text_dim), (34.0, tr("Free + collected"), free + collected, theme.ok)] {
                p.text(Pos2::new(inner.left() + 4.0, fy + y), Align2::LEFT_CENTER, label, font(12.5), theme.text_dim);
                p.text(Pos2::new(inner.right() - 4.0, fy + y), Align2::RIGHT_CENTER, fmt_size(size), bold(12.5), col);
            }
        }

        let ex = &mut self.sessions[si].ex;
        // set_spec may have asked for the top of the list meanwhile
        if ex.scroll != 0.0 || scroll != 0.0 {
            ex.scroll = scroll;
        }
        ex.reveal = false;
        ex.page = (list.height() / ROW_H) as usize;
        self.sessions[si].list_hover = new_hover;
        match action {
            // the row is under the pointer: the list stays put, or the second
            // click of a double click would land on another one
            Some((n, Act::Select)) if !self.clicked_twice(ui.ctx(), n as u64) => self.sessions[si].ex.sel = Some(n),
            Some((n, Act::Select)) => self.open_node(si, n, true),
            Some((n, Act::Open)) => {
                self.select(si, Some(n));
                self.open_node(si, n, true);
            }
            Some((n, Act::Menu)) => {
                self.select(si, Some(n));
                self.ctx_menu = Some(CtxMenu { session: si, node: n, pos: pointer.unwrap_or(panel.center()), opened: Instant::now() });
            }
            None => {}
        }
    }

    /// L-04, F-07: never a blank panel.
    fn empty_list(&mut self, ui: &mut Ui, list: Rect, si: usize, hidden: bool, scanning: bool, searched: bool) {
        let theme = self.theme.clone();
        let p = ui.painter();
        let at = Pos2::new(list.center().x, list.top() + 40.0);
        if hidden {
            let text = tr("Space in use on the disk that is not in files the scan could read. It cannot be opened or deleted from here.");
            let g = p.layout(text.to_string(), font(12.0), theme.text_dim, list.width() - 24.0);
            p.galley(list.left_top() + Vec2::new(12.0, 10.0), g, theme.text_dim);
        } else if searched {
            p.text(at, Align2::CENTER_CENTER, tr("Nothing matches"), bold(13.0), theme.text_dim);
            let b = Rect::from_center_size(at + Vec2::new(0.0, 34.0), Vec2::new(140.0, 30.0));
            self.mark("clear-empty", b);
            if widgets::button(ui, b, Self::find_id(si).with("clear-empty"), tr("Clear conditions"), None, BtnStyle::Subtle, &theme).clicked() {
                self.clear_spec(si);
            }
        } else {
            p.text(at, Align2::CENTER_CENTER, if scanning { tr("Scanning…") } else { tr("Empty") }, font(13.0), theme.text_faint);
        }
    }

    // -----------------------------------------------------------------------
    // Around the chart

    /// Above the chart: what colours mean, what it does with the conditions,
    /// and which chart (I-03, F-04, V-01).
    pub fn tools_ui(&mut self, ui: &mut Ui, r: Rect, si: usize) {
        let theme = self.theme.clone();
        let id = Id::new("chart-tools");
        let cells = [Seg { label: tr("Position"), icon: None, tip: tr("Colour by position, as in the list") }, Seg { label: tr("Type"), icon: None, tip: tr("Colour by file type") }];
        let (rects, pick) = widgets::segmented(ui, r.left_top(), false, id.with("color"), &cells, self.settings.color_by_type as usize, &theme);
        self.mark("color:position", rects[0]);
        self.mark("color:type", rects[1]);
        if let Some(k) = pick {
            self.settings.color_by_type = k == 1;
            self.settings.save();
        }
        if self.sessions[si].ex.active() {
            let cells = [Seg { label: tr("Dim"), icon: None, tip: tr("Keep the chart, dim what does not match") }, Seg { label: tr("Only"), icon: None, tip: tr("Chart only what matches") }];
            let at = Pos2::new(rects[1].right() + 12.0, r.top());
            let (rects, pick) = widgets::segmented(ui, at, false, id.with("mode"), &cells, self.settings.match_only as usize, &theme);
            self.mark("mode:dim", rects[0]);
            self.mark("mode:only", rects[1]);
            if let Some(k) = pick {
                self.settings.match_only = k == 1;
                self.settings.save();
            }
        }
        let cmd = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        let tips = [format!("{} {cmd}1", tr("Sunburst")), format!("{} {cmd}2", tr("Treemap"))];
        let cells = [Seg { label: "", icon: Some(Icon::Rings), tip: &tips[0] }, Seg { label: "", icon: Some(Icon::Tiles), tip: &tips[1] }];
        let (rects, pick) = widgets::segmented(ui, r.right_top(), true, id.with("style"), &cells, (self.settings.chart_style == "treemap") as usize, &theme);
        self.mark("style:sunburst", rects[0]);
        self.mark("style:treemap", rects[1]);
        if let Some(k) = pick {
            self.set_chart(k == 1);
        }
    }

    /// Below the chart: what the folder is made of, which is also the legend
    /// and the choice of types (F-03, I-04).
    pub fn strip_ui(&mut self, ui: &mut Ui, r: Rect, si: usize) {
        let theme = self.theme.clone();
        let Some(f) = self.sessions[si].ex.found.clone() else { return };
        let cats = self.sessions[si].ex.spec.cats;
        let total: u64 = f.facets.iter().sum();
        let on = |k: usize| cats == 0 || cats & (1 << k) != 0;
        let color = |k: usize| if k == SMALL { lerp_color(theme.neutral, theme.bg_bottom, 0.25) } else { cat_color(&theme, CATS[k]) };
        let bar = Rect::from_min_size(r.min, Vec2::new(r.width(), 7.0));
        let p = ui.painter().clone();
        p.rect_filled(bar, cr(3.5), with_alpha(theme.surface, 0.8));
        let mut x = bar.left();
        for (k, b) in f.facets.iter().enumerate().filter(|(_, b)| **b > 0) {
            let w = bar.width() * (*b as f64 / total as f64) as f32;
            let seg = Rect::from_min_max(Pos2::new(x, bar.top()), Pos2::new((x + w - 1.0).max(x + 0.5), bar.bottom()));
            p.rect_filled(seg, cr(2.0), if on(k) { color(k) } else { lerp_color(color(k), theme.bg_bottom, 0.75) });
            x += w;
        }
        // labels: with sizes on two lines if they fit, else names only
        let label = |k: usize| if k == SMALL { tr("Small files, type unknown") } else { cat_label(CATS[k]) };
        let shown: Vec<usize> = (0..f.facets.len()).filter(|k| f.facets[*k] > 0 || (cats != 0 && *k != SMALL && on(*k))).collect();
        let text = |k: usize, sizes: bool| if sizes { format!("{}  {}", label(k), fmt_size(f.facets[k])) } else { label(k).to_string() };
        let widths = |sizes: bool| -> Vec<f32> { shown.iter().map(|k| p.layout_no_wrap(text(*k, sizes), font(11.5), theme.text).size().x + 26.0).collect() };
        let lines = |w: &[f32]| w.iter().fold((1, 0.0f32), |(n, x), w| if x + w > r.width() { (n + 1, *w) } else { (n, x + w) }).0;
        let mut sizes = true;
        let mut w = widths(true);
        if lines(&w) > 2 {
            sizes = false;
            w = widths(false);
        }
        let (mut x, mut y) = (r.left() - 6.0, bar.bottom() + 6.0);
        let mut toggled = None;
        for (i, &k) in shown.iter().enumerate() {
            if x + w[i] > r.right() + 6.0 {
                x = r.left() - 6.0;
                y += 23.0;
            }
            let chip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w[i], 21.0));
            let picked = cats != 0 && k != SMALL && on(k);
            let id = Id::new(("cat", si, k));
            let resp = ui.interact(chip, id, if k == SMALL { Sense::hover() } else { Sense::click() });
            let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered() && k != SMALL, 0.1);
            if self.marking() {
                self.mark(format!("cat:{k}"), chip);
            }
            p.rect_filled(chip, cr(6.0), with_alpha(theme.surface_hi, if picked { 1.0 } else { 0.7 * h }));
            if picked {
                p.rect_stroke(chip, cr(6.0), Stroke::new(1.0, with_alpha(color(k), 0.8)), egui::StrokeKind::Inside);
            }
            p.rect_filled(Rect::from_center_size(Pos2::new(chip.left() + 11.0, chip.center().y), Vec2::splat(8.0)), cr(2.0), if on(k) { color(k) } else { lerp_color(color(k), theme.bg_bottom, 0.6) });
            p.text(Pos2::new(chip.left() + 19.0, chip.center().y), Align2::LEFT_CENTER, text(k, sizes), font(11.5), if picked { theme.text } else { lerp_color(theme.text_dim, theme.text, h) });
            if resp.hovered() && k == SMALL {
                resp.on_hover_text(tr("The scan groups small files without their names: they cannot be sorted by type or searched."));
            } else if resp.clicked() {
                toggled = Some(CATS[k]);
            }
            x += w[i] + 2.0;
        }
        if let Some(c) = toggled {
            self.toggle_cat(si, c);
        }
    }

    pub fn toggle_cat(&mut self, si: usize, c: Cat) {
        let mut spec = self.sessions[si].ex.spec.clone();
        spec.cats ^= c.bit();
        self.sessions[si].set_spec(spec);
        self.sfx(Sfx::Blip);
    }

    /// I-01, I-02: what is selected (or the folder on screen), and what can be
    /// done with it.
    pub fn inspector_ui(&mut self, ui: &mut Ui, r: Rect, si: usize) {
        let theme = self.theme.clone();
        let (only, by_type) = (self.settings.match_only, self.settings.color_by_type);
        let s = &self.sessions[si];
        let t = s.tree.read().unwrap();
        let picked = s.ex.sel.filter(|n| t.is_alive(*n));
        let node = picked.unwrap_or(s.view.node);
        let n = t.get(node);
        let name = if node == t.root { s.title.clone() } else { node_label(&t, node) };
        let what = match n.kind {
            Kind::Dir => tr("Folder"),
            Kind::File => s.ex.types.as_ref().and_then(|x| x.of(node)).map_or(tr("File"), cat_label),
            Kind::SmallFiles => tr("Small files"),
            Kind::Link => tr("Link"),
            Kind::Mount => tr("Other volume"),
            Kind::Hidden => tr("Hidden space"),
        };
        let mut facts = vec![what.to_string(), fmt_size(n.size)];
        let of = |anc: u32| {
            let name = if anc == t.root { s.title.clone() } else { node_label(&t, anc) };
            trf("{percent} of {name}", &[("percent", &percent(n.size, t.get(anc).size)), ("name", &name)])
        };
        if node != s.view.node {
            facts.push(of(s.view.node));
        }
        if s.view.node != t.root && node != t.root {
            facts.push(of(t.root));
        }
        if n.kind == Kind::Dir && n.files > 0 {
            facts.push(trf("{count} files", &[("count", &fmt_count(n.files as u64))]));
        }
        let path = if n.kind == Kind::Hidden { String::new() } else { t.path(if n.kind == Kind::SmallFiles { n.parent } else { node }) };
        let color = if node == s.view.node { theme.text_faint } else { s.chart_key(&t, node, self.settings.chart_style == "treemap").filter(|k| *k == node as u64).and_then(|k| if self.settings.chart_style == "treemap" { s.treemap.color_of(k) } else { s.anim.anims.get(&k).map(|a| a.color) }).unwrap_or_else(|| s.lens(&t, only, by_type).color(&theme, node, 0.0, 1)) };
        let kind = n.kind;
        let is_in = s.collector.contains(&node);
        let covered = !is_in && s.is_collected(&t, node);
        let can_collect = picked.is_some() && !covered && node != t.root && !matches!(kind, Kind::Hidden | Kind::Mount);
        drop(t);
        let on_disk = self.on_disk(si, node);

        let p = ui.painter().clone();
        widgets::shadow(&p, r, 12.0, 0.6, &theme);
        p.rect_filled(r, cr(12.0), with_alpha(theme.surface, if theme.dark { 0.72 } else { 0.9 }));
        p.rect_stroke(r, cr(12.0), Stroke::new(1.0, with_alpha(theme.stroke, 0.6)), egui::StrokeKind::Inside);

        // actions, from the right
        let cy = r.center().y;
        let (cmd, shift) = if cfg!(target_os = "macos") { ("⌘", "⇧") } else { ("Ctrl+", "Shift+") };
        // the facts come first; words on the buttons when there is room left
        let wide = r.width() > 900.0;
        let id = Id::new("inspector");
        let mut x = r.right() - 12.0;
        let collect_w = 98.0;
        let b = Rect::from_min_size(Pos2::new(x - collect_w, cy - 16.0), Vec2::new(collect_w, 32.0));
        self.mark("collect", b);
        let label = if is_in { tr("Put back") } else { tr("Collect") };
        let style = if is_in { BtnStyle::Subtle } else { BtnStyle::Primary };
        if widgets::button_ex(ui, b, id.with("collect"), label, Some(Icon::Acorn), style, &theme, can_collect).on_hover_text(format!("{} {cmd}⌫", tr("Collect for deletion"))).clicked() {
            self.toggle_collect(si, node);
        }
        x = b.left() - 8.0;
        let finder = if cfg!(target_os = "macos") { tr("Reveal in Finder") } else { tr("Show in file manager") };
        let acts = [
            ("copy", tr("Copy path"), Icon::Copies, format!("{cmd}C"), kind != Kind::Hidden),
            ("reveal", finder, Icon::Folder, format!("{shift}{cmd}R"), on_disk),
            ("open", tr("Open"), Icon::LinkOut, format!("{cmd}O"), on_disk),
        ];
        for (key, label, icon, keys, enabled) in acts {
            let tip = format!("{label} {keys}");
            let resp = if wide {
                let w = (p.layout_no_wrap(label.into(), bold(13.0), theme.text).size().x + 48.0).min(150.0);
                let b = Rect::from_min_size(Pos2::new(x - w, cy - 16.0), Vec2::new(w, 32.0));
                x = b.left() - 6.0;
                self.mark(key, b);
                widgets::button_ex(ui, b, id.with(key), label, Some(icon), BtnStyle::Subtle, &theme, enabled)
            } else {
                let b = Rect::from_center_size(Pos2::new(x - 14.0, cy), Vec2::splat(28.0));
                x = b.left() - 4.0;
                self.mark(key, b);
                widgets::icon_button(ui, b, id.with(key), icon, &theme, enabled)
            };
            if resp.on_hover_text(tip).clicked() {
                match key {
                    "copy" => self.copy_path(ui.ctx(), si, node),
                    _ => self.open_item(si, node, key == "reveal"),
                }
            }
        }

        // name and facts, then the path
        let left = r.left() + 16.0;
        let room = x - 8.0 - left;
        if kind == Kind::File {
            p.rect_filled(Rect::from_center_size(Pos2::new(left + 4.0, r.top() + 19.0), Vec2::splat(9.0)), cr(2.5), color);
        } else {
            p.circle_filled(Pos2::new(left + 4.0, r.top() + 19.0), 5.0, color);
        }
        let facts = facts.join(" · ");
        let fw = p.layout_no_wrap(facts.clone(), font(12.0), theme.text_dim).size().x;
        // the name keeps at least a good part of the line
        let name = widgets::truncate(&p, &name, &bold(13.5), (room - 16.0 - fw - 10.0).max((room - 16.0) * 0.45));
        let ng = p.layout_no_wrap(name, bold(13.5), theme.text);
        let nx = left + 16.0;
        let fx = nx + ng.size().x + 10.0;
        p.galley(Pos2::new(nx, r.top() + 19.0 - ng.size().y / 2.0), ng, theme.text);
        let facts = widgets::truncate(&p, &facts, &font(12.0), left + room - fx);
        p.text(Pos2::new(fx, r.top() + 19.5), Align2::LEFT_CENTER, facts, font(12.0), theme.text_dim);
        let path = truncate_middle(&p, &path, &font(11.5), room);
        p.text(Pos2::new(left, r.top() + 40.0), Align2::LEFT_CENTER, path, font(11.5), theme.text_faint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::synthetic;
    use std::path::PathBuf;

    fn session() -> Session {
        Session::with(Target::Folder(PathBuf::from("/Synthetic")), synthetic::start(5_000))
    }

    /// The largest folder inside `n`.
    fn sub(s: &Session, n: u32) -> u32 {
        let t = s.tree.read().unwrap();
        t.sorted_children(n).into_iter().find(|c| t.get(*c).kind == Kind::Dir && t.get(*c).first_child != NONE).unwrap()
    }

    #[test]
    fn percentages() {
        assert_eq!([percent(0, 10), percent(1, 100_000), percent(41, 1000), percent(996, 10_000), percent(32, 100), percent(5, 0)], ["0%", "<0.1%", "4.1%", "10%", "32%", "0%"]);
    }

    #[test]
    fn going_up_selects_where_one_came_from() {
        let mut s = session();
        let a = sub(&s, 0);
        let b = sub(&s, a);
        let c = sub(&s, b);
        for n in [a, b, c] {
            s.navigate(View::node(n));
            assert_eq!(s.ex.sel, None);
        }
        assert!(s.go_up());
        assert_eq!((s.view.node, s.ex.sel), (b, Some(c)));
        // several levels at once, by the breadcrumb
        s.navigate(View::node(0));
        assert_eq!(s.ex.sel, Some(a));
        assert!(!s.go_up());
    }

    #[test]
    fn history_brings_back_selection_and_conditions() {
        let mut s = session();
        let a = sub(&s, 0);
        s.ex.sel = Some(a);
        s.set_spec(Spec { text: "cache".into(), ..Default::default() });
        s.navigate(View::node(a));
        s.set_spec(Spec::default());
        assert!(s.go_back());
        assert_eq!((s.view.node, s.ex.sel, s.ex.spec.text.as_str()), (0, Some(a), "cache"));
        assert!(s.go_forward());
        assert_eq!((s.view.node, s.ex.active()), (a, false));
        assert!(!s.go_forward());
    }

    #[test]
    fn a_selection_that_is_gone_moves_up() {
        let mut s = session();
        let a = sub(&s, 0);
        let b = sub(&s, a);
        s.ex.sel = Some(b);
        s.tree.write().unwrap().remove(b);
        s.mend_selection();
        assert_eq!(s.ex.sel, Some(a));
        s.tree.write().unwrap().remove(a);
        s.mend_selection();
        assert_eq!(s.ex.sel, None);
    }

    #[test]
    fn rows_sort_both_ways() {
        let mut s = session();
        let check = |s: &Session| {
            let t = s.tree.read().unwrap();
            let v = s.items(&s.lens(&t, false, false));
            (v.iter().map(|n| t.get(*n).size).collect::<Vec<_>>(), v.iter().map(|n| node_label(&t, *n).to_lowercase()).collect::<Vec<_>>())
        };
        assert!(check(&s).0.is_sorted_by(|a, b| a >= b));
        s.ex.flip = true;
        assert!(check(&s).0.is_sorted());
        (s.ex.sort, s.ex.flip) = (Sort::Name, false);
        assert!(check(&s).1.is_sorted());
    }

    #[test]
    fn the_whole_folder_is_sorted_once_while_conditions_change() {
        let mut s = session();
        let whole = |s: &Session| {
            let t = s.tree.read().unwrap();
            s.kids(&s.lens(&t, true, false))
        };
        let first = whole(&s);
        for min in [1, 10_000_000, 100_000_000] {
            let spec = Spec { min, ..Default::default() };
            let t = s.tree.read().unwrap();
            let types = Arc::new(analysis::classify(&t));
            let found = Arc::new(analysis::find(&t, &types, 0, &spec));
            drop(t);
            (s.ex.spec, s.ex.types, s.ex.found) = (spec, Some(types), Some(found));
            s.ex.found_round += 1;
            let part = whole(&s);
            assert_eq!(part.1, s.ex.found.as_ref().unwrap().total);
            assert!(part.0.len() <= first.0.len());
        }
        s.ex.spec = Spec::default();
        assert!(Rc::ptr_eq(&first, &whole(&s)));
        // but not once the tree has changed
        let gone = first.0[0];
        s.tree.write().unwrap().remove(gone);
        assert!(!whole(&s).0.contains(&gone));
    }
}
