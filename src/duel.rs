//! Two tanks against each other: who sees whom first, and who wins the shootout.

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::accel::{self, Run};
use crate::armor::{Plate, ShotShell};
use crate::data::{Db, GunType, Loadout, Stats, Tank, roman};
use crate::guide;
use crate::mods::{Mods, Setup};
use crate::spot;
use crate::thousands;
use crate::top::Top;

const SIDES: [Color32; 2] = [Color32::from_rgb(110, 180, 255), Color32::from_rgb(255, 170, 70)];
const BETTER: Color32 = Color32::from_rgb(120, 210, 120);

#[derive(Clone, Copy, PartialEq, Default)]
enum Kit {
    #[default]
    None,
    Best,
    /// what's picked on its Tankopedia page
    Page,
}

#[derive(Default)]
struct Side {
    tank: Option<usize>,
    shell: usize,
    kit: Kit,
    moving: bool,
    bush: bool,
    fired: bool,
    /// 0 for no camouflage, then weakest to strongest
    paint: usize,
    best: Option<(usize, Setup)>,
}

pub struct Duel {
    sides: [Side; 2],
    /// the side a click in the tank list fills
    active: usize,
    skill: u32,
    bush: f64,
    ground: usize,
    /// share of frontal shots that go in, by everything it depends on
    fronts: HashMap<String, Option<f64>>,
    /// the ranking, and whether it's open instead of the duel
    top: Top,
    ranking: bool,
}

impl Default for Duel {
    fn default() -> Self {
        Duel { sides: Default::default(), active: 0, skill: 7, bush: 50.0, ground: 1, fronts: HashMap::new(), top: Top::default(), ranking: false }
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

impl Duel {
    pub fn clear(&mut self) {
        *self = Duel { skill: self.skill, bush: self.bush, ground: self.ground, ranking: self.ranking, ..Default::default() };
    }

    /// The tank to mark in the list.
    pub fn tank(&self) -> Option<usize> {
        self.sides[self.active].tank
    }

    /// A tank clicked in the list. True when both sides have one.
    pub fn pick(&mut self, i: usize) -> bool {
        self.ranking = false;
        let s = &mut self.sides[self.active];
        (s.tank, s.shell) = (Some(i), 0);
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
        page: Option<Page>,
        plates: &mut dyn FnMut(usize, Loadout, f32) -> Option<Vec<Plate>>,
        plan: &mut dyn FnMut(usize) -> Option<Setup>,
    ) {
        if let ([None, None], Some(p)) = ([self.sides[0].tank, self.sides[1].tank], page) {
            self.active = 0;
            self.pick(p.0);
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Duel").size(26.0).strong());
            ui.selectable_value(&mut self.ranking, false, "Two tanks");
            ui.selectable_value(&mut self.ranking, true, "Top 10").on_hover_text("The tanks of a tier that win the most duels");
            if !self.ranking && ui.button("Swap sides").clicked() {
                self.sides.swap(0, 1);
            }
        });
        if self.ranking {
            let like = self.sides[self.active].tank.map(|i| db.tanks[i].tier);
            if let Some(i) = self.top.show(ui, db, install, like) {
                self.pick(i);
            }
            return;
        }
        let width = ui.available_width().min(940.0);
        let half = (width - 12.0) / 2.0;
        let mut picked = [None, None];
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for k in 0..2 {
                let on = self.active == k;
                let frame = egui::Frame::new()
                    .fill(Color32::from_rgb(27, 32, 39))
                    .stroke(Stroke::new(1.5, if on { SIDES[k] } else { Color32::from_gray(50) }))
                    .corner_radius(6)
                    .inner_margin(10);
                frame.show(ui, |ui| {
                    ui.set_width(half - 23.0);
                    ui.vertical(|ui| picked[k] = self.side(ui, db, k, page, plan));
                });
            }
        });
        let [Some(a), Some(b)] = picked else {
            ui.label(RichText::new("Click a tank in the list on the left to fill the outlined side.").weak());
            return;
        };
        let two = [a, b];
        let tanks = two.each_ref().map(|x| &db.tanks[x.0]);
        let [Some(sa), Some(sb)] = [0, 1].map(|k| tanks[k].stats(two[k].1, &two[k].2)) else { return };
        let s = [&sa, &sb];

        // ---- spotting
        let camo = [0, 1].map(|k| {
            let (side, m, class) = (&self.sides[k], &two[k].2, tanks[k].class.game_tag());
            let paints = db.catalog.paints.get(class).map(Vec::as_slice).unwrap_or(&[]);
            let paint = side.paint.checked_sub(1).and_then(|p| paints.get(p)).copied().unwrap_or(0.0);
            let c = spot::camo(s[k], [m.camo_still_add(class), m.camo_moving_add(class)], self.skill as f64 * db.catalog.camo_skill, paint);
            (if side.moving { c.moving } else { c.still }) * if side.fired { c.fired } else { 1.0 } + if side.bush { self.bush / 100.0 } else { 0.0 }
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

        ui.add_space(4.0);
        let clean = fight(s, [1.0, 1.0]);
        let name = |k: usize| RichText::new(&tanks[k].name).size(17.0).strong().color(SIDES[k]);
        let say = |ui: &mut Ui, title: &str, tip: &str, what: Result<(usize, String), String>| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.add_sized([170.0, 22.0], egui::Label::new(RichText::new(title).weak())).on_hover_text(tip);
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
        say(ui, "Who sees first", "With what's set above for each side. Closer than 50 m everyone is seen.", if ahead.abs() < 0.5 { Err("Both at the same distance".into()) } else { Ok(((ahead < 0.0) as usize, format!("sees first, {:.0} m earlier", ahead.abs()))) });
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
            ("View range".into(), true, both(&|k| n(s[k].view_range, 0, " m"))),
            ("Concealment".into(), true, both(&|k| n(camo[k] * 100.0, 1, "%"))),
            ("Time to kill".into(), false, both(&|k| clean.times[k].map_or(missing(), |t| n(t, 1, " s")))),
            ("Shots to kill".into(), false, both(&|k| clean.shots[k].map_or(missing(), |t| n(t as f64, 0, "")))),
            ("Frontal shots that go in".into(), true, both(&|k| through[k].map_or(missing(), |t| n(t * 100.0, 0, "%")))),
            ("Health".into(), true, both(&|k| (s[k].hp, thousands(s[k].hp)))),
            ("DPM".into(), true, both(&|k| (s[k].dpm, thousands(s[k].dpm)))),
            ("Damage".into(), true, both(&|k| n(s[k].damage, 0, ""))),
            ("Penetration".into(), true, both(&|k| n(s[k].pen_near, 0, " mm"))),
            ("Reload".into(), false, both(&|k| n(s[k].reload, 2, " s"))),
            ("Aim time".into(), false, both(&|k| n(s[k].aim_time, 2, " s"))),
            ("Top speed".into(), true, both(&|k| n(s[k].speed_forward, 0, " km/h"))),
            (format!("0 to {mark:.0} km/h, {ground}"), false, both(&|k| runs[k].time_to(mark).map_or(missing(), |t| n(t, 1, " s")))),
        ];
        for (label, higher, v) in &rows {
            versus(ui, width, label, *higher, v);
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("PICKING UP SPEED").size(12.0).strong().color(Color32::WHITE));
            for (g, name) in accel::GROUNDS.iter().enumerate() {
                ui.selectable_value(&mut self.ground, g, *name);
            }
        });
        accel::graph(ui, &[(&tanks[0].name, SIDES[0], &runs[0]), (&tanks[1].name, SIDES[1], &runs[1])], vec2(width.min(560.0), 190.0));
        ui.label(RichText::new("The speeding up is an estimate: how much rolling slows a tank isn't in the game files.").weak().small());

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Camouflage crew skill, both").on_hover_text("Each level makes the tank's own concealment better.");
            ui.add(egui::Slider::new(&mut self.skill, 0..=7));
            ui.add_space(12.0);
            ui.label("Bush").on_hover_text("How much a bush adds. The game doesn't say, and bushes differ. 50% is what community tools count for a usual one.");
            ui.add(egui::Slider::new(&mut self.bush, 0.0..=80.0).suffix("%").fixed_decimals(0));
            ui.label(RichText::new("estimate").weak());
        });
    }

    /// One tank's card. Gives the tank, its modules and what its setup does.
    fn side(&mut self, ui: &mut Ui, db: &Db, k: usize, page: Option<Page>, plan: &mut dyn FnMut(usize) -> Option<Setup>) -> Option<(usize, Loadout, Mods)> {
        let on = self.active == k;
        let i = self.sides[k].tank;
        ui.horizontal(|ui| {
            match i.map(|i| &db.tanks[i]) {
                Some(t) => ui.label(RichText::new(format!("{} {}", roman(t.tier), t.name)).size(18.0).strong().color(SIDES[k])),
                None => ui.label(RichText::new("No tank yet").size(18.0).weak()),
            };
            if on {
                ui.label(RichText::new("⏴ pick from the list").weak());
            } else if ui.small_button(if i.is_some() { "Change" } else { "Pick" }).on_hover_text("Then click a tank in the list on the left").clicked() {
                self.active = k;
            }
        });
        let i = i?;
        let t: &Tank = &db.tanks[i];
        let s = &mut self.sides[k];
        let page = page.filter(|p| p.0 == i);
        if page.is_none() && s.kit == Kit::Page {
            s.kit = Kit::None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Setup").weak());
            ui.selectable_value(&mut s.kit, Kit::None, "None").on_hover_text("Top modules, no equipment or provisions");
            ui.selectable_value(&mut s.kit, Kit::Best, "Best").on_hover_text("Top modules and the best setup from its Tankopedia page");
            if page.is_some() {
                ui.selectable_value(&mut s.kit, Kit::Page, "Mine").on_hover_text("The modules and setup you picked on its Tankopedia page");
            }
        });
        if s.kit == Kit::Best && s.best.as_ref().is_none_or(|b| b.0 != i) {
            s.best = Some((i, plan(i).unwrap_or_default()));
        }
        let none = Setup::default();
        let (mut l, setup) = match (s.kit, page, &s.best) {
            (Kit::Page, Some(p), _) => (p.1, p.2),
            (Kit::Best, _, Some(b)) => (t.top_loadout(), &b.1),
            _ => (t.top_loadout(), &none),
        };
        let shells = &t.turrets.get(l.turret)?.guns.get(l.gun)?.shells;
        s.shell = s.shell.min(shells.len().saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Shell").weak());
            for (n, sh) in shells.iter().enumerate() {
                ui.selectable_value(&mut s.shell, n, sh.kind_short()).on_hover_text(&sh.name);
            }
        });
        l.shell = s.shell;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("It's").weak());
            ui.selectable_value(&mut s.moving, false, "Still");
            ui.selectable_value(&mut s.moving, true, "Driving");
            ui.separator();
            ui.toggle_value(&mut s.bush, "Behind a bush").on_hover_text("An opaque one that covers the whole tank. Back up about 15 m from it and it keeps hiding you when you fire.");
            ui.toggle_value(&mut s.fired, "Just fired");
        });
        let paints = db.catalog.paints.get(t.class.game_tag()).map(Vec::as_slice).unwrap_or(&[]);
        s.paint = s.paint.min(paints.len());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Camouflage").weak());
            ui.selectable_value(&mut s.paint, 0, "None");
            for (n, v) in paints.iter().enumerate() {
                ui.selectable_value(&mut s.paint, n + 1, format!("+{:.0}%", v * 100.0));
            }
        });
        Some((i, l, db.catalog.build(t, setup)))
    }

    /// For screenshots.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, a: usize, b: usize) {
        self.clear();
        self.pick(a);
        self.pick(b);
        self.ranking = std::env::var("BLITZKIT_DEMO_TOP").is_ok();
    }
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
