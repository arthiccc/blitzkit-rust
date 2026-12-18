//! Reads tank data straight out of a local World of Tanks Blitz install.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};

use crate::dvpl;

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
    pub const ALL: [Class; 4] = [Class::Light, Class::Medium, Class::Heavy, Class::TankDestroyer];
}

#[derive(Clone, Debug)]
pub struct Shell {
    pub name: String,
    pub kind: String,
    pub caliber: f64,
    pub damage: f64,
    pub module_damage: f64,
    pub pen_near: f64,
    pub pen_far: f64,
    pub speed: f64,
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

#[derive(Clone, Debug)]
pub struct Gun {
    pub name: String,
    pub tier: u32,
    pub reload: f64,
    /// raw reload text when the game gives several values (autoreloaders)
    pub reload_raw: String,
    pub aim_time: f64,
    pub dispersion: f64,
    pub depression: f64,
    pub elevation: f64,
    pub max_ammo: u32,
    pub weight: f64,
    pub clip: Option<Clip>,
    pub shells: Vec<Shell>,
}

impl Gun {
    pub fn is_autoreloader(&self) -> bool {
        self.reload_raw.split_whitespace().count() > 1
    }

    /// Damage per minute with the given shell. Autoreloaders use the average
    /// of their per-shell reloads, which is close enough for comparing.
    pub fn dpm(&self, shell: &Shell) -> f64 {
        let reloads: Vec<f64> = self
            .reload_raw
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        if reloads.len() > 1 {
            let cycle: f64 = reloads.iter().sum();
            return shell.damage * reloads.len() as f64 * 60.0 / cycle;
        }
        match self.clip {
            Some(c) if c.count > 1 => {
                let intra = (c.count - 1) as f64 * 60.0 / c.rate.max(1.0);
                shell.damage * c.count as f64 * 60.0 / (self.reload + intra)
            }
            _ => shell.damage * 60.0 / self.reload.max(0.01),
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
    pub guns: Vec<Gun>,
}

#[derive(Clone, Debug)]
pub struct Engine {
    pub name: String,
    pub tier: u32,
    pub power: f64,
    pub weight: f64,
    pub fire_chance: f64,
}

#[derive(Clone, Debug)]
pub struct Chassis {
    pub name: String,
    pub tier: u32,
    pub traverse: f64,
    pub weight: f64,
}

#[derive(Clone, Debug)]
pub struct Tank {
    pub nation: String,
    pub key: String,
    pub name: String,
    pub tier: u32,
    pub class: Class,
    pub premium: bool,
    pub collector: bool,
    /// test, deprecated or not in production
    pub hidden: bool,
    pub hull_hp: f64,
    pub hull_weight: f64,
    pub other_weight: f64,
    pub speed_forward: f64,
    pub speed_backward: f64,
    pub camo_still: f64,
    pub camo_moving: f64,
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

impl Tank {
    /// The fully upgraded setup (last module of each kind).
    pub fn top_loadout(&self) -> Loadout {
        let turret = self.turrets.len().saturating_sub(1);
        let gun = self
            .turrets
            .get(turret)
            .map(|t| t.guns.len().saturating_sub(1))
            .unwrap_or(0);
        Loadout {
            turret,
            gun,
            engine: self.engines.len().saturating_sub(1),
            chassis: self.chassis.len().saturating_sub(1),
            shell: 0,
        }
    }

    pub fn stats(&self, l: Loadout) -> Option<Stats<'_>> {
        let turret = self.turrets.get(l.turret)?;
        let gun = turret.guns.get(l.gun)?;
        let engine = self.engines.get(l.engine)?;
        let chassis = self.chassis.get(l.chassis)?;
        let shell = gun.shells.get(l.shell).or(gun.shells.first());
        let weight_kg = self.hull_weight
            + self.other_weight
            + turret.weight
            + gun.weight
            + engine.weight
            + chassis.weight;
        Some(Stats {
            hp: self.hull_hp + turret.hp,
            weight_t: weight_kg / 1000.0,
            power_to_weight: engine.power / (weight_kg / 1000.0).max(0.001),
            dpm: shell.map(|s| gun.dpm(s)).unwrap_or(0.0),
            turret,
            gun,
            engine,
            chassis,
            shell,
        })
    }
}

pub struct Stats<'a> {
    pub hp: f64,
    pub weight_t: f64,
    pub power_to_weight: f64,
    pub dpm: f64,
    pub turret: &'a Turret,
    pub gun: &'a Gun,
    pub engine: &'a Engine,
    pub chassis: &'a Chassis,
    pub shell: Option<&'a Shell>,
}

pub struct Db {
    pub version: String,
    pub tanks: Vec<Tank>,
    pub nations: Vec<String>,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------- xml helpers

fn elems<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(|c| c.is_element())
}

fn child<'a, 'i>(n: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    elems(n).find(|c| c.has_tag_name(tag))
}

fn text<'a>(n: Node<'a, '_>) -> &'a str {
    n.text().map(str::trim).unwrap_or("")
}

fn child_text<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    child(n, tag).map(text).filter(|s| !s.is_empty())
}

fn num(n: Node, tag: &str) -> Option<f64> {
    child_text(n, tag)?.split_whitespace().next()?.parse().ok()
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
            let value = serde_json::from_str::<String>(rest).unwrap_or_else(|_| rest.trim_matches('"').to_string());
            m.insert(key, value);
        }
        Strings(m)
    }

    pub fn get(&self, key: &str, fallback: &str) -> String {
        self.0.get(key).cloned().unwrap_or_else(|| {
            key.rsplit(':').next().unwrap_or(fallback).replace('_', " ")
        })
    }
}

// ---------------------------------------------------------------- loading

pub fn vehicles_dir(install: &Path) -> PathBuf {
    install.join("Data").join("XML").join("item_defs").join("vehicles")
}

pub fn looks_like_install(install: &Path) -> bool {
    vehicles_dir(install).is_dir()
}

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
        .unwrap_or_else(|_| Strings(HashMap::new()));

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
    tanks.sort_by(|a, b| b.tier.cmp(&a.tier).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));

    Ok(Db { version, tanks, nations, warnings })
}

fn load_nation(nation: &str, dir: &Path, strings: &Strings) -> (Vec<Tank>, Vec<String>) {
    let mut warnings = vec![];
    let comp = |name: &str| -> Option<String> {
        dvpl::read_string(&dir.join("components").join(format!("{name}.xml.dvpl"))).ok()
    };
    let srcs: Vec<(&str, Option<String>)> = ["guns", "shells", "engines", "chassis", "turrets", "fuelTanks", "radios"]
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

    let guns = shared_map(docs.get("guns"));
    let engines = shared_map(docs.get("engines"));
    let chassis = shared_map(docs.get("chassis"));
    let turrets = shared_map(docs.get("turrets"));
    let fuel = shared_map(docs.get("fuelTanks"));
    let radios = shared_map(docs.get("radios"));

    let mut shells: HashMap<&str, Shell> = HashMap::new();
    if let Some(doc) = docs.get("shells") {
        for s in elems(doc.root_element()) {
            if child(s, "kind").is_none() {
                continue;
            }
            shells.insert(s.tag_name().name(), parse_shell(s, None, strings));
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

    let ctx = Ctx { strings, guns, engines, chassis, turrets, fuel, radios, shells };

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

fn parse_shell(s: Node, over: Option<Node>, strings: &Strings) -> Shell {
    let o = |tag: &str| over.and_then(|o| num(o, tag)).or_else(|| num(s, tag));
    let pen = over
        .and_then(|o| child_text(o, "piercingPower"))
        .or_else(|| child_text(s, "piercingPower"))
        .unwrap_or("0");
    let pens: Vec<f64> = pen.split_whitespace().filter_map(|p| p.parse().ok()).collect();
    let damage = child(s, "damage");
    Shell {
        name: name_of(s, None, strings, s.tag_name().name()),
        kind: child_text(s, "kind").unwrap_or("?").to_string(),
        caliber: o("caliber").unwrap_or(0.0),
        damage: damage.and_then(|d| num(d, "armor")).unwrap_or(0.0),
        module_damage: damage.and_then(|d| num(d, "devices")).unwrap_or(0.0),
        pen_near: pens.first().copied().unwrap_or(0.0),
        pen_far: pens.last().copied().unwrap_or(0.0),
        speed: o("speed").unwrap_or(0.0),
    }
}

fn parse_gun(v: Node, ctx: &Ctx) -> Gun {
    let key = v.tag_name().name();
    let s = ctx.guns.get(key).copied();
    let pitch: Vec<f64> = mtext(v, s, "pitchLimits")
        .unwrap_or("0 0")
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect();
    let clip = mchild(v, s, "clip").map(|c| Clip {
        count: num(c, "count").unwrap_or(1.0) as u32,
        rate: num(c, "rate").unwrap_or(60.0),
    });
    let reload_raw = mtext(v, s, "reloadTime").unwrap_or("0").to_string();
    let shells = mchild(v, s, "shots")
        .map(|shots| {
            elems(shots)
                .filter_map(|shot| {
                    let base = ctx.shells.get(shot.tag_name().name())?;
                    if elems(shot).next().is_none() {
                        Some(base.clone())
                    } else {
                        // per-gun overrides: re-read with the base values as fallback
                        let mut sh = base.clone();
                        if let Some(p) = child_text(shot, "piercingPower") {
                            let pens: Vec<f64> = p.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                            if let (Some(a), Some(b)) = (pens.first(), pens.last()) {
                                sh.pen_near = *a;
                                sh.pen_far = *b;
                            }
                        }
                        if let Some(sp) = num(shot, "speed") {
                            sh.speed = sp;
                        }
                        Some(sh)
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    Gun {
        name: name_of(v, s, ctx.strings, key),
        tier: mnum(v, s, "level").unwrap_or(0.0) as u32,
        reload: reload_raw.split_whitespace().next().and_then(|r| r.parse().ok()).unwrap_or(0.0),
        reload_raw,
        aim_time: mnum(v, s, "aimingTime").unwrap_or(0.0),
        dispersion: mnum(v, s, "shotDispersionRadius").unwrap_or(0.0),
        // pitchLimits is "<up> <down>" with up written as negative, e.g. "-20 10"
        elevation: -pitch.first().copied().unwrap_or(0.0),
        depression: pitch.get(1).copied().unwrap_or(0.0),
        max_ammo: mnum(v, s, "maxAmmo").unwrap_or(0.0) as u32,
        weight: mnum(v, s, "weight").unwrap_or(0.0),
        clip,
        shells,
    }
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
    let premium = child(entry, "price").map(|p| child(p, "gold").is_some()).unwrap_or(false);

    let hull = child(root, "hull")?;
    let speed = child(root, "speedLimits");
    let camo = child(root, "invisibility");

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
                guns: mchild(t, s, "guns").map(|g| elems(g).map(|g| parse_gun(g, ctx)).collect()).unwrap_or_default(),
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
            }
        })
        .collect();

    let chassis: Vec<Chassis> = elems(child(root, "chassis")?)
        .map(|c| {
            let ck = c.tag_name().name();
            let s = ctx.chassis.get(ck).copied();
            Chassis {
                name: name_of(c, s, ctx.strings, ck),
                tier: mnum(c, s, "level").unwrap_or(0.0) as u32,
                traverse: mnum(c, s, "rotationSpeed").unwrap_or(0.0),
                weight: mnum(c, s, "weight").unwrap_or(0.0),
            }
        })
        .collect();

    if turrets.is_empty() || engines.is_empty() || chassis.is_empty() {
        return None;
    }

    let first_weight = |section: &str, map: &HashMap<&str, Node>| -> f64 {
        child(root, section)
            .and_then(|s| elems(s).next())
            .map(|n| mnum(n, map.get(n.tag_name().name()).copied(), "weight").unwrap_or(0.0))
            .unwrap_or(0.0)
    };

    Some(Tank {
        nation: nation.to_string(),
        key: key.to_string(),
        name: name_of(entry, None, ctx.strings, key),
        tier: num(entry, "level").unwrap_or(0.0) as u32,
        class,
        premium,
        collector: has("collectible"),
        hidden: has("testTank") || has("deprecated") || key.contains("tutorial_bot") || !modes.contains("production"),
        hull_hp: num(hull, "maxHealth").unwrap_or(0.0),
        hull_weight: num(hull, "weight").unwrap_or(0.0),
        other_weight: first_weight("fuelTanks", &ctx.fuel) + first_weight("radios", &ctx.radios),
        speed_forward: speed.and_then(|s| num(s, "forward")).unwrap_or(0.0),
        speed_backward: speed.and_then(|s| num(s, "backward")).unwrap_or(0.0),
        camo_still: camo.and_then(|c| num(c, "still")).unwrap_or(0.0),
        camo_moving: camo.and_then(|c| num(c, "moving")).unwrap_or(0.0),
        turrets,
        engines,
        chassis,
    })
}

pub fn roman(n: u32) -> &'static str {
    ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI"]
        .get(n as usize)
        .copied()
        .unwrap_or("?")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs against a real install: `BLITZ_PATH=... cargo test -- --nocapture`
    #[test]
    fn dump_real_install() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = load(Path::new(&p)).expect("load");
        println!("version {} tanks {} warnings {}", db.version, db.tanks.len(), db.warnings.len());
        for t in &db.tanks {
            let s = t.stats(t.top_loadout()).unwrap();
            let sh = s.shell.unwrap();
            println!(
                "{:>4} {:<28} {:<6} prem={} hid={} hp={} dmg={} pen={}/{} rl={} dpm={:.0} aim={} disp={} dep={} spd={} p/w={:.1} wt={:.1} view={} shells={}",
                roman(t.tier), t.name, t.class.label(), t.premium, t.hidden, s.hp, sh.damage, sh.pen_near, sh.pen_far,
                s.gun.reload_raw, s.dpm, s.gun.aim_time, s.gun.dispersion, s.gun.depression, t.speed_forward,
                s.power_to_weight, s.weight_t, s.turret.view_range, s.gun.shells.iter().map(|x| x.kind_short()).collect::<Vec<_>>().join("/")
            );
        }
    }
}
