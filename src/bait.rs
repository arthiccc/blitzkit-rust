//! Baiting shots at a corner: rolling out from behind a wall just far enough that
//! he shoots at armor that holds, then back. Worked out from the armor alone.

use eframe::egui::{Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind, pos2, vec2};

use crate::armor::{self, Part, RawModel, ShotShell};
use crate::data::{Loadout, Tank};
use crate::guide;
use crate::raster::{self, Camera, ColorMode, Layers};

const PX: usize = 160;
/// Degrees between the angles that are tried.
pub const STEP: usize = 5;
const ANGLES: usize = 14;
/// Showing more than this (m2) doesn't make him shoot any sooner.
const PLENTY: f64 = 1.5;
/// Rolling out further than this (meters) takes too long to be a bait.
pub const FAR: f32 = 6.0;
/// Less than this (m2) isn't worth a shot to him.
const TEMPTING: f64 = 0.6;

/// What sticks out past the wall.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Shown {
    /// m2 of tank he can hit
    pub seen: f64,
    /// share of evenly spread hits on it that go in
    pub share: f64,
    /// m2 where an aimed shot goes in at least 3 times out of 4
    pub open: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Grade {
    Yes,
    Risky,
    No,
}

impl Shown {
    pub fn grade(&self) -> Grade {
        match (self.share, self.open) {
            (s, o) if s <= 0.10 && o <= 0.03 => Grade::Yes,
            (s, o) if s <= 0.30 && o <= 0.25 => Grade::Risky,
            _ => Grade::No,
        }
    }
    fn worse(self, o: Shown) -> Shown {
        Shown { seen: self.seen.min(o.seen), share: self.share.max(o.share), open: self.open.max(o.open) }
    }
}

/// The tank as he sees it at one hull angle, added up from its left and right end.
struct Look {
    /// from the first column on: (hits, hits that go in, open pixels), nose end and rear end
    sums: [Vec<[f64; 3]>; 2],
    /// where those ends are, in meters to his right of the tank's middle
    ends: [f32; 2],
    px: f32,
}

impl Look {
    fn shown(&self, rear: bool, out: f32) -> Shown {
        let sums = &self.sums[rear as usize];
        let n = ((out / self.px).round().max(0.0) as usize).min(sums.len() - 1);
        let [seen, through, open] = sums[n];
        let m2 = (self.px as f64).powi(2);
        Shown { seen: seen * m2, share: if seen > 0.0 { through / seen } else { 0.0 }, open: open * m2 }
    }
}

/// One way to do it. The hull is `angle` degrees off him, either side.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Way {
    /// back out rear first, or drive out nose first
    pub rear: bool,
    pub angle: usize,
    /// meters to roll from fully hidden
    pub drive: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Best {
    pub way: Way,
    /// with the angle up to 5 degrees wrong and 30 cm too far
    pub grade: Grade,
}

pub struct Bait {
    looks: Vec<Look>,
    /// nose first, rear first
    pub best: [Option<Best>; 2],
    /// half the hull's length and width, and the tank's height
    size: [f32; 3],
}

impl Bait {
    pub fn new(raw: &RawModel, t: &Tank, l: Loadout, s: &ShotShell, armor_f: f32) -> Option<Bait> {
        let gun = t.turrets.get(l.turret)?.guns.get(l.gun)?;
        let plain = armor::assemble(raw, t, l, armor_f);
        let (mut top, mut wide, mut half) = (0f32, 0f32, [0f32; 2]);
        for p in plain.iter().filter(|p| !matches!(p.part, Part::Gun | Part::Barrel)) {
            for v in p.v {
                top = top.max(v[1]);
                wide = wide.max(v[0].hypot(v[2]));
                if p.part != Part::Turret {
                    half = [half[0].max(v[2].abs()), half[1].max(v[0].abs())];
                }
            }
        }
        if wide <= 0.0 {
            return None;
        }
        let px = 2.0 * wide / PX as f32;
        let looks = (0..ANGLES)
            .map(|k| {
                let h = (k * STEP) as f32;
                // the turret stays on him, as far as it goes
                let (_, turn) = gun.limit(0.0, h, (0.0, 0.0));
                let mut p = plain.clone();
                guide::aim(&mut p, t, l, 0.0, turn);
                let cam = Camera { yaw: (180.0 + h).to_radians(), pitch: 0.02, dist: 60.0, target: [0.0, top / 2.0, 0.0], fov: 2.0 * (wide / 60.0).atan() };
                let f = raster::render(&p, &cam, PX, PX, s, ColorMode::Penetration, Layers { primary: true, spaced: true });
                let chance = f.chances(&p, s);
                // tracks and skirts with nothing behind them take the shot too, the mantlet does as well
                let hit: Vec<bool> = (0..PX * PX).map(|i| f.primary[i] >= 0 || f.spaced[i] >= 0 || f.tz[i].is_finite()).collect();
                look(&chance, &hit, px)
            })
            .collect();
        let mut out = Bait { looks, best: [None; 2], size: [half[0], half[1], top] };
        out.best = [false, true].map(|r| out.find(r));
        Some(out)
    }

    /// How far it sticks out sideways after rolling this far.
    fn out(way: Way) -> f32 {
        way.drive * (way.angle as f32).to_radians().sin()
    }

    pub fn shown(&self, way: Way) -> Shown {
        self.looks[(way.angle / STEP).min(ANGLES - 1)].shown(way.rear, Self::out(way))
    }

    /// He's rarely at exactly that angle, and nobody stops to the centimeter.
    pub fn worst(&self, way: Way) -> Shown {
        let mut w = self.shown(way);
        let seen = w.seen;
        for angle in [way.angle.saturating_sub(STEP), way.angle, way.angle + STEP] {
            for more in [0.0, 0.3] {
                w = w.worse(self.shown(Way { angle, drive: way.drive + more, ..way }));
            }
        }
        Shown { seen, ..w }
    }

    fn find(&self, rear: bool) -> Option<Best> {
        let mut best: Option<(f64, Best)> = None;
        for k in 2..ANGLES - 1 {
            for d in 5..=(FAR * 10.0) as usize {
                let way = Way { rear, angle: k * STEP, drive: d as f32 / 10.0 };
                let w = self.worst(way);
                if w.seen < TEMPTING {
                    continue;
                }
                let grade = w.grade();
                // when it holds: show him enough without a long drive. when it doesn't: the least bad
                let score = match grade {
                    Grade::Yes => 10.0 + w.seen.min(PLENTY) - way.drive as f64 * 0.3,
                    _ => -w.share - w.open / w.seen + if grade == Grade::Risky { 5.0 } else { 0.0 },
                };
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, Best { way, grade }));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The better of the two ways, the rear one when they're as good.
    pub fn pick(&self) -> Option<Best> {
        self.best.into_iter().flatten().min_by_key(|b| (b.grade, !b.way.rear))
    }

    /// How far it can roll out at this angle before it stops holding, none if that's never.
    pub fn limit(&self, way: Way) -> Option<f32> {
        let holds = |d: f32| self.shown(Way { drive: d, ..way }).grade() == Grade::Yes;
        (1..=(FAR * 10.0) as usize).map(|d| d as f32 / 10.0).find(|d| !holds(*d))
    }

    /// His view with the tank `rolled` meters out: the camera, and the wall's edge in
    /// meters to his right of its middle. `aspect` is the picture's width over its height.
    pub fn view(&self, way: Way, rolled: f32, aspect: f32) -> (Camera, f32) {
        let h = (way.angle as f32).to_radians();
        let look = &self.looks[(way.angle / STEP).min(ANGLES - 1)];
        let end = look.ends[way.rear as usize];
        // his right, and the way the tank rolls. the nose points at -Z
        let right = [-h.cos(), 0.0, h.sin()];
        let go = if way.rear { 1.0 } else { -1.0 };
        // the camera stands still, with room for what comes out and most of what stays behind the wall
        let whole = (look.ends[1] - look.ends[0]).abs();
        let out = Self::out(way);
        let half = (out + whole * 0.6) / 2.0 * 1.1;
        let middle = end + go * (out * 1.12 - half);
        let target = [right[0] * middle, self.size[2] * 0.5, right[2] * middle - go * rolled];
        let fov = 2.0 * ((self.size[2] * 0.95).max(half / aspect.max(0.1)) / 40.0).atan();
        (Camera { yaw: std::f32::consts::PI + h, pitch: 0.02, dist: 40.0, target, fov }, end - middle)
    }

    /// Seen from above, with him at the bottom.
    pub fn map(&self, p: &Painter, area: Rect, way: Way, rolled: f32) {
        let gray = Color32::from_gray(150);
        p.rect(area, 4.0, Color32::from_black_alpha(130), Stroke::new(1.0, Color32::from_gray(70)), StrokeKind::Inside);
        let p = p.with_clip_rect(area.shrink(1.0));
        let h = (way.angle as f32).to_radians();
        let go = if way.rear { 1.0 } else { -1.0 };
        let end = self.looks[(way.angle / STEP).min(ANGLES - 1)].ends[way.rear as usize];
        let [long, wide, _] = self.size;
        // how much room it needs toward him and sideways, half of it each
        let (deep, across) = (long * h.cos() + wide * h.sin(), long * h.sin() + wide * h.cos());
        let (back, out) = (way.drive * h.cos(), Self::out(way));
        let m = ((area.height() - 62.0) / (2.0 * deep + back)).min((area.width() - 16.0) / (2.0 * across + out).max(long * 2.0));
        let edge = area.center().x + go * (across - out / 2.0) * m;
        // toward him is down
        let nose = vec2(-h.sin(), h.cos());
        let side = vec2(nose.y, -nose.x);
        // nose first it comes toward him, so it starts further back and passes the wall
        let front = area.bottom() - 40.0;
        let start = pos2(edge - end * m, front - 4.0 - (deep + if way.rear { 0.0 } else { back }) * m);
        let mid = start - nose * go * rolled * m;
        let at = |a: f32, b: f32| mid + nose * a * long * m + side * b * wide * m;
        let far = if way.rear { area.left() } else { area.right() };
        p.rect_filled(Rect::from_two_pos(pos2(edge, front), pos2(far, front + 8.0)), 0.0, Color32::from_gray(105));
        p.add(eframe::egui::Shape::convex_polygon(vec![at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)], Color32::from_rgb(62, 84, 108), Stroke::new(1.0, Color32::from_rgb(120, 170, 220))));
        // the nose, and which way it goes first
        p.line_segment([at(1.0, -1.0), at(1.0, 1.0)], Stroke::new(3.0, crate::garage::ORANGE));
        p.arrow(mid, nose * -go * long * 0.75 * m, Stroke::new(1.5, Color32::WHITE));
        let him = pos2(edge, area.bottom() - 11.0);
        p.extend(eframe::egui::Shape::dashed_line(&[him - vec2(0.0, 9.0), pos2(edge, area.top())], Stroke::new(1.0, crate::garage::RED), 4.0, 4.0));
        p.text(him, Align2::CENTER_CENTER, "enemy", FontId::proportional(12.0), crate::garage::RED);
        p.text(area.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, "from above", FontId::proportional(11.0), gray);
    }
}

/// Adds a picture up column by column from both ends. The nose is on his left.
fn look(chance: &[f32], hit: &[bool], px: f32) -> Look {
    // the shell lands within 15 cm of where he aims
    let blur = ((0.15 / px).round() as usize).max(1);
    let mut sum = vec![0f64; (PX + 1) * (PX + 1)];
    for y in 0..PX {
        let mut row = 0f64;
        for x in 0..PX {
            row += chance[y * PX + x] as f64;
            sum[(y + 1) * (PX + 1) + x + 1] = sum[y * (PX + 1) + x + 1] + row;
        }
    }
    let at = |x: usize, y: usize| sum[y * (PX + 1) + x];
    let cols: Vec<[f64; 3]> = (0..PX)
        .map(|x| {
            let mut c = [0f64; 3];
            for y in 0..PX {
                if !hit[y * PX + x] {
                    continue;
                }
                let (x0, y0, x1, y1) = (x.saturating_sub(blur), y.saturating_sub(blur), (x + blur + 1).min(PX), (y + blur + 1).min(PX));
                let mean = (at(x1, y1) + at(x0, y0) - at(x1, y0) - at(x0, y1)) / ((2 * blur + 1) as f64).powi(2);
                c = [c[0] + 1.0, c[1] + chance[y * PX + x] as f64, c[2] + (mean >= 0.75) as u32 as f64];
            }
            c
        })
        .collect();
    let first = cols.iter().position(|c| c[0] > 0.0).unwrap_or(0);
    let last = cols.iter().rposition(|c| c[0] > 0.0).unwrap_or(PX - 1);
    let add = |it: &mut dyn Iterator<Item = &[f64; 3]>| {
        let mut all = vec![[0f64; 3]];
        for c in it {
            let l = all[all.len() - 1];
            all.push(std::array::from_fn(|k| l[k] + c[k]));
        }
        all
    };
    let meters = |x: usize| (x as f32 - PX as f32 / 2.0) * px;
    Look { sums: [add(&mut cols[first..=last].iter()), add(&mut cols[first..=last].iter().rev())], ends: [meters(first), meters(last + 1)], px }
}

/// Meters rolled out this many seconds in: hidden for a moment, out, back.
pub fn roll(time: f32, drive: f32) -> f32 {
    let (hide, go) = (0.5, (drive * 0.9).max(1.6));
    let t = time % (hide + go);
    if t < hide { 0.0 } else { drive * (1.0 - ((t - hide) / go * std::f32::consts::TAU).cos()) / 2.0 }
}

impl Way {
    pub fn say(&self) -> String {
        let how = if self.rear { "Back out rear first" } else { "Drive out nose first" };
        let back = if self.rear { "forward" } else { "back" };
        format!("{how}, hull {}° off him, about {:.1} m, then {back} behind the wall", self.angle, self.drive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_from_both_ends() {
        // a block 20 columns wide and 50 rows tall, its right half open
        let (mut chance, mut hit) = (vec![0f32; PX * PX], vec![false; PX * PX]);
        for y in 50..100 {
            for x in 60..80 {
                hit[y * PX + x] = true;
                chance[y * PX + x] = (x >= 70) as u32 as f32;
            }
        }
        let l = look(&chance, &hit, 0.1);
        assert_eq!(l.ends, [-2.0, 0.0]);
        let nose = l.shown(false, 0.8);
        assert!((nose.seen - 4.0).abs() < 1e-3 && nose.share == 0.0 && nose.open == 0.0, "{nose:?}");
        assert_eq!(nose.grade(), Grade::Yes);
        assert_eq!(l.shown(true, 0.8).grade(), Grade::No);
        assert!((l.shown(false, 9.0).share - 0.5).abs() < 1e-6);
        assert_eq!(l.shown(true, 0.0), Shown::default());
    }

    #[test]
    fn rolls_out_and_back() {
        assert_eq!(roll(0.2, 3.0), 0.0);
        let most = (0..400).map(|k| roll(k as f32 * 0.01, 3.0)).fold(0.0, f32::max);
        assert!((most - 3.0).abs() < 0.01);
    }

    /// Prints what every copied tank should do. Needs BLITZ_PATH.
    #[test]
    fn real_tanks() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let path = std::path::PathBuf::from(p);
        let db = crate::data::load(&path).unwrap();
        for t in &db.tanks {
            let (l, Ok(raw)) = (t.top_loadout(), armor::load_raw(&path, t)) else { continue };
            let Some(sh) = t.turrets.get(l.turret).and_then(|x| x.guns.get(l.gun)).and_then(|g| g.shells.first()) else { continue };
            let began = std::time::Instant::now();
            let Some(b) = Bait::new(&raw, t, l, &ShotShell::from(sh, sh.pen_near), 1.0) else { continue };
            println!("{} vs {:.0} mm, {:?}", t.name, sh.pen_near, began.elapsed());
            for x in b.best.into_iter().flatten() {
                assert!(x.way.drive <= FAR && b.shown(x.way).seen >= TEMPTING);
                println!("  {:?} {} | {:?} limit {:?}", x.grade, x.way.say(), b.shown(x.way), b.limit(x.way));
            }
            for a in (10..=60).step_by(10) {
                println!("  {a}: {:?}", [false, true].map(|rear| [1.0, 2.0, 3.0, 5.0].map(|drive| { let s = b.shown(Way { rear, angle: a, drive }); format!("{:.1}m2 {:.0}% {:.2}", s.seen, s.share * 100.0, s.open) })));
            }
        }
    }
}
