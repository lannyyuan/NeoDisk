//! `NEODISK_DRIVE=<script.json>`: plays input events into the real window,
//! checks what the app does with them, and times it. Inert otherwise.
//!
//! Events enter where eframe hands the system's to the app
//! ([`eframe::App::raw_input_hook`]), so hit testing, layout and painting are
//! those of a real click; the way from the mouse to the app is not covered.
//! Real pointer and key events are ignored meanwhile. "Open", "reveal" and
//! "copy" are written down instead of carried out.
//!
//! For each input, in microseconds since it entered:
//! * `ui`     end of the UI code of the first frame that shows a change
//! * `paint`  drawing commands of that frame submitted (last paint callback)
//! * `swap`   the app is asked for the next frame: the buffers were swapped.
//!   Bounded by vsync, and not the moment the screen lights up
//! * `done`   the same as `paint`, once background results are in as well
//! * `cpu_ui`, `cpu_paint`  processor time of this thread up to there: what the
//!   app itself needed, without the time the system gave to others

use super::app::{App, Screen, Target};
use super::perf;
use super::sunburst::{SegKind, View};
use crate::tree::{Kind, NONE};
use eframe::egui::{self, Event, Id, Key, LayerId, Modifiers, MouseWheelUnit, Order, PointerButton, Pos2, Vec2};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// An input without any visible effect after this long has none.
const NO_EFFECT: Duration = Duration::from_millis(400);
const GIVE_UP: Duration = Duration::from_secs(20);

struct Input {
    events: Vec<Event>,
    mods: Modifiers,
    /// Time what follows, under this name.
    sample: Option<String>,
}

struct Sample {
    name: String,
    start: Instant,
    cpu: u64,
    cpu_ui: Option<u64>,
    cpu_paint: Option<u64>,
    before: u64,
    first_frame: usize,
    ui: Option<Instant>,
    paint: Option<Instant>,
    swap: Option<Instant>,
    done: Option<Instant>,
    /// The frame that is about to be painted shows the change / the result.
    shows: bool,
    complete: bool,
}

struct FrameTimes {
    start: Instant,
    ui: Instant,
    paint: Instant,
    end: Instant,
    spans: Vec<(&'static str, u32)>,
    cpu_ui: u64,
    cpu_paint: u64,
}

/// The frame being made: when it began, and when its UI code ended.
struct Frame {
    start: Instant,
    cpu: u64,
    ui: Option<(Instant, u64)>,
    spans: Vec<(&'static str, u32)>,
}

pub struct Drive {
    steps: VecDeque<Value>,
    out: String,
    began: Instant,
    queue: VecDeque<Input>,
    pos: Pos2,
    sample: Option<Sample>,
    samples: Vec<Value>,
    frames: Vec<FrameTimes>,
    frame: Option<Frame>,
    painted: Arc<Mutex<Option<(Instant, u64)>>>,
    step_at: Option<Instant>,
    idle_from: usize,
    shot: Option<String>,
    checks: Vec<Value>,
    saved: HashMap<String, Value>,
    notes: Vec<Value>,
    idles: Vec<Value>,
    focused: (usize, usize),
    finished: bool,
}

impl Drive {
    pub fn from_env() -> Option<Drive> {
        let script = std::env::var("NEODISK_DRIVE").ok().filter(|s| !s.is_empty())?;
        let out = std::env::var("NEODISK_DRIVE_OUT").unwrap_or_else(|_| "drive.json".into());
        let steps: Vec<Value> = std::fs::read_to_string(&script).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| {
            eprintln!("NeoDisk: can't read the script {script}");
            std::process::exit(2);
        });
        perf::enable();
        Some(Drive {
            steps: steps.into(),
            out,
            began: Instant::now(),
            queue: VecDeque::new(),
            pos: Pos2::new(-10.0, -10.0),
            sample: None,
            samples: Vec::new(),
            frames: Vec::new(),
            frame: None,
            painted: Arc::default(),
            step_at: None,
            idle_from: 0,
            shot: None,
            checks: Vec::new(),
            saved: HashMap::new(),
            notes: Vec::new(),
            idles: Vec::new(),
            focused: (0, 0),
            finished: false,
        })
    }

    /// Something that would leave the app: kept for the checks.
    pub fn note(&mut self, what: &str, path: &str) {
        self.notes.push(json!([what, path]));
    }

    fn push(&mut self, events: Vec<Event>) {
        self.queue.push_back(Input { events, mods: Modifiers::NONE, sample: None });
    }

    fn check(&mut self, name: String, ok: bool, detail: Value) {
        if !ok {
            eprintln!("NeoDisk check failed: {name}: {detail}");
        }
        self.checks.push(json!({ "name": name, "ok": ok, "detail": detail }));
    }

    fn us(&self, t: Instant) -> u64 {
        t.saturating_duration_since(self.began).as_micros() as u64
    }

    fn write(&self) {
        let frames: Vec<Value> = self
            .frames
            .iter()
            .map(|f| json!([self.us(f.start), self.us(f.ui), self.us(f.paint), self.us(f.end), f.spans.iter().map(|(n, v)| (n.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(), f.cpu_ui, f.cpu_paint]))
            .collect();
        let v = json!({
            "samples": self.samples, "frames": frames, "checks": self.checks, "idle": self.idles,
            "focused_frames": self.focused.0, "all_frames": self.focused.1,
        });
        if let Err(e) = std::fs::write(&self.out, v.to_string()) {
            eprintln!("NeoDisk: can't write {}: {e}", self.out);
        }
    }
}

fn mods(v: &Value) -> Modifiers {
    let has = |m: &str| v["mods"].as_str().is_some_and(|s| s.contains(m));
    let cmd = has("cmd");
    Modifiers { alt: has("alt"), ctrl: cmd && !cfg!(target_os = "macos"), shift: has("shift"), mac_cmd: cmd && cfg!(target_os = "macos"), command: cmd }
}

impl App {
    /// Everything a person could notice, as one number.
    fn fingerprint(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        self.settings.chart_style.hash(&mut h);
        (self.settings.color_by_type, self.settings.match_only, self.modal.is_some(), self.ctx_menu.is_some(), self.bin_open, self.drag.is_some()).hash(&mut h);
        if let Screen::Session(i) = self.screen {
            let s = &self.sessions[i];
            (i, s.view.node, s.view.skip, s.ex.sel, s.hovered_key, s.list_hover, s.ex.scroll.to_bits(), s.collector.len()).hash(&mut h);
            (&s.ex.spec.text, s.ex.spec.min, s.ex.spec.cats, s.ex.typing, s.ex.sort as u8, s.ex.flip).hash(&mut h);
        }
        h.finish()
    }

    /// Nothing moves and no result is awaited.
    fn quiet(&self) -> bool {
        let Screen::Session(i) = self.screen else { return true };
        let s = &self.sessions[i];
        let settled = if self.settings.chart_style == "treemap" { s.treemap.settled } else { s.anim.settled };
        settled && self.results_in() && !s.expanding.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn results_in(&self) -> bool {
        let Screen::Session(i) = self.screen else { return true };
        let s = &self.sessions[i];
        !s.is_scanning() && !s.is_rescanning() && s.ex.fresh(s.tree.read().unwrap().version, s.view.node)
    }

    /// Where `at` is on screen: a marked control (`row:3`, `find`…), a chart
    /// item by rank among the children (`child:0`, `child:0.2`) or by path
    /// (`node:Users/x`), the folder's own block of smaller items (`group`), or
    /// a fraction of the window (`frac:0.5,0.5`).
    fn aim(&self, ctx: &egui::Context, at: &str) -> Option<Pos2> {
        let screen = ctx.content_rect();
        if let Some(f) = at.strip_prefix("frac:") {
            let (x, y) = f.split_once(',')?;
            return Some(Pos2::new(screen.width() * x.parse::<f32>().ok()?, screen.height() * y.parse::<f32>().ok()?));
        }
        let Screen::Session(i) = self.screen else { return self.marks.get(at).map(|r| r.center()) };
        let s = &self.sessions[i];
        if at == "center" {
            return s.geo.map(|g| g.center);
        }
        if at == "group" {
            let key = self.own_group(i)?.0;
            if self.settings.chart_style == "treemap" {
                return s.treemap.center_of(key);
            }
            let (g, a) = (s.geo?, s.anim.anims.get(&key)?);
            let (r0, r1) = g.radii(a.d);
            return Some(g.point((r0 + r1) / 2.0, (a.a0 + a.a1) / 2.0));
        }
        if let Some(path) = at.strip_prefix("node:") {
            let t = s.tree.read().unwrap();
            let (id, exact) = t.find_path(&format!("{}/{path}", t.root_path.trim_end_matches('/')));
            drop(t);
            return exact.then(|| self.chart_point(i, id)).flatten();
        }
        if let Some(ranks) = at.strip_prefix("child:") {
            let t = s.tree.read().unwrap();
            let mut n = s.view.node;
            for r in ranks.split('.') {
                n = *t.sorted_children(n).get(r.parse::<usize>().ok()?)?;
            }
            drop(t);
            return self.chart_point(i, n);
        }
        self.marks.get(at).map(|r| r.center())
    }

    /// Key and first index of the block that stands for the smaller children
    /// of the folder on screen.
    fn own_group(&self, i: usize) -> Option<(u64, usize)> {
        let s = &self.sessions[i];
        let own = |k: SegKind| if let SegKind::Group { parent, skip, .. } = k { Some(skip).filter(|_| parent == s.view.node) } else { None };
        if self.settings.chart_style == "treemap" {
            return s.treemap.anims.iter().find_map(|(k, a)| own(a.tile.kind).map(|n| (*k, n)));
        }
        s.anim.anims.iter().filter(|(_, a)| a.alive).find_map(|(k, a)| own(a.kind).map(|n| (*k, n)))
    }

    /// Where every chart item is, as one number.
    fn geometry(&self, i: usize) -> f64 {
        let s = &self.sessions[i];
        let sum: f64 = if self.settings.chart_style == "treemap" {
            s.treemap.anims.iter().map(|(k, a)| (a.tile.rect.min.x * 3.0 + a.tile.rect.min.y * 5.0 + a.tile.rect.width() * 7.0 + a.tile.rect.height()) as f64 * (k % 97 + 1) as f64).sum()
        } else {
            s.anim.anims.iter().filter(|(_, a)| a.alive).map(|(k, a)| (a.a0 * 3.0 + a.a1 * 5.0 + a.d * 7.0) as f64 * (k % 97 + 1) as f64).sum()
        };
        (sum * 10.0).round() / 10.0
    }

    fn describe(&self, d: &Drive) -> Value {
        let mut v = json!({
            "screen": match self.screen { Screen::Session(_) => "session", Screen::Home => "home", _ => "other" },
            "chart": self.settings.chart_style, "by_type": self.settings.color_by_type, "only": self.settings.match_only,
            "modal": self.modal.is_some(), "menu": self.ctx_menu.is_some(), "bin_open": self.bin_open, "notes": d.notes,
        });
        let Screen::Session(i) = self.screen else { return v };
        let s = &self.sessions[i];
        let t = s.tree.read().unwrap();
        let path = |n: Option<u32>| n.filter(|n| t.is_alive(*n)).map_or(Value::Null, |n| json!(t.path(n)));
        let lens = s.lens(&t, self.settings.match_only, self.settings.color_by_type);
        let items = s.items(&lens);
        let r = s.ex.result();
        let lit = s.anim.anims.values().filter(|a| a.alive && a.d > 0.5 && a.dim < 0.5).count();
        let more = json!({
            "view": t.path(s.view.node), "skip": s.view.skip, "sel": path(s.ex.sel),
            "sel_size": s.ex.sel.map(|n| t.get(n).size), "sel_row": s.ex.sel.and_then(|n| items.iter().position(|x| *x == n)),
            "hover_row": path(s.list_hover), "hover_chart": path(s.ex.chart_hover),
            "rows": items.len(), "first": path(items.first().copied()), "last": path(items.last().copied()),
            "scroll": (s.ex.scroll * 10.0).round() / 10.0,
            "text": s.ex.spec.text, "min": s.ex.spec.min, "cats": s.ex.spec.cats, "typing": s.ex.typing,
            "active": s.ex.active(), "matches": r.map(|f| f.count), "total": r.map(|f| f.total), "unsearched": r.map(|f| f.unsearched_bytes),
            "facets": s.ex.found.as_ref().map(|f| f.facets.to_vec()), "chart_total": s.shown_size(&lens), "view_total": t.get(s.view.node).size,
            "chart_items": s.anim.order.len(), "chart_lit": lit, "geometry": self.geometry(i), "group_skip": self.own_group(i).map(|g| g.1),
            "collected": s.collector.iter().map(|n| t.path(*n)).collect::<Vec<_>>(), "scanning": s.is_scanning(),
        });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    }

    /// The scan or made-up tree a scripted run (or `NEODISK_SYNTH`) starts with.
    pub fn synthetic_start(&mut self) {
        if crate::scan::synthetic::nodes().is_some() && self.sessions.is_empty() {
            self.begin_session(Target::Folder(PathBuf::from("/Synthetic")));
        }
    }

    /// Called with the input of the coming frame.
    pub fn drive_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(mut d) = self.drive.take() else { return };
        let (now, cpu) = (Instant::now(), perf::cpu_us());
        // the last frame is over: its buffers were swapped
        if let Some(Frame { start, cpu, ui: Some(ui), spans }) = d.frame.take() {
            let (paint, cpu_paint) = d.painted.lock().unwrap().take().unwrap_or(ui);
            d.frames.push(FrameTimes { start, ui: ui.0, paint, end: now, spans, cpu_ui: ui.1 - cpu, cpu_paint: cpu_paint - cpu });
            if let Some(s) = d.sample.as_mut() {
                if s.shows && s.paint.is_none() {
                    (s.paint, s.swap, s.cpu_paint) = (Some(paint), Some(now), Some(cpu_paint - s.cpu));
                }
                if s.complete && s.done.is_none() {
                    s.done = Some(paint);
                }
            }
        }
        let info = raw.viewports.get(&raw.viewport_id);
        d.focused.0 += info.and_then(|v| v.focused).unwrap_or(false) as usize;
        d.focused.1 += 1;
        raw.events.retain(|e| matches!(e, Event::Screenshot { .. }));
        raw.focused = true;
        if d.sample.is_none() && d.queue.is_empty() && d.shot.is_none() {
            self.next_step(ctx, &mut d);
        }
        if d.sample.is_none() {
            if let Some(input) = d.queue.pop_front() {
                raw.events.push(Event::ModifiersChanged(input.mods));
                raw.events.extend(input.events);
                if let Some(name) = input.sample {
                    d.sample = Some(Sample { name, start: Instant::now(), cpu: perf::cpu_us(), cpu_ui: None, cpu_paint: None, before: self.fingerprint(), first_frame: d.frames.len(), ui: None, paint: None, swap: None, done: None, shows: false, complete: false });
                }
            }
        }
        d.frame = Some(Frame { start: now, cpu, ui: None, spans: Vec::new() });
        self.drive = Some(d);
    }

    /// Turns the next steps of the script into input.
    fn next_step(&mut self, ctx: &egui::Context, d: &mut Drive) {
        loop {
            let Some(step) = d.steps.front().cloned() else {
                d.finished = true;
                return;
            };
            let what = step["do"].as_str().unwrap_or("");
            let since = d.step_at.get_or_insert_with(Instant::now).elapsed();
            let ms = Duration::from_millis(step["ms"].as_u64().unwrap_or(0));
            let name = step["name"].as_str().unwrap_or(what).to_string();
            let sample = step["name"].as_str().map(str::to_string);
            // steps that take time
            match what {
                "wait" | "idle" if since < ms => return,
                "settle" if !self.quiet() || self.sessions.is_empty() => {
                    if since < GIVE_UP.max(ms) {
                        return;
                    }
                    d.check(name.clone(), false, json!("did not settle"));
                }
                "idle" => {
                    let n = d.frames.len() - d.idle_from;
                    let busy: u64 = d.frames[d.idle_from..].iter().map(|f| f.paint.duration_since(f.start).as_micros() as u64).sum();
                    d.idles.push(json!({ "name": name, "ms": ms.as_millis() as u64, "frames": n, "busy_us": busy }));
                }
                _ => {}
            }
            d.steps.pop_front();
            d.step_at = None;
            d.idle_from = d.frames.len();
            let at = |key: &str| step[key].as_str().and_then(|a| self.aim(ctx, a));
            let target = at("at");
            if step["at"].is_string() && target.is_none() {
                d.check(name, false, json!(format!("no target {}", step["at"])));
                continue;
            }
            let m = mods(&step);
            match what {
                "move" => {
                    d.pos = target.unwrap_or(d.pos);
                    d.queue.push_back(Input { events: vec![Event::PointerMoved(d.pos)], mods: m, sample });
                    return;
                }
                "click" => {
                    let pos = target.unwrap_or(d.pos);
                    let button = if step["button"] == "right" { PointerButton::Secondary } else { PointerButton::Primary };
                    if pos != d.pos {
                        d.pos = pos;
                        d.push(vec![Event::PointerMoved(pos)]);
                        d.push(vec![]);
                    }
                    let n = step["n"].as_u64().unwrap_or(1);
                    for k in 1..=n {
                        for pressed in [true, false] {
                            let events = vec![Event::PointerButton { pos, button, pressed, modifiers: m }];
                            d.queue.push_back(Input { events, mods: m, sample: sample.clone().filter(|_| k == n && !pressed) });
                        }
                    }
                    d.push(vec![]);
                    return;
                }
                "drag" => {
                    let (Some(from), Some(to)) = (at("from"), at("to")) else {
                        d.check(name, false, json!("no target for the drag"));
                        continue;
                    };
                    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: m };
                    d.push(vec![Event::PointerMoved(from)]);
                    d.push(vec![button(from, true)]);
                    for k in 1..=10 {
                        d.push(vec![Event::PointerMoved(from + (to - from) * (k as f32 / 10.0))]);
                    }
                    d.push(vec![]);
                    d.queue.push_back(Input { events: vec![button(to, false)], mods: m, sample });
                    d.pos = to;
                    return;
                }
                "key" => {
                    let k = step["key"].as_str().unwrap_or("");
                    if k == "C" && m.command {
                        d.queue.push_back(Input { events: vec![Event::Copy], mods: m, sample });
                        return;
                    }
                    let Some(key) = Key::from_name(k) else {
                        d.check(name, false, json!(format!("no key {k}")));
                        continue;
                    };
                    let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: m };
                    d.queue.push_back(Input { events: vec![ev(true), ev(false)], mods: m, sample });
                    return;
                }
                "text" => {
                    for c in step["text"].as_str().unwrap_or("").chars() {
                        d.queue.push_back(Input { events: vec![Event::Text(c.to_string())], mods: m, sample: sample.clone() });
                    }
                    return;
                }
                "scroll" => {
                    if let Some(p) = target.filter(|p| *p != d.pos) {
                        d.pos = p;
                        d.push(vec![Event::PointerMoved(p)]);
                    }
                    let delta = Vec2::new(0.0, step["dy"].as_f64().unwrap_or(-60.0) as f32);
                    let events = vec![Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, modifiers: m }];
                    d.queue.push_back(Input { events, mods: m, sample });
                    return;
                }
                "expect" => {
                    let now = self.describe(d);
                    for (k, want) in step.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "do" | "name")) {
                        // "$saved.key" stands for an earlier value
                        let want = match want.as_str().and_then(|w| w.strip_prefix('$')).and_then(|w| w.split_once('.')) {
                            Some((s, key)) => d.saved.get(s).map_or(Value::Null, |v| v[key].clone()),
                            None => want.clone(),
                        };
                        let (k, not) = k.strip_prefix('!').map_or((k.as_str(), false), |k| (k, true));
                        // "abc*" stands for a beginning
                        let start = want.as_str().and_then(|w| w.strip_suffix('*'));
                        let equal = match (now[k].as_f64(), want.as_f64()) {
                            // positions: to a hair; everything else: exactly
                            (Some(a), Some(b)) if k == "geometry" => (a - b).abs() < 1.0,
                            (Some(a), Some(b)) => a == b,
                            _ => start.map_or(now[k] == want, |w| now[k].as_str().is_some_and(|x| x.starts_with(w))),
                        };
                        d.check(format!("{name}: {}{k}", if not { "not " } else { "" }), equal != not, json!({ "is": now[k], "want": want }));
                    }
                }
                "save" => {
                    let now = self.describe(d);
                    d.saved.insert(step["as"].as_str().unwrap_or("").into(), now);
                }
                "state" => {
                    let now = self.describe(d);
                    d.checks.push(json!({ "name": name, "ok": true, "state": now }));
                }
                "shot" => {
                    d.shot = Some(step["file"].as_str().unwrap_or("shot.png").into());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                    return;
                }
                #[cfg(target_os = "macos")]
                "about" => {
                    let seen = super::macos::about_check(step["file"].as_str().unwrap_or("about.png"));
                    d.checks.push(json!({ "name": name, "ok": true, "state": seen }));
                }
                "enter" => {
                    // straight to a folder, by rank, to set a scene
                    if let (Screen::Session(i), Some(r)) = (self.screen, step["rank"].as_u64()) {
                        let s = &mut self.sessions[i];
                        let n = {
                            let t = s.tree.read().unwrap();
                            t.sorted_children(s.view.node).into_iter().filter(|c| t.get(*c).kind == Kind::Dir).nth(r as usize).unwrap_or(NONE)
                        };
                        if n != NONE {
                            s.navigate(View::node(n));
                        }
                    }
                }
                "wait" | "idle" | "settle" => {}
                other => d.check(name, false, json!(format!("unknown step {other}"))),
            }
        }
    }

    /// Called when the UI code of a frame is done.
    pub fn drive_frame(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.drive.take() else { return };
        let (now, cpu) = (Instant::now(), perf::cpu_us());
        if let Some(f) = d.frame.as_mut() {
            (f.ui, f.spans) = (Some((now, cpu)), perf::take());
        }
        // a last, empty drawing command tells when the others were submitted
        let painted = d.painted.clone();
        ctx.layer_painter(LayerId::new(Order::Debug, Id::new("drive"))).add(egui::PaintCallback {
            rect: ctx.content_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, _| *painted.lock().unwrap() = Some((Instant::now(), perf::cpu_us())))),
        });
        if let Some(file) = d.shot.clone() {
            let img = ctx.input(|i| i.raw.events.iter().find_map(|e| if let Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
            if let Some(img) = img {
                let r = super::director::write_frame(&file, &img);
                d.check(format!("shot {file}"), r.is_ok(), json!(r.err()));
                d.shot = None;
            }
        }
        if d.sample.is_some() {
            let changed = d.sample.as_ref().is_some_and(|s| s.shows || s.before != self.fingerprint());
            let (complete, quiet) = (self.results_in(), self.quiet());
            let frames = d.frames.len();
            let s = d.sample.as_mut().unwrap();
            if changed && !s.shows {
                (s.shows, s.ui, s.cpu_ui) = (true, Some(now), Some(cpu - s.cpu));
            }
            s.complete |= s.shows && complete;
            let waited = s.start.elapsed();
            let over = s.done.is_some() && quiet;
            if over || (!s.shows && waited > NO_EFFECT) || waited > GIVE_UP {
                let s = d.sample.take().unwrap();
                let us = |t: Option<Instant>| t.map(|t| t.duration_since(s.start).as_micros() as u64);
                d.samples.push(json!({ "name": s.name, "ui": us(s.ui), "paint": us(s.paint), "swap": us(s.swap), "done": us(s.done), "cpu_ui": s.cpu_ui, "cpu_paint": s.cpu_paint, "settled": waited.as_micros() as u64, "frames": [s.first_frame, frames + 1] }));
            }
        }
        if d.finished {
            d.write();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            d.finished = false; // written once
            d.steps.push_back(json!({ "do": "wait", "ms": 60_000 }));
        }
        match d.steps.front().filter(|s| s["do"] == "idle" && d.sample.is_none() && d.queue.is_empty()) {
            // leave the app alone, but come back at the end
            Some(s) => {
                let left = Duration::from_millis(s["ms"].as_u64().unwrap_or(0)).saturating_sub(d.step_at.map_or(Duration::ZERO, |t| t.elapsed()));
                ctx.request_repaint_after(left + Duration::from_millis(1));
            }
            None => ctx.request_repaint(),
        }
        self.drive = Some(d);
    }
}
