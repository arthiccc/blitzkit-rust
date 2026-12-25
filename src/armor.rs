//! Armor inspector: collision meshes from the game, armor values from the tank
//! files, and the penetration math (ported from BlitzKit's armor shaders).

use std::path::Path;

use crate::dava;
use crate::data::{ArmorMap, Loadout, Shell, Tank};
use crate::dvpl;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Hull,
    Turret,
    /// the mantlet
    Gun,
    Barrel,
    /// tracks and wheels
    Track,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Part::Hull => "Hull",
            Part::Turret => "Turret",
            Part::Gun => "Gun",
            Part::Barrel => "Barrel",
            Part::Track => "Track",
        }
    }
}

/// Raw collision geometry of one tank, in the game's Y-up space but not yet
/// moved to where each module sits.
pub struct RawModel {
    /// (lowercased node name, triangles with their armor id)
    pub nodes: Vec<(String, Vec<([[f32; 3]; 3], i32)>)>,
    /// (gun_01, its triangles), already in place. The collision file stops at the
    /// mantlet, so barrels come from the drawn model. The game's own box around
    /// each gun ends at the tip of this same piece.
    pub barrels: Vec<Piece>,
    /// Tracks and wheels, also from the drawn model. The game's own box around the
    /// chassis is exactly the size of these, without the suspension.
    pub tracks: Vec<Piece>,
}

/// A piece of the drawn model: its name and triangles.
type Piece = (String, Vec<[[f32; 3]; 3]>);

/// (barrels, tracks and wheels) of the drawn model, without mantlets and decorations.
fn load_drawn(install: &Path, t: &Tank) -> Result<(Vec<Piece>, Vec<Piece>), String> {
    let tanks = install.join("Data").join("3d");
    let info = tanks.join("Tanks").join("Parameters").join(&t.nation).join(format!("{}.yaml.dvpl", t.key));
    let info = dvpl::read_string(&info)?;
    let line = info.lines().find_map(|l| l.trim().strip_prefix("blitzModelPath:")).ok_or("no model path")?;
    let path = line.trim().trim_matches('"');
    let file = |ext: &str| {
        let p = path.replace(".sc2", ext).split('/').fold(tanks.clone(), |p, part| p.join(part));
        dvpl::read(&p)
    };
    let sc2 = dava::read_sc2(&file(".sc2.dvpl")?)?;
    let scg = dava::read_scg(&file(".scg.dvpl")?)?;
    let (mut barrels, mut tracks) = (vec![], vec![]);
    for node in dava::mesh_nodes(&sc2) {
        let name = node.name.to_lowercase();
        // "crash" is what a broken track looks like
        let track = name.starts_with("chassis_wheel_") || (name.starts_with("chassis_track_") && !name.starts_with("chassis_track_crash"));
        let number = name.strip_prefix("gun_").is_some_and(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()));
        let Some(pg) = scg.get(&node.datasource).filter(|_| number || track) else { continue };
        let at = |i: u32| pg.positions.get(i as usize).map(|p| [p[0], p[2], -p[1]]);
        let tris = pg.indices.chunks_exact(3).filter_map(|c| Some([at(c[0])?, at(c[1])?, at(c[2])?])).collect();
        if track { &mut tracks } else { &mut barrels }.push((name, tris));
    }
    Ok((barrels, tracks))
}

pub fn collision_paths(install: &Path, t: &Tank) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = install.join("Data").join("3d").join("Tanks").join("CollisionMeshes");
    let stem = format!("{}-{}", t.nation, t.key);
    (base.join(format!("{stem}.sc2.dvpl")), base.join(format!("{stem}.scg.dvpl")))
}

pub fn load_raw(install: &Path, t: &Tank) -> Result<RawModel, String> {
    let (sc2p, scgp) = collision_paths(install, t);
    let sc2 = dava::read_sc2(&dvpl::read(&sc2p)?).map_err(|e| format!("{}: {e}", sc2p.display()))?;
    let scg = dava::read_scg(&dvpl::read(&scgp)?).map_err(|e| format!("{}: {e}", scgp.display()))?;
    let mut nodes = vec![];
    for node in dava::mesh_nodes(&sc2) {
        let Some(pg) = scg.get(&node.datasource) else { continue };
        // SC2 is Z-up; the tank files are Y-up: (x, y, z) -> (x, z, -y)
        let pos: Vec<[f32; 3]> = pg.positions.iter().map(|p| [p[0], p[2], -p[1]]).collect();
        let mut tris = vec![];
        for tri in pg.indices.chunks_exact(3) {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if a >= pos.len() || b >= pos.len() || c >= pos.len() {
                continue;
            }
            let id = pg.joint.as_ref().map(|j| j[a]).unwrap_or(-1);
            tris.push(([pos[a], pos[b], pos[c]], id));
        }
        nodes.push((node.name.to_lowercase(), tris));
    }
    if nodes.is_empty() {
        return Err("the collision file has no meshes".into());
    }
    let (barrels, tracks) = load_drawn(install, t).unwrap_or_default();
    Ok(RawModel { nodes, barrels, tracks })
}

#[derive(Clone, Copy)]
pub struct Plate {
    pub v: [[f32; 3]; 3],
    pub normal: [f32; 3],
    pub part: Part,
    pub armor_id: i32,
    pub thickness: f32,
    pub spaced: bool,
}

/// Where the gun tilts, in the same space as the assembled plates.
pub fn gun_pivot(t: &Tank, l: Loadout) -> Option<[f32; 3]> {
    let (turret, chassis) = (t.turrets.get(l.turret)?, t.chassis.get(l.chassis)?);
    Some(add(add(chassis.hull_position, t.turret_position), turret.gun_position))
}

/// Tilts the gun (and the mantlet on it) by `up` radians, negative is down.
pub fn tilt_gun(plates: &mut [Plate], pivot: [f32; 3], up: f32) {
    let (s, c) = up.sin_cos();
    // the tank faces -Z, so turning -Z towards +Y lifts the barrel
    let turn = |v: [f32; 3]| [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c];
    for p in plates.iter_mut().filter(|p| matches!(p.part, Part::Gun | Part::Barrel)) {
        p.v = p.v.map(|v| add(turn(sub(v, pivot)), pivot));
        p.normal = turn(p.normal);
    }
}

// skrrrrt
/// Turns the turret with its gun, or just the gun when `gun_only`, by `yaw`
/// radians to the tank's left.
pub fn turn_turret(plates: &mut [Plate], pivot: [f32; 3], yaw: f32, gun_only: bool) {
    let (s, c) = yaw.sin_cos();
    let turn = |v: [f32; 3]| [v[0] * c + v[2] * s, v[1], v[2] * c - v[0] * s];
    for p in plates.iter_mut().filter(|p| matches!(p.part, Part::Gun | Part::Barrel) || (p.part == Part::Turret && !gun_only)) {
        p.v = p.v.map(|v| add(turn(sub(v, pivot)), pivot));
        p.normal = turn(p.normal);
    }
}

/// How far along a ray a triangle is.
pub fn ray_hits(from: [f32; 3], dir: [f32; 3], v: &[[f32; 3]; 3]) -> Option<f32> {
    let (a, b) = (sub(v[1], v[0]), sub(v[2], v[0]));
    let n = cross(dir, b);
    let det = dot(a, n);
    if det.abs() < 1e-9 {
        return None;
    }
    let s = sub(from, v[0]);
    let u = dot(s, n) / det;
    let q = cross(s, a);
    let w = dot(dir, q) / det;
    let k = dot(b, q) / det;
    (u >= 0.0 && w >= 0.0 && u + w <= 1.0 && k > 0.0).then_some(k)
}

/// The point the turret turns around.
pub fn turret_pivot(t: &Tank, l: Loadout) -> Option<[f32; 3]> {
    Some(add(t.chassis.get(l.chassis)?.hull_position, t.turret_position))
}

/// The plates for one module setup, placed where the game puts them.
pub fn assemble(raw: &RawModel, t: &Tank, l: Loadout, thickness_f: f32) -> Vec<Plate> {
    let (Some(turret), Some(chassis)) = (t.turrets.get(l.turret), t.chassis.get(l.chassis)) else {
        return vec![];
    };
    let Some(gun) = turret.guns.get(l.gun) else { return vec![] };
    let hull_o = chassis.hull_position;
    let turret_o = add(hull_o, t.turret_position);
    let gun_o = add(turret_o, turret.gun_position);
    let turret_name = format!("turret_{:02}", turret.model_id);
    let gun_name = format!("gun_{:02}", gun.model_id);

    let mut out = vec![];
    for (name, tris) in &raw.nodes {
        // dynamic armor has an "active" copy; show the normal state
        if name.contains("state_01") {
            continue;
        }
        let (part, origin, armor): (Part, [f32; 3], &ArmorMap) = if name.starts_with("hull") {
            (Part::Hull, hull_o, &t.hull_armor)
        } else if name.starts_with(&turret_name) {
            (Part::Turret, turret_o, &turret.armor)
        } else if name.starts_with(&gun_name) {
            (Part::Gun, gun_o, &gun.armor)
        } else {
            continue; // other turrets/guns, chassis
        };
        for (v, id) in tris {
            let (thick, spaced) = if *id < 0 { (0.0, false) } else { armor.get(id).copied().unwrap_or((0.0, false)) };
            let v = [add(v[0], origin), add(v[1], origin), add(v[2], origin)];
            out.push(Plate {
                normal: normalize(cross(sub(v[1], v[0]), sub(v[2], v[0]))),
                v,
                part,
                armor_id: *id,
                thickness: thick as f32 * thickness_f,
                spaced,
            });
        }
    }
    for v in raw.barrels.iter().filter(|b| b.0 == gun_name).flat_map(|b| &b.1) {
        out.push(Plate {
            normal: normalize(cross(sub(v[1], v[0]), sub(v[2], v[0]))),
            v: *v,
            part: Part::Barrel,
            armor_id: 0,
            // Enhanced Armor doesn't count here, the game files turn it off for guns
            thickness: gun.barrel as f32,
            spaced: false,
        });
    }
    if chassis.track_armor > 0.0 {
        for (k, (_, tris)) in raw.tracks.iter().enumerate() {
            out.extend(tris.iter().map(|v| Plate {
                normal: normalize(cross(sub(v[1], v[0]), sub(v[2], v[0]))),
                v: *v,
                part: Part::Track,
                armor_id: k as i32,
                thickness: chassis.track_armor as f32,
                spaced: false,
            }));
        }
    }
    out
}

// ---------------------------------------------------------------- shot math

/// Shell numbers the penetration math needs.
#[derive(Clone, Copy, Debug)]
pub struct ShotShell {
    pub pen: f32,
    pub caliber: f32,
    pub normalization: f32, // radians
    pub ricochet: f32,      // radians
    pub explosive: bool,
    pub he: bool,
    pub damage: f32,
    pub explosion_radius: f32,
}

impl ShotShell {
    pub fn from(s: &Shell, pen: f64) -> Self {
        let he = s.kind == "HIGH_EXPLOSIVE" || s.kind == "ARMOR_PIERCING_HE";
        let explosive = he || s.kind == "HOLLOW_CHARGE";
        ShotShell {
            pen: pen as f32,
            caliber: s.caliber as f32,
            normalization: (s.normalization as f32).to_radians(),
            ricochet: if explosive { 90f32.to_radians() } else { (s.ricochet as f32).to_radians() },
            explosive,
            he,
            damage: s.damage as f32,
            explosion_radius: s.explosion_radius as f32,
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct PlateHit {
    /// impact angle from the plate's normal, radians
    pub angle: f32,
    pub effective: f32,
    pub ricochet: bool,
    pub three_cal: bool,
    pub two_cal: bool,
}

/// Effective thickness and ricochet for one plate at one impact angle.
pub fn plate_hit(thickness: f32, angle: f32, s: &ShotShell) -> PlateHit {
    let three_cal = s.caliber > thickness * 3.0;
    // 70 degrees: "that one bounced". 69 degrees: straight through my ammo rack.
    // one degree decides who goes back to the garage.
    let ricochet = !three_cal && angle >= s.ricochet;
    let two_cal = thickness > 0.0 && s.caliber / thickness > 2.0;
    let norm = if two_cal { 1.4 * s.normalization * s.caliber / (2.0 * thickness) } else { s.normalization };
    let effective = thickness / (angle - norm).max(0.0).cos().max(1e-4);
    PlateHit { angle, effective, ricochet, three_cal, two_cal }
}

// 5%. FIVE. and yet it low rolls every time the guy has 12 hp left.
// i have read the files. the files are clean. it's personal.
pub const RANDOM: f32 = 0.05;

/// Penetration chance (0..1) and HE splash (0 or 1) through a primary plate,
/// optionally behind a spaced plate `gap` meters in front of it.
pub fn shot(primary: &PlateHit, primary_thickness: f32, spaced: Option<(&PlateHit, f32)>, s: &ShotShell) -> (f32, f32) {
    let under_spaced = spaced.is_some();
    // the three-caliber rule also applies to anything under spaced armor
    if primary.ricochet && !under_spaced {
        return (0.0, 0.0);
    }
    let _ = primary_thickness;
    let effective = primary.effective;
    let mut required = effective / s.pen.max(1.0);
    let mut splash = 0.0;
    if let Some((sp, gap)) = spaced {
        // a spaced plate the shell bounces off counts as eating one full penetration
        let sp_ratio = if sp.ricochet { 1.0 } else { sp.effective / s.pen.max(1.0) };
        if s.explosive {
            if s.he {
                let dmg = 0.5 * s.damage * (1.0 - gap / s.explosion_radius.max(0.01)) - 1.1 * (effective + sp_ratio * s.pen);
                return (0.0, if dmg >= 0.0 { 1.0 } else { 0.0 });
            }
            // HEAT loses half its penetration per meter after the spaced plate
            let jet = 1.0 - 0.5 * gap;
            required = if jet > 0.0 { (effective / jet + sp_ratio * s.pen) / s.pen.max(1.0) } else { 2.0 };
        } else {
            required += sp_ratio;
        }
    }
    let chance = ((1.0 + RANDOM - required) / (2.0 * RANDOM)).clamp(0.0, 1.0);
    if s.he && !under_spaced {
        splash = if 0.5 * s.damage - 1.1 * effective >= 0.0 { 1.0 } else { 0.0 };
    }
    (chance, splash)
}

/// `shot`, but also through the gun barrel or a track: (their armor, meters from there to
/// the next plate, 0 when they're behind a spaced one).
/// They take their armor off the shell once and the shell flies on.
pub fn shot_past_barrel(
    primary: &PlateHit,
    primary_thickness: f32,
    spaced: Option<(&PlateHit, f32)>,
    barrel: Option<(f32, f32)>,
    s: &ShotShell,
) -> (f32, f32) {
    let Some((mm, gap)) = barrel else { return shot(primary, primary_thickness, spaced, s) };
    if s.he {
        // it goes off on the first thing it touches
        let gap = gap + spaced.map(|(_, g)| g).unwrap_or(0.0);
        let behind = primary.effective + spaced.map(|(h, _)| h.effective).unwrap_or(0.0);
        let dmg = 0.5 * s.damage * (1.0 - gap / s.explosion_radius.max(0.01)) - 1.1 * behind;
        return (0.0, if dmg >= 0.0 { 1.0 } else { 0.0 });
    }
    let mut left = s.pen - mm;
    if s.explosive {
        left *= 1.0 - 0.5 * gap;
    }
    if left <= 1.0 {
        return (0.0, 0.0);
    }
    // a shell that already went through something can't bounce anymore
    let nothing = PlateHit::default();
    shot(primary, primary_thickness, spaced.or(Some((&nothing, 0.0))), &ShotShell { pen: left, ..*s })
}

// ---------------------------------------------------------------- small vector math

pub fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
// normalize: more than anyone ever did for me
pub fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 1e-12 { scale(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gun_tilts_the_right_way() {
        let mut p = [Plate {
            v: [[0.0, 2.0, -4.0]; 3],
            normal: [0.0, 0.0, -1.0],
            part: Part::Gun,
            armor_id: 1,
            thickness: 10.0,
            spaced: false,
        }];
        tilt_gun(&mut p, [0.0, 2.0, 0.0], -10f32.to_radians());
        // a 4 m barrel lowered 10 degrees: the muzzle drops 0.69 m and stays in front
        assert!((p[0].v[0][1] - 1.305).abs() < 0.01 && p[0].v[0][2] < -3.9);
    }

    #[test]
    fn barrel_takes_its_armor_once() {
        let s = ShotShell { pen: 250.0, caliber: 120.0, normalization: 0.0, ricochet: 1.22, explosive: false, he: false, damage: 400.0, explosion_radius: 0.0 };
        let plate = |mm: f32| plate_hit(mm, 0.0, &s);
        // 60 mm of barrel: a 200 mm plate behind it holds, a 150 mm one doesn't
        assert_eq!(shot(&plate(200.0), 200.0, None, &s).0, 1.0);
        assert_eq!(shot_past_barrel(&plate(200.0), 200.0, None, Some((60.0, 2.0)), &s).0, 0.0);
        assert_eq!(shot_past_barrel(&plate(150.0), 150.0, None, Some((60.0, 2.0)), &s).0, 1.0);
        // HEAT also loses half its penetration per meter behind it
        let heat = ShotShell { explosive: true, ..s };
        assert_eq!(shot_past_barrel(&plate(50.0), 50.0, None, Some((20.0, 1.9)), &heat).0, 0.0);
        let he = ShotShell { explosive: true, he: true, explosion_radius: 1.5, ..s };
        assert_eq!(shot_past_barrel(&plate(20.0), 20.0, None, Some((60.0, 2.0)), &he), (0.0, 0.0));
    }

    #[test]
    fn barrels_end_where_the_game_says() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let (db, p) = (crate::data::load(Path::new(&p)).unwrap(), std::path::PathBuf::from(&p));
        for t in &db.tanks {
            let Ok(raw) = load_raw(&p, t) else { continue };
            if raw.barrels.is_empty() {
                continue;
            }
            let l = t.top_loadout();
            let gun = &t.turrets[l.turret].guns[l.gun];
            let z = |part| {
                let plates = assemble(&raw, t, l, 1.0);
                plates.iter().filter(|p| p.part == part).flat_map(|p| p.v).map(|v| v[2]).fold(f32::MAX, f32::min)
            };
            let pivot = gun_pivot(t, l).unwrap();
            // the box in the tank's parameter file, measured from the gun's pivot
            let info = dvpl::read_string(&p.join(format!("Data/3d/Tanks/Parameters/{}/{}.yaml.dvpl", t.nation, t.key))).unwrap();
            let part = info.split("\ncollision:").nth(1).unwrap().split(&format!("gun_{:02}:", gun.model_id)).nth(1).unwrap();
            let max = part.split("max: [").nth(1).unwrap().split(']').next().unwrap();
            let tip: f32 = max.split(',').nth(1).unwrap().trim().parse().unwrap();
            println!("{}: barrel {} mm, tip {:.2} m, game's box {tip:.2} m, mantlet ends {:.2} m", t.name, gun.barrel, pivot[2] - z(Part::Barrel), pivot[2] - z(Part::Gun));
            assert!((pivot[2] - z(Part::Barrel) - tip).abs() < 0.05, "{}", t.name);
        }
    }

    #[test]
    fn tracks_fill_the_games_box() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let (db, p) = (crate::data::load(Path::new(&p)).unwrap(), std::path::PathBuf::from(&p));
        for t in &db.tanks {
            let Ok(raw) = load_raw(&p, t) else { continue };
            if raw.tracks.is_empty() {
                println!("{}: no tracks", t.name);
                continue;
            }
            let v: Vec<_> = raw.tracks.iter().flat_map(|k| &k.1).flatten().collect();
            let info = dvpl::read_string(&p.join(format!("Data/3d/Tanks/Parameters/{}/{}.yaml.dvpl", t.nation, t.key))).unwrap();
            let part = info.split("\ncollision:").nth(1).unwrap().split("chassis:").nth(1).unwrap();
            let edge = |name: &str| -> Vec<f32> { part.split(name).nth(1).unwrap().split(']').next().unwrap().split(',').map(|n| n.trim().parse().unwrap()).collect() };
            let (min, max) = (edge("min: ["), edge("max: ["));
            // the file is Z-up
            let far = |k: usize, sign: f32| v.iter().map(|v| v[k] * sign).fold(f32::MIN, f32::max);
            let off = [far(0, 1.0) - max[0], far(0, -1.0) + min[0], far(1, 1.0) - max[2], far(1, -1.0) + min[2], far(2, -1.0) - max[1], far(2, 1.0) + min[1]];
            println!("{}: {} mm, off by {off:.2?} m, {} triangles", t.name, t.chassis[0].track_armor, v.len() / 3);
            assert!(t.chassis[0].track_armor > 0.0 && off.iter().all(|o| o.abs() < 0.06), "{}", t.name);
        }
    }

    /// BLITZ_PATH=... cargo test armor -- --nocapture
    #[test]
    fn armor_load() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(Path::new(&p)).unwrap();
        let key = std::env::var("BLITZ_TANK").unwrap_or("A116_XM551".into());
        let t = db.tanks.iter().find(|t| t.key == key).unwrap();
        let raw = load_raw(Path::new(&p), t).unwrap();
        for (n, tris) in &raw.nodes {
            let mut ids: Vec<i32> = tris.iter().map(|t| t.1).collect();
            ids.sort();
            ids.dedup();
            println!("node {n}: {} tris, armor ids {ids:?}", tris.len());
        }
        let plates = assemble(&raw, t, t.top_loadout(), 1.0);
        println!("{} plates for top loadout", plates.len());
        for part in [Part::Hull, Part::Turret, Part::Gun] {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in plates.iter().filter(|p| p.part == part) {
                for v in p.v { for k in 0..3 { lo[k] = lo[k].min(v[k]); hi[k] = hi[k].max(v[k]); } }
            }
            println!("{part:?} bbox {lo:?} .. {hi:?}");
        }
        let tu = &t.turrets[t.top_loadout().turret];
        println!("hull pos {:?} turret pos {:?} gun pos {:?} turret model {} gun model {}", t.chassis.last().unwrap().hull_position, t.turret_position, tu.gun_position, tu.model_id, tu.guns.last().unwrap().model_id);
        for p in plates.iter().take(3) {
            println!("{:?} #{} {}mm spaced={} {:?}", p.part, p.armor_id, p.thickness, p.spaced, p.v[0]);
        }
    }
}
