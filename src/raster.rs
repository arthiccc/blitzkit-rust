//! A small CPU rasterizer for the armor view. It keeps a per-pixel triangle id
//! so hovering can tell exactly which plate is under the mouse.

use eframe::egui::{Color32, ColorImage};

use crate::armor::{Part, Plate, PlateHit, ShotShell, cross, dot, normalize, plate_hit, scale, shot_past_barrel, sub};

#[derive(Clone, Copy, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub target: [f32; 3],
    pub fov: f32,
}

impl Camera {
    pub fn eye(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        [self.target[0] + self.dist * cp * sy, self.target[1] + self.dist * sp, self.target[2] + self.dist * cp * cy]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    /// how likely the chosen shell is to get through
    Penetration,
    /// armor the shell has to beat at this angle, against its penetration
    Heat,
    /// plain thickness, thin = blue, thick = red
    Thickness,
}

/// Which layers to draw. Hidden ones still count in the math.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layers {
    pub primary: bool,
    pub spaced: bool,
}

pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub image: ColorImage,
    pub primary: Vec<i32>,
    pub spaced: Vec<i32>,
    pub pz: Vec<f32>,
    pub sz: Vec<f32>,
    pub hits: Vec<PlateHit>,
    /// distance to the barrel, infinite where it isn't
    pub bz: Vec<f32>,
    /// its armor
    barrel: f32,
}

/// What the gun barrel does for the tank from one view.
#[derive(Clone, Copy, Default, Debug)]
pub struct Block {
    /// share of the visible armor behind the barrel
    pub covers: f64,
    /// of the shots that would go in without it and hit it first, how many it stops
    pub stops: f64,
    /// shots it stops, out of all shots at the visible armor
    pub saved: f64,
    /// where the shots it stops were headed: upper hull, lower hull, turret
    pub saves: [f64; 3],
}

impl Frame {
    /// Average penetration chance over the visible armor, for (whole tank, turret).
    /// The gun is left out: its barrel would count as armor.
    pub fn through(&self, plates: &[Plate], s: &ShotShell) -> (Option<f64>, Option<f64>) {
        let (mut all, mut tur) = ((0.0, 0u32), (0.0, 0u32));
        for y in 0..self.h {
            for x in 0..self.w {
                let Some((Some(p), sp, gap)) = self.pick(x, y) else { continue };
                if plates[p].part == Part::Gun {
                    continue;
                }
                let (chance, _) = shot_past_barrel(&self.hits[p], plates[p].thickness, sp.map(|k| (&self.hits[k], gap)), self.barrel_at(x, y), s);
                all = (all.0 + chance as f64, all.1 + 1);
                if plates[p].part == Part::Turret {
                    tur = (tur.0 + chance as f64, tur.1 + 1);
                }
            }
        }
        let avg = |(sum, n): (f64, u32)| (n > 0).then(|| sum / n as f64);
        (avg(all), avg(tur))
    }

    /// (barrel armor, meters to what's behind it) when the barrel is in front at a pixel
    pub fn barrel_at(&self, x: usize, y: usize) -> Option<(f32, f32)> {
        let i = y * self.w + x;
        let (b, next) = (self.bz[i], self.pz[i].min(self.sz[i]));
        (b.is_finite() && b <= next).then(|| (self.barrel, if next.is_finite() { next - b } else { 0.0 }))
    }

    pub fn block(&self, plates: &[Plate], s: &ShotShell) -> Block {
        let (mut all, mut covered, mut would, mut stopped) = (0u32, 0u32, 0.0, 0.0);
        let mut saves = [0.0; 3];
        for y in 0..self.h {
            for x in 0..self.w {
                let Some((Some(p), sp, gap)) = self.pick(x, y) else { continue };
                all += 1;
                let Some(b) = self.barrel_at(x, y) else { continue };
                covered += 1;
                let (h, t, sp) = (&self.hits[p], plates[p].thickness, sp.map(|k| (&self.hits[k], gap)));
                let (without, _) = shot_past_barrel(h, t, sp, None, s);
                let (with, _) = shot_past_barrel(h, t, sp, Some(b), s);
                would += without as f64;
                let saved = (without - with).max(0.0) as f64;
                stopped += saved;
                // plates are one-sided enough here: what faces the enemy and leans down is the lower plate
                let n = plates[p].normal;
                let down = if n[2] > 0.0 { n[1] > 0.0 } else { n[1] < 0.0 };
                saves[if plates[p].part != Part::Hull { 2 } else { down as usize }] += saved;
            }
        }
        let part = |v: f64, of: f64| if of > 0.0 { v / of } else { 0.0 };
        Block { covers: part(covered as f64, all as f64), stops: part(stopped, would), saved: part(stopped, all as f64), saves: saves.map(|v| part(v, stopped)) }
    }

    /// (primary plate, spaced plate in front of it, gap in meters) at a pixel
    pub fn pick(&self, x: usize, y: usize) -> Option<(Option<usize>, Option<usize>, f32)> {
        if x >= self.w || y >= self.h {
            return None;
        }
        let i = y * self.w + x;
        let p = (self.primary[i] >= 0).then_some(self.primary[i] as usize);
        let s = (self.spaced[i] >= 0 && (p.is_none() || self.sz[i] < self.pz[i])).then_some(self.spaced[i] as usize);
        if p.is_none() && s.is_none() {
            return None;
        }
        Some((p, s, if p.is_some() && s.is_some() { self.pz[i] - self.sz[i] } else { 0.0 }))
    }
}

pub fn render(
    plates: &[Plate],
    cam: &Camera,
    w: usize,
    h: usize,
    s: &ShotShell,
    mode: ColorMode,
    show: Layers,
) -> Frame {
    let n = w * h;
    let mut primary = vec![-1i32; n];
    let mut spaced = vec![-1i32; n];
    let mut pinv = vec![0f32; n]; // 1/z, bigger is closer
    let mut sinv = vec![0f32; n];
    let mut barrel = vec![-1i32; n];
    let mut binv = vec![0f32; n];

    let eye = cam.eye();
    let fwd = normalize(sub(cam.target, eye));
    let right = normalize(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    let focal = (h as f32 / 2.0) / (cam.fov / 2.0).tan();
    let near = 0.05;

    // per-plate impact angle (view ray to the plate's center)
    let hits: Vec<PlateHit> = plates
        .iter()
        .map(|p| {
            let c = scale([p.v[0][0] + p.v[1][0] + p.v[2][0], p.v[0][1] + p.v[1][1] + p.v[2][1], p.v[0][2] + p.v[1][2] + p.v[2][2]], 1.0 / 3.0);
            let dir = normalize(sub(c, eye));
            let angle = dot(p.normal, dir).abs().clamp(0.0, 1.0).acos();
            plate_hit(p.thickness, angle, s)
        })
        .collect();

    for (id, p) in plates.iter().enumerate() {
        let mut sv = [[0f32; 3]; 3]; // screen x, y, 1/z
        let mut behind = false;
        for k in 0..3 {
            let d = sub(p.v[k], eye);
            let z = dot(d, fwd);
            if z < near {
                behind = true;
                break;
            }
            sv[k] = [w as f32 / 2.0 + dot(d, right) / z * focal, h as f32 / 2.0 - dot(d, up) / z * focal, 1.0 / z];
        }
        if behind {
            continue;
        }
        let area = edge(sv[0], sv[1], sv[2]);
        if area.abs() < 1e-6 {
            continue;
        }
        let minx = sv.iter().map(|v| v[0]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let maxx = sv.iter().map(|v| v[0]).fold(f32::MIN, f32::max).ceil().min(w as f32 - 1.0) as isize;
        let miny = sv.iter().map(|v| v[1]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let maxy = sv.iter().map(|v| v[1]).fold(f32::MIN, f32::max).ceil().min(h as f32 - 1.0) as isize;
        if maxx < 0 || maxy < 0 {
            continue;
        }
        let (buf, zbuf) = match (p.part, p.spaced) {
            (Part::Barrel, _) => (&mut barrel, &mut binv),
            (_, true) => (&mut spaced, &mut sinv),
            _ => (&mut primary, &mut pinv),
        };
        for y in miny..=maxy as usize {
            for x in minx..=maxx as usize {
                let pt = [x as f32 + 0.5, y as f32 + 0.5, 0.0];
                let w0 = edge(sv[1], sv[2], pt) / area;
                let w1 = edge(sv[2], sv[0], pt) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let inv = w0 * sv[0][2] + w1 * sv[1][2] + w2 * sv[2][2];
                let i = y * w + x;
                if inv > zbuf[i] {
                    zbuf[i] = inv;
                    buf[i] = id as i32;
                }
            }
        }
    }

    let pz: Vec<f32> = pinv.iter().map(|v| if *v > 0.0 { 1.0 / v } else { f32::INFINITY }).collect();
    let sz: Vec<f32> = sinv.iter().map(|v| if *v > 0.0 { 1.0 / v } else { f32::INFINITY }).collect();

    let bz: Vec<f32> = binv.iter().map(|v| if *v > 0.0 { 1.0 / v } else { f32::INFINITY }).collect();
    let barrel_mm = plates.iter().find(|p| p.part == Part::Barrel).map(|p| p.thickness).unwrap_or(0.0);
    let max_thick = plates.iter().filter(|p| !p.spaced).map(|p| p.thickness).fold(1.0, f32::max);
    let light = |id: usize| -> f32 { 0.55 + 0.45 * hits[id].angle.cos() };
    let mut pixels = vec![Color32::from_rgb(22, 25, 30); n];
    for i in 0..n {
        let p = (primary[i] >= 0).then_some(primary[i] as usize);
        let sp = (spaced[i] >= 0 && sz[i] < pz[i]).then_some(spaced[i] as usize);
        let mut c: Option<[f32; 3]> = None;
        let next = pz[i].min(sz[i]);
        let past = (bz[i].is_finite() && bz[i] <= next).then(|| (barrel_mm, if next.is_finite() { next - bz[i] } else { 0.0 }));
        if let Some(p) = p.filter(|_| show.primary) {
            let rgb = match mode {
                ColorMode::Penetration => {
                    let gap = if sp.is_some() { pz[i] - sz[i] } else { 0.0 };
                    let spaced_hit = sp.map(|j| (&hits[j], gap));
                    let (chance, splash) = shot_past_barrel(&hits[p], plates[p].thickness, spaced_hit, past, s);
                    pen_color(chance, splash, &hits[p], sp.is_some() || past.is_some(), s.ricochet)
                }
                ColorMode::Heat => match to_beat(&hits[p], sp.map(|j| &hits[j]), past.map(|b| b.0)) {
                    Some(mm) => heat_color(mm / s.pen.max(1.0)),
                    None => BOUNCE,
                },
                ColorMode::Thickness => heat(plates[p].thickness / max_thick),
            };
            c = Some(scale(rgb, light(p)));
        }
        if let (Some(j), true) = (sp, show.spaced) {
            let steel = scale([0.62, 0.68, 0.82], light(j));
            c = Some(match c {
                Some(under) => mix(under, steel, 0.55),
                None => steel,
            });
        }
        // the barrel is see-through, tinted like brass, so the result behind it shows
        if past.is_some() {
            let brass = scale([0.95, 0.80, 0.45], 0.45 + 0.55 * hits[barrel[i] as usize].angle.cos());
            c = Some(match c {
                Some(under) => mix(under, brass, 0.38),
                None => brass,
            });
        }
        if let Some(c) = c {
            pixels[i] = Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
        }
    }

    // dark outlines where one plate meets another, so plates read as plates
    let key = |i: usize| -> i64 {
        let id = if bz[i].is_finite() && bz[i] <= pz[i].min(sz[i]) {
            barrel[i]
        } else if show.spaced && spaced[i] >= 0 && sz[i] < pz[i] {
            spaced[i]
        } else if show.primary {
            primary[i]
        } else {
            -1
        };
        if id < 0 { -1 } else { plates[id as usize].part as i64 * 100_000 + plates[id as usize].armor_id as i64 }
    };
    let mut outline = vec![false; n];
    for y in 0..h.saturating_sub(1) {
        for x in 0..w.saturating_sub(1) {
            let i = y * w + x;
            let k = key(i);
            if k != key(i + 1) || k != key(i + w) {
                outline[i] = true;
            }
        }
    }
    for i in 0..n {
        if outline[i] {
            let c = pixels[i];
            pixels[i] = Color32::from_rgb(c.r() / 3, c.g() / 3, c.b() / 3);
        }
    }

    Frame { w, h, image: ColorImage::new([w, h], pixels), primary, spaced, pz, sz, hits, bz, barrel: barrel_mm }
}

fn edge(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// BlitzKit's "advanced" highlight: red = no pen, green = pen, magenta = ricochet,
/// orange = HE splash damage, cyan tint = overmatch on an angle that could bounce.
pub fn pen_color(chance: f32, splash: f32, hit: &PlateHit, under_spaced: bool, ricochet_angle: f32) -> [f32; 3] {
    let mut base = [1.0, splash * 0.392, 0.0];
    if hit.ricochet && !under_spaced {
        base = [1.0, base[1], 1.0];
    }
    let pen = if hit.three_cal && hit.angle >= ricochet_angle { [0.0, 1.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let falling = 1.0 - chance * chance;
    let gaining = 1.0 - (chance - 1.0) * (chance - 1.0);
    let c = [
        falling * base[0] + gaining * pen[0],
        falling * base[1] + gaining * pen[1],
        falling * base[2] + gaining * pen[2],
    ];
    // tone it down a little for a dark UI
    [c[0].min(1.0) * 0.85, c[1].min(1.0) * 0.85, c[2].min(1.0) * 0.85]
}

/// Millimeters the shell has to get through, spaced plate included. None = it bounces.
pub fn to_beat(primary: &PlateHit, spaced: Option<&PlateHit>, barrel: Option<f32>) -> Option<f32> {
    match spaced {
        s if barrel.is_some() => Some(primary.effective + s.map(|s| s.effective).unwrap_or(0.0) + barrel.unwrap_or(0.0)),
        None if primary.ricochet => None,
        Some(s) if s.ricochet => None,
        s => Some(primary.effective + s.map(|s| s.effective).unwrap_or(0.0)),
    }
}

pub const BOUNCE: [f32; 3] = [0.80, 0.20, 0.85];

/// Heatmap color for armor / penetration: blue is far too thin, yellow is a
/// coin flip, dark red is double what the shell can do.
pub fn heat_color(ratio: f32) -> [f32; 3] {
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.0, [0.16, 0.34, 0.85]),
        (0.5, [0.15, 0.70, 0.75]),
        (0.85, [0.25, 0.78, 0.30]),
        (1.0, [0.98, 0.88, 0.25]),
        (1.2, [0.93, 0.33, 0.16]),
        (2.0, [0.42, 0.04, 0.06]),
    ];
    let r = ratio.clamp(0.0, 2.0);
    let k = STOPS.windows(2).position(|w| r <= w[1].0).unwrap_or(4);
    let ((a, ca), (b, cb)) = (STOPS[k], STOPS[k + 1]);
    mix(ca, cb, (r - a) / (b - a))
}

/// blue (thin) -> green -> yellow -> red (thick)
pub fn heat(t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let stops = [[0.20, 0.35, 0.85], [0.20, 0.75, 0.40], [0.95, 0.85, 0.25], [0.90, 0.25, 0.20]];
    let x = t * 3.0;
    let k = (x.floor() as usize).min(2);
    mix(stops[k], stops[k + 1], x - k as f32)
}
