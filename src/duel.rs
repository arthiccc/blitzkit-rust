//! Two tanks against each other: who sees whom first, and who wins the shootout.

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::accel::{self, Run};
use crate::armor::{Plate, ShotShell};
use crate::data::{Db, GunType, Loadout, Stats, Tank, roman};
use crate::garage;
use crate::guide;
use crate::icons::Icons;
use crate::mods::{Mods, Setup};
use crate::spot;
use crate::thousands;
use crate::top::Top;

const SIDES: [Color32; 2] = [Color32::from_rgb(110, 180, 255), Color32::from_rgb(255, 170, 70)];
const BETTER: Color32 = Color32::from_rgb(120, 210, 120);

/// How many rows show before "More stats".
const MAIN_ROWS: usize = 10;

/// How it moves, as far as hiding goes.
const MOVES: [(&str, &str); 3] = [
    ("Moving", "Hides worse, and a camouflage net gives half."),
    ("Stopped", "Hides as a still tank, but the camouflage net isn't at full yet."),
    ("Stopped 3 s+", "The camouflage net gives everything."),
];

struct Side {
    tank: Option<usize>,
    loadout: Loadout,
    setup: Setup,
    /// place in `MOVES`
    moves: usize,
    bushes: usize,
    fired: bool,
    /// 0 for no camouflage, then weakest to strongest
    paint: usize,
    crew: Crew,
}

impl Default for Side {
    fn default() -> Self {
        Side { tank: None, loadout: Loadout::default(), setup: Setup::default(), moves: 2, bushes: 0, fired: false, paint: 0, crew: Crew::default() }
    }
}

/// The crew's skills. The ones that need a kill, low health or two enemies around
/// don't work at the start of a duel, and the ones that are a chance aren't counted.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Crew {
    level: u32,
    /// Deadly Accuracy: all allies are dead
    alone: bool,
    /// Close Combat Master: the enemy is within 30 m
    close: bool,
}

impl Default for Crew {
    fn default() -> Self {
        Crew { level: 7, alone: false, close: false }
    }
}

impl Crew {
    fn apply(&self, s: &mut Stats, skills: &HashMap<&'static str, f64>) {
        let by = |key: &str| self.level as f64 * skills.get(key).copied().unwrap_or(0.0);
        s.disp_move *= 1.0 - by("smooth_driving");
        s.disp_rotation *= 1.0 - by("smooth_turn");
        s.disp_turret *= 1.0 - by("smooth_turret");
        s.disp_after_shot *= 1.0 - by("soft_recoil");
        s.hull_traverse *= 1.0 + by("virtuoso");
        s.track_repair /= 1.0 + by("repair");
        if self.alone {
            s.view_range *= 1.0 + by("deadly_accuracy");
            s.aim_time /= 1.0 + by("deadly_accuracy");
        }
        if self.close {
            s.turret_traverse *= 1.0 + by("close_combat_master");
        }
    }
}

pub struct Duel {
    sides: [Side; 2],
    /// the side a click in the tank list fills
    active: usize,
    bush: f64,
    /// the best setup of a tank and why, once it was asked for
    plans: HashMap<usize, Option<guide::Plan>>,
    ground: usize,
    /// share of frontal shots that go in, by everything it depends on
    fronts: HashMap<String, Option<f64>>,
    /// the ranking, and whether it's open instead of the duel
    top: Top,
    ranking: bool,
}

impl Default for Duel {
    fn default() -> Self {
        Duel { sides: Default::default(), active: 0, plans: HashMap::new(), bush: 50.0, ground: 1, fronts: HashMap::new(), top: Top::default(), ranking: false }
    }
}

/// The open tank page's tank, modules and setup.
pub type Page<'a> = (usize, Loadout, &'a Setup);

/// Seconds until the `n`th shot leaves, starting loaded and firing the first at once.
fn time_for(s: &Stats, n: u32) -> f64 {
    let more = n.saturating_sub(1);
    let gap = s.intra_clip.unwrap_or(0.0);
    match (s.gun_type, s.gun.clip) {
        (GunType::Clip, Some(c)) => {
            let c = c.count.max(1);
            (more % c) as f64 * gap + (more / c) as f64 * ((c - 1) as f64 * gap + s.reload)
        }
        (GunType::Autoreloader, _) => {
            let mag = s.reloads.len() as u32;
            if n <= mag {
                return more as f64 * gap;
            }
            // empty some of the magazine, live off the reload that's quickest, then fire the rest
            let each = s.reloads.iter().enumerate().map(|(k, r)| if k > 0 { r + gap } else { *r }).fold(f64::MAX, f64::min);
            (mag - 1) as f64 * gap + (n - mag) as f64 * each
        }
        _ => more as f64 * s.reload,
    }
}

/// Shots fired by the time `t`.
fn shots_by(s: &Stats, t: f64) -> u32 {
    (1..500).take_while(|n| time_for(s, *n) <= t + 1e-6).count() as u32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// side, and the health it has left
    Wins(usize, f64),
    Both,
    /// neither gets through
    Neither,
}

pub struct Fight {
    shots: [Option<u32>; 2],
    times: [Option<f64>; 2],
    pub end: End,
}

/// Both start loaded and fire at once. `through` is the share of each side's shots that go in.
pub fn fight(s: [&Stats; 2], through: [f64; 2]) -> Fight {
    let shots = [0, 1].map(|k| {
        let hits = (s[1 - k].hp / s[k].damage.max(1e-9)).ceil().max(1.0);
        (through[k] >= 0.02 && s[k].damage > 0.0).then(|| (hits / through[k] - 1e-9).ceil() as u32)
    });
    let times = [0, 1].map(|k| shots[k].map(|n| time_for(s[k], n)));
    let winner = match times {
        [None, None] => return Fight { shots, times, end: End::Neither },
        [Some(a), Some(b)] if (a - b).abs() < 0.005 => return Fight { shots, times, end: End::Both },
        [Some(a), Some(b)] => (b < a) as usize,
        [a, _] => a.is_none() as usize,
    };
    let taken = shots_by(s[1 - winner], times[winner].unwrap_or(0.0)) as f64 * through[1 - winner] * s[1 - winner].damage;
    Fight { shots, times, end: End::Wins(winner, (s[winner].hp - taken).max(1.0)) }
}

/// How well one side hides with all it's doing.
fn hiding(side: &Side, s: &Stats, net: [f64; 2], per_level: f64, paint: f64, bush: f64) -> f64 {
    let skill = side.crew.level as f64 * per_level;
    let c = spot::camo(s, net, skill, paint);
    let own = match side.moves {
        0 => c.moving,
        1 => c.still - net[0] + net[1],
        _ => c.still,
    };
    // the bush right in front of the gun stops counting once it fires
    let bushes = side.bushes.saturating_sub(side.fired as usize);
    own * if side.fired { c.fired } else { 1.0 } + bushes as f64 * bush
}

impl Duel {
    pub fn clear(&mut self) {
        *self = Duel { bush: self.bush, ground: self.ground, ranking: self.ranking, ..Default::default() };
    }

    /// The tank to mark in the list.
    pub fn tank(&self) -> Option<usize> {
        self.sides[self.active].tank
    }

    /// A tank clicked in the list. True when both sides have one.
    pub fn pick(&mut self, db: &Db, i: usize) -> bool {
        self.ranking = false;
        let s = &mut self.sides[self.active];
        if s.tank != Some(i) {
            // the crew and what the tank is doing stay, what's fitted doesn't fit another tank
            (s.tank, s.loadout, s.setup) = (Some(i), db.tanks[i].top_loadout(), Setup::default());
        }
        if self.sides[1 - self.active].tank.is_none() {
            self.active = 1 - self.active;
        }
        self.sides.iter().all(|s| s.tank.is_some())
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        db: &Db,
        install: &std::path::Path,
        icons: &mut Icons,
        page: Option<Page>,
        plates: &mut dyn FnMut(usize, Loadout, f32) -> Option<Vec<Plate>>,
        plan: &mut dyn FnMut(usize) -> Option<guide::Plan>,
    ) {
        if let ([None, None], Some(p)) = ([self.sides[0].tank, self.sides[1].tank], page) {
            self.active = 0;
            self.pick(db, p.0);
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Duel").size(26.0).strong());
            ui.selectable_value(&mut self.ranking, false, "Two tanks");
            ui.selectable_value(&mut self.ranking, true, "Top 10").on_hover_text("The tanks of a tier that win the most duels");
        });
        if self.ranking {
            let like = self.sides[self.active].tank.map(|i| db.tanks[i].tier);
            if let Some(i) = self.top.show(ui, db, install, like) {
                self.pick(db, i);
            }
            return;
        }
        let width = ui.available_width().min(940.0);
        self.names(ui, db, width);
        let picked = [0, 1].map(|k| self.fitted(db, k));
        let [Some(a), Some(b)] = picked else {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Now click the {} tank in the list on the left.", ["first", "second"][self.active])).size(16.0));
            return;
        };
        let two = [a, b];
        let tanks = two.each_ref().map(|x| &db.tanks[x.0]);
        let [Some(mut sa), Some(mut sb)] = [0, 1].map(|k| tanks[k].stats(two[k].1, &two[k].2)) else { return };
        self.sides[0].crew.apply(&mut sa, &db.catalog.crew_skills);
        self.sides[1].crew.apply(&mut sb, &db.catalog.crew_skills);
        let s = [&sa, &sb];

        // ---- spotting
        let camo = [0, 1].map(|k| {
            let (side, m, class) = (&self.sides[k], &two[k].2, tanks[k].class.game_tag());
            let paints = db.catalog.paints.get(class).map(Vec::as_slice).unwrap_or(&[]);
            let paint = side.paint.checked_sub(1).and_then(|p| paints.get(p)).copied().unwrap_or(0.0);
            hiding(side, s[k], [m.camo_still_add(class), m.camo_moving_add(class)], db.catalog.camo_skill, paint, self.bush / 100.0)
        });
        let sees = [0, 1].map(|k| spot::distance(s[k].view_range, camo[1 - k]));

        // ---- armor
        let he = s.iter().any(|x| x.shell.is_some_and(|h| ShotShell::from(h, 1.0).he));
        let through = [0, 1].map(|k| {
            let (e, shell) = (&two[1 - k], ShotShell::from(s[k].shell?, s[k].pen_near));
            let key = format!("{} {:?} {} {shell:?}", e.0, Loadout { shell: 0, ..e.1 }, e.2.armor_f);
            *self.fronts.entry(key).or_insert_with(|| {
                let plates = plates(e.0, e.1, e.2.armor_f as f32)?;
                (!plates.is_empty()).then(|| guide::frontal(&plates, &shell))
            })
        });

        ui.add_space(6.0);
        let clean = fight(s, [1.0, 1.0]);
        let name = |k: usize| RichText::new(&tanks[k].name).size(17.0).strong().color(SIDES[k]);
        let say = |ui: &mut Ui, title: &str, tip: &str, what: Result<(usize, String), String>| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (rect, hit) = ui.allocate_exact_size(vec2(150.0, 22.0), Sense::hover());
                ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, title, FontId::proportional(14.0), Color32::from_gray(150));
                if !tip.is_empty() {
                    hit.on_hover_text(tip);
                }
                match what {
                    Ok((k, rest)) => {
                        ui.label(name(k));
                        ui.label(RichText::new(rest).size(17.0));
                    }
                    Err(text) => {
                        ui.label(RichText::new(text).size(17.0));
                    }
                }
            });
        };
        let ahead = sees[0] - sees[1];
        let top = ui.cursor().top();
        let first = if ahead.abs() < 0.5 { Err("Both at the same distance".into()) } else { Ok(((ahead < 0.0) as usize, format!("sees first, {:.0} m earlier", ahead.abs()))) };
        say(ui, "Who sees first", "With each side's setup below. Closer than 50 m everyone is seen.", first.clone());
        let result = |f: &Fight| match f.end {
            End::Wins(k, hp) => Ok((k, format!("wins with {} HP left", thousands(hp)))),
            End::Both => Err("Both die at the same moment".into()),
            End::Neither => Err("Neither gets through the other's front".into()),
        };
        say(ui, "If every shot goes in", "Both start loaded and fire at the same moment, every shot hits, goes in and does its average damage.", result(&clean));
        match through {
            [Some(a), Some(b)] if !he => say(
                ui,
                "Front to front",
                "The same, but only the share of shots below goes in: hits spread evenly over the front, from straight on to 20° off, at up to 100 m. Aiming at weak spots does better.",
                result(&fight(s, [a, b])),
            ),
            _ if he => say(ui, "Front to front", "", Err("Not worked out for HE, it also hurts without going in".into())),
            _ => say(ui, "Front to front", "", Err("No armor model for one of them".into())),
        }
        let verdict = egui::Rect::from_min_max(pos2(ui.min_rect().left(), top), pos2(ui.min_rect().left() + width, ui.cursor().top()));
        ui.add_space(6.0);

        // ---- side by side
        let n = |v: f64, digits: usize, unit: &str| (v, format!("{v:.digits$}{unit}"));
        let missing = || (f64::NAN, "-".to_string());
        let runs = [0, 1].map(|k| Run::of(s[k], self.ground));
        let mark = accel::mark(runs[0].top.min(runs[1].top));
        let ground = accel::GROUNDS[self.ground].to_lowercase();
        let both = |f: &dyn Fn(usize) -> (f64, String)| [f(0), f(1)];
        let rows: Vec<(String, bool, [(f64, String); 2])> = vec![
            ("Sees the other from".into(), true, both(&|k| n(sees[k], 0, " m"))),
            ("Time to kill".into(), false, both(&|k| clean.times[k].map_or(missing(), |t| n(t, 1, " s")))),
            ("Shots to kill".into(), false, both(&|k| clean.shots[k].map_or(missing(), |t| n(t as f64, 0, "")))),
            ("Frontal shots that go in".into(), true, both(&|k| through[k].map_or(missing(), |t| n(t * 100.0, 0, "%")))),
            ("DPM".into(), true, both(&|k| (s[k].dpm, thousands(s[k].dpm)))),
            ("Damage".into(), true, both(&|k| n(s[k].damage, 0, ""))),
            ("Health".into(), true, both(&|k| (s[k].hp, thousands(s[k].hp)))),
            ("Reload".into(), false, both(&|k| n(s[k].reload, 2, " s"))),
            ("View range".into(), true, both(&|k| n(s[k].view_range, 0, " m"))),
            ("Concealment".into(), true, both(&|k| n(camo[k] * 100.0, 1, "%"))),
            ("Penetration".into(), true, both(&|k| n(s[k].pen_near, 0, " mm"))),
            ("Aim time".into(), false, both(&|k| n(s[k].aim_time, 2, " s"))),
            ("Dispersion moving".into(), false, both(&|k| n(s[k].disp_move, 3, ""))),
            ("Dispersion turning turret".into(), false, both(&|k| n(s[k].disp_turret, 3, ""))),
            ("Dispersion after a shot".into(), false, both(&|k| n(s[k].disp_after_shot, 2, ""))),
            ("Turret traverse".into(), true, both(&|k| n(s[k].turret_traverse, 1, "°/s"))),
            ("Hull traverse".into(), true, both(&|k| n(s[k].hull_traverse, 1, "°/s"))),
            ("Track repair".into(), false, both(&|k| n(s[k].track_repair, 2, " s"))),
            ("Top speed".into(), true, both(&|k| n(s[k].speed_forward, 0, " km/h"))),
            (format!("0 to {mark:.0} km/h, {ground}"), false, both(&|k| runs[k].time_to(mark).map_or(missing(), |t| n(t, 1, " s")))),
        ];
        let (main, more) = rows.split_at(MAIN_ROWS);
        for (label, higher, v) in main {
            versus(ui, width, label, *higher, v);
        }
        egui::CollapsingHeader::new("More stats").id_salt("duel more").show_unindented(ui, |ui| {
            for (label, higher, v) in more {
                versus(ui, width, label, *higher, v);
            }
        });

        self.setups(ui, db, width, icons, page, plan);

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("PICKING UP SPEED").size(12.0).strong().color(Color32::WHITE));
            for (g, name) in accel::GROUNDS.iter().enumerate() {
                ui.selectable_value(&mut self.ground, g, *name);
            }
        });
        accel::graph(ui, &[(&tanks[0].name, SIDES[0], &runs[0]), (&tanks[1].name, SIDES[1], &runs[1])], vec2(width.min(560.0), 190.0));
        ui.label(RichText::new("The speeding up is an estimate: how much rolling slows a tank isn't in the game files.").weak().small());

        // the answer stays in sight while the setup below it is being changed
        let view = ui.clip_rect();
        if verdict.bottom() < view.top() + 8.0 {
            let bar = egui::Rect::from_min_size(pos2(verdict.left(), view.top()), vec2(width, 34.0));
            let hit = ui.interact(bar, ui.scope_id().with("duel bar"), Sense::click()).on_hover_text("Back to the result").on_hover_cursor(egui::CursorIcon::PointingHand);
            if hit.clicked() {
                ui.scroll_to_rect(verdict.expand(60.0), Some(egui::Align::Min));
            }
            let p = ui.painter();
            p.rect(bar, 0, Color32::from_rgb(20, 24, 30), Stroke::new(1.0, Color32::from_gray(60)), egui::StrokeKind::Inside);
            let half = bar.width() / 2.0;
            let short = |at: f32, what: Result<(usize, String), String>| {
                let (color, text) = match what {
                    Ok((k, rest)) => (SIDES[k], format!("{} {rest}", tanks[k].name)),
                    Err(text) => (Color32::from_gray(200), text),
                };
                p.with_clip_rect(egui::Rect::from_min_size(pos2(at, bar.top()), vec2(half - 12.0, bar.height())).intersect(view)).text(pos2(at, bar.center().y), Align2::LEFT_CENTER, text, FontId::proportional(14.0), color);
            };
            short(bar.left() + 12.0, result(&clean));
            short(bar.left() + half + 6.0, first);
        }
    }

    /// The two tanks, big, with the swap between them. Clicking one makes the list change it.
    fn names(&mut self, ui: &mut Ui, db: &Db, width: f32) {
        const SWAP: f32 = 40.0;
        let half = (width - SWAP) / 2.0;
        let mut swap = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for k in 0..2 {
                let on = self.active == k;
                let (rect, hit) = ui.allocate_exact_size(vec2(half, 50.0), Sense::click());
                let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click, then pick a tank in the list on the left");
                let fill = if on || hit.hovered() { Color32::from_rgb(34, 40, 49) } else { Color32::from_rgb(27, 32, 39) };
                let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                p.rect(rect, 6, fill, Stroke::new(if on { 2.0 } else { 1.0 }, if on { SIDES[k] } else { Color32::from_gray(50) }), egui::StrokeKind::Inside);
                let (text, color) = match self.sides[k].tank.map(|i| &db.tanks[i]) {
                    Some(t) => (format!("{} {}", roman(t.tier), t.name), SIDES[k]),
                    None => ("Pick a tank".into(), Color32::from_gray(150)),
                };
                p.text(rect.left_center() + vec2(14.0, -8.0), Align2::LEFT_CENTER, text, FontId::proportional(18.0), color);
                let hint = if on { "the list on the left changes this one" } else { "click to change" };
                p.text(rect.left_center() + vec2(14.0, 13.0), Align2::LEFT_CENTER, hint, FontId::proportional(12.0), Color32::from_gray(140));
                if hit.clicked() {
                    self.active = k;
                }
                if k == 0 {
                    ui.allocate_ui_with_layout(vec2(SWAP, 50.0), egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                        swap = ui.add(egui::Button::new(RichText::new("⇄").size(20.0)).frame(false)).on_hover_text("Swap sides").clicked();
                    });
                }
            }
        });
        if swap {
            self.sides.swap(0, 1);
        }
    }

    /// One side's tank, its modules and what its setup does.
    fn fitted(&mut self, db: &Db, k: usize) -> Option<(usize, Loadout, Mods)> {
        let s = &mut self.sides[k];
        let t = &db.tanks[s.tank?];
        let shells = &t.turrets.get(s.loadout.turret)?.guns.get(s.loadout.gun)?.shells;
        s.loadout.shell = s.loadout.shell.min(shells.len().saturating_sub(1));
        Some((s.tank?, s.loadout, db.catalog.build(t, &s.setup)))
    }

    fn setups(&mut self, ui: &mut Ui, db: &Db, width: f32, icons: &mut Icons, page: Option<Page>, plan: &mut dyn FnMut(usize) -> Option<guide::Plan>) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("SETUP").size(12.0).strong().color(Color32::WHITE));
            ui.add_space(6.0);
            let nothing = ui.button("Nothing on both").on_hover_text("Top modules, nothing fitted").clicked();
            let best = ui.button("★ Best on both");
            if best.hovered() || best.clicked() {
                for i in self.sides.iter().filter_map(|s| s.tank) {
                    self.plans.entry(i).or_insert_with(|| plan(i));
                }
            }
            let best = best
                .on_hover_ui(|ui| {
                    ui.set_max_width(460.0);
                    ui.label("Top modules and the app's all-round pick for each tank. Hover ★ Best on one side to see why.");
                    ui.add_space(4.0);
                    ui.horizontal_top(|ui| {
                        for (k, s) in self.sides.iter().enumerate() {
                            let Some((t, Some(p))) = s.tank.and_then(|i| Some((&db.tanks[i], self.plans.get(&i)?.as_ref()))) else { continue };
                            ui.vertical(|ui| {
                                ui.set_width(215.0);
                                ui.label(RichText::new(&t.name).strong().color(SIDES[k]));
                                garage::contents(ui, db, t, &p.setup, None, icons);
                            });
                        }
                    });
                })
                .clicked();
            for s in &mut self.sides {
                let (Some(i), true) = (s.tank, nothing || best) else { continue };
                s.loadout = db.tanks[i].top_loadout();
                s.setup = if best { self.plans.get(&i).and_then(|p| Some(p.as_ref()?.setup.clone())).unwrap_or_default() } else { Setup::default() };
            }
            ui.add_space(10.0);
            ui.label("A bush adds").on_hover_text("An estimate: the game doesn't say, and bushes differ. 50% is what community tools count for a usual one. Two bushes count twice.");
            ui.add(egui::Slider::new(&mut self.bush, 0.0..=80.0).suffix("%").fixed_decimals(0));
        });
        let mut card = |ui: &mut Ui, k: usize, wide: f32| {
            let frame = egui::Frame::new().fill(Color32::from_rgb(27, 32, 39)).stroke(Stroke::new(1.0, Color32::from_gray(50))).corner_radius(6).inner_margin(10);
            frame.show(ui, |ui| {
                ui.set_width(wide - 22.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.vertical(|ui| self.side(ui, db, k, icons, page, plan));
            });
        };
        let half = (width - 12.0) / 2.0;
        if half < 455.0 {
            // no room for the equipment twice in one row
            card(ui, 0, width);
            card(ui, 1, width);
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                card(ui, 0, half);
                card(ui, 1, half);
            });
        }
    }

    /// One tank's setup.
    fn side(&mut self, ui: &mut Ui, db: &Db, k: usize, icons: &mut Icons, page: Option<Page>, plan: &mut dyn FnMut(usize) -> Option<guide::Plan>) {
        let (s, plans) = (&mut self.sides[k], &mut self.plans);
        let Some(i) = s.tank else { return };
        let t: &Tank = &db.tanks[i];
        ui.label(RichText::new(&t.name).size(16.0).strong().color(SIDES[k]));
        row(ui, "Fitted", "", |ui| {
            if ui.button("Nothing").on_hover_text("Top modules, nothing fitted").clicked() {
                (s.loadout, s.setup) = (t.top_loadout(), Setup::default());
            }
            let best = ui.button("★ Best");
            if best.hovered() || best.clicked() {
                let p = plans.entry(i).or_insert_with(|| plan(i)).as_ref();
                let best = best.on_hover_ui(|ui| {
                    ui.set_max_width(430.0);
                    let Some(p) = p else {
                        ui.label("Couldn't work out a setup for this tank.");
                        return;
                    };
                    ui.label("Top modules and the app's all-round pick, worked out from the tank's stats and armor. It's a suggestion, not what players vote for.");
                    ui.add_space(4.0);
                    garage::contents(ui, db, t, &p.setup, Some(&p.why), icons);
                });
                if best.clicked() {
                    (s.loadout, s.setup) = (t.top_loadout(), p.map(|p| p.setup.clone()).unwrap_or_default());
                }
            }
            // only when something was picked there
            if let Some(p) = page.filter(|p| p.0 == i && *p.2 != Setup::default()) {
                let mine = ui.button("From Tankopedia").on_hover_ui(|ui| {
                    ui.set_max_width(300.0);
                    ui.label("Copies what you picked yourself on this tank's Tankopedia page:");
                    ui.add_space(4.0);
                    garage::contents(ui, db, t, p.2, None, icons);
                });
                if mine.clicked() {
                    (s.loadout, s.setup) = (p.1, p.2.clone());
                }
            }
        });
        if t.turrets.len() > 1 || t.engines.len() > 1 || t.chassis.len() > 1 || t.turrets.iter().any(|x| x.guns.len() > 1) {
            row(ui, "Modules", "", |ui| modules(ui, t, &mut s.loadout, k));
        }
        if let Some(gun) = t.turrets.get(s.loadout.turret).and_then(|x| x.guns.get(s.loadout.gun)) {
            row(ui, "Shell", "", |ui| {
                for (n, sh) in gun.shells.iter().enumerate() {
                    ui.selectable_value(&mut s.loadout.shell, n, sh.kind_short()).on_hover_text(&sh.name);
                }
            });
        }
        row(ui, "Movement", "", |ui| {
            for (n, (name, tip)) in MOVES.iter().enumerate() {
                ui.selectable_value(&mut s.moves, n, *name).on_hover_text(*tip);
            }
        });
        row(ui, "Cover", "", |ui| {
            for (n, name) in ["Open", "Bush", "Double bush"].iter().enumerate() {
                ui.selectable_value(&mut s.bushes, n, *name);
            }
            ui.checkbox(&mut s.fired, "Firing").on_hover_text("Its own camouflage drops for a moment, and the bush nearest to it stops counting.");
        });
        let paints = db.catalog.paints.get(t.class.game_tag()).map(Vec::as_slice).unwrap_or(&[]);
        s.paint = s.paint.min(paints.len());
        row(ui, "Camouflage", "The paint on the tank, not the crew skill", |ui| {
            for (n, v) in paints.iter().enumerate() {
                paint(ui, icons, &mut s.paint, n + 1, *v);
            }
        });
        row(ui, "Crew skills", "All at this level. Counted: Camouflage, Smooth Ride, Smooth Turn, Smooth Turret Traverse, Soft Recoil, Clutch Braking and Repairs.\n\nNot counted: skills that are only a chance (Hasty Shot, Penetration Boost, Sniper, Precision Fire), the damaged-module ones (Robustness, Firefighting), and Rage, Adrenaline Rush and Breakthrough, which need a kill, less than 15% HP or two enemies close by.", |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for n in 0..=7 {
                ui.selectable_value(&mut s.crew.level, n, if n == 0 { "Off".to_string() } else { n.to_string() });
            }
        });
        row(ui, "Only when", "Two skills that work only then", |ui| {
            ui.checkbox(&mut s.crew.alone, "Last one alive").on_hover_text("Deadly Accuracy works once all your allies are dead: more view range, faster aiming.");
            ui.checkbox(&mut s.crew.close, "Enemy within 30 m").on_hover_text("Close Combat Master works then: the turret turns faster.");
        });
        ui.add_space(4.0);
        garage::tiles(ui, db, t, s.loadout, &mut s.setup, icons);
    }

    /// For screenshots.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, db: &Db, a: usize, b: usize) {
        self.clear();
        self.pick(db, a);
        self.pick(db, b);
        self.ranking = std::env::var("BLITZKIT_DEMO_TOP").is_ok();
    }
}

/// The game's own camouflage button. Clicking it paints the tank, clicking again takes it off.
fn paint(ui: &mut Ui, icons: &mut Icons, now: &mut usize, n: usize, adds: f64) {
    let on = *now == n;
    let text = format!("+{:.0}%", adds * 100.0);
    let (rect, hit) = ui.allocate_exact_size(vec2(74.0, 30.0), Sense::click());
    hit.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, format!("Camouflage {text}")));
    let p = ui.painter();
    let fill = if on { Color32::from_rgb(38, 78, 44) } else { Color32::from_rgb(48, 54, 62) };
    p.rect(rect, 4, if hit.hovered() { fill.gamma_multiply(1.25) } else { fill }, Stroke::new(1.0, if on { BETTER } else { Color32::from_gray(66) }), egui::StrokeKind::Inside);
    let tint = if on { Color32::WHITE } else { Color32::from_white_alpha(110) };
    let mut left = rect.left() + 10.0;
    if let Some(tex) = icons.picture(ui.ctx(), "Gfx/UI/Hangar/IconCamouflage", 36.0) {
        // the picture has an empty edge
        let at = egui::Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y + 1.0), vec2(36.0, 36.0));
        ui.painter().image(tex.id(), at, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
        left = rect.left() + 34.0;
    }
    ui.painter().text(pos2(left, rect.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), if on { Color32::WHITE } else { Color32::from_gray(170) });
    let tip = if on { "Painted: hides better. Click to take it off." } else { "Not painted. Click to put a camouflage on." };
    if hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
        *now = if on { 0 } else { n };
    }
}

/// A setting: its name on the left, the choices lined up next to it.
fn row(ui: &mut Ui, label: &str, tip: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let (rect, hit) = ui.allocate_exact_size(vec2(82.0, ui.spacing().interact_size.y), Sense::hover());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(13.0), Color32::from_gray(150));
        if !tip.is_empty() {
            hit.on_hover_text(tip);
        }
        ui.vertical(|ui| ui.horizontal_wrapped(add));
    });
}

/// Turret, gun, engine and tracks, for tanks that have a choice.
fn modules(ui: &mut Ui, t: &Tank, l: &mut Loadout, k: usize) {
    let pick = |ui: &mut Ui, what: &str, now: &mut usize, names: Vec<String>| {
        *now = (*now).min(names.len().saturating_sub(1));
        if names.len() > 1 {
            egui::ComboBox::from_id_salt((what, k)).selected_text(&names[*now]).width(150.0).show_ui(ui, |ui| {
                for (n, name) in names.iter().enumerate() {
                    ui.selectable_value(now, n, name);
                }
            });
        }
    };
    ui.horizontal_wrapped(|ui| {
        let turret = l.turret;
        pick(ui, "turret", &mut l.turret, t.turrets.iter().map(|x| x.name.clone()).collect());
        if turret != l.turret {
            l.gun = usize::MAX;
        }
        if let Some(x) = t.turrets.get(l.turret) {
            pick(ui, "gun", &mut l.gun, x.guns.iter().map(|x| x.name.clone()).collect());
        }
        pick(ui, "engine", &mut l.engine, t.engines.iter().map(|x| x.name.clone()).collect());
        pick(ui, "tracks", &mut l.chassis, t.chassis.iter().map(|x| x.name.clone()).collect());
    });
}

/// Two numbers with bars growing out from the label between them.
fn versus(ui: &mut Ui, width: f32, label: &str, higher: bool, v: &[(f64, String); 2]) {
    const MIDDLE: f32 = 176.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    let p = ui.painter();
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), Color32::from_gray(150));
    let (most, least) = (v[0].0.max(v[1].0), v[0].0.min(v[1].0));
    for k in 0..2 {
        let (value, text) = &v[k];
        let better = match (value.is_nan(), v[1 - k].0.is_nan()) {
            (true, _) => false,
            (_, true) => true,
            _ => (most - least).abs() > 1e-6 && (*value == most) == higher,
        };
        let way = if k == 0 { -1.0 } else { 1.0 };
        let inner = rect.center().x + way * MIDDLE / 2.0;
        let room = (width - MIDDLE) / 2.0;
        let share = if value.is_nan() || most <= 0.0 { 0.0 } else { (value / most) as f32 };
        let y = rect.bottom() - 3.0;
        p.line_segment([pos2(inner, y), pos2(inner + way * room, y)], Stroke::new(3.0, Color32::from_white_alpha(14)));
        p.line_segment([pos2(inner, y), pos2(inner + way * room * share, y)], Stroke::new(3.0, if better { BETTER } else { Color32::from_gray(105) }));
        let align = if k == 0 { Align2::RIGHT_BOTTOM } else { Align2::LEFT_BOTTOM };
        p.text(pos2(inner, y - 4.0), align, text, FontId::proportional(15.0), if better { BETTER } else { Color32::from_gray(215) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against what xkdkw.com says for the same two tanks. Needs BLITZ_PATH.
    #[test]
    fn leopard_and_is7() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        let find = |key: &str| db.tanks.iter().find(|t| t.key == key);
        let (Some(a), Some(b)) = (find("Leopard1"), find("IS-7")) else { return };
        let none = Mods::default();
        let s = [a, b].map(|t| t.stats(t.top_loadout(), &none).unwrap());
        let f = fight([&s[0], &s[1]], [1.0, 1.0]);
        assert_eq!(f.shots, [Some(7), Some(4)]);
        assert!((f.times[0].unwrap() - 38.9).abs() < 0.1 && (f.times[1].unwrap() - 35.7).abs() < 0.1, "{:?}", f.times);
        assert_eq!(f.end, End::Wins(1, 330.0));
        let camo = s.each_ref().map(|s| spot::camo(s, [0.0; 2], 7.0 * db.catalog.camo_skill, 0.0).still);
        let sees = [0, 1].map(|k| spot::distance(s[k].view_range, camo[1 - k]).round());
        assert_eq!(sees, [235.0, 190.0]);
    }

    /// Moving, bushes and firing, and what the crew does. Needs BLITZ_PATH.
    #[test]
    fn hiding_and_crew() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        for key in ["soft_recoil", "smooth_driving", "smooth_turret", "smooth_turn", "virtuoso", "close_combat_master", "deadly_accuracy", "repair"] {
            assert!(db.catalog.crew_skills.get(key).is_some_and(|v| (0.005..0.1).contains(v)), "{key}: {:?}", db.catalog.crew_skills.get(key));
        }
        let Some(t) = db.tanks.iter().find(|t| t.key == "Leopard1") else { return };
        let s = t.stats(t.top_loadout(), &Mods::default()).unwrap();
        let hide = |f: &dyn Fn(&mut Side)| {
            let mut side = Side::default();
            f(&mut side);
            hiding(&side, &s, [0.1, 0.05], db.catalog.camo_skill, 0.0, 0.5)
        };
        let still = hide(&|_| {});
        assert!((still - hide(&|s| s.moves = 1) - 0.05).abs() < 1e-9);
        assert!(hide(&|s| s.moves = 0) < still);
        assert!((hide(&|s| s.bushes = 2) - still - 1.0).abs() < 1e-9);
        assert_eq!(hide(&|s| (s.bushes, s.fired) = (1, true)), hide(&|s| s.fired = true));
        assert!(hide(&|s| s.crew.level = 0) < still);

        let with = |crew: Crew| {
            let mut x = t.stats(t.top_loadout(), &Mods::default()).unwrap();
            crew.apply(&mut x, &db.catalog.crew_skills);
            x
        };
        let off = with(Crew { level: 0, alone: true, close: true });
        assert_eq!((off.disp_move, off.view_range, off.turret_traverse), (s.disp_move, s.view_range, s.turret_traverse));
        let full = with(Crew::default());
        assert!((full.disp_move / s.disp_move - 0.93).abs() < 1e-6 && (full.disp_turret / s.disp_turret - 0.86).abs() < 1e-6);
        assert_eq!(full.view_range, s.view_range);
        assert!((with(Crew { alone: true, ..Crew::default() }).view_range / s.view_range - 1.07).abs() < 1e-6);
    }

    /// Every tank's magazine and reloads agree with its DPM in a long fight.
    #[test]
    fn long_fights_match_dpm() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        for t in &db.tanks {
            let Some(s) = t.stats(t.top_loadout(), &Mods::default()) else { continue };
            if s.damage <= 0.0 || s.reload <= 0.0 {
                continue;
            }
            // whole magazines, so where in one it stops doesn't matter
            let n = 600 * s.gun.clip.map_or(1, |c| c.count.max(1));
            let dpm = s.damage * n as f64 / (time_for(&s, n + 1) / 60.0);
            assert!((dpm / s.dpm - 1.0).abs() < 0.03, "{}: {dpm:.0} and {:.0}", t.name, s.dpm);
        }
    }
}
