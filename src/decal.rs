//! Regular camos: a tiling pattern laid over the tank's own paint.
//!
//! The settings are in `camouflages.yaml`. A nation or a single tank can change any
//! of them. Ported from BlitzKit (camouflageFashion.ts, tiledDecal.ts,
//! materialScaleFactors.ts and the camouflage shaders), AGPL-3.0. Left out: the
//! bumps and metal of the pattern, and patterns that creep over the tank.

use std::collections::HashMap;

/// The parts that can have a pattern of their own.
pub const HULL: usize = 0;
pub const TURRET: usize = 1;
pub const MANTLET: usize = 2;
pub const GUN: usize = 3;
/// wheels and tracks: the hull's pattern, not turned or moved
pub const RUNNING_GEAR: usize = 4;

const ENDS: [&str; 4] = ["", "Turret", "Mask", "Gun"];

/// One pattern's settings as written: (who for, name, value). `who` is "" for every
/// tank, a nation, or "nation/tank". Lists have spaces between their numbers.
pub type Settings = Vec<(String, String, String)>;

/// Reads every camo's settings. Four spaces per level, lists as `- 1` lines.
pub fn parse(src: &str) -> HashMap<String, Settings> {
    let mut out: HashMap<String, Settings> = HashMap::new();
    let mut path: Vec<&str> = vec![];
    for line in src.lines() {
        let body = line.trim();
        let Some(camo) = path.first().copied() else {
            path = body.split_once(':').map(|(k, _)| vec![k.trim_matches('"')]).unwrap_or_default();
            continue;
        };
        if let Some(item) = body.strip_prefix("- ") {
            if let Some(last) = out.get_mut(camo).and_then(|s| s.last_mut()) {
                if !last.2.is_empty() {
                    last.2.push(' ');
                }
                last.2.push_str(item.trim());
            }
            continue;
        }
        let Some((key, value)) = body.split_once(':') else { continue };
        path.truncate((line.len() - line.trim_start().len()) / 4);
        path.push(key.trim_matches('"'));
        let (who, rest) = match path[1..] {
            ["override", nation, "override", tank, ref rest @ ..] => (format!("{nation}/{tank}"), rest),
            ["override", nation, ref rest @ ..] => (nation.to_string(), rest),
            ref rest => (String::new(), rest),
        };
        if !rest.is_empty() {
            out.entry(path[0].to_string()).or_default().push((who, rest.join("/"), value.trim().trim_matches('"').to_string()));
        }
    }
    out
}

/// How one part's pattern is laid out.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Tile {
    shear: [f32; 2],
    scale: [f32; 2],
    /// degrees
    turn: f32,
    offset: [f32; 2],
}

const PLAIN: Tile = Tile { shear: [0.0; 2], scale: [1.0; 2], turn: 0.0, offset: [0.0; 2] };

/// Rows of a 3x3 matrix without its last column. A point is a row in front of it.
pub type Matrix = [[f32; 2]; 3];

fn times(a: Matrix, b: Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| a[r][0] * b[0][c] + a[r][1] * b[1][c] + if r == 2 { b[2][c] } else { 0.0 }))
}

impl Tile {
    fn set(&mut self, key: &str, v: &[f32]) {
        match (key, v) {
            ("decalTileShear", &[x, y]) => self.shear = [x, y],
            ("decalTileScale", &[x, y]) => self.scale = [x, y],
            ("decalTileRotation", &[a]) => self.turn = a,
            ("decalTileOffset", &[x, y]) => self.offset = [x, y],
            _ => {}
        }
    }

    /// Shear, size, turn, then move.
    fn matrix(&self) -> Matrix {
        let (s, c) = self.turn.to_radians().sin_cos();
        let shear = [[1.0 + self.shear[0] * self.shear[1], self.shear[1]], [self.shear[0], 1.0], [0.0; 2]];
        let size = [[self.scale[0], 0.0], [0.0, self.scale[1]], [0.0; 2]];
        times(times(shear, size), [[c, s], [-s, c], self.offset])
    }
}

/// How a pattern glows and moves.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Motion {
    /// the picture's alpha says where it moves, instead of where there is paint
    pub by_alpha: bool,
    amplitude: f32,
    middle: f32,
    power: f32,
    smooth: f32,
    speed: f32,
    wave_length: f32,
    wave_speed: f32,
    width: f32,
}

const STILL: Motion =
    Motion { by_alpha: false, amplitude: 0.5, middle: 0.5, power: 1.0, smooth: 0.3, speed: 1.0, wave_length: 1.0, wave_speed: 2.0, width: 0.1 };

impl Motion {
    /// How much brighter a pixel this bright gets at `time` seconds, before `wave`.
    pub fn band(&self, time: f32) -> impl Fn(f32) -> f32 + Copy + use<> {
        let k = 1.0 / self.smooth.max(1e-4);
        let at = self.middle + self.amplitude * (time * self.speed).sin();
        let (low, high) = ((at - 0.5 * self.width - self.smooth) * k, (at + 0.5 * self.width) * k);
        move |bright: f32| (bright * k - low).clamp(0.0, 1.0) - (bright * k - high).clamp(0.0, 1.0)
    }

    /// The light running along the tank. `ahead` is metres towards the front.
    pub fn wave(&self, ahead: f32, time: f32) -> f32 {
        self.power * 0.5 * (1.0 + (ahead * self.wave_length + time * self.wave_speed).cos())
    }
}

/// A regular camo on one tank.
#[derive(Clone, PartialEq, Debug)]
pub struct Paint {
    /// pictures under `3d/Tanks/Camouflages`, per part, none = the hull's
    pictures: [Option<String>; 4],
    /// newer versions of the same, which the game uses now
    newer: [Option<String>; 4],
    scale: [f32; 2],
    all: Tile,
    parts: [Tile; 4],
    pub motion: Option<Motion>,
    /// the picture's alpha shines in this color
    pub shine: Option<[f32; 3]>,
}

impl Paint {
    /// None when the camo has no pattern for this tank.
    pub fn new(settings: &Settings, nation: &str, tank: &str) -> Option<Paint> {
        let mut p = Paint { pictures: Default::default(), newer: Default::default(), scale: [0.0; 2], all: PLAIN, parts: [PLAIN; 4], motion: None, shine: None };
        let (mut motion, mut moves) = (STILL, false);
        let (mut shine, mut shines) = ([1.0f32; 3], false);
        let own = format!("{nation}/{tank}");
        for who in ["", nation, &own] {
            for (_, key, value) in settings.iter().filter(|s| s.0 == who) {
                let v: Vec<f32> = value.split(' ').filter_map(|x| x.parse().ok()).collect();
                let yes = value == "true";
                let one = |to: &mut f32| {
                    if let [x] = v[..] {
                        *to = x;
                    }
                };
                match key.split('/').collect::<Vec<_>>()[..] {
                    ["type"] if v != [0.0] => return None,
                    ["scale"] => {
                        if let [x, y] = v[..] {
                            p.scale = [x, y];
                        }
                    }
                    ["general", k] => p.all.set(k, &v),
                    ["hull", k] => p.parts[HULL].set(k, &v),
                    ["turret", k] => p.parts[TURRET].set(k, &v),
                    ["mask", k] => p.parts[MANTLET].set(k, &v),
                    ["gun", k] => p.parts[GUN].set(k, &v),
                    ["animation", k] => match k {
                        "isAnimated" => moves = yes,
                        "aniMask" => motion.by_alpha = yes,
                        "aniAmplitude" => one(&mut motion.amplitude),
                        "middle" => one(&mut motion.middle),
                        "power" => one(&mut motion.power),
                        "smooth" => one(&mut motion.smooth),
                        "speed" => one(&mut motion.speed),
                        "waveLength" => one(&mut motion.wave_length),
                        "waveSpeed" => one(&mut motion.wave_speed),
                        "width" => one(&mut motion.width),
                        _ => {}
                    },
                    ["emission", "useBaseColorAlphaAsEmissive"] => shines = yes,
                    ["emission", "emissiveColor"] => {
                        if let [r, g, b, _] = v[..] {
                            shine = [r, g, b];
                        }
                    }
                    [k] => {
                        for (n, end) in ENDS.iter().enumerate() {
                            if k.strip_prefix("texture") == Some(end) {
                                p.pictures[n] = Some(value.clone());
                            } else if k.strip_prefix("colorMap") == Some(end) {
                                p.newer[n] = Some(value.clone());
                            }
                        }
                        p.all.set(k, &v);
                    }
                    _ => {}
                }
            }
        }
        // two camos only have a size on the tanks they are for
        if p.pictures[HULL].is_none() || p.scale[0] == 0.0 {
            return None;
        }
        p.motion = moves.then_some(motion);
        p.shine = shines.then_some(shine);
        Some(p)
    }

    /// Pictures for a part, the one the game uses first.
    pub fn pictures(&self, part: usize) -> Vec<&str> {
        let n = if part < 4 && self.pictures[part].is_some() { part } else { HULL };
        [&self.newer[n], &self.pictures[n]].into_iter().flatten().map(String::as_str).collect()
    }

    /// Takes a point on the tank's own picture to one on the pattern. `size` is how
    /// many metres that picture covers, so a pattern is as big on every tank.
    pub fn place(&self, part: usize, size: f32) -> Matrix {
        let tile = if part < 4 { times(self.all.matrix(), self.parts[part].matrix()) } else { PLAIN.matrix() };
        // around the middle of the picture
        let first = [[self.scale[0] * size, 0.0], [0.0, self.scale[1] * size], [-0.5; 2]];
        let mut m = times(first, tile);
        m[2] = [m[2][0] + 0.5, m[2][1] + 0.5];
        m
    }
}

/// Where a point lands.
#[inline(always)]
pub fn put(m: &Matrix, uv: [f32; 2]) -> [f32; 2] {
    [uv[0] * m[0][0] + uv[1] * m[1][0] + m[2][0], uv[0] * m[0][1] + uv[1] * m[1][1] + m[2][1]]
}

/// Adds up how long triangles are on the tank and on its picture.
#[derive(Default, Clone, Copy)]
pub struct Measure {
    tank: f64,
    picture: f64,
}

impl Measure {
    pub fn add(&mut self, at: [[f32; 3]; 3], uv: [[f32; 2]; 3]) {
        const LEAST: f32 = f32::EPSILON;
        // both ends of an edge have to be on the same copy of the picture
        let same = |a: f32, b: f32| (a - b).abs() <= 1.0 && (a.trunc() == b.trunc() || a.fract() == 0.0 || b.fract() == 0.0);
        let mut sums = (0.0f64, 0.0f64);
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            if !uv[i].iter().zip(&uv[j]).all(|(a, b)| same(*a, *b)) {
                return;
            }
            let d = crate::armor::sub(at[i], at[j]);
            let (long, short) = (crate::armor::dot(d, d).sqrt(), (uv[i][0] - uv[j][0]).hypot(uv[i][1] - uv[j][1]));
            // written this way so a broken number is left out too
            if !(long >= LEAST && short >= LEAST) {
                return;
            }
            sums = (sums.0 + long as f64, sums.1 + short as f64);
        }
        self.tank += sums.0;
        self.picture += sums.1;
    }

    /// Metres one whole picture covers.
    pub fn size(&self) -> Option<f32> {
        (self.picture > f32::EPSILON as f64).then_some((self.tank / self.picture) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = "fog:\n    colorMap: \"fr/new_01\"\n    override:\n        france:\n            override:\n                AMX:\n                    scale:\n                    - 0.5\n                    - 0.25\n    scale:\n    - 0.4\n    - 0.2\n    texture: \"fr/01\"\nspin:\n    animation:\n        isAnimated: true\n        power: 3.0\n    general:\n        decalTileRotation: 90\n    scale:\n    - 1\n    - 1\n    texture: \"c/spin\"\n    textureGun: \"c/gun\"\nskin:\n    preset: \"x\"\n    type: 1\n";

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn settings() {
        let all = parse(YAML);
        let paint = |c: &str, n: &str, t: &str| Paint::new(&all[c], n, t);
        assert_eq!(paint("fog", "ussr", "IS").unwrap().scale, [0.4, 0.2]);
        assert_eq!(paint("fog", "france", "AMX").unwrap().scale, [0.5, 0.25]);
        assert_eq!(paint("fog", "france", "ARL").unwrap().scale, [0.4, 0.2]);
        assert_eq!(paint("fog", "ussr", "IS").unwrap().pictures(TURRET), ["fr/new_01", "fr/01"]);
        let spin = paint("spin", "ussr", "IS").unwrap();
        assert_eq!((spin.pictures(GUN), spin.pictures(TURRET)), (vec!["c/gun"], vec!["c/spin"]));
        assert_eq!(spin.motion.unwrap().power, 3.0);
        assert!(paint("skin", "ussr", "IS").is_none());
    }

    #[test]
    fn laid_out() {
        let all = parse(YAML);
        let fog = Paint::new(&all["fog"], "ussr", "IS").unwrap();
        assert!(near(put(&fog.place(HULL, 10.0), [0.5, 0.5]), [2.0, 1.0]));
        let spin = Paint::new(&all["spin"], "ussr", "IS").unwrap();
        // a quarter turn around the middle, but not on the wheels
        assert!(near(put(&spin.place(HULL, 1.0), [1.0, 0.5]), [0.5, 1.0]));
        assert!(near(put(&spin.place(RUNNING_GEAR, 1.0), [1.0, 0.5]), [1.0, 0.5]));
    }

    #[test]
    fn as_big_on_every_tank() {
        let mut m = Measure::default();
        assert_eq!(m.size(), None);
        m.add([[0.0; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]], [[0.0; 2], [0.5, 0.0], [0.0, 0.5]]);
        assert!((m.size().unwrap() - 4.0).abs() < 1e-5);
        // from one copy of the picture to the next: left out
        m.add([[0.0; 3], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]], [[0.9, 0.1], [1.1, 0.1], [0.9, 0.2]]);
        assert!((m.size().unwrap() - 4.0).abs() < 1e-5);
    }

    #[test]
    fn moving() {
        let m = Motion { amplitude: 0.0, width: 0.2, smooth: 0.1, ..STILL };
        let band = m.band(3.0);
        // only pixels about as bright as the band light up
        assert!(band(0.5) > 0.9 && band(0.1) == 0.0 && band(0.95) == 0.0);
        for t in 0..50 {
            assert!((0.0..=m.power).contains(&m.wave(1.0, t as f32 * 0.1)));
        }
    }

    #[test]
    fn real_file() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let all = parse(&crate::dvpl::read_string(&std::path::Path::new(&p).join("Data/camouflages.yaml.dvpl")).unwrap());
        let paints: Vec<Paint> = all.values().filter_map(|s| Paint::new(s, "ussr", "IS-7")).collect();
        println!("{} camos, {} patterns, {} move", all.len(), paints.len(), paints.iter().filter(|p| p.motion.is_some()).count());
        assert!(paints.len() > 600);
    }
}
