//! The game's maps: names, spawn points, minimap pictures, and heatmaps drawn from replays.

use std::path::Path;

use eframe::egui::{self, Color32, ColorImage, FontId, Pos2, Rect, Stroke, TextureHandle, Ui, pos2, vec2};

use crate::icons::Thumb;
use crate::data::Strings;
use crate::dvpl;

pub const ALLY: Color32 = Color32::from_rgb(86, 214, 92);
pub const ENEMY: Color32 = Color32::from_rgb(240, 84, 72);
pub const ME: Color32 = Color32::from_rgb(255, 255, 255);

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub key: String,
    pub id: u32,
    pub name: String,
    /// starting spots of team 1 and team 2, in metres from the map center
    pub spawns: [Vec<[f32; 2]>; 2],
}

impl Map {
    /// Replays name the map, but event battles use names the map list doesn't have.
    pub fn is(&self, key: &str, id: u32) -> bool {
        self.key == key || (id != 0 && self.id == id) || self.is_mode(key)
    }

    /// "Mines - Hill" is a corner of "Mines", with the rest of the picture grayed out.
    pub fn is_part(&self) -> bool {
        self.key.rsplit_once('_').is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    }

    /// "port_dominance" is played on "port"
    fn is_mode(&self, key: &str) -> bool {
        key.strip_prefix(self.key.as_str()).and_then(|r| r.strip_prefix('_')).is_some_and(|r| r.starts_with(char::is_alphabetic) && r != "old")
    }

    /// Metres from the center of the minimap to its edge. The files don't say, so
    /// this comes from laying recorded tank tracks over the roads: measured for the
    /// maps listed, the average for the rest (off by up to about 6%).
    pub fn half(key: &str) -> f32 {
        match key {
            "faust" => 252.0,
            "neptune" | "neptune_01" | "neptune_02" => 278.0,
            _ => 262.0,
        }
    }
}

pub fn find<'a>(maps: &'a [Map], key: &str, id: u32) -> Option<&'a Map> {
    maps.iter().find(|m| m.key == key).or_else(|| maps.iter().find(|m| m.is(key, id))).or_else(|| maps.iter().find(|m| m.is_mode(key)))
}

pub fn load(install: &Path, strings: &Strings) -> Vec<Map> {
    dvpl::read_string(&install.join("Data/maps.yaml.dvpl")).map(|s| parse(&s, strings)).unwrap_or_default()
}

/// `maps.yaml` has one block per map, always indented the same way.
fn parse(src: &str, strings: &Strings) -> Vec<Map> {
    let mut out: Vec<Map> = vec![];
    let mut side = 0;
    for line in src.lines() {
        let text = line.trim_start();
        let depth = line.len() - text.len();
        let text = text.trim_end();
        if depth == 4 && text.ends_with(':') {
            let key = text.trim_end_matches(':').to_string();
            out.push(Map { name: key.clone(), key, id: 0, spawns: Default::default() });
            continue;
        }
        let Some(m) = out.last_mut() else { continue };
        if let Some(v) = text.strip_prefix("id:") {
            m.id = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = text.strip_prefix("localName:") {
            let fallback = m.key.trim_end_matches(char::is_numeric).replace('_', " ");
            m.name = strings.find(&format!("#maps:{}:{}", m.key, v.trim().trim_matches('"'))).unwrap_or_else(|| title(fallback.trim()));
        } else if text == "allies:" {
            side = 0;
        } else if text == "enemies:" {
            side = 1;
        } else if let Some(v) = text.strip_prefix("- [").and_then(|v| v.strip_suffix(']')) {
            if let Some((x, z)) = v.split_once(',') {
                if let (Ok(x), Ok(z)) = (x.trim().parse(), z.trim().parse()) {
                    m.spawns[side].push([x, z]);
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn title(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- drawing

/// A square of screen showing the map, north up.
#[derive(Clone, Copy)]
pub struct Canvas {
    pub rect: Rect,
    half: f32,
}

impl Canvas {
    pub fn new(rect: Rect, map: &str) -> Self {
        Canvas { rect, half: Map::half(map) }
    }
    pub fn at(&self, x: f32, z: f32) -> Pos2 {
        let k = self.rect.width() / 2.0 / self.half;
        self.rect.center() + vec2(x * k, -z * k)
    }
    pub fn background(&self, ui: &Ui, picture: &Thumb) {
        let p = ui.painter();
        p.rect_filled(self.rect, 6.0, Color32::from_rgb(24, 30, 34));
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Thumb::Ready(t) = picture {
            p.image(t.id(), self.rect, uv, Color32::from_gray(205));
        } else if let Thumb::Missing = picture {
            // no minimap in this install: a 100 m grid keeps distances readable
            for i in -2..=2 {
                let d = i as f32 * 100.0;
                let line = Stroke::new(1.0, Color32::from_white_alpha(18));
                p.line_segment([self.at(d, -self.half), self.at(d, self.half)], line);
                p.line_segment([self.at(-self.half, d), self.at(self.half, d)], line);
            }
            p.text(self.rect.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, "No minimap picture found. Grid: 100 m", FontId::proportional(12.0), Color32::from_gray(150));
        }
    }

    pub fn overlay(&self, ui: &Ui, t: &TextureHandle) {
        ui.painter().image(t.id(), self.rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    pub fn spawns(&self, ui: &Ui, m: &Map) {
        for (points, color) in m.spawns.iter().zip([ALLY, ENEMY]) {
            for [x, z] in points {
                ui.painter().circle(self.at(*x, *z), 3.5, color.gamma_multiply(0.75), Stroke::new(1.0, Color32::from_black_alpha(160)));
            }
        }
    }
}

// ---------------------------------------------------------------- heatmaps

const SIDE: usize = 192;

/// Turns weighted spots (metres from the center) into a see-through heat picture.
pub fn heat(map: &str, spots: impl Iterator<Item = ([f32; 2], f32)>, spread: f32) -> Option<ColorImage> {
    let half = Map::half(map);
    let cell = 2.0 * half / SIDE as f32;
    let mut grid = vec![0.0f32; SIDE * SIDE];
    let mut any = false;
    for ([x, z], w) in spots {
        let (cx, cy) = (((x + half) / cell) as i32, ((half - z) / cell) as i32);
        if cx < 0 || cy < 0 || cx >= SIDE as i32 || cy >= SIDE as i32 {
            continue;
        }
        grid[cy as usize * SIDE + cx as usize] += w;
        any = true;
    }
    if !any {
        return None;
    }
    // a gaussian, one direction at a time
    let sigma = (spread / cell).max(0.5);
    let r = (sigma * 3.0).ceil() as i32;
    let kernel: Vec<f32> = (-r..=r).map(|d| (-(d * d) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    for down in [false, true] {
        let src = grid.clone();
        for y in 0..SIDE as i32 {
            for x in 0..SIDE as i32 {
                let mut sum = 0.0;
                for (d, k) in (-r..=r).zip(&kernel) {
                    let (a, b) = if down { (x, y + d) } else { (x + d, y) };
                    if (0..SIDE as i32).contains(&a) && (0..SIDE as i32).contains(&b) {
                        sum += src[b as usize * SIDE + a as usize] * k;
                    }
                }
                grid[y as usize * SIDE + x as usize] = sum;
            }
        }
    }
    // one very hot spot (a spawn, a camper) shouldn't wash out the rest
    let peak = grid.iter().copied().fold(0.0, f32::max);
    let mut lit: Vec<f32> = grid.iter().copied().filter(|v| *v > peak * 0.01).collect();
    lit.sort_by(f32::total_cmp);
    let top = lit.get(lit.len() * 98 / 100).copied().unwrap_or(peak).max(peak * 0.05);
    let pixels = grid.iter().map(|v| ramp((v / top).min(1.0).powf(0.6))).collect();
    Some(ColorImage::new([SIDE, SIDE], pixels))
}

/// Clear, blue, green, yellow, red.
fn ramp(v: f32) -> Color32 {
    const STOPS: [[f32; 4]; 6] =
        [[40.0, 60.0, 200.0, 0.0], [40.0, 90.0, 230.0, 70.0], [30.0, 190.0, 200.0, 125.0], [90.0, 220.0, 70.0, 160.0], [250.0, 215.0, 40.0, 195.0], [240.0, 45.0, 30.0, 225.0]];
    let f = v.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (f as usize).min(STOPS.len() - 2);
    let mix = |c: usize| (STOPS[i][c] + (STOPS[i + 1][c] - STOPS[i][c]) * (f - i as f32)) as u8;
    Color32::from_rgba_unmultiplied(mix(0), mix(1), mix(2), mix(3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_parts_of_maps() {
        let part = |k: &str| Map { key: k.into(), id: 0, name: String::new(), spawns: Default::default() }.is_part();
        assert!(part("rudniki_02") && part("canal_01"));
        assert!(!part("rudniki") && !part("desert_train") && !part("savanna_old"));
    }

    #[test]
    fn reads_maps() {
        let src = "maps:\n    karelia:\n        id: 1\n        localName: \"a/b.sc2\"\n        assaultRespawnPoints:\n            allies:\n            -   respawnNumber: 1\n                points:\n                - [-220.5, 165.9]\n            enemies:\n            -   respawnNumber: 1\n                points:\n                - [152.2, -240.2]\n                - [1, 2]\n    milbase_02:\n        id: 50\n";
        let m = parse(src, &Strings::empty());
        assert_eq!(m.len(), 2);
        let k = m.iter().find(|m| m.key == "karelia").unwrap();
        assert_eq!((k.id, k.name.as_str(), k.spawns[0].len(), k.spawns[1].len()), (1, "Karelia", 1, 2));
        assert_eq!(k.spawns[0][0], [-220.5, 165.9]);
        assert!(k.is("karelia_dominance", 0) && !k.is("karelia_02", 0) && !k.is("karelia_old", 0));
        assert_eq!(find(&m, "karelia_dominance", 0), Some(k));
    }

    #[test]
    fn heat_is_where_the_spots_are() {
        assert!(heat("x", std::iter::empty(), 8.0).is_none());
        // north-east corner is the top right of the picture
        let h = heat("x", std::iter::once(([200.0, 200.0], 1.0)), 8.0).unwrap();
        let alpha = |x: usize, y: usize| h.pixels()[y * SIDE + x].a();
        assert!(alpha(SIDE * 88 / 100, SIDE * 12 / 100) > 150);
        assert_eq!(alpha(SIDE * 12 / 100, SIDE * 88 / 100), 0);
    }

    #[test]
    fn maps_of_the_install() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(Path::new(&install)).unwrap();
        for m in &db.maps {
            println!("{:<18} {:>3} {:<28} {} {}", m.key, m.id, m.name, m.spawns[0].len(), m.spawns[1].len());
        }
        assert!(db.maps.len() > 40);
        assert!(db.maps.iter().any(|m| m.key == "faust" && m.name == "Faust" && m.id == 39));
        assert!(db.maps.iter().flat_map(|m| m.spawns.iter().flatten()).all(|p| p[0].abs() < 300.0 && p[1].abs() < 300.0));
    }
}
