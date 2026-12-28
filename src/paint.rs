//! Draws the textured tank on the CPU, the same way `raster` draws its armor:
//! first which triangle each pixel shows, then its color.

use eframe::egui::{Color32, ColorImage};

use crate::armor::{Part, add, cross, dot, normalize, scale, sub};
use crate::data::{Loadout, Tank};
use crate::decal;
use crate::raster::{Camera, edge, side_by_side, threads};
use crate::skins::{Model, Tri};
use crate::texture::Level;

const BACKGROUND: Color32 = Color32::from_rgb(22, 25, 30);

/// Moves the turret and gun: gun up and turret left, in degrees.
pub fn pose(tris: &mut [Tri], t: &Tank, l: Loadout, up: f32, turn: f32) {
    let (Some(gun), Some(ring)) = (crate::armor::gun_pivot(t, l), crate::armor::turret_pivot(t, l)) else { return };
    let fixed = crate::guide::gun_only(t, l);
    let ((us, uc), (ts, tc)) = (up.to_radians().sin_cos(), turn.to_radians().sin_cos());
    let lift = |v: [f32; 3]| [v[0], v[1] * uc - v[2] * us, v[1] * us + v[2] * uc];
    let spin = |v: [f32; 3]| [v[0] * tc + v[2] * ts, v[1], v[2] * tc - v[0] * ts];
    let around = if fixed { gun } else { ring };
    for t in tris {
        let gun_part = matches!(t.part, Part::Gun | Part::Barrel);
        let turns = gun_part || (t.part == Part::Turret && !fixed);
        for c in &mut t.c {
            if gun_part && up != 0.0 {
                c.at = add(lift(sub(c.at, gun)), gun);
                c.normal = lift(c.normal);
            }
            if turns && turn != 0.0 {
                c.at = add(spin(sub(c.at, around)), around);
                c.normal = spin(c.normal);
            }
        }
    }
}

/// A triangle on screen.
struct Shape {
    id: u32,
    v: [[f32; 3]; 3],
    inv_area: f32,
    x: (usize, usize),
    y: (usize, usize),
    /// which copy of its texture is the right size
    level: u8,
    /// the same before rounding
    detail: f32,
}

struct Band<'a> {
    top: usize,
    pixels: &'a mut [Color32],
}

/// The color between the four nearest texels, 0 to 255.
#[inline(always)]
fn sample(l: &Level, uv: [f32; 2]) -> [f32; 4] {
    // 256 steps from one texel to the next
    let (x, y) = ((uv[0] * l.w as f32 * 256.0) as i32 - 128, (uv[1] * l.h as f32 * 256.0) as i32 - 128);
    let (dx, dy, x, y) = ((x & 255) as u32, (y & 255) as u32, x >> 8, y >> 8);
    // sizes are nearly always powers of two
    let wrap = |v: i32, n: usize| if n.is_power_of_two() { v as usize & (n - 1) } else { v.rem_euclid(n as i32) as usize };
    let (x0, x1) = (wrap(x, l.w), wrap(x + 1, l.w));
    let (y0, y1) = (wrap(y, l.h) * l.w, wrap(y + 1, l.h) * l.w);
    let (a, b, c, d) = (l.px[y0 + x0], l.px[y0 + x1], l.px[y1 + x0], l.px[y1 + x1]);
    std::array::from_fn(|k| {
        let (top, low) = (a[k] as u32 * (256 - dx) + b[k] as u32 * dx, c[k] as u32 * (256 - dx) + d[k] as u32 * dx);
        (top * (256 - dy) + low * dy) as f32 * (1.0 / 65536.0)
    })
}

/// Calls `hit` with (place in the band, x, y, 1/z) for every pixel of a triangle.
#[inline(always)]
fn each(s: &Shape, w: usize, top: usize, rows: usize, mut hit: impl FnMut(usize, usize, usize, f32)) {
    let v = &s.v;
    let step0 = -(v[2][1] - v[1][1]) * s.inv_area;
    let step1 = -(v[0][1] - v[2][1]) * s.inv_area;
    for y in s.y.0.max(top)..(s.y.1 + 1).min(top + rows) {
        let start = [s.x.0 as f32 + 0.5, y as f32 + 0.5, 0.0];
        let (a0, a1) = (edge(v[1], v[2], start) * s.inv_area, edge(v[2], v[0], start) * s.inv_area);
        // the part of the row inside the triangle, a pixel wider to be safe
        let (mut from, mut to) = (0.0f32, (s.x.1 - s.x.0) as f32);
        for (a, step) in [(a0, step0), (a1, step1), (1.0 - a0 - a1, -step0 - step1)] {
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
        for x in s.x.0 + from as usize..=s.x.0 + to as usize {
            let k = (x - s.x.0) as f32;
            let (a, b) = (a0 + step0 * k, a1 + step1 * k);
            let c = 1.0 - a - b;
            if (a >= 0.0) & (b >= 0.0) & (c >= 0.0) {
                hit((y - top) * w + x, x, y, a * v[0][2] + b * v[1][2] + c * v[2][2]);
            }
        }
    }
}

/// A regular camo on one material and part.
struct Coat<'a> {
    pattern: &'a [Level],
    place: decal::Matrix,
    /// how much coarser its copies are than the tank's own picture's
    detail: f32,
    cover: &'a [Level],
    cover_detail: f32,
    cover_alpha: bool,
}

fn pick(levels: &[Level], detail: f32) -> &Level {
    &levels[(detail.clamp(0.0, 32.0) as usize).min(levels.len() - 1)]
}

/// `time` in seconds moves animated camos.
pub fn render(model: &Model, tris: &[Tri], cam: &Camera, w: usize, h: usize, time: f32) -> ColorImage {
    let eye = cam.eye();
    let fwd = normalize(sub(cam.target, eye));
    let right = normalize(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    let focal = (h as f32 / 2.0) / (cam.fov / 2.0).tan();
    // the light hangs over the camera's left shoulder, so every side you turn to is lit
    let sun = normalize(add(add(scale(right, -0.55), [0.0, 0.85, 0.0]), scale(fwd, -0.6)));
    let half = normalize(sub(sun, fwd));

    let project = |list: &[Tri], first: usize| -> Vec<Shape> {
        let mut out = Vec::with_capacity(list.len() / 2);
        'next: for (k, t) in list.iter().enumerate() {
            let mut v = [[0f32; 3]; 3]; // screen x, y, 1/z
            for (v, c) in v.iter_mut().zip(&t.c) {
                let d = sub(c.at, eye);
                let z = dot(d, fwd);
                if z < 0.05 {
                    continue 'next;
                }
                *v = [w as f32 / 2.0 + dot(d, right) / z * focal, h as f32 / 2.0 - dot(d, up) / z * focal, 1.0 / z];
            }
            let area = edge(v[0], v[1], v[2]);
            // pixels are hit in their middle, so a triangle between middles shows nothing
            let range = |k: usize, size: usize| {
                let lo = (v.iter().map(|v| v[k]).fold(f32::MAX, f32::min) - 0.5).ceil().max(0.0);
                let hi = (v.iter().map(|v| v[k]).fold(f32::MIN, f32::max) - 0.5).floor().min(size as f32 - 1.0);
                (hi >= lo).then_some((lo as usize, hi as usize))
            };
            let (Some(x), Some(y), true) = (range(0, w), range(1, h), area.abs() > 1e-6) else { continue };
            let tex = &model.textures[model.materials[t.material as usize].texture];
            let uv = t.c.map(|c| [c.uv[0] * tex.levels[0].w as f32, c.uv[1] * tex.levels[0].h as f32, 0.0]);
            let detail = 0.5 * (edge(uv[0], uv[1], uv[2]) / area).abs().max(1e-9).log2() + 0.2;
            let level = detail.clamp(0.0, tex.levels.len() as f32 - 1.0);
            out.push(Shape { id: (first + k) as u32, v, inv_area: 1.0 / area, x, y, level: level as u8, detail });
        }
        out
    };
    let count = threads(w * h);
    let mut lists: Vec<Vec<Shape>> = (0..count).map(|_| vec![]).collect();
    let size = tris.len().div_ceil(count).max(1);
    side_by_side(tris.chunks(size).enumerate().zip(&mut lists).collect(), |((k, part), out): ((usize, &[Tri]), &mut Vec<Shape>)| *out = project(part, k * size));
    let (mut glass, shapes): (Vec<Shape>, Vec<Shape>) = lists.into_iter().flatten().partition(|s| model.materials[tris[s.id as usize].material as usize].blend);
    // far glass first
    glass.sort_by(|a, b| (a.v[0][2] + a.v[1][2] + a.v[2][2]).total_cmp(&(b.v[0][2] + b.v[1][2] + b.v[2][2])));

    // the share each corner has in a pixel, with distance taken into account
    let shares = |s: &Shape, x: usize, y: usize| -> ([f32; 3], f32) {
        let p = [x as f32 + 0.5, y as f32 + 0.5, 0.0];
        let a = edge(s.v[1], s.v[2], p) * s.inv_area;
        let b = edge(s.v[2], s.v[0], p) * s.inv_area;
        let k = [a * s.v[0][2], b * s.v[1][2], (1.0 - a - b) * s.v[2][2]];
        let sum = k[0] + k[1] + k[2];
        ([k[0] / sum, k[1] / sum, k[2] / sum], sum)
    };
    let uv_at = |t: &Tri, k: [f32; 3]| -> [f32; 2] { std::array::from_fn(|i| t.c[0].uv[i] * k[0] + t.c[1].uv[i] * k[1] + t.c[2].uv[i] * k[2]) };
    let level_of = |s: &Shape, t: &Tri| &model.textures[model.materials[t.material as usize].texture].levels[s.level as usize];
    // a pattern for every material and part, where there is one
    let coats: Vec<[Option<Coat>; 5]> = model
        .materials
        .iter()
        .map(|m| {
            std::array::from_fn(|part| {
                let ((paint, pictures), cover) = (model.paint.as_ref()?, m.cover?);
                let area = |k: usize| (model.textures[k].levels[0].w * model.textures[k].levels[0].h) as f32;
                let place = paint.place(part, cover.size);
                let grows = (place[0][0] * place[1][1] - place[0][1] * place[1][0]).abs().max(1e-9);
                Some(Coat {
                    pattern: &model.textures[pictures[part]].levels,
                    place,
                    detail: 0.5 * (grows * area(pictures[part]) / area(m.texture)).log2(),
                    cover: &model.textures[cover.texture].levels,
                    cover_detail: 0.5 * (area(cover.texture) / area(m.texture)).log2(),
                    cover_alpha: cover.alpha,
                })
            })
        })
        .collect();
    let (motion, shine) = model.paint.as_ref().map_or((None, None), |(p, _)| (p.motion, p.shine));
    let moves = motion.as_ref().map(|m| (m, m.band(time)));
    let color = |s: &Shape, k: [f32; 3]| -> [f32; 4] {
        let t = &tris[s.id as usize];
        let uv = uv_at(t, k);
        let mut c = sample(level_of(s, t), uv);
        let mut glow = [0.0; 3];
        if let Some(coat) = &coats[t.material as usize][t.slot as usize] {
            let cover = sample(pick(coat.cover, s.detail + coat.cover_detail), uv);
            let mut amount = cover[0] / 255.0 * if coat.cover_alpha { cover[3] / 255.0 } else { 1.0 };
            if amount > 0.0 {
                let mut p = sample(pick(coat.pattern, s.detail + coat.detail), decal::put(&coat.place, uv));
                let alpha = p[3] / 255.0;
                let by_alpha = motion.is_some_and(|m| m.by_alpha);
                if let Some(shine) = shine {
                    glow = shine.map(|x| x * amount * alpha * 255.0);
                } else if !by_alpha {
                    amount *= alpha;
                }
                if let Some((m, band)) = &moves {
                    let lit = band((p[0] + p[1] + p[2]) / 765.0);
                    if lit > 0.0 {
                        // the tank faces -Z
                        let ahead = -(t.c[0].at[2] * k[0] + t.c[1].at[2] * k[1] + t.c[2].at[2] * k[2]);
                        let more = 1.0 + lit * m.wave(ahead, time) * if by_alpha { alpha } else { amount };
                        p = [p[0] * more, p[1] * more, p[2] * more, p[3]];
                    }
                }
                for i in 0..3 {
                    c[i] += (p[i] - c[i]) * amount;
                }
            }
        }
        let n: [f32; 3] = std::array::from_fn(|i| t.c[0].normal[i] * k[0] + t.c[1].normal[i] * k[1] + t.c[2].normal[i] * k[2]);
        let mut n = normalize(n);
        // thin sheets are drawn from both sides
        if dot(n, fwd) > 0.25 {
            n = scale(n, -1.0);
        }
        let sun = dot(n, sun).max(0.0);
        let sky = 0.5 + 0.5 * n[1];
        let light = 0.40 + 0.30 * sky + 0.72 * sun;
        // the picture's alpha says how shiny it is
        let gleam = dot(n, half).max(0.0).powi(16) * c[3] * 0.12;
        [c[0] * light + gleam + glow[0], c[1] * light + gleam + glow[1], c[2] * light + gleam + glow[2], c[3]]
    };

    let mut pixels = vec![BACKGROUND; w * h];
    let fill = |b: Band| {
        let rows = b.pixels.len() / w;
        let mut depth = vec![0f32; b.pixels.len()];
        let mut front = vec![u32::MAX; b.pixels.len()];
        for (k, s) in shapes.iter().enumerate() {
            if s.y.1 < b.top || s.y.0 >= b.top + rows {
                continue;
            }
            let t = &tris[s.id as usize];
            let cutoff = model.materials[t.material as usize].cutoff.map(|c| c * 255.0);
            each(s, w, b.top, rows, |i, x, y, z| {
                if z > depth[i] && cutoff.is_none_or(|c| sample(level_of(s, t), uv_at(t, shares(s, x, y).0))[3] >= c) {
                    depth[i] = z;
                    front[i] = k as u32;
                }
            });
        }
        let paint = |c: [f32; 4]| Color32::from_rgb(c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8);
        for (i, p) in b.pixels.iter_mut().enumerate() {
            if front[i] != u32::MAX {
                let s = &shapes[front[i] as usize];
                *p = paint(color(s, shares(s, i % w, b.top + i / w).0));
            }
        }
        let pixels = &mut *b.pixels;
        for s in glass.iter().filter(|s| s.y.1 >= b.top && s.y.0 < b.top + rows) {
            each(s, w, b.top, rows, |i, x, y, z| {
                if z > depth[i] {
                    let c = color(s, shares(s, x, y).0);
                    let (a, old) = (c[3] / 255.0, pixels[i]);
                    let mix = |new: f32, old: u8| new.min(255.0) * a + old as f32 * (1.0 - a);
                    pixels[i] = paint([mix(c[0], old.r()), mix(c[1], old.g()), mix(c[2], old.b()), 255.0]);
                }
            });
        }
    };
    if w * h > 0 {
        let size = h.div_ceil(if count == 1 { 1 } else { count * 4 }) * w;
        let mut jobs: Vec<Vec<Band>> = (0..count).map(|_| vec![]).collect();
        for (k, pixels) in pixels.chunks_mut(size).enumerate() {
            jobs[k % count].push(Band { top: k * size / w, pixels });
        }
        side_by_side(jobs, |bands| bands.into_iter().for_each(&fill));
    }
    ColorImage::new([w, h], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run with --release. FRAMES=dir saves a picture of every camo.
    #[test]
    fn textured() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let install = std::path::Path::new(&install);
        let db = crate::data::load(install).unwrap();
        for t in db.tanks.iter().filter(|t| crate::skins::available(install, t)) {
            let id = format!("{}:{}", t.nation, t.key);
            for (n, camo) in std::iter::once(None).chain(db.camos.iter().filter(|c| c.tank == id).map(Some)).enumerate() {
                let a = std::time::Instant::now();
                let m = crate::skins::load(install, t, t.top_loadout(), camo, None, std::env::var("MARKS").is_ok()).unwrap();
                let load = a.elapsed().as_secs_f64() * 1e3;
                let cam = Camera { yaw: 215f32.to_radians(), pitch: 0.3, dist: 14.0, target: [0.0, 1.2, 0.0], fov: 0.6 };
                let a = std::time::Instant::now();
                for _ in 0..5 {
                    render(&m, &m.tris, &cam, 1258, 926, 0.0);
                }
                let draw = a.elapsed().as_secs_f64() * 200.0;
                println!("{id} {:<20} load {load:4.0} ms, draw {draw:4.1} ms, {} triangles, {} files missing", camo.map_or("stock", |c| &c.name), m.tris.len(), m.missing.len());
                if let Ok(d) = std::env::var("FRAMES") {
                    let f = render(&m, &m.tris, &cam, 1258, 926, 0.0);
                    std::fs::write(format!("{d}/{}-{n}.raw", t.key), f.pixels().iter().flat_map(|c| c.to_array()).collect::<Vec<u8>>()).unwrap();
                }
            }
        }
    }
}
