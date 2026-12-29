//! The chart screen: breadcrumb, sunburst, side list and the collector.

use super::app::{App, CtxMenu, DeleteItem, Modal, Screen, Target};
use super::fx::Drag;
use super::shader;
use super::perf::span;
use super::sunburst::{self, Geometry, SegKind, SegStyle, View};
use super::theme::{lerp_color, lighten, with_alpha, Theme};
use super::widgets::{self, bold, cr, display, font, BtnStyle, Icon};
use crate::i18n::{tr, tr_status, trf};
use crate::safety::{Os, Rules};
use crate::scan::local::expand_small;
use crate::sound::Sfx;
use crate::tree::{fmt_count, fmt_size, Kind, Tree, F_EXPANDABLE, HIDDEN_RESERVED, HIDDEN_REST, HIDDEN_VOLUME_SUFFIX, NONE};
use eframe::egui::{self, Align2, Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use std::f32::consts::TAU;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

/// Room an item of the context menu takes besides its label: the margins,
/// the icon and the space around it.
const CTX_LABEL_SPACE: f32 = 6.0 + 34.0 + 14.0 + 6.0;

/// Width of the context menu for labels up to `widest` points, in a window
/// `window` points wide: at least 230, at most 420 or the window less margins.
fn ctx_menu_width(widest: f32, window: f32) -> f32 {
    let max = 420.0f32.min(window - 16.0).max(160.0);
    (widest.ceil() + CTX_LABEL_SPACE).clamp(230.0f32.min(max), max)
}

/// `text` cut in the middle to fit `max_w`: its start, "…", its end. The
/// end gets the larger share, as it holds the file's name.
pub fn truncate_middle(painter: &egui::Painter, text: &str, font: &egui::FontId, max_w: f32) -> String {
    let width = |s: &str| painter.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| {
        let head = keep * 2 / 5;
        let tail = keep - head;
        let mut s: String = chars[..head].iter().collect();
        s.push('…');
        s.extend(&chars[chars.len() - tail..]);
        s
    };
    // the most characters that still fit
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if width(&cut(mid)) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// Pause before the full-path tooltip shows.
const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(600);

pub fn node_label(t: &Tree, id: u32) -> String {
    let n = t.get(id);
    match n.kind {
        Kind::SmallFiles => trf("{count} smaller files", &[("count", &fmt_count(n.files as u64))]),
        Kind::Mount => trf("{name} (other volume)", &[("name", &n.name)]),
        // the item itself, or one of its parts (see `Tree::add_hidden`)
        Kind::Hidden => match &*n.name {
            HIDDEN_RESERVED => tr("Reserved by the file system").to_string(),
            HIDDEN_REST => tr("Unreadable folders and file system data").to_string(),
            name => match name.strip_suffix(HIDDEN_VOLUME_SUFFIX) {
                Some(volume) => trf("{name} (system volume)", &[("name", &volume)]),
                None => tr("Hidden space").to_string(),
            },
        },
        _ => n.name.to_string(),
    }
}

pub fn view_label(t: &Tree, v: View) -> String {
    if v.skip > 0 {
        let n = t.child_count(v.node).saturating_sub(v.skip);
        trf("{count} smaller items", &[("count", &fmt_count(n as u64))])
    } else {
        node_label(t, v.node)
    }
}

impl App {
    pub fn session_ui(&mut self, ui: &mut Ui, screen: Rect, si: usize) {
        let theme = self.theme.clone();
        // keep the view alive if things were deleted underneath
        {
            let s = &mut self.sessions[si];
            let t = s.tree.read().unwrap();
            let mut v = s.view.node;
            while v != NONE && !t.is_alive(v) {
                v = t.get(v).parent;
            }
            let fix = v != s.view.node;
            drop(t);
            if fix {
                s.set_view(View::node(if v == NONE { 0 } else { v }), None);
            }
        }
        {
            let _t = span("begin");
            self.explore_begin(ui.ctx(), si);
        }

        // --- top bar
        // The bar is centred on the traffic lights (macOS) so everything sits on one line.
        let bar_h = self.chrome.0 * 2.0;
        let bar = Rect::from_min_size(screen.min, Vec2::new(screen.width(), bar_h));
        self.window_drag_area(ui, Rect::from_min_size(screen.min, Vec2::new(screen.width(), bar_h + 4.0)));
        self.top_bar(ui, bar, si);

        // list on the left, chart on the right, what is selected and what is
        // collected in a dock below both
        let body = Rect::from_min_max(Pos2::new(screen.left() + 14.0, bar.bottom() + 6.0), screen.max - Vec2::splat(12.0));
        let dock = Rect::from_min_max(Pos2::new(body.left(), body.bottom() - 58.0), body.max);
        let panel_w = (body.width() * 0.36).clamp(320.0, 460.0);
        let sponsor = self.sponsor();
        let banner = Rect::from_min_size(Pos2::new(body.left(), dock.top() - 10.0 - 52.0), Vec2::new(panel_w, 52.0));
        // without a sponsor the list takes the banner's place
        let panel_bottom = if sponsor.is_some() { banner.top() - 10.0 } else { dock.top() - 10.0 };
        let panel = Rect::from_min_max(body.min, Pos2::new(body.left() + panel_w, panel_bottom));
        let area = Rect::from_min_max(Pos2::new(panel.right() + 16.0, body.top()), Pos2::new(body.right(), dock.top() - 10.0));
        let strip = Rect::from_min_max(Pos2::new(area.left() + 2.0, area.bottom() - 62.0), area.max);
        let chart = Rect::from_min_max(Pos2::new(area.left(), area.top() + 26.0), Pos2::new(area.right(), strip.top() - 8.0));
        let bin_w = (body.width() * 0.34).clamp(330.0, 420.0);
        let collector = Rect::from_min_max(Pos2::new(dock.right() - bin_w, dock.top()), dock.max);
        let inspector = Rect::from_min_max(dock.min, Pos2::new(collector.left() - 10.0, dock.bottom()));

        {
            let _t = span("chart");
            if self.settings.chart_style == "treemap" {
                self.treemap_ui(ui, chart, si);
            } else {
                self.chart_ui(ui, chart, si);
            }
        }
        self.tools_ui(ui, area, si);
        {
            let _t = span("strip");
            self.strip_ui(ui, strip, si);
        }
        {
            let _t = span("list");
            self.list_ui(ui, panel, si);
        }
        if let Some(choice) = sponsor {
            self.sponsor_banner(ui, banner, "panel", choice);
        }
        {
            let _t = span("dock");
            self.inspector_ui(ui, inspector, si);
            self.collector_ui(ui, collector, si);
        }

        // Linux: follow the view with inotify watches
        let s = &mut self.sessions[si];
        if s.watch.is_some() && s.watch_focus != Some(s.view) {
            s.watch_focus = Some(s.view);
            let dirs: Vec<std::path::PathBuf> = {
                let t = s.tree.read().unwrap();
                let mut v = vec![t.path_buf(s.view.node)];
                v.extend(t.children(s.view.node).filter(|c| t.get(*c).kind == Kind::Dir).map(|c| t.path_buf(c)));
                v
            };
            if let Some(w) = s.watch.as_mut() {
                w.focus(dirs);
            }
        }
        let _ = theme;
    }

    fn top_bar(&mut self, ui: &mut Ui, bar: Rect, si: usize) {
        let theme = self.theme.clone();
        let mut x = bar.left() + if cfg!(target_os = "macos") { self.chrome.1 + 18.0 } else { 14.0 };
        let cy = bar.center().y;
        let nav = 24.0;
        let can_fwd = !self.sessions[si].fwd.is_empty();
        if widgets::icon_button(ui, Rect::from_center_size(Pos2::new(x + nav / 2.0, cy), Vec2::splat(nav)), Id::new("nav-back"), Icon::Back, &theme, true).clicked() {
            if !self.sessions[si].go_back() {
                self.screen = Screen::Home;
            }
            self.sfx(Sfx::BlipDown);
        }
        x += nav + 2.0;
        if widgets::icon_button(ui, Rect::from_center_size(Pos2::new(x + nav / 2.0, cy), Vec2::splat(nav)), Id::new("nav-fwd"), Icon::Forward, &theme, can_fwd).clicked() {
            self.sessions[si].go_forward();
            self.sfx(Sfx::Blip);
        }
        x += nav + 12.0;

        // breadcrumb: ghost links
        let crumbs: Vec<(String, Option<View>)> = {
            let s = &self.sessions[si];
            let t = s.tree.read().unwrap();
            let mut v: Vec<(String, Option<View>)> = vec![(tr("Disks").into(), None)];
            for id in t.ancestry(s.view.node) {
                let name = if id == t.root { s.title.clone() } else { node_label(&t, id) };
                v.push((name, Some(View::node(id))));
            }
            if s.view.skip > 0 {
                v.push((view_label(&t, s.view), Some(s.view)));
            }
            v
        };
        let f_link = font(13.0);
        let f_last = bold(13.0);
        let right_limit = bar.right() - 90.0;
        let mut shown = crumbs.clone();
        let widths = |v: &Vec<(String, Option<View>)>, p: &egui::Painter| -> f32 {
            v.iter().map(|(n, _)| p.layout_no_wrap(n.clone(), bold(13.0), Color32::WHITE).size().x.min(200.0) + 30.0).sum()
        };
        while shown.len() > 3 && x + widths(&shown, ui.painter()) > right_limit {
            if shown[1].0 == "\u{2026}" {
                shown.remove(2);
            } else {
                shown[1] = ("\u{2026}".into(), shown[1].1);
            }
        }
        let n = shown.len();
        for (k, (name, target)) in shown.into_iter().enumerate() {
            let last = k + 1 == n;
            let fnt = if last { f_last.clone() } else { f_link.clone() };
            let label = widgets::truncate(ui.painter(), &name, &fnt, 200.0);
            let tw = ui.painter().layout_no_wrap(label.clone(), fnt.clone(), Color32::WHITE).size().x;
            let r = Rect::from_min_size(Pos2::new(x, cy - 11.0), Vec2::new(tw + 12.0, 22.0));
            let id = Id::new(("crumb", k));
            let resp = ui.interact(r, id, if last { Sense::hover() } else { Sense::click() });
            let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered() && !last, 0.1);
            let p = ui.painter();
            if h > 0.0 {
                p.rect_filled(r, cr(5.0), with_alpha(theme.surface_hi, 0.7 * h));
            }
            let col = if last { theme.text } else { lerp_color(theme.text_dim, theme.text, h) };
            p.text(Pos2::new(r.left() + 6.0, cy), Align2::LEFT_CENTER, &label, fnt, col);
            if resp.hovered() && !last {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                match target {
                    None => self.screen = Screen::Home,
                    Some(v) => self.sessions[si].navigate(v),
                }
                self.sfx(Sfx::BlipDown);
            }
            x += r.width();
            if !last {
                ui.painter().text(Pos2::new(x + 4.0, cy), Align2::CENTER_CENTER, "/", font(13.0), theme.text_faint);
                x += 8.0;
            }
        }

        // right side
        let gear = Rect::from_center_size(Pos2::new(bar.right() - 24.0, cy), Vec2::splat(nav));
        self.mark("settings", gear);
        if widgets::icon_button(ui, gear, Id::new("settings2"), Icon::Gear, &theme, true).clicked() {
            self.open_modal(Modal::Settings);
        }
        let scanning = self.sessions[si].live_progress().is_some();
        let rs = Rect::from_center_size(Pos2::new(gear.left() - 18.0, cy), Vec2::splat(nav));
        // an update is downloaded and waiting: offer the restart here too
        if matches!(self.updater.state(), crate::update::State::Ready(_)) {
            self.update_pill(ui, bar, rs.left() - 10.0);
        }
        if widgets::icon_button(ui, rs, Id::new("rescan"), if scanning { Icon::Close } else { Icon::Refresh }, &theme, true).clicked() {
            if let Some(p) = self.sessions[si].live_progress() {
                p.cancel.store(true, Ordering::Relaxed);
            } else {
                let t = self.sessions[si].target.clone();
                self.start_session(t);
            }
        }
    }

    fn chart_ui(&mut self, ui: &mut Ui, chart: Rect, si: usize) {
        let theme = self.theme.clone();
        let rings = self.settings.rings.clamp(3, 9);
        let radius = (chart.width().min(chart.height()) / 2.0 - 18.0).max(60.0);
        let geo = Geometry::new(chart.center(), radius, rings);
        self.sessions[si].geo = Some(geo);
        self.mark("center", Rect::from_center_size(geo.center, Vec2::splat(8.0)));
        let dragging_node = self.drag.as_ref().filter(|d| d.session == si).map(|d| d.node);
        let modal_open = self.modal.is_some() || self.ctx_menu.is_some();

        // --- free space slice (root of a whole-disk scan)
        {
            let s = &mut self.sessions[si];
            if let Target::Volume(v) = &s.target {
                if s.free_at.elapsed().as_secs_f32() > 2.0 || s.free_seen != crate::disks::changes() {
                    s.free_space = if crate::scan::demo::enabled() { v.available } else { crate::scan::platform::volume_space(std::path::Path::new(&v.mount)).map(|x| x.1).unwrap_or(v.available) };
                    s.free_at = Instant::now();
                    s.free_seen = crate::disks::changes();
                }
            }
        }
        // --- layout (throttled while scanning)
        {
            let s = &mut self.sessions[si];
            let t = s.tree.read().unwrap();
            let free = if s.view == View::node(t.root) && matches!(s.target, Target::Volume(_)) { s.free_space } else { 0 };
            // include free space (MB resolution) so the slice follows deletions
            let (only, by_type) = (self.settings.match_only, self.settings.color_by_type);
            let sig = (t.version ^ (free >> 20).rotate_left(40), s.view, rings, radius as i32, theme.name.to_string(), s.lens_sig(only, by_type));
            let view_changed = sig.1 != s.layout_sig.1 || sig.2 != s.layout_sig.2 || sig.4 != s.layout_sig.4 || sig.5 != s.layout_sig.5;
            let interval = if s.is_scanning() { 160 } else { 30 };
            if sig != s.layout_sig && (view_changed || s.last_layout.elapsed().as_millis() > interval) {
                let _t = span("layout");
                let segs = sunburst::layout(s.lens(&t, only, by_type), s.view, &geo, rings, &theme, free);
                drop(t);
                let intro = s.intro && !s.is_scanning();
                s.anim.set_target(&segs, intro || s.intro);
                s.intro = false;
                s.layout_sig = sig;
                s.last_layout = Instant::now();
            } else if sig != s.layout_sig {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(interval as u64));
            }
        }

        // --- interaction
        let resp = ui.interact(chart, Id::new(("chart", si)), Sense::click_and_drag());
        let pointer = ui.ctx().input(|i| i.pointer.latest_pos());
        let hit = if !modal_open && self.drag.is_none() {
            pointer.filter(|p| chart.contains(*p)).and_then(|p| self.sessions[si].anim.hit(&geo, p).cloned())
        } else {
            None
        };
        {
            let s = &mut self.sessions[si];
            // S-04: the row under the pointer lights up the chart, and the
            // other way round; neither changes what is shown or selected
            let from_list = s.list_hover.and_then(|n| {
                let t = s.tree.read().unwrap();
                Some(n).filter(|n| t.is_alive(*n)).and_then(|n| s.chart_key(&t, n, false))
            });
            s.hovered_key = hit.as_ref().map(|a| a.key).or(from_list);
            s.ex.chart_hover = hit.as_ref().filter(|a| a.d > 0.5 && a.kind != SegKind::Free).map(|a| a.node);
        }
        if hit.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let tip = hit.as_ref().filter(|a| a.d > 0.5).map(|a| (a.key, a.node, a.kind));
        self.path_tip(ui.ctx(), si, tip, pointer, &theme);
        if resp.clicked() {
            if let (Some(a), Some(p)) = (&hit, pointer) {
                if self.still_entering(ui.ctx(), p) {
                    // the rest of a double click: the folder is entered already
                } else if a.d < 0.5 {
                    if self.sessions[si].go_up() {
                        self.sfx(Sfx::BlipDown);
                    }
                } else {
                    self.sunburst_click(ui.ctx(), si, a, p);
                }
            }
        }
        if resp.secondary_clicked() {
            if let (Some(a), Some(p)) = (&hit, pointer) {
                if matches!(a.kind, SegKind::Node(_)) {
                    if a.d > 0.5 {
                        self.chart_pick(si, a.node, a.kind);
                    }
                    self.ctx_menu = Some(CtxMenu { session: si, node: a.node, pos: p, opened: Instant::now() });
                }
            }
        }
        if resp.drag_started() && self.drag.is_none() {
            let origin = ui.ctx().input(|i| i.pointer.press_origin());
            if let Some(o) = origin {
                let a = self.sessions[si].anim.hit(&geo, o).cloned();
                if let Some(a) = a {
                    if let SegKind::Node(k) = a.kind {
                        let is_root = self.sessions[si].tree.read().unwrap().root == a.node;
                        if !matches!(k, Kind::Hidden | Kind::Mount) && !is_root {
                            self.begin_drag(si, a.node, a.color, o);
                        }
                    }
                }
            }
        }

        // --- animate
        let animate = span("animate");
        let dt = self.dt;
        {
            let s = &mut self.sessions[si];
            let hk = s.hovered_key;
            s.anim.step(dt, hk);
        }
        drop(animate);

        // --- background decoration
        {
            let p = ui.painter();
            widgets::glow(p, geo.center, radius * 1.2, with_alpha(theme.accent, if theme.dark { 0.05 } else { 0.03 }));
            p.circle_filled(geo.center, radius + 6.0, with_alpha(theme.bg_bottom, 0.25));
        }

        // --- geometry
        let build = span("geometry");
        let s = &mut self.sessions[si];
        let t = s.tree.read().unwrap();
        let root = t.root;
        let collector = s.collector.clone();
        let draw = s.anim.draw_list();
        // the buffers of the last frame, if it is painted and gone
        let (mut verts, mut idx) = s.last_frame.take().and_then(|f| Arc::try_unwrap(f).ok()).map_or_else(Default::default, |f| (f.vertices, f.indices));
        let scanning = s.is_scanning();
        let junk = if self.settings.cleanup_stripes { s.junk.found.clone() } else { None };
        sunburst::build_vertices(
            &draw,
            &geo,
            theme.bg_bottom,
            |a| {
                let mut flags = 0.0;
                if let SegKind::Node(k) = a.kind {
                    if a.node != root && t.is_alive(a.node) && collector.iter().any(|c| *c == a.node || t.is_ancestor(*c, a.node)) {
                        flags += sunburst::FLAG_COLLECTED;
                    }
                    if Some(a.node) == dragging_node {
                        flags += sunburst::FLAG_DRAGGED;
                    }
                    if matches!(k, Kind::SmallFiles | Kind::Hidden) {
                        flags += sunburst::FLAG_AGGREGATE;
                    } else if junk.as_ref().is_some_and(|m| m.hit(&t, a.node).is_some()) {
                        flags += sunburst::FLAG_JUNK;
                    }
                } else {
                    flags += sunburst::FLAG_AGGREGATE;
                }
                if scanning {
                    flags += sunburst::FLAG_SCANNING;
                }
                SegStyle { flags, lift: 0.0 }
            },
            &mut verts,
            &mut idx,
        );
        let hovered_anim = s.hovered_key.and_then(|k| s.anim.anims.get(&k)).filter(|a| a.d > 0.5).cloned();
        let center_anim_color = s.anim.anims.get(&s.view.key()).map(|a| a.color);
        let view = s.view;
        let center_label = view_label(&t, view);
        let center_size = s.shown_size(&s.lens(&t, self.settings.match_only, false));
        let hovered_label = hovered_anim.as_ref().map(|a| match a.kind {
            SegKind::Group { count, .. } => (trf("{count} smaller items", &[("count", &fmt_count(count as u64))]), a.size),
            SegKind::Free => (tr("Free space").to_string(), a.size),
            _ => (if t.is_alive(a.node) { node_label(&t, a.node) } else { String::new() }, a.size),
        });
        drop(t);

        let screen = ui.ctx().content_rect();
        let frame = {
            let frame = shader::Frame {
                vertices: verts,
                indices: idx,
                screen: [screen.width(), screen.height()],
                center: [geo.center.x, geo.center.y],
                time: self.time as f32,
                fx: self.settings.shader_fx,
            };
            Arc::new(frame)
        };
        if let Some(gl) = &self.gl {
            ui.painter().with_clip_rect(chart.expand(30.0)).add(shader::callback(gl.clone(), frame.clone(), screen));
        } else {
            cpu_mesh(ui.painter(), &frame.vertices, &frame.indices);
        }
        let s = &mut self.sessions[si];
        s.last_frame = Some(frame);
        drop(build);

        // --- the selection
        let shown = {
            let t = s.tree.read().unwrap();
            s.ex.sel.filter(|n| t.is_alive(*n)).and_then(|n| s.chart_key(&t, n, false))
        };
        if let Some(a) = shown.and_then(|k| s.anim.anims.get(&k)) {
            outline(ui.painter(), &geo, a, if theme.dark { Color32::WHITE } else { theme.text });
        }

        // --- center label
        let p = ui.painter();
        let r0 = geo.r0;
        let _ = center_anim_color;
        let (title, size) = hovered_label.unwrap_or((center_label, center_size));
        let size_txt = fmt_size(size);
        let fs = (r0 * 0.42).clamp(14.0, 34.0);
        let g = p.layout_no_wrap(size_txt.clone(), display(fs), theme.text);
        let fs = if g.size().x > r0 * 1.7 { fs * r0 * 1.7 / g.size().x } else { fs };
        p.text(geo.center - Vec2::new(0.0, fs * 0.22), Align2::CENTER_CENTER, size_txt, display(fs), theme.text);
        let name = widgets::truncate(p, &title, &font(12.0), r0 * 1.6);
        p.text(geo.center + Vec2::new(0.0, fs * 0.55), Align2::CENTER_CENTER, name, font(12.0), theme.text_dim);

        // --- scan status
        let s = &self.sessions[si];
        if let Some(err) = s.progress.error.lock().unwrap().clone() {
            if err != "cancelled" && center_size == 0 {
                let r = Rect::from_center_size(geo.center + Vec2::new(0.0, r0 + 50.0), Vec2::new(chart.width().min(460.0), 60.0));
                p.rect_filled(r, cr(14.0), with_alpha(theme.danger, 0.18));
                let msg = widgets::truncate(p, &err, &font(12.5), r.width() - 30.0);
                p.text(r.center() - Vec2::new(0.0, 9.0), Align2::CENTER_CENTER, tr("Scan failed"), bold(13.0), theme.danger);
                p.text(r.center() + Vec2::new(0.0, 10.0), Align2::CENTER_CENTER, msg, font(12.5), theme.text);
            }
        } else if s.is_scanning() {
            let pr = &s.progress;
            let frac = pr.fraction();
            // spinning arc around the center disc
            let a0 = (self.time * 2.2) as f32;
            let pts: Vec<Pos2> = (0..=32).map(|i| geo.point(r0 - 5.0, a0 + i as f32 / 32.0 * 1.4)).collect();
            p.add(Shape::line(pts, Stroke::new(2.5, theme.accent2)));
            if let Some(f) = frac {
                widgets::ring(p, geo.center, r0 + 1.0, 2.0, f, theme.accent, Color32::TRANSPARENT);
            }
            self.scan_pill(p, chart, pr);
        } else if let Some(pr) = s.live_progress() {
            self.scan_pill(p, chart, pr);
        }
    }

    /// Floating "Scanning · 42% · 1.2M files · 300 GB" badge at the top of the chart.
    pub fn scan_pill(&self, p: &egui::Painter, chart: Rect, pr: &crate::scan::Progress) {
        let theme = &self.theme;
        if pr.is_done() {
            return;
        }
        let frac = pr.fraction();
        let status = pr.status.lock().unwrap().clone();
        let files = pr.files.load(Ordering::Relaxed);
        let bytes = pr.bytes.load(Ordering::Relaxed);
        let txt = match frac {
            Some(f) => trf("{status} · {percent}% · {files} files · {size}", &[("status", &tr_status(&status)), ("percent", &format!("{:.0}", f * 100.0)), ("files", &crate::tree::fmt_count_compact(files)), ("size", &fmt_size(bytes))]),
            None => trf("{status} · {files} files · {size}", &[("status", &tr_status(&status)), ("files", &crate::tree::fmt_count_compact(files)), ("size", &fmt_size(bytes))]),
        };
        let g = p.layout_no_wrap(txt.clone(), bold(12.0), theme.text);
        let pill = Rect::from_center_size(Pos2::new(chart.center().x, chart.top() + 18.0), Vec2::new(g.size().x + 40.0, 30.0));
        widgets::shadow(p, pill, 8.0, 0.6, theme);
        p.rect_filled(pill, cr(8.0), with_alpha(theme.surface_hi, 0.95));
        p.circle_filled(Pos2::new(pill.left() + 16.0, pill.center().y), 3.5, with_alpha(theme.accent2, 0.6 + 0.4 * (self.time as f32 * 4.0).sin().abs()));
        p.galley(Pos2::new(pill.left() + 26.0, pill.center().y - g.size().y / 2.0), g, theme.text);
        // Only surface a path when a folder is blocking us (network mount, huge dir…).
        if let Some((cur, secs)) = pr.stuck(10.0) {
            let c = widgets::truncate(p, &trf("Still reading {path} ({seconds}s)", &[("path", &cur), ("seconds", &format!("{secs:.0}"))]), &font(11.0), chart.width() - 60.0);
            p.text(Pos2::new(chart.center().x, pill.bottom() + 12.0), Align2::CENTER_CENTER, c, font(11.0), theme.warn);
        }
    }

    /// The full path of the chart item under the pointer, in a tooltip once
    /// the pointer has rested on it for [`TIP_DELAY`]. `item` is the hovered
    /// item's key, node and kind; groups, free and hidden space have none.
    pub fn path_tip(&mut self, ctx: &egui::Context, si: usize, item: Option<(u64, u32, SegKind)>, pointer: Option<Pos2>, theme: &Theme) {
        let item = item.filter(|(_, _, k)| matches!(k, SegKind::Node(Kind::Dir | Kind::File | Kind::Mount | Kind::Link)));
        let (Some((key, node, _)), Some(pos)) = (item, pointer) else {
            self.path_tip = None;
            return;
        };
        if self.ctx_menu.is_some() || ctx.input(|i| i.pointer.any_down()) {
            self.path_tip = None;
            return;
        }
        let now = Instant::now();
        // a new item, or moving before the tooltip shows, starts the wait over
        let restart = match self.path_tip {
            Some((k, at, since)) => k != key || (now.duration_since(since) < TIP_DELAY && at.distance(pos) > 4.0),
            None => true,
        };
        if restart {
            self.path_tip = Some((key, pos, now));
        }
        let since = self.path_tip.map_or(now, |t| t.2);
        let waited = now.duration_since(since);
        if waited < TIP_DELAY {
            ctx.request_repaint_after(TIP_DELAY - waited);
            return;
        }
        let (path, junk) = {
            let s = &self.sessions[si];
            let t = s.tree.read().unwrap();
            if !t.is_alive(node) {
                return;
            }
            (t.path(node), s.junk.hit(&t, node).map(|h| super::cleanup::tip_line(&h)))
        };
        let screen = ctx.content_rect();
        let f = font(12.0);
        let max_w = (screen.width() - 40.0).clamp(120.0, 560.0);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("path-tip")));
        let text = truncate_middle(&painter, &path, &f, max_w);
        let galley = painter.layout_no_wrap(text, f, theme.text);
        // what can be cleaned says so, on a second line
        let junk = junk.map(|j| painter.layout_no_wrap(truncate_middle(&painter, &j, &font(11.5), max_w), font(11.5), theme.warn));
        let mut size = galley.size() + Vec2::new(20.0, 12.0);
        if let Some(j) = &junk {
            size.x = size.x.max(j.size().x + 20.0);
            size.y += j.size().y + 3.0;
        }
        // below and right of the pointer, kept on screen
        let mut at = pos + Vec2::new(14.0, 20.0);
        if at.x + size.x > screen.right() - 8.0 {
            at.x = (pos.x - size.x - 6.0).max(screen.left() + 8.0);
        }
        if at.y + size.y > screen.bottom() - 8.0 {
            at.y = pos.y - size.y - 10.0;
        }
        let r = Rect::from_min_size(at, size);
        let fade = ((waited - TIP_DELAY).as_secs_f32() / 0.12).min(1.0);
        if fade < 1.0 {
            ctx.request_repaint();
        }
        widgets::shadow(&painter, r, 8.0, fade, theme);
        painter.rect_filled(r, cr(7.0), with_alpha(theme.surface_hi, fade));
        painter.rect_stroke(r, cr(7.0), Stroke::new(1.0, with_alpha(theme.stroke, fade)), egui::StrokeKind::Inside);
        let below = r.min.y + 6.0 + galley.size().y + 3.0;
        painter.galley(r.min + Vec2::new(10.0, 6.0), galley, with_alpha(theme.text, fade));
        if let Some(j) = junk {
            painter.galley(Pos2::new(r.min.x + 10.0, below), j, with_alpha(theme.warn, fade));
        }
    }

    pub fn expand(&mut self, si: usize, node: u32) {
        let s = &self.sessions[si];
        let expandable = {
            let t = s.tree.read().unwrap();
            t.is_alive(node) && t.get(node).flags & F_EXPANDABLE != 0 && t.source.is_local()
        };
        if !expandable {
            self.toasts.push(tr("These files can't be listed individually here").into(), self.theme.text_faint);
            return;
        }
        if s.expanding.swap(true, Ordering::Relaxed) {
            return;
        }
        let (tree, flag) = (s.tree.clone(), s.expanding.clone());
        std::thread::spawn(move || {
            expand_small(&tree, node);
            flag.store(false, Ordering::Relaxed);
            crate::wake::ui();
        });
        self.sfx(Sfx::Blip);
    }

    /// Scans a folder again (⌘R, or "Rescan" in its context menu). The whole
    /// place for its top folder or a remote source, just that folder otherwise.
    pub fn rescan(&mut self, si: usize, node: u32) {
        let s = &self.sessions[si];
        if s.is_scanning() || s.is_rescanning() {
            return;
        }
        let (local, root, dir, name, size) = {
            let t = s.tree.read().unwrap();
            (t.source.is_local(), t.root, t.is_alive(node) && t.get(node).kind == Kind::Dir, node_label(&t, node), t.get(node).size)
        };
        if !local || node == root {
            let target = s.target.clone();
            self.start_session(target);
            return;
        }
        if !dir {
            return;
        }
        // its previous size is the best guess of what there is to read
        let progress = Arc::new(crate::scan::Progress::default());
        progress.expected.store(size, Ordering::Relaxed);
        progress.set_status(trf("Rescanning {name}…", &[("name", &name)]));
        let tree = self.sessions[si].tree.clone();
        self.sessions[si].rescan = Some(progress.clone());
        std::thread::spawn(move || crate::scan::local::rescan_dir(&tree, node, progress));
        self.sfx(Sfx::Blip);
    }

    pub fn begin_drag(&mut self, si: usize, node: u32, color: Color32, at: Pos2) {
        let (label, size) = {
            let t = self.sessions[si].tree.read().unwrap();
            if !t.is_alive(node) {
                return;
            }
            (node_label(&t, node), t.get(node).size)
        };
        self.drag = Some(Drag { session: si, node, label, size, color, pos: at, vel: Vec2::ZERO, over_bin: false, started: Instant::now() });
        self.sfx(Sfx::Pick);
    }

    fn collector_ui(&mut self, ui: &mut Ui, rect: Rect, si: usize) {
        let theme = self.theme.clone();
        let dragging = self.drag.as_ref().is_some_and(|d| d.session == si);
        let over = self.drag.as_ref().is_some_and(|d| d.over_bin);
        let deleting = self.sessions[si].delete.as_ref().is_some_and(|d| !d.finished.load(Ordering::Relaxed));
        let count = self.sessions[si].collector.len();
        let size = self.sessions[si].collected_size();
        self.bin_bounce = (self.bin_bounce - self.dt * 2.5).max(0.0);
        let dg = ui.ctx().animate_bool_with_time(Id::new("bin-drag"), dragging, 0.2);
        let ov = ui.ctx().animate_bool_with_time(Id::new("bin-over"), over, 0.12);
        let bounce = (self.bin_bounce * 14.0).sin() * self.bin_bounce * 0.03;
        let grow = 1.0 + 0.015 * ov + bounce;
        let r = Rect::from_center_size(rect.center(), rect.size() * grow);
        self.bin_rect = r;

        let id = Id::new(("collector", si));
        let resp = ui.interact(Rect::from_min_max(r.min, Pos2::new(r.right() - 118.0, r.bottom())), id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
        let p = ui.painter();
        if dg > 0.0 {
            let pulse = 0.5 + 0.5 * (self.time as f32 * 6.0).sin();
            widgets::glow(p, r.center(), r.width() * 0.6, with_alpha(theme.warn, (0.04 + 0.04 * pulse) * dg + 0.1 * ov));
        }
        widgets::shadow(p, r, 12.0, 0.7, &theme);
        p.rect_filled(r, cr(12.0), lerp_color(lerp_color(theme.surface_hi, lighten(theme.surface_hi, 0.04), h), lerp_color(theme.surface_hi, theme.warn, 0.35), ov));
        let border = lerp_color(with_alpha(theme.stroke, 0.8), theme.warn, dg);
        p.rect_stroke(r, cr(12.0), Stroke::new(1.0 + dg, border), egui::StrokeKind::Inside);
        let tx = r.left() + 20.0;
        if count == 0 {
            let msg = if dragging { tr("Drop here to collect") } else { tr("Drag slices or rows here to collect them") };
            let m = widgets::truncate(p, msg, &font(12.5), r.width() - 150.0);
            p.text(Pos2::new(tx, r.center().y), Align2::LEFT_CENTER, m, font(12.5), if dragging { theme.warn } else { theme.text_dim });
        } else {
            p.text(Pos2::new(tx, r.center().y - 8.0), Align2::LEFT_CENTER, fmt_size(size), display(16.0), theme.text);
            p.text(Pos2::new(tx, r.center().y + 11.0), Align2::LEFT_CENTER, if count == 1 { tr("collected · 1 item").to_string() } else { trf("collected · {count} items", &[("count", &count)]) }, font(11.5), theme.text_dim);
        }
        let btn = Rect::from_min_size(Pos2::new(r.right() - 112.0, r.center().y - 16.0), Vec2::new(100.0, 32.0));
        let del = widgets::button_ex(ui, btn, id.with("del"), tr("Delete"), Some(Icon::Trash), BtnStyle::Danger, &theme, count > 0 && !deleting);
        self.mark("delete", btn);
        self.mark("bin", r);
        if del.clicked() {
            self.open_delete_confirm(si);
        }
        if resp.clicked() && count > 0 {
            self.bin_open = !self.bin_open;
        }
        if count == 0 {
            self.bin_open = false;
        }
        if self.bin_open {
            self.collector_popover(ui.ctx(), r, si);
        }
    }

    fn collector_popover(&mut self, ctx: &egui::Context, anchor: Rect, si: usize) {
        let theme = self.theme.clone();
        let items: Vec<(u32, String, u64, String)> = {
            let s = &self.sessions[si];
            let t = s.tree.read().unwrap();
            s.collector.iter().filter(|n| t.is_alive(**n)).map(|n| (*n, node_label(&t, *n), t.get(*n).size, t.path(*n))).collect()
        };
        let row_h = 40.0;
        let h = (items.len().min(8) as f32) * row_h + 52.0;
        let rect = Rect::from_min_size(Pos2::new(anchor.left(), anchor.top() - h - 10.0), Vec2::new(anchor.width(), h));
        let mut remove = None;
        let mut close = false;
        egui::Area::new(Id::new("collector-pop")).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            let (resp_rect, _) = ui.allocate_exact_size(rect.size(), Sense::click());
            let p = ui.painter();
            widgets::shadow(p, resp_rect, 16.0, 1.0, &theme);
            p.rect_filled(resp_rect, cr(16.0), theme.surface_hi);
            p.rect_stroke(resp_rect, cr(16.0), Stroke::new(1.0, theme.stroke), egui::StrokeKind::Inside);
            p.text(resp_rect.left_top() + Vec2::new(16.0, 18.0), Align2::LEFT_CENTER, tr("Collected for deletion"), bold(13.0), theme.text);
            let clear = Rect::from_min_size(Pos2::new(resp_rect.right() - 86.0, resp_rect.top() + 6.0), Vec2::new(74.0, 24.0));
            if widgets::button(ui, clear, Id::new("clear-bin"), tr("Clear"), None, BtnStyle::Ghost, &theme).clicked() {
                close = true;
            }
            for (k, (node, label, size, path)) in items.iter().take(8).enumerate() {
                let rr = Rect::from_min_size(Pos2::new(resp_rect.left() + 8.0, resp_rect.top() + 40.0 + k as f32 * row_h), Vec2::new(resp_rect.width() - 16.0, row_h - 4.0));
                let id = Id::new(("bin-row", *node));
                let resp = ui.interact(rr, id, Sense::hover());
                let hh = ui.ctx().animate_bool_with_time(id, resp.hovered(), 0.1);
                let p = ui.painter();
                p.rect_filled(rr, cr(10.0), with_alpha(theme.surface, hh));
                let lw = rr.width() - 140.0;
                p.text(Pos2::new(rr.left() + 12.0, rr.top() + 12.0), Align2::LEFT_CENTER, widgets::truncate(p, label, &bold(12.5), lw), bold(12.5), theme.text);
                p.text(Pos2::new(rr.left() + 12.0, rr.top() + 27.0), Align2::LEFT_CENTER, widgets::truncate(p, path, &font(10.5), lw), font(10.5), theme.text_faint);
                p.text(Pos2::new(rr.right() - 44.0, rr.center().y), Align2::RIGHT_CENTER, fmt_size(*size), bold(12.5), theme.text_dim);
                let x = Rect::from_center_size(Pos2::new(rr.right() - 20.0, rr.center().y), Vec2::splat(24.0));
                if widgets::icon_button(ui, x, id.with("x"), Icon::Close, &theme, true).clicked() {
                    remove = Some(*node);
                }
            }
        });
        let s = &mut self.sessions[si];
        if let Some(n) = remove {
            s.collector.retain(|c| *c != n);
        }
        if close {
            s.collector.clear();
            self.bin_open = false;
        }
        // click elsewhere closes
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(p) && !anchor.contains(p) {
                    self.bin_open = false;
                }
            }
        }
    }

    pub fn open_delete_confirm(&mut self, si: usize) {
        let nodes = self.sessions[si].collector.clone();
        self.open_delete_nodes(si, nodes);
    }

    /// Asks to delete `nodes` of session `si`.
    pub fn open_delete_nodes(&mut self, si: usize, nodes: Vec<u32>) {
        let s = &self.sessions[si];
        let t = s.tree.read().unwrap();
        let rules = match &t.source {
            crate::tree::Source::Local => Rules::current(),
            _ => Rules::for_os(Os::Linux, None),
        };
        let is_rclone = matches!(t.source, crate::tree::Source::Rclone { .. });
        let items: Vec<DeleteItem> = nodes
            .iter()
            .filter(|n| t.is_alive(**n))
            .map(|n| {
                let path = t.path(*n);
                let verdict = if is_rclone { crate::safety::Verdict::Ok } else { rules.check(&path) };
                DeleteItem { node: *n, name: node_label(&t, *n), size: t.get(*n).size, path, verdict }
            })
            .collect();
        let local = t.source.is_local();
        drop(t);
        let backup_folder = self.settings.backup_folder.clone().unwrap_or_default();
        let backup_remote = self.settings.backup_remote.clone().unwrap_or_default();
        self.bin_open = false;
        self.open_modal(Modal::ConfirmDelete { session: si, items, mode: if local { 0 } else { 1 }, backup_folder, backup_remote, ack: false, secure: false });
    }

    pub fn context_menu_ui(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.ctx_menu else { return };
        let (si, node, pos, opened) = (m.session, m.node, m.pos, m.opened);
        let theme = self.theme.clone();
        let Some(s) = self.sessions.get(si) else {
            self.ctx_menu = None;
            return;
        };
        let (path, kind, local, name, enter) = {
            let t = s.tree.read().unwrap();
            if !t.is_alive(node) {
                self.ctx_menu = None;
                return;
            }
            (t.path(node), t.get(node).kind, t.source.is_local(), node_label(&t, node), t.can_enter(node))
        };
        let mut items: Vec<(&str, Icon, u8)> = Vec::new();
        if enter {
            items.push((tr("Zoom in"), Icon::Eye, 0));
        }
        // hidden space is in no file or folder: nothing to open, no path
        if kind != Kind::Hidden {
            if local && kind != Kind::SmallFiles {
                items.push((tr("Open"), Icon::File, 1));
                items.push((if cfg!(target_os = "macos") { tr("Reveal in Finder") } else { tr("Show in file manager") }, Icon::Folder, 2));
            }
            items.push((tr("Copy path"), Icon::File, 3));
        }
        if kind == Kind::Dir && !s.is_scanning() && !s.is_rescanning() {
            items.push((tr("Rescan"), Icon::Refresh, 5));
        }
        if !matches!(kind, Kind::Hidden | Kind::Mount) {
            items.push((tr("Collect for deletion"), Icon::Acorn, 4));
        }
        if items.is_empty() {
            self.ctx_menu = None;
            return;
        }
        let screen = ctx.content_rect();
        // as wide as the longest label (translations run long), within the
        // usual width and what the window allows; a label longer still is
        // shortened with an ellipsis
        let widest = items.iter().map(|(label, ..)| ctx.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font(13.0), Color32::WHITE).size().x)).fold(0.0, f32::max);
        let w = ctx_menu_width(widest, screen.width());
        let h = items.len() as f32 * 32.0 + 44.0;
        let mut origin = pos;
        origin.x = origin.x.min(screen.right() - w - 8.0).max(screen.left() + 8.0);
        origin.y = origin.y.min(screen.bottom() - h - 8.0).max(screen.top() + 8.0);
        let appear = (opened.elapsed().as_secs_f32() / 0.12).min(1.0);
        if appear < 1.0 {
            ctx.request_repaint();
        }
        let mut chosen = None;
        let mut rect_out = Rect::NOTHING;
        egui::Area::new(Id::new("ctx-menu")).order(egui::Order::Foreground).fixed_pos(origin).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
            rect_out = rect;
            let p = ui.painter();
            widgets::shadow(p, rect, 12.0, appear, &theme);
            p.rect_filled(rect, cr(12.0), with_alpha(theme.surface_hi, appear));
            p.rect_stroke(rect, cr(12.0), Stroke::new(1.0, with_alpha(theme.stroke, appear)), egui::StrokeKind::Inside);
            let n = widgets::truncate(p, &name, &bold(12.0), w - 28.0);
            p.text(rect.left_top() + Vec2::new(14.0, 20.0), Align2::LEFT_CENTER, n, bold(12.0), with_alpha(theme.text_dim, appear));
            for (k, (label, icon, act)) in items.iter().enumerate() {
                let rr = Rect::from_min_size(rect.left_top() + Vec2::new(6.0, 38.0 + k as f32 * 32.0), Vec2::new(w - 12.0, 30.0));
                let id = Id::new(("ctx", k));
                let resp = ui.interact(rr, id, Sense::click());
                let hh = ui.ctx().animate_bool_with_time(id, resp.hovered(), 0.08);
                let p = ui.painter();
                p.rect_filled(rr, cr(8.0), with_alpha(theme.accent, 0.85 * hh));
                widgets::draw_icon(p, *icon, Rect::from_center_size(Pos2::new(rr.left() + 16.0, rr.center().y), Vec2::splat(14.0)), lerp_color(theme.text_dim, Color32::WHITE, hh));
                let label = widgets::truncate(p, label, &font(13.0), w - CTX_LABEL_SPACE);
                p.text(Pos2::new(rr.left() + 34.0, rr.center().y), Align2::LEFT_CENTER, label, font(13.0), lerp_color(theme.text, Color32::WHITE, hh));
                if resp.clicked() {
                    chosen = Some(*act);
                }
            }
        });
        if let Some(a) = chosen {
            self.ctx_menu = None;
            match a {
                0 => {
                    self.sessions[si].navigate(View::node(node));
                    self.sfx(Sfx::Blip);
                }
                1 => self.open_path(&path, false),
                2 => self.open_path(&path, true),
                3 => {
                    ctx.copy_text(path);
                    self.toasts.push(tr("Path copied").into(), theme.accent);
                }
                4 => {
                    if self.sessions[si].collect(node) {
                        self.collected(si, node);
                    }
                }
                5 => self.rescan(si, node),
                _ => {}
            }
            return;
        }
        if opened.elapsed().as_millis() > 150 && ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                if !rect_out.contains(p) {
                    self.ctx_menu = None;
                }
            }
        }
        let _ = TAU;
    }
}

/// The edge of a segment, to show the selection.
fn outline(p: &egui::Painter, geo: &Geometry, a: &sunburst::Anim, color: Color32) {
    if a.d < 0.5 || a.alpha < 0.3 {
        return;
    }
    let (r0, r1) = geo.radii(a.d);
    let stroke = Stroke::new(2.0, with_alpha(color, a.alpha));
    let span = a.a1 - a.a0;
    if span > TAU - 0.01 {
        p.circle_stroke(geo.center, r0 + 1.0, stroke);
        p.circle_stroke(geo.center, r1 - 1.0, stroke);
        return;
    }
    let n = ((span * r1 / 5.0).ceil() as usize).clamp(1, 128);
    let at = |i: usize| a.a0 + span * i as f32 / n as f32;
    let mut pts: Vec<Pos2> = (0..=n).map(|i| geo.point(r1 - 1.0, at(i))).collect();
    pts.extend((0..=n).rev().map(|i| geo.point(r0 + 1.0, at(i))));
    p.add(Shape::closed_line(pts, stroke));
}

/// CPU fallback when OpenGL shaders are unavailable.
fn cpu_mesh(painter: &egui::Painter, verts: &[f32], idx: &[u32]) {
    let mut mesh = egui::Mesh::default();
    for v in verts.chunks_exact(sunburst::VERT_FLOATS) {
        let a = v[5];
        let shade = 1.0;
        let c = Color32::from_rgba_premultiplied(
            (v[2] * shade * a * 255.0) as u8,
            (v[3] * shade * a * 255.0) as u8,
            (v[4] * shade * a * 255.0) as u8,
            (a * 255.0) as u8,
        );
        mesh.colored_vertex(Pos2::new(v[0], v[1]), c);
    }
    mesh.indices = idx.to_vec();
    painter.add(Shape::mesh(mesh));
}

#[allow(dead_code)]
fn _unused(_: &Theme) {}

#[cfg(test)]
mod ctx_menu_tests {
    use super::ctx_menu_width;

    #[test]
    fn context_menu_fits_its_labels() {
        assert_eq!(ctx_menu_width(0.0, 1200.0), 230.0); // short labels: the usual width
        assert_eq!(ctx_menu_width(216.0, 1200.0), 276.0); // Russian "Show in file manager"
        assert_eq!(ctx_menu_width(2000.0, 1200.0), 420.0); // capped, then ellipsized
        assert_eq!(ctx_menu_width(216.0, 250.0), 234.0); // narrow window
        assert_eq!(ctx_menu_width(216.0, 100.0), 160.0); // tiny window: still usable
    }
}
