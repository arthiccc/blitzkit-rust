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

    /// Moves the eye up or down to a height above the ground, still looking at the same spot.
    pub fn eye_at(&mut self, height: f32) {
        self.pitch = ((height - self.target[1]) / self.dist).clamp(-0.95, 0.95).asin();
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
    /// distance to the nearest track or wheel, infinite where there's none
    pub tz: Vec<f32>,
    /// armor of the barrel and the tracks
    barrel: f32,
    track: f32,
}

/// What a barrel and a track in front take off a shell: (armor, meters to the next plate).
fn in_the_way(bz: f32, tz: f32, pz: f32, sz: f32, barrel: f32, track: f32) -> Option<(f32, f32)> {
    let next = pz.min(sz);
    let b = bz.is_finite() && bz <= next;
    // a track can also sit behind a side skirt
    let t = tz.is_finite() && tz <= pz;
    let first = if b { bz } else { f32::INFINITY }.min(if t { tz } else { f32::INFINITY });
    let gap = if next.is_finite() { (next - first).max(0.0) } else { 0.0 };
    (b || t).then(|| (if b { barrel } else { 0.0 } + if t { track } else { 0.0 }, gap))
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
    /// Penetration chance at every pixel, 0 where a shell would miss.
    pub fn chances(&self, plates: &[Plate], s: &ShotShell) -> Vec<f32> {
        (0..self.primary.len())
            .map(|i| {
                let (x, y) = (i % self.w, i / self.w);
                let Some((Some(p), sp, gap)) = self.pick(x, y) else { return 0.0 };
                if plates[p].part == Part::Gun {
                    return 0.0;
                }
                shot_past_barrel(&self.hits[p], plates[p].thickness, sp.map(|k| (&self.hits[k], gap)), self.past(x, y), s).0
            })
            .collect()
    }

    /// Average penetration chance over the visible armor, for (whole tank, turret).
    /// The gun is left out: its barrel would count as armor.
    pub fn through(&self, plates: &[Plate], s: &ShotShell) -> (Option<f64>, Option<f64>) {
        // with nothing in front, every pixel of a plate has the same chance
        let plain: Vec<f32> = plates.iter().zip(&self.hits).map(|(p, h)| shot_past_barrel(h, p.thickness, None, None, s).0).collect();
        let (mut all, mut tur) = ((0.0, 0u32), (0.0, 0u32));
        for i in 0..self.primary.len() {
            if self.primary[i] < 0 {
                continue;
            }
            let p = self.primary[i] as usize;
            if plates[p].part == Part::Gun {
                continue;
            }
            let chance = if self.spaced[i] < 0 && self.bz[i] == f32::INFINITY && self.tz[i] == f32::INFINITY {
                plain[p]
            } else {
                let (x, y) = (i % self.w, i / self.w);
                let Some((_, sp, gap)) = self.pick(x, y) else { continue };
                shot_past_barrel(&self.hits[p], plates[p].thickness, sp.map(|k| (&self.hits[k], gap)), self.past(x, y), s).0
            };
            all = (all.0 + chance as f64, all.1 + 1);
            if plates[p].part == Part::Turret {
                tur = (tur.0 + chance as f64, tur.1 + 1);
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

    /// (track armor, meters to what's behind it) when a track is in front of the hull at a pixel
    pub fn track_at(&self, x: usize, y: usize) -> Option<(f32, f32)> {
        let i = y * self.w + x;
        in_the_way(f32::INFINITY, self.tz[i], self.pz[i], self.sz[i], self.barrel, self.track)
    }

    /// The barrel and the track in front at a pixel, together.
    pub fn past(&self, x: usize, y: usize) -> Option<(f32, f32)> {
        let i = y * self.w + x;
        in_the_way(self.bz[i], self.tz[i], self.pz[i], self.sz[i], self.barrel, self.track)
    }

    pub fn block(&self, plates: &[Plate], s: &ShotShell) -> Block {
        let (mut all, mut covered, mut would, mut stopped) = (0u32, 0u32, 0.0, 0.0);
        let mut saves = [0.0; 3];
        for y in 0..self.h {
            for x in 0..self.w {
                let i = y * self.w + x;
                if self.primary[i] < 0 {
                    continue;
                }
                all += 1;
                if self.bz[i] == f32::INFINITY {
                    continue;
                }
                let (Some((Some(p), sp, gap)), Some(_)) = (self.pick(x, y), self.barrel_at(x, y)) else { continue };
                covered += 1;
                let (h, t, sp) = (&self.hits[p], plates[p].thickness, sp.map(|k| (&self.hits[k], gap)));
                let (without, _) = shot_past_barrel(h, t, sp, self.track_at(x, y), s);
                let (with, _) = shot_past_barrel(h, t, sp, self.past(x, y), s);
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

/// A plate on screen: corners, box and the size it's divided by.
struct Tri {
    id: usize,
    v: [[f32; 3]; 3],
    area: f32,
    x: (usize, usize),
    y: (usize, usize),
    layer: Layer,
}

#[derive(Clone, Copy, PartialEq)]
enum Layer {
    Primary,
    Spaced,
    Barrel,
    Track,
}

/// Threads worth using for a picture this big. Small ones (the guide draws many) stay on one.
pub(crate) fn threads(pixels: usize) -> usize {
    if pixels < 150_000 {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
}

/// Runs jobs side by side, the last one on this thread.
pub(crate) fn side_by_side<J: Send>(mut jobs: Vec<J>, work: impl Fn(J) + Sync) {
    let mine = jobs.pop();
    std::thread::scope(|scope| {
        for j in jobs {
            let work = &work;
            scope.spawn(move || work(j));
        }
        if let Some(j) = mine {
            work(j);
        }
    });
}

/// The rows one thread fills in.
struct Band<'a> {
    top: usize,
    primary: &'a mut [i32],
    spaced: &'a mut [i32],
    pz: &'a mut [f32],
    sz: &'a mut [f32],
    bz: &'a mut [f32],
    tz: &'a mut [f32],
    keys: &'a mut [i32],
    pixels: &'a mut [Color32],
}

// a whole 3d renderer on the cpu, because i looked at the gpu and chose violence.
// no shaders were harmed. several triangles were.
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

    let mut tris = Vec::with_capacity(plates.len());
    'plates: for (id, p) in plates.iter().enumerate() {
        let mut v = [[0f32; 3]; 3]; // screen x, y, 1/z
        for k in 0..3 {
            let d = sub(p.v[k], eye);
            let z = dot(d, fwd);
            if z < near {
                continue 'plates;
            }
            v[k] = [w as f32 / 2.0 + dot(d, right) / z * focal, h as f32 / 2.0 - dot(d, up) / z * focal, 1.0 / z];
        }
        let area = edge(v[0], v[1], v[2]);
        if area.abs() < 1e-6 {
            continue;
        }
        let range = |k: usize, size: usize| {
            let lo = v.iter().map(|v| v[k]).fold(f32::MAX, f32::min).floor().max(0.0);
            let hi = v.iter().map(|v| v[k]).fold(f32::MIN, f32::max).ceil().min(size as f32 - 1.0);
            (hi >= lo).then_some((lo as usize, hi as usize))
        };
        let (Some(x), Some(y)) = (range(0, w), range(1, h)) else { continue };
        let layer = match (p.part, p.spaced) {
            (Part::Barrel, _) => Layer::Barrel,
            (Part::Track, _) => Layer::Track,
            (_, true) => Layer::Spaced,
            _ => Layer::Primary,
        };
        tris.push(Tri { id, v, area, x, y, layer });
    }

    let barrel_mm = plates.iter().find(|p| p.part == Part::Barrel).map(|p| p.thickness).unwrap_or(0.0);
    let track_mm = plates.iter().find(|p| p.part == Part::Track).map(|p| p.thickness).unwrap_or(0.0);
    let max_thick = plates.iter().filter(|p| !p.spaced).map(|p| p.thickness).fold(1.0, f32::max);
    let lights: Vec<f32> = hits.iter().map(|h| 0.55 + 0.45 * h.angle.cos()).collect();
    let light = |id: usize| lights[id];
    // color of a plate, given the spaced plate (and gap) and the barrel in front of it
    let color = |p: usize, sp: Option<(usize, f32)>, past: Option<(f32, f32)>| -> [f32; 3] {
        let rgb = match mode {
            ColorMode::Penetration => {
                let (chance, splash) = shot_past_barrel(&hits[p], plates[p].thickness, sp.map(|(j, gap)| (&hits[j], gap)), past, s);
                pen_color(chance, splash, &hits[p], sp.is_some() || past.is_some(), s.ricochet)
            }
            ColorMode::Heat => match to_beat(&hits[p], sp.map(|(j, _)| &hits[j]), past) {
                Some(mm) => heat_color(mm / s.pen.max(1.0)),
                None => BOUNCE,
            },
            ColorMode::Thickness => heat(plates[p].thickness / max_thick),
        };
        scale(rgb, light(p))
    };
    let paint = |c: [f32; 3]| Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
    // most pixels have nothing in front, so those colors are worked out once per plate
    let plain: Vec<Color32> = (0..plates.len()).map(|p| paint(color(p, None, None))).collect();
    // the same goes for plates behind a track, unless the distance matters (HEAT and HE)
    let flat = track_mm > 0.0 && (!s.explosive || mode != ColorMode::Penetration);
    let under_track: Vec<[f32; 3]> = if flat { (0..plates.len()).map(|p| color(p, None, Some((track_mm, 0.0)))).collect() } else { vec![] };
    let group: Vec<i32> = plates.iter().map(|p| p.part as i32 * 100_000 + p.armor_id as i32).collect();

    let mut primary = vec![-1i32; n];
    let mut spaced = vec![-1i32; n];
    let mut pz = vec![0f32; n];
    let mut sz = vec![0f32; n];
    let mut bz = vec![0f32; n];
    let mut tz = vec![0f32; n];
    let mut keys = vec![-1i32; n];
    let mut pixels = vec![Color32::from_rgb(22, 25, 30); n];

    let fill = |b: Band| {
        let rows = b.primary.len() / w;
        let mut barrel = vec![-1i32; b.primary.len()];
        let mut track = vec![-1i32; b.primary.len()];
        // while drawing, the z buffers hold 1/z: bigger is closer
        for t in &tris {
            let (y0, y1) = (t.y.0.max(b.top), (t.y.1 + 1).min(b.top + rows));
            if y0 >= y1 {
                continue;
            }
            let (buf, zbuf): (&mut [i32], &mut [f32]) = match t.layer {
                Layer::Primary => (b.primary, b.pz),
                Layer::Spaced => (b.spaced, b.sz),
                Layer::Barrel => (&mut barrel, b.bz),
                Layer::Track => (&mut track, b.tz),
            };
            let v = &t.v;
            let inv_area = 1.0 / t.area;
            // each corner's weight changes by a fixed step from one pixel to the next
            let step0 = -(v[2][1] - v[1][1]) * inv_area;
            let step1 = -(v[0][1] - v[2][1]) * inv_area;
            for y in y0..y1 {
                let start = [t.x.0 as f32 + 0.5, y as f32 + 0.5, 0.0];
                let (a0, a1) = (edge(v[1], v[2], start) * inv_area, edge(v[2], v[0], start) * inv_area);
                let (a2, step2) = (1.0 - a0 - a1, -step0 - step1);
                // the part of the row inside the plate, a pixel wider to be safe
                let (mut from, mut to) = (0.0f32, (t.x.1 - t.x.0) as f32);
                for (a, step) in [(a0, step0), (a1, step1), (a2, step2)] {
                    if step > 1e-9 {
                        from = from.max((-a / step).floor() - 1.0);
                    } else if step < -1e-9 {
                        to = to.min((-a / step).ceil() + 1.0);
                    } else if a < -1e-3 {
                        to = -1.0;
                    }
                }
                if from > to {
                    continue;
                }
                let (from, to) = (from as usize, to as usize);
                let row = (y - b.top) * w + t.x.0;
                let depth = a0 * v[0][2] + a1 * v[1][2] + a2 * v[2][2];
                let deeper = step0 * v[0][2] + step1 * v[1][2] + step2 * v[2][2];
                let ids = &mut buf[row + from..=row + to];
                let zs = &mut zbuf[row + from..=row + to];
                for (k, (id, z)) in ids.iter_mut().zip(zs).enumerate() {
                    let k = (from + k) as f32;
                    let inside = (a0 + step0 * k >= 0.0) & (a1 + step1 * k >= 0.0) & (a2 + step2 * k >= 0.0);
                    let inv = depth + deeper * k;
                    if inside & (inv > *z) {
                        *z = inv;
                        *id = t.id as i32;
                    }
                }
            }
        }

        for i in 0..b.primary.len() {
            let far = |v: f32| if v > 0.0 { 1.0 / v } else { f32::INFINITY };
            if b.primary[i] < 0 && b.spaced[i] < 0 && barrel[i] < 0 && track[i] < 0 {
                (b.pz[i], b.sz[i], b.bz[i], b.tz[i]) = (f32::INFINITY, f32::INFINITY, f32::INFINITY, f32::INFINITY);
                continue;
            }
            let (pz, sz, bz, tz) = (far(b.pz[i]), far(b.sz[i]), far(b.bz[i]), far(b.tz[i]));
            (b.pz[i], b.sz[i], b.bz[i], b.tz[i]) = (pz, sz, bz, tz);
            let p = (b.primary[i] >= 0).then_some(b.primary[i] as usize);
            // bare armor, most of the picture
            if let (Some(p), true, true) = (p, show.primary, b.spaced[i] < 0 && barrel[i] < 0 && track[i] < 0) {
                b.keys[i] = group[p];
                b.pixels[i] = plain[p];
                continue;
            }
            let sp = (b.spaced[i] >= 0 && sz < pz).then_some(b.spaced[i] as usize);
            let past = in_the_way(bz, tz, pz, sz, barrel_mm, track_mm);
            let next = pz.min(sz);
            let on_barrel = bz.is_finite() && bz <= next;
            let on_track = tz.is_finite() && tz <= pz;

            let front = if on_barrel && bz <= tz {
                barrel[i]
            } else if on_track && tz <= sz {
                track[i]
            } else if let (Some(j), true) = (sp, show.spaced) {
                j as i32
            } else if show.primary {
                b.primary[i]
            } else {
                -1
            };
            if front >= 0 {
                b.keys[i] = group[front as usize];
            }

            if let (Some(p), None, None, true) = (p, sp, past, show.primary) {
                b.pixels[i] = plain[p];
                continue;
            }
            let mut c = p.filter(|_| show.primary).map(|p| match (sp, on_barrel) {
                (None, false) if flat => under_track[p],
                _ => color(p, sp.map(|j| (j, pz - sz)), past),
            });
            // tracks are see-through too, so the hull behind them still reads
            let rubber = |c: Option<[f32; 3]>| {
                let dark = scale([0.50, 0.53, 0.58], light(track[i] as usize));
                Some(match c {
                    Some(under) => mix(under, dark, 0.45),
                    None => dark,
                })
            };
            if on_track && tz > sz {
                c = rubber(c);
            }
            if let (Some(j), true) = (sp, show.spaced) {
                let steel = scale([0.62, 0.68, 0.82], light(j));
                c = Some(match c {
                    Some(under) => mix(under, steel, 0.55),
                    None => steel,
                });
            }
            // the barrel is see-through, tinted like brass, so the result behind it shows
            if on_track && tz <= sz {
                c = rubber(c);
            }
            if on_barrel {
                let brass = scale([0.95, 0.80, 0.45], 0.45 + (light(barrel[i] as usize) - 0.55) * (0.55 / 0.45));
                c = Some(match c {
                    Some(under) => mix(under, brass, 0.38),
                    None => brass,
                });
            }
            if let Some(c) = c {
                b.pixels[i] = paint(c);
            }
        }
    };

    let count = threads(n);
    if n > 0 {
        // more bands than threads: the tank isn't spread evenly over the rows
        let bands = if count == 1 { 1 } else { count * 4 };
        let size = h.div_ceil(bands) * w;
        let mut jobs: Vec<Vec<Band>> = (0..count).map(|_| vec![]).collect();
        let slices = primary.chunks_mut(size).zip(spaced.chunks_mut(size)).zip(pz.chunks_mut(size)).zip(sz.chunks_mut(size)).zip(bz.chunks_mut(size)).zip(tz.chunks_mut(size)).zip(keys.chunks_mut(size)).zip(pixels.chunks_mut(size));
        for (k, (((((((primary, spaced), pz), sz), bz), tz), keys), pixels)) in slices.enumerate() {
            jobs[k % count].push(Band { top: k * size / w, primary, spaced, pz, sz, bz, tz, keys, pixels });
        }
        side_by_side(jobs, |bands| bands.into_iter().for_each(&fill));

        // dark outlines where one plate meets another, so plates read as plates
        let size = h.div_ceil(count) * w;
        let jobs = pixels.chunks_mut(size).enumerate().map(|(k, p)| (k * size, p)).collect();
        side_by_side(jobs, |(at, pixels): (usize, &mut [Color32])| {
            for (row, line) in pixels.chunks_mut(w).enumerate() {
                let i = at + row * w;
                let Some(below) = keys.get(i + w..i + 2 * w) else { break };
                let here = &keys[i..i + w];
                for x in 0..w - 1 {
                    if (here[x] != here[x + 1]) | (here[x] != below[x]) {
                        let c = line[x];
                        line[x] = Color32::from_rgb(c.r() / 3, c.g() / 3, c.b() / 3);
                    }
                }
            }
        });
    }

    Frame { w, h, image: ColorImage::new([w, h], pixels), primary, spaced, pz, sz, hits, bz, tz, barrel: barrel_mm, track: track_mm }
}

pub(crate) fn edge(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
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
pub fn to_beat(primary: &PlateHit, spaced: Option<&PlateHit>, past: Option<(f32, f32)>) -> Option<f32> {
    match spaced {
        // the skirt in front of a track still bounces
        Some(s) if s.ricochet && past.is_none_or(|p| p.1 <= 0.0) => None,
        s if past.is_some() => Some(primary.effective + s.map(|s| s.effective).unwrap_or(0.0) + past.map_or(0.0, |p| p.0)),
        None if primary.ricochet => None,
        s => Some(primary.effective + s.map(|s| s.effective).unwrap_or(0.0)),
    }
}

// purple = your shell is now a tourist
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

#[cfg(test)]
mod speed {
    use super::*;

    /// Run with --release. Turns three tanks in a big window and times each step.
    /// FRAMES=dir saves the pictures, to compare before and after a change.
    #[test]
    fn enemy_height() {
        let mut c = Camera { yaw: std::f32::consts::PI, pitch: 0.0, dist: 5.0, target: [0.0, 1.8, -1.5], fov: 0.75 };
        c.eye_at(2.8);
        assert!((c.eye()[1] - 2.8).abs() < 1e-4);
        c.dist = 9.0;
        c.eye_at(1.5);
        assert!((c.eye()[1] - 1.5).abs() < 1e-4);
    }

    #[test]
    fn turning_a_tank() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let install = std::path::Path::new(&install);
        let db = crate::data::load(install).unwrap();
        for key in ["IS-7", "E-100", "A116_XM551"] {
            let t = db.tanks.iter().find(|t| t.key == key).unwrap();
            let raw = crate::armor::load_raw(install, t).unwrap();
            let l = t.top_loadout();
            let plates = crate::armor::assemble(&raw, t, l, 1.0);
            let s = ShotShell { pen: 251.0, caliber: 130.0, normalization: 5f32.to_radians(), ricochet: 70f32.to_radians(), explosive: false, he: false, damage: 460.0, explosion_radius: 0.0 };
            for (dist, zoom) in [(14.0, "whole tank"), (5.0, "zoomed in")] {
                let (mut draw, mut stats) = (0.0, 0.0);
                const N: u32 = 24;
                for k in 0..N {
                    let cam = Camera { yaw: k as f32 * 0.26, pitch: 0.3, dist, target: [0.0, 1.2, 0.0], fov: 0.6 };
                    let a = std::time::Instant::now();
                    let f = render(&plates, &cam, 1258, 926, &s, ColorMode::Heat, Layers { primary: true, spaced: true });
                    draw += a.elapsed().as_secs_f64();
                    let a = std::time::Instant::now();
                    let r = (f.through(&plates, &s), f.block(&plates, &s).covers);
                    stats += a.elapsed().as_secs_f64();
                    if let Ok(d) = std::env::var("FRAMES") {
                        let bytes: Vec<u8> = f.image.pixels().iter().flat_map(|c| c.to_array()).collect();
                        std::fs::write(format!("{d}/{key}-{dist}-{k}.raw"), bytes).unwrap();
                        std::fs::write(format!("{d}/{key}-{dist}-{k}.txt"), format!("{r:?}")).unwrap();
                    }
                }
                println!("{key:<12} {zoom:<11} draw {:5.1} ms, numbers {:5.1} ms", draw * 1e3 / N as f64, stats * 1e3 / N as f64);
            }
        }
    }
}
