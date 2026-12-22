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
    Gun,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Part::Hull => "Hull",
            Part::Turret => "Turret",
            Part::Gun => "Gun",
        }
    }
}

/// Raw collision geometry of one tank, in the game's Y-up space but not yet
/// moved to where each module sits.
pub struct RawModel {
    /// (lowercased node name, triangles with their armor id)
    pub nodes: Vec<(String, Vec<([[f32; 3]; 3], i32)>)>,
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
    Ok(RawModel { nodes })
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
    for p in plates.iter_mut().filter(|p| p.part == Part::Gun) {
        p.v = p.v.map(|v| add(turn(sub(v, pivot)), pivot));
        p.normal = turn(p.normal);
    }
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
    out
}

// ---------------------------------------------------------------- shot math

/// Shell numbers the penetration math needs.
#[derive(Clone, Copy)]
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
    let ricochet = !three_cal && angle >= s.ricochet;
    let two_cal = thickness > 0.0 && s.caliber / thickness > 2.0;
    let norm = if two_cal { 1.4 * s.normalization * s.caliber / (2.0 * thickness) } else { s.normalization };
    let effective = thickness / (angle - norm).max(0.0).cos().max(1e-4);
    PlateHit { angle, effective, ricochet, three_cal, two_cal }
}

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
