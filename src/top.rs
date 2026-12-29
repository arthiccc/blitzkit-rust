//! The best duelists of a tier: every tank of it against every other, front to front.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, CursorIcon, FontId, Rect, RichText, Sense, Ui, pos2, vec2};

use crate::armor::{self, ShotShell};
use crate::data::{Class, Db, Loadout, Stats, Tank, roman};
use crate::duel::{End, fight};
use crate::garage;
use crate::guide;
use crate::mods::Mods;

const SHOWN: usize = 10;

/// A tank's result: (place in `Db::tanks`, duels won, duels fought). A draw is half a win.
type Score = (usize, f64, usize);

/// Which shell each tank of the tier fires, and how often each shell goes through each front.
struct Work {
    /// places in `Db::tanks`, and the shell each one uses
    tanks: Vec<(usize, Loadout)>,
    /// shell of each tank in the list of different ones
    shell: Vec<usize>,
    /// by defender: share per shell, none without an armor model
    through: Vec<Option<Vec<f64>>>,
    done: usize,
    rx: Receiver<(usize, Option<Vec<f64>>)>,
}

enum Tier {
    Working(Work),
    /// front to front, every shot goes in
    Done([Vec<Score>; 2]),
}

pub struct Top {
    tier: Option<u32>,
    class: Option<Class>,
    /// 0 counts armor, 1 lets every shot in
    how: usize,
    tiers: HashMap<u32, Tier>,
}

impl Default for Top {
    fn default() -> Self {
        Top { tier: None, class: None, how: 0, tiers: HashMap::new() }
    }
}

/// Top modules and the first shell. HE hurts without going in, so another one if there is.
fn loadout(t: &Tank) -> Loadout {
    let l = t.top_loadout();
    let shells = t.turrets.get(l.turret).and_then(|x| x.guns.get(l.gun)).map(|g| g.shells.as_slice()).unwrap_or(&[]);
    let shell = shells.iter().position(|s| !ShotShell::from(s, s.pen_near).he).unwrap_or(0);
    Loadout { shell, ..l }
}

fn start(db: &Db, install: &Path, tier: u32) -> Work {
    let none = Mods::default();
    let mut tanks = vec![];
    let (mut shells, mut names, mut shell) = (vec![], Vec::<String>::new(), vec![]);
    for (i, t) in db.tanks.iter().enumerate().filter(|(_, t)| !t.hidden && t.tier == tier) {
        let l = loadout(t);
        let Some(s) = t.stats(l, &none).filter(|s| s.damage > 0.0 && s.hp > 0.0) else { continue };
        let Some(sh) = s.shell.map(|x| ShotShell::from(x, s.pen_near)) else { continue };
        let name = format!("{sh:?}");
        let k = names.iter().position(|n| *n == name).unwrap_or_else(|| {
            names.push(name);
            shells.push(sh);
            shells.len() - 1
        });
        tanks.push((i, l));
        shell.push(k);
    }
    let (tx, rx) = channel();
    let jobs: Vec<(Tank, Loadout)> = tanks.iter().map(|(i, l)| (db.tanks[*i].clone(), *l)).collect();
    let install = install.to_path_buf();
    std::thread::spawn(move || work(&jobs, &shells, &install, &tx));
    Work { through: vec![None; tanks.len()], tanks, shell, done: 0, rx }
}

fn work(jobs: &[(Tank, Loadout)], shells: &[ShotShell], install: &PathBuf, tx: &Sender<(usize, Option<Vec<f64>>)>) {
    let next = AtomicUsize::new(0);
    // one core stays free for the window
    let n = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 8);
    std::thread::scope(|scope| {
        for _ in 0..n {
            let (next, tx) = (&next, tx.clone());
            scope.spawn(move || {
                while let Some((k, (t, l))) = { let k = next.fetch_add(1, Ordering::Relaxed); jobs.get(k).map(|j| (k, j)) } {
                    let plates = armor::load_raw(install, t).map(|r| armor::assemble(&r, t, *l, 1.0)).unwrap_or_default();
                    let share = (!plates.is_empty()).then(|| guide::frontal_all(&plates, shells));
                    // nobody's waiting for it any more
                    if tx.send((k, share)).is_err() {
                        return;
                    }
                }
            });
        }
    });
}

impl Work {
    fn rank(&self, db: &Db) -> [Vec<Score>; 2] {
        let none = Mods::default();
        let stats: Vec<Option<Stats>> = self.tanks.iter().map(|(i, l)| db.tanks[*i].stats(*l, &none)).collect();
        [true, false].map(|armor| {
            let mut out: Vec<Score> = self.tanks.iter().map(|t| (t.0, 0.0, 0)).collect();
            for a in 0..out.len() {
                for b in a + 1..out.len() {
                    let (Some(sa), Some(sb)) = (&stats[a], &stats[b]) else { continue };
                    let through = if armor {
                        let (Some(ta), Some(tb)) = (&self.through[a], &self.through[b]) else { continue };
                        [tb[self.shell[a]], ta[self.shell[b]]]
                    } else {
                        [1.0, 1.0]
                    };
                    let won = match fight([sa, sb], through).end {
                        End::Wins(0, _) => 1.0,
                        End::Wins(..) => 0.0,
                        _ => 0.5,
                    };
                    out[a] = (out[a].0, out[a].1 + won, out[a].2 + 1);
                    out[b] = (out[b].0, out[b].1 + 1.0 - won, out[b].2 + 1);
                }
            }
            out.retain(|s| s.2 > 0);
            out.sort_by(|a, b| (b.1 / b.2 as f64).total_cmp(&(a.1 / a.2 as f64)));
            out
        })
    }
}

impl Top {
    /// Gives the tank that was clicked.
    pub fn show(&mut self, ui: &mut Ui, db: &Db, install: &Path, like: Option<u32>) -> Option<usize> {
        let tier = *self.tier.get_or_insert(like.unwrap_or(10));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Tier").weak());
            for t in 1..=10 {
                if ui.selectable_label(tier == t, roman(t)).clicked() {
                    self.tier = Some(t);
                }
            }
        });
        let tier = self.tier.unwrap_or(tier);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Type").weak());
            for (c, name) in [(None, "All"), (Some(Class::Light), "Light"), (Some(Class::Medium), "Medium"), (Some(Class::Heavy), "Heavy"), (Some(Class::TankDestroyer), "TD")] {
                ui.selectable_value(&mut self.class, c, name).on_hover_text("Still against every type");
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Count").weak());
            ui.selectable_value(&mut self.how, 0, "Front to front").on_hover_text("Only the share of shots that really goes through the other's front counts: hits spread evenly, from straight on to 20° off, at up to 100 m.");
            ui.selectable_value(&mut self.how, 1, "If every shot goes in").on_hover_text("As if nobody had armor: health, damage and reload alone.");
        });
        ui.add_space(4.0);

        let state = self.tiers.entry(tier).or_insert_with(|| Tier::Working(start(db, install, tier)));
        if let Tier::Working(w) = state {
            while let Ok((k, share)) = w.rx.try_recv() {
                w.through[k] = share;
                w.done += 1;
            }
            if w.done >= w.tanks.len() {
                *state = Tier::Done(w.rank(db));
            } else {
                let all = w.tanks.len();
                ui.label(format!("Shooting at tier {} tanks: {} of {all}", roman(tier), w.done));
                ui.add(egui::ProgressBar::new(w.done as f32 / all as f32).desired_width(320.0));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                return None;
            }
        }
        let Tier::Done(ranks) = state else { return None };
        let all = &ranks[self.how];
        let mut clicked = None;
        let width = ui.available_width().min(640.0);
        let picked = all.iter().filter(|s| self.class.is_none_or(|c| c == db.tanks[s.0].class)).take(SHOWN);
        let mut n = 0;
        for (i, won, of) in picked {
            n += 1;
            let t = &db.tanks[*i];
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(rect, 4.0, Color32::from_gray(48));
            }
            let share = won / *of as f64;
            let y = rect.center().y;
            let put = |x: f32, a: egui::Align2, s: String, size: f32, c: Color32| p.text(pos2(rect.left() + x, y), a, s, FontId::proportional(size), c);
            use egui::Align2 as A;
            put(28.0, A::RIGHT_CENTER, format!("{n}"), 16.0, if n <= 3 { garage::ORANGE } else { Color32::from_gray(150) });
            put(40.0, A::LEFT_CENTER, t.class.label().into(), 12.0, Color32::from_gray(150));
            p.with_clip_rect(Rect::from_min_max(rect.min, pos2(rect.left() + 270.0, rect.bottom()))).text(pos2(rect.left() + 90.0, y), A::LEFT_CENTER, &t.name, FontId::proportional(16.0), Color32::WHITE);
            put(width - 8.0, A::RIGHT_CENTER, format!("wins {} of {of}", (won * 2.0).round() / 2.0), 13.0, Color32::from_gray(190));
            let bar = Rect::from_min_max(pos2(rect.left() + 280.0, y - 4.0), pos2(rect.right() - 130.0, y + 4.0));
            if bar.width() > 20.0 {
                p.rect_filled(bar, 2.0, Color32::from_gray(50));
                p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * share as f32, bar.height())), 2.0, garage::GREEN);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Click to put it in the duel").clicked() {
                clicked = Some(*i);
            }
        }
        if n == 0 {
            ui.label("Nothing to rank here.");
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("Every tank of the tier against every other, one on one: top modules, no equipment, standard shell, average damage, nobody misses. A test of dueling only: it doesn't know about speed, camo, gun handling, hiding between shots or how players do in it.")
                .weak()
                .small(),
        );
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ranks what was copied, and the shares are the same as in a single duel. Needs BLITZ_PATH.
    #[test]
    fn ranks_a_tier() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let path = PathBuf::from(p);
        let db = crate::data::load(&path).unwrap();
        let mut w = start(&db, &path, 10);
        let began = std::time::Instant::now();
        while let Ok((k, s)) = w.rx.recv() {
            w.through[k] = s;
            w.done += 1;
        }
        println!("{} tanks in {:?}", w.done, began.elapsed());
        assert_eq!(w.done, w.tanks.len());
        for (d, (i, l)) in w.tanks.iter().enumerate() {
            let t = &db.tanks[*i];
            let Some(all) = &w.through[d] else { continue };
            let plates = armor::assemble(&armor::load_raw(&path, t).unwrap(), t, *l, 1.0);
            let (j, lj) = w.tanks[0];
            let s = db.tanks[j].stats(lj, &Mods::default()).unwrap();
            let one = guide::frontal(&plates, &ShotShell::from(s.shell.unwrap(), s.pen_near));
            assert!((one - all[w.shell[0]]).abs() < 1e-9, "{}: {one} and {}", t.name, all[w.shell[0]]);
        }
        let ranks = w.rank(&db);
        for r in &ranks {
            // every duel gives out exactly one win
            let (won, fought) = r.iter().fold((0.0, 0), |a, s| (a.0 + s.1, a.1 + s.2));
            assert!((won - fought as f64 / 2.0).abs() < 1e-9);
            assert!(r.windows(2).all(|w| w[0].1 / w[0].2 as f64 >= w[1].1 / w[1].2 as f64));
            println!("{:?}", r.iter().map(|s| (&db.tanks[s.0].name, s.1, s.2)).collect::<Vec<_>>());
        }
    }
}
