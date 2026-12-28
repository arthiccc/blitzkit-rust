//! The Replays and Maps tabs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Shape, Stroke, TextureHandle, Ui, pos2, vec2};

use crate::data::{Class, Db, roman};
use crate::icons::Icons;
use crate::library::{Entry, Kind, Library, Side};
use crate::maps::{self, ALLY, Canvas, ENEMY, ME, Map};
use crate::replay::{Cause, Replay};
use crate::thousands;

const GOLD: Color32 = Color32::from_rgb(255, 200, 92);

/// What the heatmap counts.
const LAYERS: [(Kind, &str, &str); 5] = [
    (Kind::Dealt, "Damage dealt from", "Where tanks stood when their hits did damage. Bigger hits count more."),
    (Kind::Taken, "Damage taken", "Where tanks lost hit points. Bigger hits count more."),
    (Kind::Shot, "Shots fired from", "Where tanks stood when they fired, hit or miss."),
    (Kind::Drive, "Where tanks go", "One dot per tank per second while it's alive and spotted."),
    (Kind::Death, "Destroyed", "Where tanks died."),
];

struct Open {
    path: PathBuf,
    replay: Result<Replay, String>,
    /// battle clock, in the recording's own time
    now: f32,
    playing: bool,
    /// tables show the final numbers until the battle is played or scrubbed
    moved: bool,
    picked: Option<usize>,
}

pub struct Battles {
    pub library: Library,
    scanned: Option<PathBuf>,
    /// extra folder with replays
    pub folder: String,
    open: Option<Open>,
    speed: f32,
    names: bool,
    trails: bool,

    map: usize,
    layer: Kind,
    side: Option<Side>,
    class: Option<Class>,
    demos: bool,
    spawns: bool,
    heat: Option<(String, Option<TextureHandle>)>,
}

impl Battles {
    pub fn new(folder: String) -> Self {
        Battles {
            library: Library::default(),
            scanned: None,
            folder,
            open: None,
            speed: 4.0,
            names: true,
            trails: true,
            map: 0,
            layer: Kind::Dealt,
            side: None,
            class: None,
            demos: true,
            spawns: true,
            heat: None,
        }
    }

    /// Looks for replays the first time a tab needs them, and takes in new ones.
    pub fn update(&mut self, install: &Path, ctx: &egui::Context) {
        if self.scanned.as_deref() != Some(install) {
            self.scanned = Some(install.to_path_buf());
            self.library.scan(install, &self.folder, ctx);
        }
        self.library.poll();
    }

    pub fn rescan(&mut self) {
        self.scanned = None;
    }

    pub fn open(&mut self, path: &Path) {
        let replay = crate::replay::open(path);
        let (now, picked) = replay.as_ref().map_or((0.0, None), |r| (r.start, r.me));
        self.open = Some(Open { path: path.to_path_buf(), replay, now, playing: false, moved: false, picked });
    }

    pub fn drop_file(&mut self, path: &Path) {
        self.library.add(path);
        self.open(path);
    }

    /// For screenshots.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, db: &Db, install: &Path, map: &str, at: f32) {
        self.map = db.maps.iter().position(|m| m.key == map).unwrap_or(0);
        self.open(&install.join(format!("Data/replays/{map}.wotbreplay")));
        if let Some(o) = self.open.as_mut().filter(|_| at > 0.0) {
            o.now += at;
            o.moved = true;
        }
    }

    // ------------------------------------------------------------ lists

    /// True when one was opened.
    pub fn replay_list(&mut self, ui: &mut Ui, db: &Db) -> bool {
        ui.horizontal(|ui| {
            ui.label(RichText::new("REPLAYS").size(12.0).strong().color(Color32::WHITE));
            let mine = self.library.entries.iter().filter(|e| !e.demo).count();
            ui.label(RichText::new(if self.library.busy() { "reading...".into() } else { format!("{mine} yours") }).size(12.0).weak());
        });
        ui.horizontal(|ui| {
            let w = ui.available_width() - 70.0;
            ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(w).hint_text("Another replay folder"));
            if ui.button("Search").on_hover_text("Look again, also in this folder").clicked() {
                self.rescan();
            }
        });
        ui.label(RichText::new("Or drop a .wotbreplay file on the window.").small().weak());
        ui.separator();
        let mut clicked = None;
        crate::scroll::show(ui, "replays", egui::ScrollArea::vertical().auto_shrink(false), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut demos = false;
            if !self.library.busy() && self.library.entries.iter().all(|e| e.demo) {
                ui.label(RichText::new("None of your own found. Turn on battle recording in the game's settings, or give the folder above.").weak());
            }
            for (n, e) in self.library.entries.iter().enumerate() {
                if e.demo && !demos {
                    demos = true;
                    ui.add_space(6.0);
                    ui.label(RichText::new("Demo replays that come with the game").size(12.0).weak());
                }
                let on = self.open.as_ref().is_some_and(|o| o.path == e.path);
                if entry_row(ui, db, e, on).clicked() {
                    clicked = Some(n);
                }
            }
        });
        if let Some(n) = clicked {
            let path = self.library.entries[n].path.clone();
            self.open(&path);
        }
        clicked.is_some()
    }

    pub fn map_list(&mut self, ui: &mut Ui, db: &Db) -> bool {
        ui.label(RichText::new("MAPS").size(12.0).strong().color(Color32::WHITE));
        ui.separator();
        let mut clicked = false;
        let mut count: HashMap<&str, (usize, usize, usize)> = HashMap::new();
        for e in self.library.entries.iter().filter(|e| !e.demo) {
            let c = count.entry(&e.map).or_default();
            c.0 += 1;
            c.1 += (e.won == Some(true)) as usize;
            c.2 += e.won.is_some() as usize;
        }
        crate::scroll::show(ui, "maps", egui::ScrollArea::vertical().auto_shrink(false), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, m) in db.maps.iter().enumerate() {
                let (rect, resp) = row(ui, 26.0, self.map == i, &m.name);
                let p = ui.painter();
                p.text(rect.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, &m.name, FontId::proportional(14.0), Color32::from_gray(222));
                if let Some((n, won, known)) = count.get(m.key.as_str()) {
                    let text = if *known > 0 { format!("{n} • {}% won", won * 100 / known) } else { n.to_string() };
                    p.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, text, FontId::proportional(12.0), Color32::from_gray(150));
                }
                if resp.clicked() {
                    self.map = i;
                    clicked = true;
                }
            }
        });
        clicked
    }

    // ------------------------------------------------------------ maps

    pub fn map_view(&mut self, ui: &mut Ui, db: &Db, icons: &mut Icons) {
        let Some(m) = db.maps.get(self.map) else {
            ui.label("The map list isn't in this game folder (Data\\maps.yaml).");
            return;
        };
        let tall = ui.available_width() < 640.0 && ui.clip_rect().height() > 500.0;
        let size = if tall { ui.available_width() } else { ui.clip_rect().height().min(ui.available_height()) - 8.0 }.min(ui.available_width() - if tall { 0.0 } else { 270.0 }).max(200.0);
        let picture = icons.minimap(ui.ctx(), &m.key);
        self.refresh_heat(ui.ctx(), db, m);
        let draw = |ui: &mut Ui, me: &Self| {
            let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
            let c = Canvas::new(rect, &m.key);
            c.background(ui, picture.as_ref());
            if let Some((_, Some(t))) = &me.heat {
                c.overlay(ui, t);
            }
            if me.spawns {
                c.spawns(ui, m);
            }
        };
        if tall {
            draw(ui, self);
            self.map_options(ui, m);
        } else {
            ui.horizontal_top(|ui| {
                draw(ui, self);
                ui.add_space(8.0);
                ui.vertical(|ui| self.map_options(ui, m));
            });
        }
    }

    fn map_options(&mut self, ui: &mut Ui, m: &Map) {
        ui.label(RichText::new(&m.name).size(24.0).strong());
        let (mine, demo) = self.library.entries.iter().filter(|e| m.is(&e.map, e.map_id)).fold((0, 0), |c, e| if e.demo { (c.0, c.1 + 1) } else { (c.0 + 1, c.1) });
        ui.label(RichText::new(format!("Heatmap from {mine} of your replays{}", if self.demos && demo > 0 { format!(" + {demo} demo") } else { String::new() })).weak());
        ui.add_space(8.0);
        for (k, name, tip) in LAYERS {
            ui.radio_value(&mut self.layer, k, name).on_hover_text(tip);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.side, None, "Everyone");
            ui.selectable_value(&mut self.side, Some(Side::Me), "Me");
            ui.selectable_value(&mut self.side, Some(Side::Ally), "Allies");
            ui.selectable_value(&mut self.side, Some(Side::Enemy), "Enemies");
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.class, None, "All classes");
            for c in Class::ALL {
                ui.selectable_value(&mut self.class, Some(c), c.label());
            }
        });
        ui.add_space(8.0);
        ui.checkbox(&mut self.demos, "Count the game's demo replays");
        ui.checkbox(&mut self.spawns, "Starting spots");
        if self.spawns {
            ui.horizontal(|ui| {
                ui.colored_label(ALLY, "● team 1");
                ui.colored_label(ENEMY, "● team 2");
            });
        }
        ui.add_space(8.0);
        if self.heat.as_ref().is_none_or(|h| h.1.is_none()) {
            ui.label("Nothing recorded for these choices yet.");
        } else if mine + demo < 5 {
            ui.label(RichText::new("Only a few battles so far, so this shows those battles, not how the map is usually played. It fills in as you record more.").weak());
        }
    }

    fn refresh_heat(&mut self, ctx: &egui::Context, db: &Db, m: &Map) {
        let key = format!("{} {:?} {:?} {:?} {} {}", m.key, self.layer, self.side, self.class, self.demos, self.library.version);
        if self.heat.as_ref().is_some_and(|h| h.0 == key) {
            return;
        }
        let class: HashMap<u32, Class> = db.tanks.iter().filter_map(|t| Some((t.tank_id()?, t.class))).collect();
        let spots = self
            .library
            .entries
            .iter()
            .filter(|e| m.is(&e.map, e.map_id) && (self.demos || !e.demo))
            .flat_map(|e| &e.events)
            .filter(|e| e.kind == self.layer && self.side.is_none_or(|s| s == e.side))
            .filter(|e| self.class.is_none_or(|c| class.get(&e.tank) == Some(&c)))
            .map(|e| (e.at, e.weight));
        let spread = if self.layer == Kind::Drive { 5.0 } else { 9.0 };
        let image = maps::heat(&m.key, spots, spread).map(|i| ctx.load_texture("heat", i, egui::TextureOptions::LINEAR));
        self.heat = Some((key, image));
    }

    // ------------------------------------------------------------ replay

    pub fn replay_view(&mut self, ui: &mut Ui, db: &Db, icons: &mut Icons) {
        let Some(mut o) = self.open.take() else {
            ui.label("Pick a replay on the left.");
            return;
        };
        match &o.replay {
            Err(e) => {
                ui.heading("This replay can't be read");
                ui.label(e);
            }
            Ok(_) => self.battle(ui, db, icons, &mut o),
        }
        self.open = Some(o);
    }

    fn battle(&mut self, ui: &mut Ui, db: &Db, icons: &mut Icons, o: &mut Open) {
        let Open { replay: Ok(r), now, playing, moved, picked, .. } = o else { return };
        if *playing {
            *now += ui.input(|i| i.stable_dt).min(0.1) * self.speed;
            if *now >= r.end {
                *now = r.end;
                *playing = false;
            }
            ui.ctx().request_repaint();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Space)) && !ui.ctx().egui_wants_keyboard_input() {
            toggle_play(r, now, playing, moved);
        }

        // header
        let map = maps::find(&db.maps, &r.map, r.map_id).map_or(r.map.clone(), |m| m.name.clone());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&map).size(24.0).strong());
            match r.won() {
                Some(true) => ui.colored_label(ALLY, RichText::new("Victory").size(18.0)),
                Some(false) => ui.colored_label(ENEMY, RichText::new("Defeat").size(18.0)),
                None => ui.label(RichText::new("Result not recorded").weak()),
            };
            if let Some(i) = r.me {
                let p = &r.players[i];
                ui.label(format!("{} in {}", p.name, tank_name(db, p.tank)));
            }
            ui.label(RichText::new(format!("{} • {} • game {}", clock(r.duration()), date(r.started), r.version)).weak());
        });
        ui.add_space(4.0);

        let tall = ui.available_width() < 700.0 && ui.clip_rect().height() > 500.0;
        let side = 330.0f32.max(ui.available_width() * 0.38);
        let size = if tall { ui.available_width() } else { (ui.clip_rect().bottom() - ui.cursor().top() - 62.0).min(ui.available_width() - side) }.max(200.0);
        let key = maps::find(&db.maps, &r.map, r.map_id).map_or(r.map.clone(), |m| m.key.clone());
        let picture = icons.minimap(ui.ctx(), &key);
        let mut both = |ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.set_width(size);
                let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
                let c = Canvas::new(rect, &key);
                c.background(ui, picture.as_ref());
                if let Some(i) = self.draw_battle(ui, db, r, &c, *now, *picked, resp.hover_pos()) {
                    if resp.clicked() {
                        *picked = Some(i);
                    }
                }
                self.controls(ui, r, now, playing, moved);
            });
            ui.add_space(6.0);
            ui.vertical(|ui| tables(ui, db, icons, r, if *moved { *now } else { r.end }, picked));
        };
        if tall {
            both(ui);
        } else {
            ui.horizontal_top(both);
        }
    }

    fn controls(&mut self, ui: &mut Ui, r: &Replay, now: &mut f32, playing: &mut bool, moved: &mut bool) {
        // timeline with a mark for every tank lost
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
        let line = Rect::from_center_size(rect.center(), vec2(rect.width() - 12.0, 6.0));
        let x = |t: f32| line.left() + (t - r.start) / r.duration().max(1.0) * line.width();
        if let Some(p) = resp.interact_pointer_pos() {
            *now = (r.start + (p.x - line.left()) / line.width() * r.duration()).clamp(r.start, r.end);
            *moved = true;
        }
        let p = ui.painter();
        p.rect_filled(line, 3.0, Color32::from_white_alpha(30));
        p.rect_filled(Rect::from_min_max(line.min, pos2(x(*now), line.max.y)), 3.0, Color32::from_rgb(200, 130, 20));
        for k in r.kills.iter().filter(|k| k.t >= r.start && k.t <= r.end) {
            let color = if r.players[k.to].team == r.my_team() { ENEMY } else { ALLY };
            p.line_segment([pos2(x(k.t), rect.top() + 1.0), pos2(x(k.t), rect.bottom() - 1.0)], Stroke::new(2.0, color));
        }
        p.circle_filled(pos2(x(*now), line.center().y), 7.0, Color32::WHITE);
        resp.on_hover_text("Green marks: enemies lost. Red marks: allies lost.");

        ui.horizontal_wrapped(|ui| {
            if ui.add_sized([64.0, 24.0], egui::Button::new(if *playing { "Pause" } else { "Play" })).on_hover_text("Space").clicked() {
                toggle_play(r, now, playing, moved);
            }
            ui.label(format!("{} / {}", clock(*now - r.start), clock(r.duration())));
            for s in [1.0, 2.0, 4.0, 8.0] {
                ui.selectable_value(&mut self.speed, s, format!("{s}×"));
            }
            ui.checkbox(&mut self.names, "Names");
            ui.checkbox(&mut self.trails, "Trails");
            if let Some((_, a, b)) = r.points.iter().rev().find(|p| p.0 <= *now).filter(|_| r.points.len() > 2) {
                let (us, them) = if r.my_team() == 1 { (a, b) } else { (b, a) };
                ui.colored_label(ALLY, us.to_string()).on_hover_text("Supremacy points");
                ui.colored_label(ENEMY, them.to_string()).on_hover_text("Supremacy points");
            }
        });
    }

    /// Tanks, tracers and damage at one moment. Gives the tank under the pointer.
    fn draw_battle(&self, ui: &Ui, db: &Db, r: &Replay, c: &Canvas, now: f32, picked: Option<usize>, pointer: Option<egui::Pos2>) -> Option<usize> {
        let p = ui.painter().with_clip_rect(c.rect);
        let color = |i: usize| if r.me == Some(i) { ME } else if r.players[i].team == r.my_team() { ALLY } else { ENEMY };
        if self.trails {
            for (i, pl) in r.players.iter().enumerate() {
                let until = now.min(pl.died.unwrap_or(f32::MAX));
                let from = if picked == Some(i) { r.start } else { until - 12.0 };
                let mut line: Vec<egui::Pos2> = vec![];
                let mut last = f32::MIN;
                let (a, b) = (pl.path.partition_point(|q| q.t < from), pl.path.partition_point(|q| q.t <= until));
                let stroke = Stroke::new(if picked == Some(i) { 2.0 } else { 1.5 }, color(i).gamma_multiply(0.55));
                for q in pl.path.get(a..b).unwrap_or(&[]) {
                    if q.t - last > 1.5 {
                        p.add(Shape::line(std::mem::take(&mut line), stroke));
                    }
                    last = q.t;
                    let at = c.at(q.x, q.z);
                    // very short steps make the corners shoot out in spikes
                    if line.last().is_none_or(|l| l.distance(at) > 1.5) {
                        line.push(at);
                    }
                }
                p.add(Shape::line(line, stroke));
            }
        }
        for s in r.shots.iter().filter(|s| s.t <= now && s.t > now - 0.7) {
            let Some(to) = s.to else { continue };
            let fade = 1.0 - (now - s.t) / 0.7;
            p.line_segment([c.at(s.from[0], s.from[1]), c.at(to[0], to[1])], Stroke::new(1.5, GOLD.gamma_multiply(fade)));
        }
        let mut under = None;
        let k = (c.rect.width() / 640.0).clamp(0.6, 1.4);
        // dead tanks first, the recorder last
        let mut order: Vec<usize> = (0..r.players.len()).collect();
        order.sort_by_key(|i| (r.players[*i].died.is_none_or(|d| d > now), r.me == Some(*i)));
        for i in order {
            let Some((q, visible)) = r.at(i, now) else { continue };
            let pl = &r.players[i];
            let at = c.at(q.x, q.z);
            if pl.died.is_some_and(|d| d <= now) {
                let s = Stroke::new(2.0 * k, color(i).gamma_multiply(0.6));
                for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
                    p.line_segment([at - d * k, at + d * k], s);
                }
                continue;
            }
            let col = if visible { color(i) } else { color(i).gamma_multiply(0.35) };
            let ahead = |a: f32, l: f32| vec2(a.sin(), -a.cos()) * l * k;
            let (f, s) = (ahead(q.yaw, 9.0), ahead(q.yaw + std::f32::consts::FRAC_PI_2, 6.0));
            if picked == Some(i) {
                p.circle_stroke(at, 14.0 * k, Stroke::new(1.5, GOLD));
            }
            p.add(Shape::convex_polygon(vec![at + f, at - f * 0.75 + s, at - f * 0.75 - s], col, Stroke::new(1.0, Color32::from_black_alpha(200))));
            if visible {
                let gun = ahead(q.yaw + q.turret, 15.0);
                p.line_segment([at, at + gun], Stroke::new(2.0 * k, Color32::from_black_alpha(190)));
                p.line_segment([at, at + gun], Stroke::new(1.0 * k, col));
            }
            if self.names || picked == Some(i) {
                label(&p, at - vec2(0.0, 13.0 * k), &tank_name(db, pl.tank), 11.0, col);
            }
            let max = pl.max_hp.max(1) as f32;
            if visible {
                let bar = Rect::from_center_size(at + vec2(0.0, 14.0 * k), vec2(24.0 * k, 3.0));
                p.rect_filled(bar.expand(1.0), 1.0, Color32::from_black_alpha(170));
                let w = bar.width() * (r.hp_at(i, now) as f32 / max).clamp(0.0, 1.0);
                p.rect_filled(Rect::from_min_size(bar.min, vec2(w, 3.0)), 1.0, col);
            }
            if pointer.is_some_and(|m| m.distance(at) < 14.0 * k) {
                under = Some(i);
            }
        }
        for h in r.hits.iter().filter(|h| h.t <= now && h.t > now - 1.6) {
            let Some((q, _)) = r.at(h.to, h.t) else { continue };
            let age = (now - h.t) / 1.6;
            let what = if h.cause == Cause::Shell { String::new() } else { format!(" {}", h.cause.label()) };
            label(&p, c.at(q.x, q.z) - vec2(0.0, (22.0 + 16.0 * age) * k), &format!("-{}{what}", h.damage), 13.0, GOLD.gamma_multiply(1.0 - age * 0.7));
        }
        if let (Some(i), Some(m)) = (under, pointer) {
            let pl = &r.players[i];
            let text = format!("{}  {}\n{} of {} HP", pl.name, tank_name(db, pl.tank), r.hp_at(i, now), pl.max_hp);
            let g = p.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
            let mut b = Rect::from_min_size(m + vec2(14.0, 10.0), g.size() + vec2(12.0, 8.0));
            // stay on the map
            b = b.translate(vec2((c.rect.right() - b.right()).min(0.0), (c.rect.bottom() - b.bottom()).min(0.0)));
            p.rect_filled(b, 4.0, Color32::from_black_alpha(225));
            p.galley(b.min + vec2(6.0, 4.0), g, Color32::WHITE);
        }
        under
    }
}

fn toggle_play(r: &Replay, now: &mut f32, playing: &mut bool, moved: &mut bool) {
    if !*playing && *now >= r.end {
        *now = r.start;
    }
    *playing = !*playing;
    *moved = true;
}

fn label(p: &egui::Painter, at: egui::Pos2, text: &str, size: f32, color: Color32) {
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(size), color);
    let r = Align2::CENTER_BOTTOM.anchor_size(at, g.size());
    p.rect_filled(r.expand2(vec2(2.0, 0.0)), 2.0, Color32::from_black_alpha(120));
    p.galley(r.min, g, color);
}

pub fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Unix time as a UTC day.
fn date(t: i64) -> String {
    if t <= 0 {
        return "no date".into();
    }
    // days to a calendar date, after Howard Hinnant's civil_from_days
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {y}", M[(m - 1) as usize])
}

fn tank_name(db: &Db, id: u32) -> String {
    db.tanks.iter().find(|t| t.tank_id() == Some(id)).map_or(format!("tank {id}"), |t| t.name.clone())
}

/// A clickable full-width row.
fn row(ui: &mut Ui, h: f32, on: bool, name: &str) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let bg = if on {
        Color32::from_rgb(150, 86, 0)
    } else if resp.hovered() {
        Color32::from_white_alpha(12)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 4.0, bg);
    (rect, resp)
}

fn entry_row(ui: &mut Ui, db: &Db, e: &Entry, on: bool) -> egui::Response {
    let file = e.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let map = maps::find(&db.maps, &e.map, e.map_id).map_or(if e.map.is_empty() { file.clone() } else { e.map.clone() }, |m| m.name.clone());
    let (rect, resp) = row(ui, 40.0, on, &map);
    let p = ui.painter();
    let color = match e.won {
        Some(true) => ALLY,
        Some(false) => ENEMY,
        None => Color32::from_gray(110),
    };
    p.rect_filled(Rect::from_min_size(rect.min + vec2(3.0, 6.0), vec2(4.0, 28.0)), 2.0, color);
    let font = FontId::proportional(14.0);
    let small = FontId::proportional(12.0);
    let weak = Color32::from_gray(if on { 225 } else { 155 });
    if let Some(why) = &e.error {
        p.text(rect.min + vec2(14.0, 4.0), Align2::LEFT_TOP, file, font, weak);
        p.text(rect.min + vec2(14.0, 22.0), Align2::LEFT_TOP, "can't be read", small, ENEMY);
        return resp.on_hover_text(why);
    }
    let r = p.text(rect.right_top() + vec2(-8.0, 4.0), Align2::RIGHT_TOP, thousands(e.damage as f64), font.clone(), Color32::from_gray(222));
    p.text(rect.right_top() + vec2(-8.0, 22.0), Align2::RIGHT_TOP, format!("{} kills", e.kills), small.clone(), weak);
    let left = p.with_clip_rect(Rect::from_min_max(rect.min, pos2(r.left() - 8.0, rect.bottom())));
    left.text(rect.min + vec2(14.0, 4.0), Align2::LEFT_TOP, map, font, Color32::WHITE);
    left.text(rect.min + vec2(14.0, 22.0), Align2::LEFT_TOP, format!("{} • {}", tank_name(db, e.tank), date(e.started)), small, weak);
    resp.on_hover_text(format!("{}\n{file}", e.player))
}

/// Both teams, then the picked player's battle.
fn tables(ui: &mut Ui, db: &Db, icons: &mut Icons, r: &Replay, now: f32, picked: &mut Option<usize>) {
    let live = now < r.end;
    // numbers as they stood at `now`
    let mut cut = r.clone_until(now);
    cut.results = if live { None } else { r.results.clone() };
    let mine = r.my_team();
    for (team, title, color) in [(mine, "ALLIES", ALLY), (3 - mine, "ENEMIES", ENEMY)] {
        let mut list: Vec<(usize, i64)> = (0..r.players.len())
            .filter(|i| r.players[*i].team == team)
            .map(|i| (i, cut.score(i).map_or(cut.seen(i).damage as i64, |s| s.damage as i64)))
            .collect();
        list.sort_by_key(|(i, d)| (-d, *i));
        let left = list.iter().filter(|(i, _)| r.players[*i].died.is_none_or(|d| d > now)).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(12.0).strong().color(color));
            ui.label(RichText::new(format!("{left} of {} left", list.len())).size(12.0).weak());
        });
        ui.spacing_mut().item_spacing.y = 1.0;
        for (i, damage) in list {
            let pl = &r.players[i];
            let (rect, resp) = row(ui, 24.0, *picked == Some(i), &pl.name);
            if resp.clicked() {
                *picked = Some(i);
            }
            let dead = pl.died.is_some_and(|d| d <= now);
            let text = if dead { Color32::from_gray(125) } else if r.me == Some(i) { GOLD } else { Color32::from_gray(225) };
            let p = ui.painter();
            let font = FontId::proportional(13.0);
            let tank = db.tanks.iter().find(|t| t.tank_id() == Some(pl.tank));
            if let Some(t) = tank {
                let icon = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(16.0, 16.0));
                crate::filters::picture(ui, icons, &crate::filters::class_icon(t.class), icon, 14.0, text, t.class.label());
            }
            let y = rect.center().y;
            let right = rect.right() - 6.0;
            p.text(pos2(right, y), Align2::RIGHT_CENTER, cut.seen_kills(i).to_string(), font.clone(), text);
            p.text(pos2(right - 24.0, y), Align2::RIGHT_CENTER, thousands(damage as f64), font.clone(), text);
            // hit points
            let hp = r.hp_at(i, now);
            let bar = Rect::from_min_size(pos2(right - 142.0, y - 7.0), vec2(64.0, 14.0));
            p.rect_filled(bar, 2.0, Color32::from_black_alpha(110));
            if pl.max_hp > 0 {
                let w = bar.width() * (hp as f32 / pl.max_hp as f32).clamp(0.0, 1.0);
                p.rect_filled(Rect::from_min_size(bar.min, vec2(w, 14.0)), 2.0, color.gamma_multiply(0.45));
                p.text(bar.center(), Align2::CENTER_CENTER, hp.to_string(), FontId::proportional(11.0), text);
            } else {
                // never spotted
                p.text(bar.center(), Align2::CENTER_CENTER, "?", FontId::proportional(11.0), text);
            }
            let names = p.with_clip_rect(Rect::from_min_max(rect.min, pos2(bar.left() - 6.0, rect.bottom())));
            let tier = tank.map_or(String::new(), |t| format!("{} ", roman(t.tier)));
            let a = names.text(pos2(rect.left() + 26.0, y), Align2::LEFT_CENTER, format!("{tier}{}", tank_name(db, pl.tank)), font.clone(), text);
            let who = if pl.clan.is_empty() { pl.name.clone() } else { format!("{} [{}]", pl.name, pl.clan) };
            names.text(pos2(a.right() + 8.0, y), Align2::LEFT_CENTER, &who, FontId::proportional(12.0), Color32::from_gray(140));
            resp.on_hover_text(format!("{who}\nHit points, damage, kills"));
        }
        ui.add_space(8.0);
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    let Some(i) = *picked else { return };
    let (pl, s) = (&r.players[i], cut.seen(i));
    ui.horizontal(|ui| {
        ui.label(RichText::new(pl.name.to_uppercase()).size(12.0).strong().color(Color32::WHITE));
        let note = if live { format!("up to {}", clock(now - r.start)) } else { "whole battle".into() };
        ui.label(RichText::new(note).size(12.0).weak());
    });
    let share = |a: u64, b: u64| if b > 0 { format!("{a} of {b} ({}%)", a * 100 / b) } else { "0".into() };
    let mut rows: Vec<(&str, String)> = vec![];
    if let Some(x) = cut.score(i) {
        rows.extend([
            ("Damage", thousands(x.damage as f64)),
            ("Assist", thousands(x.assist as f64)),
            ("Blocked", thousands(x.blocked as f64)),
            ("Hits", share(x.hits, x.shots)),
            ("Penetrations", share(x.pens, x.hits)),
            ("Bounced", share(x.bounced, x.hits_taken)),
            ("Base XP", thousands(x.xp as f64)),
            ("Base credits", thousands(x.credits as f64)),
        ]);
        if let (Some(t), true) = (&cut.results, r.me == Some(i)) {
            rows.push(("XP earned", thousands(t.total_xp as f64)));
            rows.push(("Credits earned", thousands(t.total_credits as f64)));
        }
    } else {
        rows.extend([("Damage", thousands(s.damage as f64)), ("Damaging hits", share(s.hits as u64, s.shots as u64))]);
    }
    rows.extend([
        ("Damage taken", thousands(s.taken as f64)),
        ("Time alive", clock(s.alive)),
        ("Driven", format!("{:.0} m", s.driven)),
    ]);
    if s.driven > 0.0 && s.alive > 0.0 {
        rows.push(("Average speed", format!("{:.0} km/h", s.driven / s.alive * 3.6)));
    }
    let cols = if ui.available_width() > 440.0 { 3 } else { 2 };
    let w = ui.available_width() / cols as f32 - 8.0;
    egui::Grid::new("battle report").num_columns(cols).spacing([8.0, 4.0]).show(ui, |ui| {
        for (n, (k, v)) in rows.iter().enumerate() {
            ui.scope(|ui| {
                ui.set_width(w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(*k).size(12.0).weak());
                    ui.label(RichText::new(v).size(13.0));
                });
            });
            if n % cols == cols - 1 {
                ui.end_row();
            }
        }
    });
    if r.results.is_none() {
        ui.label(RichText::new("This recording has no result file, so these are the hits it saw. Assist, blocked, XP and credits need one.").small().weak());
    } else if live {
        ui.label(RichText::new("Counted from the recording. The server's numbers show at the end of the battle.").small().weak());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_clocks() {
        assert_eq!(date(0), "no date");
        assert_eq!(date(1_789_369_669), "14 Sep 2026");
        assert_eq!(date(951_782_400), "29 Feb 2000");
        assert_eq!(clock(207.9), "3:27");
    }
}
