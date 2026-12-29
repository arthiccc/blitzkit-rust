//! Reads tank data straight out of a local World of Tanks Blitz install.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};

use crate::dvpl;
use crate::mechanics;
use crate::mods::{self, Catalog, Mods};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Class {
    Light,
    Medium,
    Heavy,
    TankDestroyer,
    Unknown,
}

impl Class {
    pub fn label(self) -> &'static str {
        match self {
            Class::Light => "Light",
            Class::Medium => "Medium",
            Class::Heavy => "Heavy",
            Class::TankDestroyer => "TD",
            Class::Unknown => "?",
        }
    }
    pub fn plural(self) -> &'static str {
        match self {
            Class::Light => "lights",
            Class::Medium => "mediums",
            Class::Heavy => "heavies",
            Class::TankDestroyer => "TDs",
            Class::Unknown => "tanks",
        }
    }
    /// the class names used inside the game files
    pub fn game_tag(self) -> &'static str {
        match self {
            Class::Light => "lightTank",
            Class::Medium => "mediumTank",
            Class::Heavy => "heavyTank",
            Class::TankDestroyer => "AT-SPG",
            Class::Unknown => "",
        }
    }
    pub const ALL: [Class; 4] = [Class::Light, Class::Medium, Class::Heavy, Class::TankDestroyer];
}

pub fn nation_label(n: &str) -> String {
    match n {
        "usa" => "U.S.A.".into(),
        "ussr" => "U.S.S.R.".into(),
        "uk" => "U.K.".into(),
        "germany" => "Germany".into(),
        "france" => "France".into(),
        "china" => "China".into(),
        "japan" => "Japan".into(),
        "european" => "European".into(),
        "other" => "Mercenaries".into(),
        other => other.to_string(),
    }
}

/// armor id -> (thickness mm, spaced armor?)
pub type ArmorMap = HashMap<i32, (f64, bool)>;

fn parse_armor(n: Option<Node>) -> ArmorMap {
    let mut m = HashMap::new();
    if let Some(n) = n {
        for a in elems(n) {
            let tag = a.tag_name().name();
            let Some(id) = tag.strip_prefix("armor_").and_then(|x| x.parse::<i32>().ok()) else { continue };
            let Some(v) = a.text().and_then(|t| nums(t).first().copied()) else { continue };
            // a repeated tag overrides the earlier one, like the game does
            m.insert(id, (v, child(a, "vehicleDamageFactor").is_some()));
        }
    }
    m
}

/// A position from the tank files, in the same space as the converted models.
/// The files use +Z forward, the models -Z forward, so Z flips (as in BlitzKit).
fn vec3(s: Option<&str>) -> [f32; 3] {
    let v = nums(s.unwrap_or(""));
    [
        v.first().copied().unwrap_or(0.0) as f32,
        v.get(1).copied().unwrap_or(0.0) as f32,
        -v.get(2).copied().unwrap_or(0.0) as f32,
    ]
}

/// "vehicles/.../Turret_02.model" -> 2
fn model_number(models: Option<Node>) -> u32 {
    models
        .and_then(|m| child_text(m, "undamaged"))
        .and_then(|p| p.rsplit('/').next())
        .and_then(|f| f.split('.').next())
        .and_then(|stem| stem.split('_').nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
}

#[derive(Clone, Debug)]
pub struct Shell {
    pub name: String,
    pub kind: String,
    pub icon: String,
    pub caliber: f64,
    pub damage: f64,
    pub module_damage: f64,
    pub pen_near: f64,
    pub pen_far: f64,
    pub speed: f64,
    pub normalization: f64,
    pub ricochet: f64,
    pub max_distance: f64,
    pub explosion_radius: f64,
    /// steered by the player after firing
    pub guided: bool,
}

impl Shell {
    pub fn kind_short(&self) -> &str {
        match self.kind.as_str() {
            "ARMOR_PIERCING" => "AP",
            "ARMOR_PIERCING_CR" => "APCR",
            "HIGH_EXPLOSIVE" => "HE",
            "HOLLOW_CHARGE" => "HEAT",
            "ARMOR_PIERCING_HE" => "HESH",
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Clip {
    pub count: u32,
    /// shots per minute inside the clip
    pub rate: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct RearPitch {
    pub elevation: f64,
    pub depression: f64,
    /// half-width of the rear zone in degrees
    pub arc: f64,
}

/// Damage that depends on the distance to the target.
#[derive(Clone, Debug, PartialEq)]
pub struct Assault {
    /// shell kinds it works with
    pub kinds: Vec<String>,
    /// (up to this many meters, damage factor), nearest first
    pub ranges: Vec<(f64, f64)>,
}

impl Assault {
    fn parse(n: Node) -> Option<Self> {
        let mut ranges: Vec<(f64, f64)> =
            child(n, "sectors").into_iter().flat_map(elems).filter_map(|s| Some((num(s, "distance")?, num(s, "factor")?))).collect();
        ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let kinds = child_text(n, "kinds").unwrap_or("").split_whitespace().map(String::from).collect();
        (!ranges.is_empty()).then_some(Assault { kinds, ranges })
    }

    pub fn works_with(&self, s: &Shell) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&s.kind)
    }

    /// Point blank and longest range factors.
    pub fn best_and_worst(&self) -> (f64, f64) {
        (self.ranges[0].1, self.ranges[self.ranges.len() - 1].1)
    }

    /// One line per range, with the damage of the gun's first shell it works with.
    pub fn text(&self, shells: &[Shell]) -> String {
        let shell = shells.iter().find(|s| self.works_with(s));
        let mut kinds: Vec<&str> = shells.iter().filter(|s| self.works_with(s)).map(Shell::kind_short).collect();
        kinds.dedup();
        let mut out = format!("Damage depends on the distance: the closer, the more. {} only.", kinds.join(" and "));
        let last = self.ranges.len() - 1;
        for (k, (to, factor)) in self.ranges.iter().enumerate() {
            let from = if k > 0 { self.ranges[k - 1].0 } else { 0.0 };
            let range = match k {
                0 => format!("{to:.0} m or less"),
                k if k == last => format!("{from:.0} m or more"),
                _ => format!("{from:.0} to {to:.0} m"),
            };
            let damage = shell.map(|s| format!(" = {:.0}", s.damage * factor)).unwrap_or_default();
            out += &format!("\n• {range}: damage x {:.0}%{damage}", factor * 100.0);
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Gun {
    pub name: String,
    pub tier: u32,
    /// all reload values; more than one means an autoreloader
    pub reloads: Vec<f64>,
    pub aim_time: f64,
    pub dispersion: f64,
    pub disp_turret: f64,
    pub disp_after_shot: f64,
    pub disp_damaged: f64,
    pub depression: f64,
    pub elevation: f64,
    pub rear: Option<RearPitch>,
    /// other limits over the front of the hull
    pub front: Option<RearPitch>,
    /// degrees over which the gun goes from one set of limits to another
    pub ease: f64,
    pub max_ammo: u32,
    pub weight: f64,
    pub invis_at_shot: f64,
    pub clip: Option<Clip>,
    /// Assault Shells
    pub assault: Option<Assault>,
    /// shells fired by one press
    pub burst: u32,
    pub tags: Vec<String>,
    pub shells: Vec<Shell>,
    pub armor: ArmorMap,
    /// armor of the barrel itself, taken off a shell once whatever the angle
    pub barrel: f64,
    pub hp: f64,
    /// how far the gun turns side to side, in degrees (360 = all the way round)
    pub yaw: f64,
    /// how far to the left and right, when it can't go all the way round
    pub swing: Option<(f64, f64)>,
    /// number in the model name, e.g. Gun_01 -> 1
    pub model_id: u32,
}

impl Gun {
    /// The closest the gun can get to `up` and `turn` (left), in degrees. `more`
    /// is the extra depression and elevation from equipment.
    pub fn limit(&self, up: f32, turn: f32, more: (f64, f64)) -> (f32, f32) {
        let turn = (turn as f64 + 180.0).rem_euclid(360.0) - 180.0;
        let turn = self.swing.map_or(turn, |(left, right)| turn.clamp(-right.max(0.0), left.max(0.0)));
        let (mut down, mut top) = (self.depression + more.0, self.elevation + more.1);
        for (zone, off) in [(self.rear, 180.0 - turn.abs()), (self.front, turn.abs())] {
            let Some(z) = zone else { continue };
            let past = off - z.arc / 2.0;
            if past <= self.ease {
                let k = if past <= 0.0 { 0.0 } else { past / self.ease };
                // equipment doesn't help inside a zone
                down = if k == 0.0 { z.depression } else { z.depression * (1.0 - k) + self.depression * k };
                top = if k == 0.0 { z.elevation } else { z.elevation * (1.0 - k) + self.elevation * k };
            }
        }
        ((up as f64).clamp(-down, top.max(-down)) as f32, turn as f32)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GunType {
    Regular,
    Clip,
    Autoreloader,
}

impl GunType {
    pub fn label(self) -> &'static str {
        match self {
            GunType::Regular => "Regular",
            GunType::Clip => "Autoloader (clip)",
            GunType::Autoreloader => "Autoreloader",
        }
    }
}

impl Gun {
    pub fn gun_type(&self) -> GunType {
        if self.reloads.len() > 1 {
            GunType::Autoreloader
        } else if self.clip.is_some_and(|c| c.count > 1) {
            GunType::Clip
        } else {
            GunType::Regular
        }
    }
}

#[derive(Clone, Debug)]
pub struct Turret {
    pub name: String,
    pub tier: u32,
    pub hp: f64,
    pub traverse: f64,
    pub view_range: f64,
    pub weight: f64,
    pub invis_factor: f64,
    pub rotator_hp: f64,
    pub optics_hp: f64,
    pub guns: Vec<Gun>,
    pub armor: ArmorMap,
    pub model_id: u32,
    /// gun pivot relative to the turret origin (Y up)
    pub gun_position: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct Engine {
    pub name: String,
    pub tier: u32,
    pub power: f64,
    pub weight: f64,
    pub fire_chance: f64,
    pub hp: f64,
}

#[derive(Clone, Debug)]
pub struct Chassis {
    pub name: String,
    pub tier: u32,
    pub traverse: f64,
    pub weight: f64,
    /// hard, medium, soft ground resistance (lower is better)
    pub terrain: [f64; 3],
    pub disp_move: f64,
    pub disp_rotation: f64,
    /// hull position relative to the tank origin (Y up)
    pub hull_position: [f32; 3],
    pub track_armor: f64,
    pub hp: f64,
    /// how far a track repairs itself, Enhanced Tracks bring it back to `hp`
    pub hp_repaired: f64,
    /// seconds until a broken track drives again, with nothing speeding it up
    pub repair: f64,
}

#[derive(Clone, Debug)]
pub struct Tank {
    pub nation: String,
    /// country inside "european", e.g. poland
    pub subnation: Option<String>,
    pub key: String,
    pub id: u32,
    pub name: String,
    pub tier: u32,
    pub class: Class,
    pub premium: bool,
    pub collector: bool,
    /// test, deprecated or not in production
    pub hidden: bool,
    pub tags: Vec<String>,
    pub price: f64,
    pub price_gold: bool,
    /// XP to research this tank from `parent`
    pub research_xp: Option<f64>,
    /// the tank before it on the cheapest route from tier I
    pub parent: Option<usize>,
    /// every tank that leads to it, and the XP it costs from there
    pub parents: Vec<(usize, f64)>,
    pub children: Vec<usize>,
    unlock_targets: Vec<(String, f64)>,
    pub crew: Vec<String>,
    pub equipment_preset: String,
    /// special mode -> combat role
    pub roles: Vec<(String, String)>,
    pub consumable_slots: u32,
    pub provision_slots: u32,
    pub hull_hp: f64,
    pub ammo_hp: f64,
    pub fuel_hp: f64,
    pub hull_weight: f64,
    pub hull_armor: ArmorMap,
    /// turret origin relative to the hull (Y up)
    pub turret_position: [f32; 3],
    pub other_weight: f64,
    pub speed_forward: f64,
    pub speed_backward: f64,
    pub camo_still: f64,
    pub camo_moving: f64,
    /// credit coefficient after enrichment / before, 0 when it can't be enriched
    pub enrichment_boost: f64,
    /// keys of the tank's special mechanics
    pub mechanics: Vec<&'static str>,
    pub turrets: Vec<Turret>,
    pub engines: Vec<Engine>,
    pub chassis: Vec<Chassis>,
}

/// One chosen set of modules for a tank.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loadout {
    pub turret: usize,
    pub gun: usize,
    pub engine: usize,
    pub chassis: usize,
    pub shell: usize,
}

/// Every number on the tank page, after modules and equipment are applied.
pub struct Stats<'a> {
    pub turret: &'a Turret,
    pub gun: &'a Gun,
    pub shell: Option<&'a Shell>,
    pub gun_type: GunType,

    pub hp: f64,
    pub weight_t: f64,
    pub power: f64,
    pub power_to_weight: f64,
    pub dpm: f64,
    pub damage: f64,
    pub pen_near: f64,
    pub pen_far: f64,
    pub shell_speed: f64,
    /// single reload, clip reload, or average for autoreloaders
    pub reload: f64,
    pub reloads: Vec<f64>,
    pub intra_clip: Option<f64>,
    pub aim_time: f64,
    pub dispersion: f64,
    pub disp_move: f64,
    pub disp_rotation: f64,
    pub disp_turret: f64,
    pub disp_after_shot: f64,
    pub disp_damaged: f64,
    pub depression: f64,
    pub elevation: f64,
    pub rear: Option<RearPitch>,
    pub speed_forward: f64,
    pub speed_backward: f64,
    pub terrain: [f64; 3],
    pub hull_traverse: f64,
    pub turret_traverse: f64,
    pub view_range: f64,
    pub camo_still: f64,
    pub camo_moving: f64,
    pub camo_shot_still: f64,
    pub camo_shot_moving: f64,
    pub fire_chance: f64,
    /// seconds until a broken track drives again
    pub track_repair: f64,
    /// the same with the crew's Repairs skill maxed
    pub track_repair_skilled: Option<f64>,
}

impl Tank {
    /// The fully upgraded setup (last module of each kind).
    pub fn top_loadout(&self) -> Loadout {
        let turret = self.turrets.len().saturating_sub(1);
        let gun = self.turrets.get(turret).map(|t| t.guns.len().saturating_sub(1)).unwrap_or(0);
        Loadout {
            turret,
            gun,
            engine: self.engines.len().saturating_sub(1),
            chassis: self.chassis.len().saturating_sub(1),
            shell: 0,
        }
    }

    /// The stock setup (first module of each kind).
    pub fn stock_loadout(&self) -> Loadout {
        Loadout::default()
    }

    /// The id the game and Wargaming's API use: (list id << 8) | (nation << 4) | 1
    pub fn tank_id(&self) -> Option<u32> {
        let nation = match self.nation.as_str() {
            "ussr" => 0,
            "germany" => 1,
            "usa" => 2,
            "china" => 3,
            "france" => 4,
            "uk" => 5,
            "japan" => 6,
            "other" => 7,
            "european" => 8,
            _ => return None,
        };
        Some((self.id << 8) | (nation << 4) | 1)
    }

    pub fn type_label(&self) -> &'static str {
        if self.collector {
            "Collector"
        } else if self.premium {
            "Premium"
        } else {
            "Tech tree"
        }
    }

    /// Tags the game checks in consumable/provision filters.
    pub fn extended_tags(&self, l: Loadout) -> Vec<String> {
        let mut t = self.tags.clone();
        if let Some(g) = self.turrets.get(l.turret).and_then(|t| t.guns.get(l.gun)) {
            t.extend(g.tags.iter().cloned());
            if g.gun_type() == GunType::Clip {
                t.push("clip".into());
            }
        }
        t
    }

    pub fn stats(&self, l: Loadout, m: &Mods) -> Option<Stats<'_>> {
        let turret = self.turrets.get(l.turret)?;
        let gun = turret.guns.get(l.gun)?;
        let engine = self.engines.get(l.engine)?;
        let chassis = self.chassis.get(l.chassis)?;
        let shell = gun.shells.get(l.shell).or(gun.shells.first());
        let gun_type = gun.gun_type();

        let weight_kg =
            self.hull_weight + self.other_weight + turret.weight + gun.weight + engine.weight + chassis.weight;
        let weight_t = weight_kg / 1000.0;

        // A 100% crew, as the garage shows it. The commander lends the others 10%
        // of his level, and a role nobody has as a main job gets half of that.
        let commander = 1.0 + m.crew_pct / 100.0;
        let skill = |role: &str| -> f64 {
            let main = self.crew.iter().any(|c| c.split(' ').next() == Some(role));
            crew_factor(commander * if main { 1.1 } else { 1.05 })
        };
        let (loader, gunner, driver) = (skill("Loader"), skill("Gunner"), skill("Driver"));
        let power = engine.power * m.power_f;

        // reload: factor (rammer), then reload-speed bonuses (berserk)
        let speedup = 1.0 + m.reload_speed_pct / 100.0;
        let reloads: Vec<f64> = gun.reloads.iter().map(|r| r * m.reload_f / speedup / loader).collect();
        let clip_reload_f = if gun_type == GunType::Clip { m.clip_reload_f } else { 1.0 };
        let reload = match gun_type {
            GunType::Autoreloader => reloads.iter().sum::<f64>() / reloads.len() as f64,
            _ => reloads.first().copied().unwrap_or(0.0) * clip_reload_f,
        };
        let intra_clip = match (gun_type, gun.clip) {
            (GunType::Clip | GunType::Autoreloader, Some(c)) => Some(60.0 / c.rate.max(1.0)),
            _ => None,
        };

        let damage = shell.map(|s| s.damage).unwrap_or(0.0) * m.damage_f;
        let dpm = match (gun_type, gun.clip) {
            (GunType::Autoreloader, _) => {
                // long fights: keep firing the shell that comes back fastest.
                // It can't be the first one unless the magazine is empty.
                let gap = intra_clip.unwrap_or(0.0);
                let cycle = reloads.iter().enumerate().map(|(k, r)| if k > 0 { r + gap } else { *r }).fold(f64::MAX, f64::min);
                damage * 60.0 / cycle.max(0.01)
            }
            (GunType::Clip, Some(c)) => {
                let intra = (c.count - 1) as f64 * 60.0 / c.rate.max(1.0);
                damage * c.count as f64 * 60.0 / (reload + intra)
            }
            _ => damage * 60.0 / reload.max(0.01),
        };

        let (pen_near, pen_far) = match shell {
            Some(s) => {
                let bonus = 1.0 + m.pen_pct(&s.kind) / 100.0;
                let near = s.pen_near * bonus;
                let drop = (s.pen_near - s.pen_far) * bonus * m.pen_drop_f;
                (near, near - drop)
            }
            None => (0.0, 0.0),
        };

        let terrain = [
            chassis.terrain[0] / m.terrain_f[0] / driver,
            chassis.terrain[1] / m.terrain_f[1] / driver,
            chassis.terrain[2] / m.terrain_f[2] / driver,
        ];
        let class = self.class.game_tag();
        let camo_base_still = self.camo_still * turret.invis_factor;
        let camo_base_moving = self.camo_moving * turret.invis_factor;
        let camo_still = camo_base_still + m.camo_still_add(class);
        let camo_moving = camo_base_moving + m.camo_moving_add(class);

        Some(Stats {
            turret,
            gun,
            shell,
            gun_type,
            hp: (self.hull_hp + turret.hp) * m.hp_f,
            weight_t,
            power,
            power_to_weight: power / weight_t.max(0.001),
            dpm,
            damage,
            pen_near,
            pen_far,
            shell_speed: shell.map(|s| s.speed * m.shell_speed_f).unwrap_or(0.0),
            reload,
            reloads,
            intra_clip,
            aim_time: gun.aim_time * m.aim_f / gunner,
            dispersion: gun.dispersion * m.dispersion_f / gunner,
            disp_move: chassis.disp_move * m.disp_factor_f,
            disp_rotation: chassis.disp_rotation * m.disp_factor_f,
            disp_turret: gun.disp_turret * m.disp_factor_f,
            disp_after_shot: gun.disp_after_shot,
            disp_damaged: gun.disp_damaged,
            depression: gun.depression + m.pitch_down,
            elevation: gun.elevation + m.pitch_up,
            rear: gun.rear,
            speed_forward: self.speed_forward + m.speed_fwd_add,
            speed_backward: self.speed_backward + m.speed_bwd_add,
            terrain,
            hull_traverse: chassis.traverse * m.hull_traverse_f,
            turret_traverse: turret.traverse * m.turret_traverse_f * gunner,
            view_range: turret.view_range * (1.0 + m.view_pct(class) / 100.0) * crew_factor(commander),
            camo_still,
            camo_moving,
            camo_shot_still: camo_still * gun.invis_at_shot,
            camo_shot_moving: camo_moving * gun.invis_at_shot,
            fire_chance: engine.fire_chance,
            track_repair: chassis.repair / m.repair_f,
            track_repair_skilled: (m.repair_skill > 0.0).then(|| chassis.repair / m.repair_f / (1.0 + m.repair_skill)),
        })
    }
}

/// How much better than its raw file value a stat is at crew level `level` (1.0 = 100%).
fn crew_factor(level: f64) -> f64 {
    (0.375 * level + 0.5) / 0.875
}

pub struct Db {
    pub version: String,
    pub tanks: Vec<Tank>,
    pub catalog: Catalog,
    pub maps: Vec<crate::maps::Map>,
    /// legendary camos and other looks made for one tank
    pub camos: Vec<crate::skins::Camo>,
    pub warnings: Vec<String>,
}

impl Db {
    /// XP to get tank `c` from tank `p`.
    pub fn xp_from(&self, p: usize, c: usize) -> Option<f64> {
        self.tanks[c].parents.iter().find(|e| e.0 == p).map(|e| e.1)
    }

    /// XP and credits a research line costs.
    pub fn line_cost(&self, line: &[usize]) -> (f64, f64) {
        let xp = line.windows(2).filter_map(|w| self.xp_from(w[0], w[1])).sum();
        (xp, line.iter().map(|j| self.tanks[*j].price).sum())
    }

    /// Every way from tier I up to `i`, the least XP first.
    pub fn research_routes(&self, i: usize) -> Vec<Vec<usize>> {
        // enough for any real tank, and safe if the files ever go in circles
        const MOST: usize = 64;
        let (mut out, mut open) = (vec![], vec![vec![i]]);
        while let Some(line) = open.pop() {
            let before: Vec<usize> = self.leads(line[line.len() - 1]).filter(|p| !line.contains(p)).collect();
            if before.is_empty() || line.len() > 12 {
                out.push(line.into_iter().rev().collect::<Vec<_>>());
                continue;
            }
            for p in before {
                if open.len() + out.len() < MOST {
                    open.push(line.iter().copied().chain([p]).collect());
                }
            }
        }
        out.sort_by(|a, b| self.line_cost(a).0.total_cmp(&self.line_cost(b).0));
        out
    }

    /// What can be swapped in the first of these routes to get the others, the least
    /// extra XP first. Each part is listed once, however many routes it's in.
    pub fn detours(&self, routes: &[Vec<usize>]) -> Vec<Detour> {
        let Some(main) = routes.first() else { return vec![] };
        let mut out: Vec<Detour> = vec![];
        for r in &routes[1..] {
            // the next tank of the main route and of this one after the last they share
            let (mut m, mut k) = (0, 0);
            for (n, tank) in r.iter().enumerate() {
                let Some(at) = main.iter().skip(m).position(|x| x == tank).map(|p| p + m) else { continue };
                if at > m || n > k {
                    let (steps, instead) = (r[k..n].to_vec(), main[m..at].to_vec());
                    if !out.iter().any(|d| d.steps == steps && d.instead == instead) {
                        let whole = [&main[..m], &steps, &main[at..]].concat();
                        let xp = self.line_cost(&whole).0 - self.line_cost(main).0;
                        out.push(Detour { steps, instead, xp });
                    }
                }
                (m, k) = (at + 1, n + 1);
            }
        }
        out.sort_by(|a, b| a.xp.total_cmp(&b.xp));
        out
    }

    /// The tanks you can research `i` from. Ones no longer in the game only count
    /// when there is nothing else.
    fn leads(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        leads(&self.tanks, i).map(|e| e.0)
    }

    /// Tanks from tier I up to `i` along the cheapest research line.
    #[cfg(test)]
    pub fn research_line(&self, i: usize) -> Vec<usize> {
        let mut line = vec![i];
        let mut cur = i;
        while let Some(p) = self.tanks[cur].parent {
            if line.contains(&p) {
                break;
            }
            line.push(p);
            cur = p;
        }
        line.reverse();
        line
    }
}

// ---------------------------------------------------------------- xml helpers

pub(crate) fn elems<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(|c| c.is_element())
}

pub(crate) fn child<'a, 'i>(n: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    elems(n).find(|c| c.has_tag_name(tag))
}

pub(crate) fn text<'a>(n: Node<'a, '_>) -> &'a str {
    n.text().map(str::trim).unwrap_or("")
}

pub(crate) fn child_text<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    child(n, tag).map(text).filter(|s| !s.is_empty())
}

pub(crate) fn num(n: Node, tag: &str) -> Option<f64> {
    child_text(n, tag)?.split_whitespace().next()?.parse().ok()
}

pub(crate) fn nums(s: &str) -> Vec<f64> {
    s.split_whitespace().filter_map(|p| p.parse().ok()).collect()
}

/// Looks in the vehicle's own node first, then the shared component node.
fn mnum(v: Node, s: Option<Node>, tag: &str) -> Option<f64> {
    num(v, tag).or_else(|| s.and_then(|s| num(s, tag)))
}

fn mtext<'a>(v: Node<'a, '_>, s: Option<Node<'a, '_>>, tag: &str) -> Option<&'a str> {
    child_text(v, tag).or_else(|| s.and_then(|s| child_text(s, tag)))
}

fn mchild<'a, 'i>(v: Node<'a, 'i>, s: Option<Node<'a, 'i>>, tag: &str) -> Option<Node<'a, 'i>> {
    child(v, tag).or_else(|| s.and_then(|s| child(s, tag)))
}

/// Nested lookup like `shotDispersionFactors/afterShot`, vehicle first.
fn mpath(v: Node, s: Option<Node>, parent: &str, tag: &str) -> Option<f64> {
    child(v, parent)
        .and_then(|p| num(p, tag))
        .or_else(|| s.and_then(|s| child(s, parent)).and_then(|p| num(p, tag)))
}

fn shared_map<'a, 'i>(doc: Option<&'a Document<'i>>) -> HashMap<&'a str, Node<'a, 'i>> {
    let mut m = HashMap::new();
    if let Some(doc) = doc {
        if let Some(shared) = child(doc.root_element(), "shared") {
            for e in elems(shared) {
                m.insert(e.tag_name().name(), e);
            }
        }
    }
    m
}

// ---------------------------------------------------------------- strings

pub struct Strings(HashMap<String, String>);

impl Strings {
    /// en.yaml is one `"key": "value"` pair per line, both JSON-style strings.
    fn parse(src: &str) -> Self {
        let mut m = HashMap::new();
        for line in src.lines() {
            let mut de = serde_json::Deserializer::from_str(line).into_iter::<String>();
            let Some(Ok(key)) = de.next() else { continue };
            let rest = &line[de.byte_offset()..];
            let rest = rest.trim_start().trim_start_matches(':').trim();
            let value =
                serde_json::from_str::<String>(rest).unwrap_or_else(|_| rest.trim_matches('"').to_string());
            m.insert(key, value);
        }
        Strings(m)
    }

    pub fn empty() -> Self {
        Strings(HashMap::new())
    }

    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key) || self.0.contains_key(key.trim_start_matches('#'))
    }

    pub fn find(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    pub fn get(&self, key: &str, fallback: &str) -> String {
        if let Some(v) = self.0.get(key) {
            return v.clone();
        }
        // some keys are stored without the leading '#'
        if let Some(v) = self.0.get(key.trim_start_matches('#')) {
            return v.clone();
        }
        if key.ends_with("tungstentip/name") {
            return "Tungsten Rounds".into();
        }
        if key.starts_with("TankMechanics/") {
            return fallback.to_string();
        }
        let tail = key.rsplit(':').next().unwrap_or(fallback);
        // a few items have no text in the files: "provisions/headOfCheese/Name" -> "Head of cheese"
        if let Some(stem) = tail.strip_suffix("/Name").or(tail.strip_suffix("/name")) {
            return words(stem.rsplit('/').next().unwrap_or(stem));
        }
        if tail.ends_with("/Description") || tail.ends_with("/descr") {
            return fallback.to_string();
        }
        let tail = tail.split('/').next().unwrap_or(tail);
        if tail.is_empty() { fallback.replace('_', " ") } else { tail.replace('_', " ") }
    }
}

/// "headOfCheese" or "ration_czech_hq" -> "Head of cheese", "Czech food (big)"
fn words(key: &str) -> String {
    if let Some((who, size)) = key.strip_prefix("ration_").and_then(|k| k.split_once('_')) {
        return format!("{} food ({})", title_case(who), if size == "hq" { "big" } else { "small" });
    }
    let mut out = String::new();
    for c in key.chars() {
        if c == '_' {
            out.push(' ');
        } else if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    title_case(&out)
}

// ---------------------------------------------------------------- loading

pub fn vehicles_dir(install: &Path) -> PathBuf {
    install.join("Data").join("XML").join("item_defs").join("vehicles")
}

pub fn looks_like_install(install: &Path) -> bool {
    vehicles_dir(install).is_dir()
}

// reads every tank in the game before you can say "just one more battle".
// it is never one more battle.
pub fn load(install: &Path) -> Result<Db, String> {
    let data = install.join("Data");
    if !looks_like_install(install) {
        return Err(format!(
            "{} doesn't look like a WoT Blitz folder (no Data\\XML\\item_defs\\vehicles)",
            install.display()
        ));
    }

    let version = dvpl::read_string(&data.join("version.txt.dvpl"))
        .map(|s| s.split_whitespace().next().unwrap_or("").to_string())
        .unwrap_or_else(|_| "unknown".into());

    let strings = dvpl::read_string(&data.join("Strings").join("en.yaml.dvpl"))
        .map(|s| Strings::parse(&s))
        .unwrap_or_else(|_| Strings::empty());

    let mut nations: Vec<String> = std::fs::read_dir(vehicles_dir(install))
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "common")
        .collect();
    nations.sort();

    // nations are independent, so load them in parallel
    let results: Vec<(Vec<Tank>, Vec<String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = nations
            .iter()
            .map(|n| {
                let dir = vehicles_dir(install).join(n);
                let strings = &strings;
                scope.spawn(move || load_nation(n, &dir, strings))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| (vec![], vec!["a loader thread crashed".into()])))
            .collect()
    });

    let mut tanks = vec![];
    let mut warnings = vec![];
    for (t, w) in results {
        tanks.extend(t);
        warnings.extend(w);
    }
    tanks.sort_by(|a, b| {
        b.tier.cmp(&a.tier).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    link_tech_tree(&mut tanks);

    let (mut catalog, cat_warn) = mods::load_catalog(&vehicles_dir(install).join("common"), &strings);
    warnings.extend(cat_warn);
    catalog.mechanics = mechanics::texts(&strings, &tanks);

    let maps = crate::maps::load(install, &strings);
    let camos = crate::skins::camos(install, &strings);
    Ok(Db { version, tanks, catalog, maps, camos, warnings })
}

/// Turns each tank's "unlocks vehicle X" entries into parent/child links.
fn link_tech_tree(tanks: &mut [Tank]) {
    let index: HashMap<(String, String), usize> =
        tanks.iter().enumerate().map(|(i, t)| ((t.nation.clone(), t.key.clone()), i)).collect();
    let mut links = vec![];
    for (i, t) in tanks.iter().enumerate() {
        for (target, xp) in &t.unlock_targets {
            if let Some(&c) = index.get(&(t.nation.clone(), target.clone())) {
                links.push((i, c, *xp));
            }
        }
    }
    for (p, c, xp) in links {
        if !tanks[p].children.contains(&c) {
            tanks[p].children.push(c);
        }
        if p != c && !tanks[c].parents.iter().any(|e| e.0 == p) {
            tanks[c].parents.push((p, xp));
        }
    }
    // the least XP from tier I. One round settles one more tier
    let mut total: Vec<f64> = tanks.iter().map(|t| if t.parents.is_empty() { 0.0 } else { f64::INFINITY }).collect();
    for _ in 0..12 {
        for c in 0..tanks.len() {
            let best = leads(tanks, c).map(|(p, xp)| (total[p] + xp, p, xp)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((sum, p, xp)) = best
                && sum < total[c]
            {
                total[c] = sum;
                tanks[c].parent = Some(p);
                tanks[c].research_xp = Some(xp);
            }
        }
    }
}

fn leads(tanks: &[Tank], i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
    let all = &tanks[i].parents;
    let gone = all.iter().all(|e| tanks[e.0].hidden);
    all.iter().copied().filter(move |e| gone || !tanks[e.0].hidden)
}

fn load_nation(nation: &str, dir: &Path, strings: &Strings) -> (Vec<Tank>, Vec<String>) {
    let mut warnings = vec![];
    let comp = |name: &str| -> Option<String> {
        dvpl::read_string(&dir.join("components").join(format!("{name}.xml.dvpl"))).ok()
    };
    let srcs: Vec<(&str, Option<String>)> =
        ["guns", "shells", "engines", "chassis", "turrets", "fuelTanks", "radios"]
            .into_iter()
            .map(|n| (n, comp(n)))
            .collect();
    let docs: HashMap<&str, Document> = srcs
        .iter()
        .filter_map(|(n, s)| {
            let s = s.as_ref()?;
            match Document::parse(s) {
                Ok(d) => Some((*n, d)),
                Err(e) => {
                    warnings.push(format!("{nation}/components/{n}.xml: {e}"));
                    None
                }
            }
        })
        .collect();

    let mut shells: HashMap<&str, Shell> = HashMap::new();
    if let Some(doc) = docs.get("shells") {
        for s in elems(doc.root_element()) {
            if child(s, "kind").is_none() {
                continue;
            }
            shells.insert(s.tag_name().name(), parse_shell(s, strings));
        }
    }

    let list_src = match dvpl::read_string(&dir.join("list.xml.dvpl")) {
        Ok(s) => s,
        Err(e) => return (vec![], vec![e]),
    };
    let list = match Document::parse(&list_src) {
        Ok(d) => d,
        Err(e) => return (vec![], vec![format!("{nation}/list.xml: {e}")]),
    };

    let ctx = Ctx {
        strings,
        guns: shared_map(docs.get("guns")),
        engines: shared_map(docs.get("engines")),
        chassis: shared_map(docs.get("chassis")),
        turrets: shared_map(docs.get("turrets")),
        fuel: shared_map(docs.get("fuelTanks")),
        radios: shared_map(docs.get("radios")),
        shells,
    };

    let mut tanks = vec![];
    for entry in elems(list.root_element()) {
        let key = entry.tag_name().name();
        let path = dir.join(format!("{key}.xml.dvpl"));
        let src = match dvpl::read_string(&path) {
            Ok(s) => s,
            Err(e) => {
                warnings.push(e);
                continue;
            }
        };
        let doc = match Document::parse(&src) {
            Ok(d) => d,
            Err(e) => {
                warnings.push(format!("{nation}/{key}.xml: {e}"));
                continue;
            }
        };
        match parse_tank(nation, key, entry, doc.root_element(), &ctx) {
            Some(t) => tanks.push(t),
            None => warnings.push(format!("{nation}/{key}: missing modules, skipped")),
        }
    }
    (tanks, warnings)
}

struct Ctx<'a, 'i> {
    strings: &'a Strings,
    guns: HashMap<&'a str, Node<'a, 'i>>,
    engines: HashMap<&'a str, Node<'a, 'i>>,
    chassis: HashMap<&'a str, Node<'a, 'i>>,
    turrets: HashMap<&'a str, Node<'a, 'i>>,
    fuel: HashMap<&'a str, Node<'a, 'i>>,
    radios: HashMap<&'a str, Node<'a, 'i>>,
    shells: HashMap<&'a str, Shell>,
}

fn name_of(v: Node, s: Option<Node>, strings: &Strings, fallback: &str) -> String {
    match mtext(v, s, "userString") {
        Some(k) => strings.get(k, fallback),
        None => fallback.replace('_', " "),
    }
}

/// Distances people really fight at, in metres. The maps are about 550 m across.
pub const PEN_AT: [u32; 4] = [50, 100, 200, 300];

/// Penetration at a distance. The game's files only have two numbers: up close and at
/// 500 m. Where the drop starts isn't in them: this takes 100 m, and a straight line from there.
pub fn pen_at(near: f64, far: f64, metres: u32) -> f64 {
    near - (near - far) * ((metres as f64 - 100.0) / 400.0).clamp(0.0, 1.0)
}

fn parse_shell(s: Node, strings: &Strings) -> Shell {
    let pens = nums(child_text(s, "piercingPower").unwrap_or("0"));
    let damage = child(s, "damage");
    Shell {
        name: name_of(s, None, strings, s.tag_name().name()),
        kind: child_text(s, "kind").unwrap_or("?").to_string(),
        icon: child_text(s, "icon").unwrap_or("ap").to_string(),
        caliber: num(s, "caliber").unwrap_or(0.0),
        damage: damage.and_then(|d| num(d, "armor")).unwrap_or(0.0),
        module_damage: damage.and_then(|d| num(d, "devices")).unwrap_or(0.0),
        pen_near: pens.first().copied().unwrap_or(0.0),
        pen_far: pens.last().copied().unwrap_or(0.0),
        speed: num(s, "speed").unwrap_or(0.0),
        normalization: num(s, "normalizationAngle").unwrap_or(0.0),
        ricochet: num(s, "ricochetAngle").unwrap_or(90.0),
        max_distance: num(s, "maxDistance").unwrap_or(0.0),
        explosion_radius: num(s, "explosionRadius").unwrap_or(0.0),
        guided: child_text(s, "isATGM") == Some("true"),
    }
}

fn parse_gun(v: Node, ctx: &Ctx) -> Gun {
    let key = v.tag_name().name();
    let s = ctx.guns.get(key).copied();
    let pitch = nums(mtext(v, s, "pitchLimits").unwrap_or("0 0"));
    let extra = mchild(v, s, "extraPitchLimits");
    let zone = |name: &str| {
        extra.and_then(|e| child_text(e, name)).map(nums).filter(|b| b.len() >= 2).map(|b| RearPitch {
            elevation: -b[0],
            depression: b[1],
            arc: b.get(2).copied().unwrap_or(0.0),
        })
    };
    let (rear, front) = (zone("back"), zone("front"));
    // the game's own default is 0.4 rad
    let ease = extra.and_then(|e| child_text(e, "transition")).map(nums).and_then(|n| n.first().copied()).unwrap_or(0.4f64.to_degrees());
    let clip = mchild(v, s, "clip").map(|c| Clip {
        count: num(c, "count").unwrap_or(1.0) as u32,
        rate: num(c, "rate").unwrap_or(60.0),
    });
    // autoreloaders have a time per shell, the first one is for an empty magazine
    let pump = mtext(v, s, "pumpGunMode") == Some("true");
    let times = if pump { mtext(v, s, "pumpGunReloadTimes") } else { None };
    let mut reloads = nums(times.or(mtext(v, s, "reloadTime")).unwrap_or("0"));
    if reloads.is_empty() {
        reloads.push(0.0);
    }
    let shells = mchild(v, s, "shots")
        .map(|shots| {
            elems(shots)
                .filter_map(|shot| {
                    let mut sh = ctx.shells.get(shot.tag_name().name())?.clone();
                    // per-gun overrides
                    if let Some(p) = child_text(shot, "piercingPower") {
                        let p = nums(p);
                        if let (Some(a), Some(b)) = (p.first(), p.last()) {
                            sh.pen_near = *a;
                            sh.pen_far = *b;
                        }
                    }
                    if let Some(sp) = num(shot, "speed") {
                        sh.speed = sp;
                    }
                    if let Some(d) = num(shot, "maxDistance") {
                        sh.max_distance = d;
                    }
                    Some(sh)
                })
                .collect()
        })
        .unwrap_or_default();

    Gun {
        name: name_of(v, s, ctx.strings, key),
        tier: mnum(v, s, "level").unwrap_or(0.0) as u32,
        reloads,
        aim_time: mnum(v, s, "aimingTime").unwrap_or(0.0),
        dispersion: mnum(v, s, "shotDispersionRadius").unwrap_or(0.0),
        disp_turret: mpath(v, s, "shotDispersionFactors", "turretRotation").unwrap_or(0.0),
        disp_after_shot: mpath(v, s, "shotDispersionFactors", "afterShot").unwrap_or(0.0),
        disp_damaged: mpath(v, s, "shotDispersionFactors", "whileGunDamaged").unwrap_or(0.0),
        // pitchLimits is "<up> <down>" with up written as negative, e.g. "-20 10"
        elevation: -pitch.first().copied().unwrap_or(0.0),
        depression: pitch.get(1).copied().unwrap_or(0.0),
        rear,
        front,
        ease,
        max_ammo: mnum(v, s, "maxAmmo").unwrap_or(0.0) as u32,
        weight: mnum(v, s, "weight").unwrap_or(0.0),
        invis_at_shot: mnum(v, s, "invisibilityFactorAtShot").unwrap_or(1.0),
        clip,
        assault: mchild(v, s, "extras").and_then(|e| child(e, "trayShell")).and_then(Assault::parse),
        burst: mpath(v, s, "burst", "count").unwrap_or(1.0) as u32,
        tags: mtext(v, s, "tags").unwrap_or("").split_whitespace().map(String::from).collect(),
        shells,
        armor: parse_armor(mchild(v, s, "armor")),
        barrel: mchild(v, s, "armor").and_then(|a| child(a, "gun")).and_then(|g| nums(text(g)).first().copied()).unwrap_or(0.0),
        hp: mnum(v, s, "maxHealth").unwrap_or(0.0),
        yaw: mtext(v, s, "turretYawLimits").map(nums).filter(|y| y.len() == 2).map(|y| y[1] - y[0]).unwrap_or(360.0),
        // the file counts to the right: "-10 12" is 10 left, 12 right
        swing: mtext(v, s, "turretYawLimits").map(nums).filter(|y| y.len() == 2 && y[1] - y[0] < 359.0).map(|y| (-y[0], y[1])),
        model_id: model_number(mchild(v, s, "models")),
    }
}

/// The full name, or the short one, or the key without its "Oth85_" part.
fn tank_name(entry: Node, strings: &Strings, key: &str) -> String {
    ["userString", "shortUserString"]
        .iter()
        .filter_map(|tag| child_text(entry, tag))
        .find(|k| strings.has(k))
        .map(|k| strings.get(k, key))
        .unwrap_or_else(|| {
            let rest = key.split_once('_').filter(|(a, _)| a.ends_with(|c: char| c.is_ascii_digit())).map(|(_, b)| b);
            rest.unwrap_or(key).replace('_', " ")
        })
}

fn parse_tank(nation: &str, key: &str, entry: Node, root: Node, ctx: &Ctx) -> Option<Tank> {
    let tags: Vec<&str> = child_text(entry, "tags").unwrap_or("").split_whitespace().collect();
    let has = |t: &str| tags.contains(&t);
    let class = if has("lightTank") {
        Class::Light
    } else if has("mediumTank") {
        Class::Medium
    } else if has("heavyTank") {
        Class::Heavy
    } else if has("AT-SPG") {
        Class::TankDestroyer
    } else {
        Class::Unknown
    };
    let modes = child_text(entry, "configurationModes").unwrap_or("production");
    let price_node = child(entry, "price");
    let price_gold = price_node.map(|p| child(p, "gold").is_some()).unwrap_or(false);
    let price = price_node.map(text).and_then(|t| t.parse().ok()).unwrap_or(0.0);

    let hull = child(root, "hull")?;
    let speed = child(root, "speedLimits");
    let camo = |tag| child(root, "invisibility").and_then(|c| num(c, tag)).unwrap_or(0.0);
    let (camo_still, camo_moving) = (camo("still"), camo("moving"));
    let tier = num(entry, "level").unwrap_or(0.0) as u32;

    let turrets: Vec<Turret> = elems(child(root, "turrets0")?)
        .map(|t| {
            let tk = t.tag_name().name();
            let s = ctx.turrets.get(tk).copied();
            Turret {
                name: name_of(t, s, ctx.strings, tk),
                tier: mnum(t, s, "level").unwrap_or(0.0) as u32,
                hp: mnum(t, s, "maxHealth").unwrap_or(0.0),
                traverse: mnum(t, s, "rotationSpeed").unwrap_or(0.0),
                view_range: mnum(t, s, "circularVisionRadius").unwrap_or(0.0),
                weight: mnum(t, s, "weight").unwrap_or(0.0),
                invis_factor: mnum(t, s, "invisibilityFactor").unwrap_or(1.0),
                rotator_hp: mpath(t, s, "turretRotatorHealth", "maxHealth").unwrap_or(0.0),
                optics_hp: mpath(t, s, "surveyingDeviceHealth", "maxHealth").unwrap_or(0.0),
                guns: mchild(t, s, "guns").map(|g| elems(g).map(|g| parse_gun(g, ctx)).collect()).unwrap_or_default(),
                armor: parse_armor(mchild(t, s, "armor")),
                model_id: model_number(mchild(t, s, "models")),
                gun_position: vec3(mtext(t, s, "gunPosition")),
            }
        })
        .filter(|t| !t.guns.is_empty())
        .collect();

    let engines: Vec<Engine> = elems(child(root, "engines")?)
        .map(|e| {
            let ek = e.tag_name().name();
            let s = ctx.engines.get(ek).copied();
            Engine {
                name: name_of(e, s, ctx.strings, ek),
                tier: mnum(e, s, "level").unwrap_or(0.0) as u32,
                power: mnum(e, s, "power").unwrap_or(0.0),
                weight: mnum(e, s, "weight").unwrap_or(0.0),
                fire_chance: mnum(e, s, "fireStartingChance").unwrap_or(0.0),
                hp: mnum(e, s, "maxHealth").unwrap_or(0.0),
            }
        })
        .collect();

    let chassis: Vec<Chassis> = elems(child(root, "chassis")?)
        .map(|c| {
            let ck = c.tag_name().name();
            let s = ctx.chassis.get(ck).copied();
            let tr = nums(mtext(c, s, "terrainResistance").unwrap_or("1 1 1"));
            Chassis {
                name: name_of(c, s, ctx.strings, ck),
                tier: mnum(c, s, "level").unwrap_or(0.0) as u32,
                traverse: mnum(c, s, "rotationSpeed").unwrap_or(0.0),
                weight: mnum(c, s, "weight").unwrap_or(0.0),
                terrain: [
                    tr.first().copied().unwrap_or(1.0),
                    tr.get(1).copied().unwrap_or(1.0),
                    tr.get(2).copied().unwrap_or(1.0),
                ],
                disp_move: mpath(c, s, "shotDispersionFactors", "vehicleMovement").unwrap_or(0.0),
                disp_rotation: mpath(c, s, "shotDispersionFactors", "vehicleRotation").unwrap_or(0.0),
                hull_position: vec3(mtext(c, s, "hullPosition")),
                track_armor: mpath(c, s, "armor", "leftTrack").unwrap_or(0.0),
                hp: mnum(c, s, "maxHealth").unwrap_or(0.0),
                hp_repaired: mnum(c, s, "maxRegenHealth").unwrap_or(0.0),
                // it works again at this much health
                repair: match (mnum(c, s, "hysteresisHealth"), mnum(c, s, "healthRegenPerSec")) {
                    (Some(hp), Some(speed)) if speed > 0.0 => hp / speed,
                    _ => 0.0,
                },
            }
        })
        .collect();

    if turrets.is_empty() || engines.is_empty() || chassis.is_empty() {
        return None;
    }

    let first = |section: &str, map: &HashMap<&str, Node>, tag: &str| -> f64 {
        child(root, section)
            .and_then(|s| elems(s).next())
            .map(|n| mnum(n, map.get(n.tag_name().name()).copied(), tag).unwrap_or(0.0))
            .unwrap_or(0.0)
    };

    // every "unlocks > vehicle" anywhere in the tank file
    let unlock_targets: Vec<(String, f64)> = root
        .descendants()
        .filter(|n| n.has_tag_name("unlocks"))
        .flat_map(|u| elems(u).filter(|c| c.has_tag_name("vehicle")))
        .map(|v| (text(v).to_string(), num(v, "cost").unwrap_or(0.0)))
        .filter(|(k, _)| !k.is_empty())
        .collect();

    let crew: Vec<String> = child(root, "crew")
        .map(|c| {
            elems(c)
                .map(|r| {
                    let main = title_case(r.tag_name().name());
                    let extra = text(r);
                    if extra.is_empty() {
                        main
                    } else {
                        let extras: Vec<String> = extra.split_whitespace().map(title_case).collect();
                        format!("{main} ({})", extras.join(", "))
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    Some(Tank {
        nation: nation.to_string(),
        subnation: child_text(root, "subnation").map(String::from),
        key: key.to_string(),
        id: num(entry, "id").unwrap_or(0.0) as u32,
        name: tank_name(entry, ctx.strings, key),
        tier,
        class,
        premium: price_gold,
        collector: has("collectible"),
        hidden: has("testTank")
            || has("deprecated")
            || key.contains("tutorial_bot")
            || !modes.contains("production"),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        price,
        price_gold,
        research_xp: None,
        parent: None,
        parents: vec![],
        children: vec![],
        unlock_targets,
        crew,
        roles: child(entry, "combatRole")
            .map(|c| elems(c).map(|m| (m.tag_name().name().to_string(), text(m).to_string())).collect())
            .unwrap_or_default(),
        equipment_preset: child_text(root, "optDevicePreset").unwrap_or("defaultPreset").to_string(),
        consumable_slots: num(root, "consumableSlots").unwrap_or(3.0) as u32,
        provision_slots: num(root, "provisionSlots").unwrap_or(3.0) as u32,
        hull_hp: num(hull, "maxHealth").unwrap_or(0.0),
        ammo_hp: child(hull, "ammoBayHealth").and_then(|a| num(a, "maxHealth")).unwrap_or(0.0),
        fuel_hp: first("fuelTanks", &ctx.fuel, "maxHealth"),
        hull_weight: num(hull, "weight").unwrap_or(0.0),
        hull_armor: parse_armor(child(hull, "armor")),
        turret_position: vec3(child(hull, "turretPositions").and_then(|t| child_text(t, "turret"))),
        other_weight: first("fuelTanks", &ctx.fuel, "weight") + first("radios", &ctx.radios, "weight"),
        speed_forward: speed.and_then(|s| num(s, "forward")).unwrap_or(0.0),
        speed_backward: speed.and_then(|s| num(s, "backward")).unwrap_or(0.0),
        camo_still,
        camo_moving,
        enrichment_boost: num(root, "enrichmentBoost").unwrap_or(0.0),
        mechanics: mechanics::find(key, tier, root, &turrets, (camo_moving, camo_still)),
        turrets,
        engines,
        chassis,
    })
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub fn roman(n: u32) -> &'static str {
    ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI"]
        .get(n as usize)
        .copied()
        .unwrap_or("?")
}

/// A part of a research route that can be done another way.
pub struct Detour {
    pub steps: Vec<usize>,
    /// what it replaces
    pub instead: Vec<usize>,
    /// how much more XP it costs
    pub xp: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five ways to the Jagdpanzer E 100, but only three things to choose.
    #[test]
    fn detours_say_each_part_once() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = load(std::path::Path::new(&p)).unwrap();
        let Some(i) = db.tanks.iter().position(|t| t.key == "JagdPz_E100") else { return };
        let routes = db.research_routes(i);
        if routes.len() != 5 {
            return;
        }
        let key = |v: &[usize]| v.iter().map(|j| db.tanks[*j].key.as_str()).collect::<Vec<_>>().join(" ");
        let got: Vec<_> = db.detours(&routes).iter().map(|d| (key(&d.steps), key(&d.instead), d.xp)).collect();
        println!("{} | {got:?}", key(&routes[0]));
        assert_eq!(got.len(), 3);
        assert_eq!(got.iter().map(|g| g.2).collect::<Vec<_>>(), [0.0, 10_700.0, 66_070.0]);
        assert_eq!(got[1].1, "Nashorn");
    }

    /// Tiger II can be had from Panther I or Tiger I, for different XP.
    #[test]
    fn research_from_each_parent() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = load(std::path::Path::new(&p)).unwrap();
        let named = |n: &str| db.tanks.iter().position(|t| t.name == n).unwrap();
        let (king, tiger, panther) = (named("Tiger II"), named("Tiger I"), named("Panther I"));
        assert_eq!((db.xp_from(tiger, king), db.xp_from(panther, king)), (Some(78000.0), Some(108000.0)));
        for i in 0..db.tanks.len() {
            let routes = db.research_routes(i);
            let cost = |r: &Vec<usize>| db.line_cost(r).0;
            assert!(!routes.is_empty() && routes.iter().all(|r| r.last() == Some(&i)));
            assert!(routes.windows(2).all(|w| cost(&w[0]) <= cost(&w[1])));
            // the one the rest of the app uses is as cheap as it gets
            assert_eq!(cost(&db.research_line(i)), cost(&routes[0]), "{}", db.tanks[i].name);
        }
    }


    /// Runs against a real install: `BLITZ_PATH=... cargo test -- --nocapture`
    /// Dragged guns stop where the game's own limits are.
    /// Ho-Ri Type III in the garage of game 11.22, crew skills maxed: 4.06 s with both
    /// fitted, and the game says Toolbox takes off 0.81 s, Protective Kit 0.40 s.
    #[test]
    fn pen_over_distance() {
        let at = |d| pen_at(250.0, 230.0, d);
        assert_eq!([50, 100, 200, 300, 500, 700].map(at), [250.0, 250.0, 245.0, 240.0, 230.0, 230.0]);
        // HEAT and HE keep theirs
        assert_eq!(pen_at(90.0, 90.0, 300), 90.0);
    }

    #[test]
    fn track_repair_matches_the_game() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = load(Path::new(&p)).unwrap();
        let t = db.tanks.iter().find(|t| t.key == "J20_Ho_Ri_type3").unwrap();
        let time = |toolbox: bool, kit: bool| {
            let mut m = db.catalog.build(t, &Default::default());
            if toolbox {
                db.catalog.devices["toolbox"].apply(&mut m);
            }
            if kit {
                db.catalog.provisions.iter().find(|i| i.key == "safety_set").unwrap().apply(&mut m);
            }
            (t.stats(t.top_loadout(), &m).unwrap().track_repair_skilled.unwrap() * 100.0).round() as i32
        };
        assert_eq!(time(true, true), 406);
        assert_eq!(time(false, true) - 406, 81);
        assert_eq!(time(true, false) - 406, 40);
        let without: Vec<_> = db.tanks.iter().filter(|t| t.chassis.iter().any(|c| c.repair <= 0.0)).map(|t| &t.name).collect();
        println!("no repair time: {without:?}");
    }

    #[test]
    fn real_gun_limits() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = load(Path::new(&p)).unwrap();
        let (mut front, mut lopsided) = (0, 0);
        for t in &db.tanks {
            for g in t.turrets.iter().flat_map(|x| &x.guns) {
                for turn in (-360..=360).step_by(15) {
                    let (up, at) = g.limit(-90.0, turn as f32, (0.0, 0.0));
                    let (top, _) = g.limit(90.0, turn as f32, (0.0, 0.0));
                    assert!(up <= top && at.abs() <= 180.0, "{} {turn}", t.key);
                    if let Some((l, r)) = g.swing {
                        assert!(at <= l as f32 + 0.01 && at >= -r as f32 - 0.01, "{}", t.key);
                    }
                }
                if g.front.is_none() {
                    assert_eq!(g.limit(-90.0, 0.0, (0.0, 0.0)).0, -g.depression as f32, "{}", t.key);
                }
                if let (Some(z), None) = (g.rear, g.swing) {
                    assert_eq!(g.limit(-90.0, 180.0, (0.0, 0.0)).0, -z.depression as f32, "{}", t.key);
                }
                if let Some(z) = g.front { front += 1; println!("front {} {} -> {} arc {}", t.key, g.depression, z.depression, z.arc); }
                if let Some((l, r)) = g.swing.filter(|s| s.0 != s.1) { lopsided += 1; println!("swing {} {l} left {r} right", t.key); }
            }
        }
        println!("{front} guns with front limits, {lopsided} lopsided");
    }

    #[test]
    fn dump_real_install() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = load(Path::new(&p)).expect("load");
        println!(
            "version {} tanks {} warnings {} equipment presets {} consumables {} provisions {}",
            db.version,
            db.tanks.len(),
            db.warnings.len(),
            db.catalog.presets.len(),
            db.catalog.consumables.len(),
            db.catalog.provisions.len()
        );
        for w in db.warnings.iter().filter(|w| !w.contains("os error")) {
            println!("warn: {w}");
        }
        let none = Mods::default();
        for (i, t) in db.tanks.iter().enumerate() {
            let s = t.stats(t.top_loadout(), &none).unwrap();
            let line: Vec<String> = db.research_line(i).iter().map(|j| db.tanks[*j].name.clone()).collect();
            println!(
                "{:>4} {:<24} {:<6} {} price={}{} xp={:?} hp={} dmg={} pen={:.0}/{:.0} rl={:.2} dpm={:.0} aim={} disp={} dep={}/{} rear={:?} p/w={:.1} terr={:?} camo={:.3}/{:.3} shot={:.3} crew={:?} line={}",
                roman(t.tier), t.name, t.class.label(), t.type_label(), t.price, if t.price_gold {"g"} else {""},
                t.research_xp, s.hp, s.damage, s.pen_near, s.pen_far, s.reload, s.dpm, s.aim_time, s.dispersion,
                s.depression, s.elevation, s.rear.map(|r| (r.depression, r.elevation)), s.power_to_weight, s.terrain,
                s.camo_still, s.camo_moving, s.camo_shot_still, t.crew, line.join(" > ")
            );
        }
    }
}
