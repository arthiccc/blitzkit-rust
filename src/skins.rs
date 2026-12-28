//! The tank as the game draws it, with its camos and attachments. Regular camos are
//! a pattern over the tank's paint, see `decal`.
//!
//! A legendary camo is up to three things: other textures for the tank (a named
//! "config" inside the model file), extra models on its attachment points, and stock
//! parts it hides or swaps. A small script inside the model decides that last one;
//! `states` runs it. Ported from BlitzKit (2_camouflages.ts, model.glb.ts,
//! switcherStates.ts), AGPL-3.0. Left out: animations and particle effects.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::armor::Part;
use crate::dava::{self, PolygonGroup, Value};
use crate::decal::{self, Measure, Paint, Settings};
use crate::data::{Loadout, Strings, Tank, vehicles_dir};
use crate::dvpl;
use crate::texture::{self, Texture};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a whole look for one tank
    Skin,
    /// a pattern for many tanks
    Pattern,
    /// things to hang on the tank, over any camo
    Attachment,
}

/// The game's four grades, rarest last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    Standard,
    Improved,
    Special,
    Legendary,
}

/// Which tanks can have a camo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    include: Vec<Rule>,
    exclude: Vec<Rule>,
}

/// Everything it lists has to fit.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rule {
    nations: Vec<String>,
    names: Vec<String>,
    tags: Vec<String>,
    tiers: (u32, u32),
}

impl Rule {
    fn read(n: roxmltree::Node) -> Rule {
        let words = |tag: &str| -> Vec<String> {
            n.descendants().filter(|c| c.has_tag_name(tag)).filter_map(|c| c.text()).flat_map(str::split_whitespace).map(String::from).collect()
        };
        let tier = |tag: &str, none: u32| words(tag).first().and_then(|v| v.parse().ok()).filter(|v| *v > 0).unwrap_or(none);
        Rule { nations: words("nations"), names: words("name"), tags: words("tags"), tiers: (tier("minLevel", 0), tier("maxLevel", u32::MAX)) }
    }

    fn fits(&self, t: &Tank) -> bool {
        (self.nations.is_empty() || self.nations.contains(&t.nation))
            && (self.names.is_empty() || self.names.iter().any(|n| n.split_once(':') == Some((&t.nation, &t.key))))
            && self.tags.iter().all(|x| t.tags.contains(x))
            && (self.tiers.0..=self.tiers.1).contains(&t.tier)
    }
}

impl Filter {
    fn read(camo: roxmltree::Node) -> Filter {
        let rules = |tag: &str| camo.descendants().filter(|n| n.has_tag_name(tag)).map(Rule::read).collect();
        Filter { include: rules("include"), exclude: rules("exclude") }
    }

    fn fits(&self, t: &Tank) -> bool {
        !self.exclude.iter().any(|r| r.fits(t)) && (self.include.is_empty() || self.include.iter().any(|r| r.fits(t)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camo {
    pub kind: Kind,
    pub grade: Grade,
    filter: Filter,
    /// a pattern's or attachment's settings, which can differ per tank
    settings: Settings,
    /// attachment name -> model path under `Data`
    models: HashMap<String, String>,
    /// what the files call it
    pub key: String,
    /// "usa:A116_XM551" for skins, "" for the others
    pub tank: String,
    pub name: String,
    /// what the game calls the tank with it on, "" when it keeps its name
    pub tank_name: String,
    /// sprite path under `Data`, without the extension
    pub icon: String,
    /// the texture config it turns on
    pub preset: Option<String>,
    /// (attachment point, model path under `Data`)
    pub items: Vec<(String, String)>,
    /// where its Gun Marks go, for guns that wear them differently with it on
    pub marks: HashMap<String, Mark>,
}

impl Camo {
    pub fn fits(&self, t: &Tank) -> bool {
        match self.kind {
            Kind::Skin => self.tank.split_once(':') == Some((&t.nation, &t.key)),
            _ => self.filter.fits(t),
        }
    }

    /// The pattern on this tank.
    pub fn paint(&self, t: &Tank) -> Option<Paint> {
        (self.kind == Kind::Pattern).then(|| Paint::new(&self.settings, &t.nation, &t.key)).flatten()
    }

    /// The pattern's picture under `Data`, for camos without an icon.
    pub fn swatch(&self, t: &Tank) -> Option<String> {
        Some(format!("{PATTERNS}/{}", self.paint(t)?.pictures(decal::HULL).last()?))
    }

    /// (attachment point, model path under `Data`) on this tank.
    pub fn items(&self, t: &Tank) -> Vec<(String, String)> {
        if self.kind != Kind::Attachment {
            return self.items.clone();
        }
        // a tank's own list replaces its nation's, and that one the usual one
        let own = format!("{}/{}", t.nation, t.key);
        for who in [&own, &t.nation, ""] {
            let list = self.settings.iter().filter(|s| s.0 == who).filter_map(|(_, k, v)| Some((k.strip_prefix("customEntities/")?.strip_suffix("/item")?, v)));
            let list: Vec<_> = list.map(|(at, item)| (at.to_string(), self.models.get(item).cloned())).collect();
            if !list.is_empty() {
                return list.into_iter().filter_map(|(at, m)| Some((at, m?))).collect();
            }
        }
        vec![]
    }
}

const PATTERNS: &str = "3d/Tanks/Camouflages";

fn res(path: &str) -> String {
    path.trim_start_matches("~res:").trim_start_matches('/').to_string()
}

// some of these don't hide you at all. they are just clothes. drip is not concealment.
/// Every camo and attachment, in the game's order.
pub fn camos(install: &Path, strings: &Strings) -> Vec<Camo> {
    let data = install.join("Data");
    let read = |p: PathBuf| dvpl::read_string(&p).unwrap_or_default();
    let xml = read(vehicles_dir(install).join("common").join("camouflages.xml.dvpl"));
    let yaml = read(data.join("camouflages.yaml.dvpl"));
    let (looks, mut settings) = (parse_looks(&yaml), decal::parse(&yaml));
    let items = parse_items(&read(data.join("3d").join("Customization.yaml.dvpl")));
    let Ok(doc) = roxmltree::Document::parse(&xml) else { return vec![] };
    let mut out: Vec<Camo> = vec![];
    for c in doc.descendants().filter(|n| n.children().any(|c| c.has_tag_name("vehicleFilter"))) {
        let text = |tag: &str| c.children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).unwrap_or("").trim();
        if text("kind") == "voiceover" {
            continue;
        }
        let key = c.tag_name().name();
        let Some(look) = looks.get(key) else { continue };
        let grade = match text("group") {
            "legendary" => Grade::Legendary,
            "special" => Grade::Special,
            "improved" => Grade::Improved,
            _ => Grade::Standard,
        };
        let find = |k: &str| strings.find(k).or_else(|| strings.find(k.trim_start_matches('#')));
        let plain = |n: String| n.replace("%(camo_num)", "").trim().to_string();
        let tank_name = [&look.short, &look.long].into_iter().find_map(|k| find(k)).map(plain).unwrap_or_default();
        let name = find(text("userString")).map(plain).filter(|n| !n.is_empty()).or_else(|| (!tank_name.is_empty()).then(|| tank_name.clone()));
        let icon = res(text("icon")).trim_end_matches(".txt").to_string();

        let tanks: Vec<String> = c
            .descendants()
            .filter(|n| n.has_tag_name("name") && n.ancestors().any(|p| p.has_tag_name("include")))
            .filter_map(|n| n.text())
            .flat_map(str::split_whitespace)
            .map(String::from)
            .collect();
        let hangs = text("kind") == "customization";
        let mut skin = false;
        for tank in tanks.iter().filter(|_| !hangs) {
            let own = tank.replace(':', "/");
            // for more than one tank, each has its own
            let preset = look.preset.clone().filter(|_| tanks.len() == 1).or_else(|| look.presets.get(&own).cloned());
            let parts: Vec<_> = look.items.iter().filter(|_| tanks.len() == 1).filter_map(|(at, item)| Some((at.clone(), items.get(item)?.clone()))).collect();
            if preset.is_none() && parts.is_empty() {
                continue;
            }
            skin = true;
            let name = name.clone().unwrap_or_else(|| "No name in the game files".into());
            // numbered copies of one camo look the same
            if out.iter().any(|o| o.tank == *tank && o.name == name && o.preset == preset) {
                continue;
            }
            let marks = look.tank_marks.get(&own).unwrap_or(&look.marks).clone();
            out.push(Camo {
                kind: Kind::Skin,
                key: key.to_string(),
                grade,
                filter: Filter::default(),
                settings: vec![],
                models: HashMap::new(),
                tank: tank.clone(),
                name,
                tank_name: tank_name.clone(),
                icon: icon.clone(),
                preset,
                items: parts,
                marks,
            });
        }
        if skin {
            continue;
        }
        let settings = settings.remove(key).unwrap_or_default();
        let kind = if hangs { Kind::Attachment } else { Kind::Pattern };
        let used: HashMap<String, String> = settings
            .iter()
            .filter(|(_, k, _)| hangs && k.starts_with("customEntities/") && k.ends_with("/item"))
            .filter_map(|(_, _, item)| Some((item.clone(), items.get(item)?.clone())))
            .collect();
        let something = if hangs { !used.is_empty() } else { settings.iter().any(|x| x.1 == "texture") };
        if !something {
            continue;
        }
        // "battlepass_ny21_gold" -> "battlepass ny21 gold"
        let name = name.unwrap_or_else(|| key.replace(['_', '-'], " "));
        out.push(Camo { kind, key: key.to_string(), grade, filter: Filter::read(c), settings, models: used, tank: String::new(), name, tank_name: String::new(), icon, preset: None, items: vec![], marks: look.marks.clone() });
    }
    out
}

#[derive(Default)]
struct Look {
    short: String,
    long: String,
    preset: Option<String>,
    /// "nation/tank" -> preset, for camos that only set it there
    presets: HashMap<String, String>,
    /// (attachment point, item name)
    items: Vec<(String, String)>,
    /// gun -> its Gun Marks
    marks: HashMap<String, Mark>,
    /// the same, for one tank only
    tank_marks: HashMap<String, HashMap<String, Mark>>,
}

/// `camouflages.yaml`: four spaces per level, one `key: value` per line.
fn parse_looks(src: &str) -> HashMap<String, Look> {
    let mut out: HashMap<String, Look> = HashMap::new();
    let mut path: Vec<&str> = vec![];
    for line in src.lines() {
        let depth = (line.len() - line.trim_start().len()) / 4;
        let Some((key, value)) = line.trim().split_once(':') else { continue };
        path.truncate(depth);
        path.push(key.trim_matches('"'));
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            continue;
        }
        let look = match out.get_mut(path[0]) {
            Some(l) => l,
            None => out.entry(path[0].to_string()).or_default(),
        };
        match path[1..] {
            ["shortUserString"] => look.short = value.into(),
            ["userString"] => look.long = value.into(),
            ["preset"] => look.preset = Some(value.into()),
            ["customEntities", at, "item"] => look.items.push((at.into(), value.into())),
            ["override", nation, "override", tank, "preset"] => {
                look.presets.insert(format!("{nation}/{tank}"), value.into());
            }
            ["gunMarksOverride", gun, key] => look.marks.entry(gun.into()).or_default().set(key, value),
            ["override", nation, "override", tank, "gunMarksOverride", gun, key] => {
                look.tank_marks.entry(format!("{nation}/{tank}")).or_default().entry(gun.into()).or_default().set(key, value);
            }
            _ => {}
        }
    }
    out
}

/// `Customization.yaml`: a list of `Name`, `Path`, `Type`.
fn parse_items(src: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut name = "";
    for line in src.lines() {
        let line = line.trim().trim_start_matches("- ");
        if let Some(v) = line.strip_prefix("Name:") {
            name = v.trim().trim_matches('"');
        } else if let Some(v) = line.strip_prefix("Path:") {
            out.insert(name.to_string(), res(v.trim().trim_matches('"')));
        }
    }
    out
}

// ---------------------------------------------------------------- the model

#[derive(Clone, Copy)]
pub struct Corner {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Copy)]
pub struct Tri {
    pub c: [Corner; 3],
    /// which part it moves with
    pub part: Part,
    /// which part's pattern it wears, see `decal`
    pub slot: u8,
    pub material: u16,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Material {
    pub texture: usize,
    /// pixels less solid than this (0 to 1) aren't there
    pub cutoff: Option<f32>,
    /// glass
    pub blend: bool,
    /// where a regular camo goes
    pub cover: Option<Cover>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cover {
    /// the picture that says where, in its red
    pub texture: usize,
    /// and in its alpha
    pub alpha: bool,
    /// metres the tank's own picture covers
    pub size: f32,
}

pub struct Model {
    pub tris: Vec<Tri>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    /// a regular camo, and its picture for each part
    pub paint: Option<(Paint, [usize; 5])>,
    /// an attachment's or skin's extra model is missing
    pub unhung: bool,
    /// what couldn't be loaded
    pub missing: Vec<String>,
}

/// The tank's file about its looks.
fn parameters(install: &Path, t: &Tank) -> Result<String, String> {
    dvpl::read_string(&install.join("Data").join("3d").join("Tanks").join("Parameters").join(&t.nation).join(format!("{}.yaml.dvpl", t.key)))
}

/// Where the tank's drawn model is, without the extension.
pub fn model_path(install: &Path, t: &Tank) -> Result<PathBuf, String> {
    let root = install.join("Data").join("3d");
    let info = parameters(install, t)?;
    let line = info.lines().find_map(|l| l.trim().strip_prefix("blitzModelPath:")).ok_or("no model path")?;
    let path = line.trim().trim_matches('"').trim_end_matches(".sc2");
    Ok(path.split('/').fold(root, |p, part| p.join(part)))
}

fn with(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(ext);
    s.into()
}

/// Whether the tank's drawn model is in this install.
pub fn available(install: &Path, t: &Tank) -> bool {
    model_path(install, t).is_ok_and(|p| with(&p, ".sc2.dvpl").is_file())
}

/// Where things can be attached to a tank.
pub fn attachment_points(install: &Path, t: &Tank) -> Vec<String> {
    fn walk(e: &Value, out: &mut Vec<String>) {
        out.extend(components(e).into_iter().filter(|c| matches!(kind(c), "NewSlotComponent" | "SlotComponent")).flat_map(slots).map(|s| s.0));
        for c in e.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[]) {
            walk(c, out);
        }
    }
    let mut out = vec![];
    let file = model_path(install, t).and_then(|p| dvpl::read(&with(&p, ".sc2.dvpl"))).and_then(|b| dava::read_sc2(&b));
    for e in file.iter().flat_map(|f| f.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[])) {
        walk(e, &mut out);
    }
    out
}

/// `hung` is an attachment, over the camo. `marks` puts three Gun Marks on the barrel.
pub fn load(install: &Path, t: &Tank, l: Loadout, camo: Option<&Camo>, hung: Option<&Camo>, marks: bool) -> Result<Model, String> {
    let (turret, gun) = t.turrets.get(l.turret).and_then(|x| Some((x, x.guns.get(l.gun)?))).ok_or("no such gun")?;
    let (turret, gun) = (format!("turret_{:02}", turret.model_id), format!("gun_{:02}", gun.model_id));
    let mask = format!("{gun}_mask");
    let which = |name: &str| match name {
        "hull" => Some((Part::Hull, decal::HULL)),
        n if n == turret => Some((Part::Turret, decal::TURRET)),
        n if n == gun => Some((Part::Barrel, decal::GUN)),
        n if n == mask => Some((Part::Gun, decal::MANTLET)),
        n if n.starts_with("chassis_wheel_") || (n.starts_with("chassis_track_") && !n.starts_with("chassis_track_crash")) => Some((Part::Hull, decal::RUNNING_GEAR)),
        _ => None,
    };
    let preset = camo.and_then(|c| c.preset.as_deref());
    let items: Vec<_> = [camo, hung].into_iter().flatten().flat_map(|c| c.items(t)).collect();
    let mut b = Builder { model: Model { tris: vec![], materials: vec![], textures: vec![], paint: None, unhung: false, missing: vec![] }, paths: vec![], wanted: vec![] };
    b.scene(&model_path(install, t)?, preset, &items, None, Chain::default(), &which)?;

    let own = b.model.tris.len();

    // the extra models, on their points
    let hung = std::mem::take(&mut b.wanted);
    for (path, part, place) in hung {
        // light cones and smoke; they only make sense moving
        if path.contains("/FX/") {
            continue;
        }
        let full = path.trim_end_matches(".sc2").split('/').fold(install.join("Data"), |p, x| p.join(x));
        if let Err(e) = b.scene(&full, preset, &[], Some(part), place, &|_| None) {
            b.model.missing.push(e);
            b.model.unhung = true;
        }
    }
    if b.model.tris.is_empty() {
        return Err("the model has nothing to draw".into());
    }

    if marks && let Some((mark, art)) = mark(install, t, &gun, camo) {
        b.marks(install, &mark, &art, own)?;
    }

    if let Some(paint) = camo.and_then(|c| c.paint(t)) {
        let mut at = [None; 5];
        for (part, at) in at.iter_mut().enumerate() {
            let files = paint.pictures(part).into_iter().map(|p| format!("{PATTERNS}/{p}.tex").split('/').fold(install.join("Data"), |p, x| p.join(x)));
            *at = files.clone().find(|f| exists(f)).map(|f| b.path(f));
            if at.is_none() {
                b.model.missing.extend(files.take(1).map(|f| f.display().to_string()));
            }
        }
        if let [Some(a), c, d, e, f] = at {
            b.model.paint = Some((paint, [a, c.unwrap_or(a), d.unwrap_or(a), e.unwrap_or(a), f.unwrap_or(a)]));
        }
    }

    // big pictures, so two at a time
    let loaded: Vec<_> = std::thread::scope(|s| {
        let jobs: Vec<_> = b.paths.iter().map(|p| s.spawn(move || texture::load(p))).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("damaged".into()))).collect()
    });
    for (tex, p) in loaded.into_iter().zip(&b.paths) {
        b.model.textures.push(tex.unwrap_or_else(|e| {
            b.model.missing.push(format!("{}: {e}", p.display()));
            Texture { levels: vec![texture::Level { w: 1, h: 1, px: vec![[120, 122, 110, 255]] }] }
        }));
    }
    Ok(b.model)
}

/// Position, turn (a quaternion) and size, in the model file's Z-up space.
#[derive(Clone, Copy)]
struct Place {
    at: [f32; 3],
    turn: [f32; 4],
    size: [f32; 3],
}

impl Default for Place {
    fn default() -> Self {
        Place { at: [0.0; 3], turn: [0.0, 0.0, 0.0, 1.0], size: [1.0; 3] }
    }
}

fn turned(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    use crate::armor::{add, cross, scale};
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}

/// Places inside places, outermost first.
#[derive(Clone, Default)]
struct Chain(Vec<Place>);

impl Chain {
    fn then(&self, p: Place) -> Chain {
        let mut c = self.clone();
        c.0.push(p);
        c
    }
    fn point(&self, v: [f32; 3]) -> [f32; 3] {
        self.0.iter().rev().fold(v, |v, p| crate::armor::add(turned(p.turn, [v[0] * p.size[0], v[1] * p.size[1], v[2] * p.size[2]]), p.at))
    }
    fn normal(&self, v: [f32; 3]) -> [f32; 3] {
        self.0.iter().rev().fold(v, |v, p| {
            let by = |k: usize| v[k] / if p.size[k].abs() < 1e-6 { 1.0 } else { p.size[k] };
            turned(p.turn, [by(0), by(1), by(2)])
        })
    }
}

fn components(e: &Value) -> Vec<&Value> {
    let Some(c) = e.get("components") else { return vec![] };
    let n = c.get("count").and_then(Value::as_i64).unwrap_or(0).clamp(0, 256);
    (0..n).filter_map(|i| c.get(&format!("{i:04}"))).collect()
}

fn kind(c: &Value) -> &str {
    text(c, "comp.typename")
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn floats<const N: usize>(v: &Value, key: &str) -> Option<[f32; N]> {
    v.get(key)?.as_floats()?.try_into().ok()
}

struct Builder {
    model: Model,
    paths: Vec<PathBuf>,
    /// extra models found on the way: (path, the part they move with, where)
    wanted: Vec<(String, Part, Chain)>,
}

/// What stays the same while walking one model file.
struct Scene<'a> {
    scg: HashMap<u64, PolygonGroup>,
    materials: HashMap<u64, u16>,
    states: HashMap<*const Value, Option<String>>,
    items: &'a [(String, String)],
    which: &'a dyn Fn(&str) -> Option<(Part, usize)>,
    /// it's an extra model, not the tank
    extra: bool,
}

impl Builder {
    /// The place of a picture in the list. The game mixes upper and lower case, so one
    /// can go by two names.
    fn path(&mut self, file: PathBuf) -> usize {
        let same = |p: &PathBuf| p.to_string_lossy().eq_ignore_ascii_case(&file.to_string_lossy());
        self.paths.iter().position(same).unwrap_or_else(|| {
            self.paths.push(file);
            self.paths.len() - 1
        })
    }

    /// Three Gun Marks on the barrel. The first `own` triangles are the tank's, the rest hang on it.
    fn marks(&mut self, install: &Path, m: &Mark, art: &Art, own: usize) -> Result<(), String> {
        // their model is one flat triangle; only its material is of use
        let path = art.scene.trim_end_matches(".sc2").split('/').fold(install.join("Data"), |p, x| p.join(x));
        let file = with(&path, ".sc2.dvpl");
        let sc2 = dava::read_sc2(&dvpl::read(&file).map_err(|e| format!("{}: {e}", file.display()))?)?;
        let Some(&material) = self.materials(&sc2, path.parent().unwrap_or(&path), None, &HashMap::new()).values().next() else { return Ok(()) };

        let solid = |t: &&Tri| !self.model.materials[t.material as usize].blend;
        let of = |part: Part| self.model.tris[..own].iter().filter(solid).filter(move |t| t.part == part);
        // the tank faces -Z
        let ahead = |list: &mut dyn Iterator<Item = &Tri>| {
            list.flat_map(|t| t.c).map(|c| -c.at[2]).fold((f32::MAX, f32::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)))
        };
        let (rear, tip) = ahead(&mut of(Part::Barrel));
        let (_, mantlet) = ahead(&mut of(Part::Gun));
        let rear = if m.ignore_mask { rear } else { rear.max(mantlet) };
        if rear >= tip {
            return Ok(());
        }
        // `position` is where the first one starts, as a share of the barrel you can see.
        // It isn't written down anywhere, but read this way the KV-2, SU-100, T-54 and
        // M103 all start 0.2 m out, which is the padding in GunMarks.yaml.
        let first = rear + m.position * (tip - rear);

        let barrel: Vec<Tri> = of(Part::Barrel).copied().collect();
        let hung = self.model.tris[own..].iter().filter(solid).filter(|t| t.part == Part::Barrel && !m.ignore_attachments);
        let skin: Vec<Tri> = barrel.iter().copied().chain(hung.copied()).collect();
        // steps along a mark and around the barrel
        const LONG: usize = 8;
        const ROUND: usize = 180;
        for k in 0..3 {
            let from = first + k as f32 * (m.width + m.gap);
            let rings: Vec<([f32; 2], Vec<[f32; 2]>, f32)> = (0..=LONG)
                .map(|i| {
                    let z = -(from + m.width * i as f32 / LONG as f32);
                    let (middle, _) = around(&cut(&barrel, z));
                    (middle, cut(&skin, z), z)
                })
                .collect();
            let radius = rings.iter().map(|(_, c, _)| around(c).1).fold(0.0, f32::max);
            if radius <= 0.0 {
                continue;
            }
            // (first angle, how far round, u the other way)
            let half = (m.width / 2.0 / radius).min(1.0);
            let left = std::f32::consts::PI;
            let sides: &[(f32, f32, bool)] = match art.sides {
                Sides::Closed => &[(0.0, 2.0 * left, false)],
                Sides::Mirrored => &[(half, -2.0 * half, false), (left - half, 2.0 * half, false)],
                Sides::Readable => &[(half, -2.0 * half, false), (left - half, 2.0 * half, true)],
                Sides::Right => &[(half, -2.0 * half, false)],
            };
            for &(start, turn, flip) in sides {
                let steps = ((turn.abs() / (2.0 * left) * ROUND as f32).ceil() as usize).max(2);
                let tall = if art.sides == Sides::Closed { (2.0 * left * radius / m.width).round().max(1.0) } else { 1.0 };
                let corner = |i: usize, j: usize| {
                    let (middle, cut, z) = &rings[i];
                    let (s, c) = (start + turn * j as f32 / steps as f32).sin_cos();
                    let r = reach(cut, *middle, [c, s])? + m.lift;
                    let u = i as f32 / LONG as f32;
                    let uv = [if flip { 1.0 - u } else { u }, j as f32 / steps as f32 * tall];
                    Some(Corner { at: [middle[0] + c * r, middle[1] + s * r, *z], normal: [c, s, 0.0], uv: std::array::from_fn(|k| art.at[k] + art.size[k] * uv[k]) })
                };
                let grid: Vec<Option<Corner>> = (0..=LONG).flat_map(|i| (0..=steps).map(move |j| (i, j))).map(|(i, j)| corner(i, j)).collect();
                for i in 0..LONG {
                    for j in 0..steps {
                        let at = |a: usize, b: usize| grid[a * (steps + 1) + b];
                        if let (Some(a), Some(b), Some(c), Some(d)) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)) {
                            self.model.tris.push(Tri { c: [a, b, c], part: Part::Barrel, slot: decal::GUN as u8, material });
                            self.model.tris.push(Tri { c: [a, c, d], part: Part::Barrel, slot: decal::GUN as u8, material });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn scene(
        &mut self,
        path: &Path,
        preset: Option<&str>,
        items: &[(String, String)],
        part: Option<Part>,
        at: Chain,
        which: &dyn Fn(&str) -> Option<(Part, usize)>,
    ) -> Result<(), String> {
        let file = |ext: &str| {
            let p = with(path, ext);
            dvpl::read(&p).map_err(|e| format!("{}: {e}", p.display()))
        };
        let sc2 = dava::read_sc2(&file(".sc2.dvpl")?)?;
        let scg = dava::read_scg(&file(".scg.dvpl")?)?;
        let sizes = if part.is_none() { sizes(&sc2, &scg) } else { HashMap::new() };
        let materials = self.materials(&sc2, path.parent().unwrap_or(path), preset, &sizes);
        let root = sc2.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[]);
        let states = states(&sc2, root, preset, items);
        let s = Scene { scg, materials, states, items, which, extra: part.is_some() };
        for e in root {
            self.entity(e, &s, part.map(|p| (p, decal::RUNNING_GEAR)), &at);
        }
        Ok(())
    }

    fn entity(&mut self, e: &Value, s: &Scene, part: Option<(Part, usize)>, at: &Chain) {
        let name = text(e, "name");
        let part = part.or_else(|| (s.which)(&name.to_lowercase()));
        let list = components(e);
        let mut here = at.clone();
        if let Some(t) = list.iter().find(|c| kind(c) == "TransformComponent") {
            let d = Place::default();
            here = here.then(Place {
                at: floats(t, "tc.localTranslation").unwrap_or(d.at),
                turn: floats(t, "tc.localRotation").unwrap_or(d.turn),
                size: floats(t, "tc.localScale").unwrap_or(d.size),
            });
        }
        if let Some(part) = part {
            for c in &list {
                match kind(c) {
                    "RenderComponent" => self.mesh(c, s, part, &here),
                    "NewSlotComponent" | "SlotComponent" => {
                        for (slot, place) in slots(c) {
                            for (_, item) in s.items.iter().filter(|i| i.0 == slot) {
                                self.wanted.push((item.clone(), part.0, here.then(place)));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let children = e.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[]);
        let switch = list.iter().find(|c| kind(c) == "StateSwitcherComponent").map(|c| state_names(c));
        for child in children {
            let n = text(child, "name");
            if let Some(names) = &switch
                && names.iter().any(|x| x == n)
                && s.states.get(&(e as *const Value)).cloned().flatten().as_deref() != Some(n)
            {
                continue;
            }
            self.entity(child, s, part, &here);
        }
    }

    fn mesh(&mut self, c: &Value, s: &Scene, (part, slot): (Part, usize), at: &Chain) {
        let Some(ro) = c.get("rc.renderObj") else { return };
        let count = ro.get("ro.batchCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 256);
        for i in 0..count {
            // 0 is the closest, most detailed version; -1 has no others
            let lod = ro.get(&format!("rb{i}.lodIndex")).and_then(Value::as_i64).unwrap_or(-1);
            if lod != 0 && !(s.extra && lod == -1) {
                continue;
            }
            let Some(batch) = ro.get("ro.batches").and_then(|b| b.get(&format!("{i:04}"))) else { continue };
            let id = |k: &str| batch.get(k).and_then(Value::as_u64);
            let Some(&material) = id("rb.nmatname").and_then(|m| s.materials.get(&m)) else { continue };
            let Some(g) = id("rb.datasource").and_then(|d| s.scg.get(&d)) else { continue };
            // the tank files are Y-up: (x, y, z) -> (x, z, -y)
            let up = |v: [f32; 3]| [v[0], v[2], -v[1]];
            let corners: Vec<Corner> = (0..g.positions.len())
                .map(|k| Corner {
                    at: up(at.point(g.positions[k])),
                    normal: g.normals.get(k).map_or([0.0; 3], |n| crate::armor::normalize(up(at.normal(*n)))),
                    uv: g.uvs.get(k).copied().unwrap_or_default(),
                })
                .collect();
            for t in g.indices.chunks_exact(3) {
                let get = |k: usize| corners.get(t[k] as usize).copied();
                if let (Some(a), Some(b), Some(c)) = (get(0), get(1), get(2)) {
                    self.model.tris.push(Tri { c: [a, b, c], part, slot: slot as u8, material });
                }
            }
        }
    }

    /// Material id in the file -> index in the model. Ones without a picture (shadows) are left out.
    fn materials(&mut self, sc2: &Value, dir: &Path, preset: Option<&str>, sizes: &HashMap<u64, f32>) -> HashMap<u64, u16> {
        let mut out = HashMap::new();
        let mut parents = vec![];
        for n in sc2.get("#dataNodes").and_then(Value::as_array).unwrap_or(&[]) {
            let Some(id) = n.get("#id").and_then(Value::as_u64) else { continue };
            if let Some(p) = n.get("parentMaterialKey").and_then(Value::as_u64) {
                parents.push((id, p));
                continue;
            }
            let count = n.get("configCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 64);
            let configs: Vec<&Value> = (0..count).filter_map(|i| n.get(&format!("configArchive_{i}"))).collect();
            let called = |name: &str| configs.iter().copied().find(|c| text(c, "configName") == name);
            let stock = called("Default").or(configs.first().copied()).unwrap_or(n);
            let look = preset.and_then(called).unwrap_or(stock);
            let field = |k: &str| look.get(k).or_else(|| n.get(k)).or_else(|| stock.get(k));
            let Some(t) = field("textures") else { continue };
            // the older set has its shadows painted in, which suits a simple renderer
            let Some(file) = ["albedo", "baseColorMap"].into_iter().filter_map(|k| t.get(k)?.as_str()).find(|f| exists(&dir.join(f))).or(text(t, "albedo").into()).filter(|f| !f.is_empty())
            else {
                continue;
            };
            // the auction camos' number plates; this is a sheet of digits, not a number
            if file.contains("number_skin") {
                continue;
            }
            let on = |k: &str| field("enabledPresets").and_then(|p| p.get(k)).and_then(Value::as_i64) == Some(1);
            if on("AlphaBlendAdditive") {
                continue;
            }
            let threshold = field("properties").and_then(|p| p.get("alphatestThreshold")?.as_bytes()?.last_chunk::<4>().copied()).map(f32::from_le_bytes);
            let whole = |f: &str| f.split('/').fold(dir.to_path_buf(), |p, x| if x == ".." { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p.join(x) });
            let texture = self.path(whole(file));
            // only what has an old-style cover is painted at all, but the new one is what counts
            let cover = sizes.get(&id).filter(|_| t.get("decalmask").is_some()).and_then(|size| {
                let (file, alpha) = [("maskMap", true), ("decalmask", false)].into_iter().map(|(k, a)| (whole(text(t, k)), a)).find(|(f, _)| exists(f))?;
                Some(Cover { texture: self.path(file), alpha, size: *size })
            });
            let m = Material { texture, cutoff: on("AlphaTest").then(|| threshold.unwrap_or(0.5)), blend: on("AlphaBlend"), cover };
            let at = self.model.materials.iter().position(|o| *o == m).unwrap_or_else(|| {
                self.model.materials.push(m);
                self.model.materials.len() - 1
            });
            out.insert(id, at as u16);
        }
        // parents can have parents
        for _ in 0..4 {
            for (id, p) in &parents {
                if let (false, Some(&m)) = (out.contains_key(id), out.get(p)) {
                    out.insert(*id, m);
                }
            }
        }
        out
    }
}

/// How many metres each material's picture covers, so a pattern is the same size on
/// every tank. Measured on a simpler version of the model, like the game does.
fn sizes(sc2: &Value, scg: &HashMap<u64, PolygonGroup>) -> HashMap<u64, f32> {
    const LOD: i64 = 2;
    let nodes = sc2.get("#dataNodes").and_then(Value::as_array).unwrap_or(&[]);
    let id = |n: &Value, k: &str| n.get(k).and_then(Value::as_u64);
    let parents: HashMap<u64, u64> = nodes.iter().filter_map(|n| Some((id(n, "#id")?, id(n, "parentMaterialKey")?))).collect();
    let mut out: HashMap<u64, f32> = nodes.iter().filter_map(|n| Some((id(n, "#id")?, 1.0))).collect();

    fn walk<'a>(e: &'a Value, out: &mut Vec<(&'a str, &'a Value)>) {
        out.extend(components(e).into_iter().filter(|c| kind(c) == "RenderComponent").map(|c| (text(e, "name"), c)));
        for c in e.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[]) {
            walk(c, out);
        }
    }
    let mut meshes = vec![];
    for e in sc2.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[]) {
        walk(e, &mut meshes);
    }
    let measure = |mesh: &Value, to: &mut HashMap<u64, Measure>| {
        let Some(ro) = mesh.get("rc.renderObj") else { return };
        for i in 0..ro.get("ro.batchCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 256) {
            if ro.get(&format!("rb{i}.lodIndex")).and_then(Value::as_i64) != Some(LOD) {
                continue;
            }
            let Some(batch) = ro.get("ro.batches").and_then(|b| b.get(&format!("{i:04}"))) else { continue };
            let (Some(&m), Some(g)) = (id(batch, "rb.nmatname").and_then(|m| parents.get(&m)), id(batch, "rb.datasource").and_then(|d| scg.get(&d))) else { continue };
            let sum = to.entry(m).or_default();
            for t in g.indices.chunks_exact(3) {
                let get = |k: usize| Some((*g.positions.get(t[k] as usize)?, *g.uvs.get(t[k] as usize)?));
                if let (Some(a), Some(b), Some(c)) = (get(0), get(1), get(2)) {
                    sum.add([a.0, b.0, c.0], [a.1, b.1, c.1]);
                }
            }
        }
    };
    // the running gear first, and what it measured stays
    let has = |n: &str| meshes.iter().any(|m| m.0 == n);
    let track = |side: &str| if has(&format!("chassis_track_{side}_01")) { format!("chassis_track_{side}_01") } else { format!("chassis_track_{side}") };
    let mut done = std::collections::HashSet::new();
    let mut keep = |found: HashMap<u64, Measure>| {
        for (m, size) in found.into_iter().filter_map(|(m, s)| Some((m, s.size()?))) {
            if done.insert(m) {
                out.insert(m, size);
            }
        }
    };
    for name in [track("L"), track("R"), "chassis_chassis_R".into(), "chassis_chassis_L".into()] {
        let mut found = HashMap::new();
        if let Some(m) = meshes.iter().find(|m| m.0 == name) {
            measure(m.1, &mut found);
        }
        keep(found);
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let body = |n: &str| n == "hull" || n.strip_prefix("turret_").is_some_and(digits) || n.strip_prefix("gun_").is_some_and(|r| digits(r.strip_suffix("_mask").unwrap_or(r)));
    let mut found = HashMap::new();
    for m in meshes.iter().filter(|m| body(m.0)) {
        measure(m.1, &mut found);
    }
    keep(found);
    out
}

// ---------------------------------------------------------------- Gun Marks

/// Where one gun wears its Gun Marks, in metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    on: bool,
    art: String,
    /// the first one's start, from the mantlet (0) to the muzzle (1)
    position: f32,
    width: f32,
    gap: f32,
    /// how far off the barrel, so it doesn't sink in
    lift: f32,
    ignore_mask: bool,
    ignore_attachments: bool,
}

impl Default for Mark {
    fn default() -> Self {
        Mark { on: false, art: String::new(), position: 0.0, width: 0.0, gap: 0.0, lift: 0.001, ignore_mask: false, ignore_attachments: false }
    }
}

impl Mark {
    fn set(&mut self, key: &str, value: &str) {
        let n = value.parse().unwrap_or(0.0);
        match key {
            "isEnabled" => self.on = value == "true",
            "gunMark" => self.art = value.into(),
            "position" => self.position = n,
            "markWidth" => self.width = n,
            "gapWidth" => self.gap = n,
            "extensionAmount" => self.lift = n,
            "ignoreMask" => self.ignore_mask = value == "true",
            "ignoreAllAttachments" => self.ignore_attachments = value == "true",
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sides {
    /// a ring
    Closed,
    /// left and right, both facing the muzzle
    Mirrored,
    /// left and right, both the right way to read
    Readable,
    Right,
}

/// One kind of mark: a star, a stripe, a duck.
#[derive(Debug, PartialEq)]
struct Art {
    scene: String,
    sides: Sides,
    /// its place in the picture
    at: [f32; 2],
    size: [f32; 2],
}

/// `GunMarks.yaml`, for one kind of mark.
fn parse_art(src: &str, name: &str) -> Option<Art> {
    let mut a = Art { scene: String::new(), sides: Sides::Mirrored, at: [0.0; 2], size: [1.0; 2] };
    let (mut inside, mut list, mut k) = (false, "", 0);
    for line in src.lines() {
        let depth = (line.len() - line.trim_start().len()) / 4;
        let line = line.trim();
        if let Some(n) = line.strip_prefix("- ") {
            let to = match list {
                "UvOffset" => &mut a.at,
                "UvScale" => &mut a.size,
                _ => continue,
            };
            if let (true, Some(v)) = (inside, to.get_mut(k)) {
                *v = n.trim().parse().ok()?;
            }
            k += 1;
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let (key, value) = (key.trim_matches('"'), value.trim().trim_matches('"'));
        if depth <= 1 {
            inside = depth == 1 && key == name;
        }
        (list, k) = (key, 0);
        match key {
            "ScenePath" if inside => a.scene = res(value),
            "Type" if inside => {
                a.sides = match value {
                    "Closed" => Sides::Closed,
                    "TwoSidedNonMirrored" => Sides::Readable,
                    "Right" => Sides::Right,
                    _ => Sides::Mirrored,
                }
            }
            _ => {}
        }
    }
    (!a.scene.is_empty()).then_some(a)
}

/// The `gunMarks` part of a tank's file.
fn parse_marks(src: &str) -> HashMap<String, Mark> {
    let mut out: HashMap<String, Mark> = HashMap::new();
    let mut gun = "";
    for line in src.lines().skip_while(|l| l.trim_end() != "gunMarks:").skip(1).take_while(|l| l.starts_with(' ')) {
        let Some((key, value)) = line.trim().split_once(':') else { continue };
        match value.trim().trim_matches('"') {
            "" => gun = key,
            v => out.entry(gun.to_string()).or_default().set(key, v),
        }
    }
    out
}

fn mark(install: &Path, t: &Tank, gun: &str, camo: Option<&Camo>) -> Option<(Mark, Art)> {
    let m = camo.and_then(|c| c.marks.get(gun).cloned()).or_else(|| parse_marks(&parameters(install, t).ok()?).remove(gun)).filter(|m| m.on && m.width > 0.0)?;
    let list = dvpl::read_string(&install.join("Data").join("3d").join("Tanks").join("GunMarks").join("GunMarks.yaml.dvpl")).ok()?;
    let art = parse_art(&list, &m.art)?;
    Some((m, art))
}

/// Whether the game puts Gun Marks on this gun.
pub fn has_marks(install: &Path, t: &Tank, l: Loadout, camo: Option<&Camo>) -> bool {
    let gun = t.turrets.get(l.turret).and_then(|x| x.guns.get(l.gun));
    gun.is_some_and(|g| mark(install, t, &format!("gun_{:02}", g.model_id), camo).is_some())
}

/// The barrel's outline where it crosses `z`: pairs of points.
fn cut(tris: &[Tri], z: f32) -> Vec<[f32; 2]> {
    let mut out = vec![];
    for t in tris {
        let mut hits = (0..3).filter_map(|k| {
            let (a, b) = (t.c[k].at, t.c[(k + 1) % 3].at);
            ((a[2] < z) != (b[2] < z)).then(|| {
                let s = (z - a[2]) / (b[2] - a[2]);
                [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s]
            })
        });
        if let (Some(a), Some(b)) = (hits.next(), hits.next()) {
            out.extend([a, b]);
        }
    }
    out
}

/// The middle of an outline and half its width.
fn around(cut: &[[f32; 2]]) -> ([f32; 2], f32) {
    if cut.is_empty() {
        return ([0.0; 2], 0.0);
    }
    let range = |k: usize| cut.iter().map(|p| p[k]).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let ((l, r), (d, u)) = (range(0), range(1));
    ([(l + r) / 2.0, (d + u) / 2.0], (r - l) / 2.0)
}

/// How far the outline reaches from `from` in one direction.
fn reach(cut: &[[f32; 2]], from: [f32; 2], dir: [f32; 2]) -> Option<f32> {
    let mut best: Option<f32> = None;
    for s in cut.chunks_exact(2) {
        let (a, b) = ([s[0][0] - from[0], s[0][1] - from[1]], [s[1][0] - from[0], s[1][1] - from[1]]);
        // how far each end is to the side of the ray, and along it
        let side = |p: [f32; 2]| dir[0] * p[1] - dir[1] * p[0];
        let along = |p: [f32; 2]| dir[0] * p[0] + dir[1] * p[1];
        let (sa, sb) = (side(a), side(b));
        if (sa <= 0.0) == (sb <= 0.0) {
            continue;
        }
        let r = along(a) + (along(b) - along(a)) * sa / (sa - sb);
        if r > 0.0 && best.is_none_or(|x| r > x) {
            best = Some(r);
        }
    }
    best
}

fn exists(tex: &Path) -> bool {
    let s = tex.to_string_lossy();
    let s = s.strip_suffix(".tex").unwrap_or(&s);
    ["dds", "pvr"].iter().any(|e| Path::new(&format!("{s}.dx11.{e}.dvpl")).is_file())
}

/// Attachment points in one component.
fn slots(c: &Value) -> Vec<(String, Place)> {
    let d = Place::default();
    if kind(c) == "SlotComponent" {
        let place = Place {
            at: floats(c, "sc.attachmentTranslation").unwrap_or(d.at),
            turn: floats(c, "sc.attachmentRotation").unwrap_or(d.turn),
            size: floats(c, "sc.attachmentScale").unwrap_or(d.size),
        };
        return vec![(text(c, "sc.slotName").to_string(), place)];
    }
    let Some(Value::Map(m)) = c.get("slots") else { return vec![] };
    m.values()
        .map(|s| {
            let place = floats::<10>(s, "transform").map_or(d, |t| Place { at: [t[0], t[1], t[2]], size: [t[3], t[4], t[5]], turn: [t[6], t[7], t[8], t[9]] });
            (text(s, "name").to_string(), place)
        })
        .collect()
}

fn state_names(c: &Value) -> Vec<String> {
    let n = c.get("ssc.statesCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 64);
    (0..n).map(|i| text(c, &format!("ssc.state{i}")).to_string()).collect()
}

// ---------------------------------------------------------------- the model's own scripts

/// What the game fires as a tank is shown in the garage, in order.
const EVENTS: [&str; 3] = ["Added", "TankAliveInHangar", "TankIsShownInNewScreen"];

struct Entity<'a> {
    name: String,
    parent: Option<usize>,
    children: Vec<usize>,
    node: Option<&'a Value>,
    names: Vec<String>,
}

#[derive(Clone, PartialEq, Debug)]
enum V {
    Nothing,
    Entity(usize),
    Bool(bool),
    Number(f64),
    Text(String),
}

impl V {
    fn from(v: &Value) -> V {
        match v {
            Value::Bool(b) => V::Bool(*b),
            Value::Int(i) => V::Number(*i as f64),
            Value::UInt(u) => V::Number(*u as f64),
            Value::Float(f) => V::Number(*f),
            Value::Str(s) => V::Text(s.clone()),
            _ => V::Nothing,
        }
    }
    fn yes(&self) -> bool {
        match self {
            V::Nothing => false,
            V::Entity(_) => true,
            V::Bool(b) => *b,
            V::Number(n) => *n != 0.0,
            V::Text(s) => !s.is_empty(),
        }
    }
    fn number(&self) -> f64 {
        match self {
            V::Number(n) => *n,
            V::Bool(b) => *b as i32 as f64,
            _ => 0.0,
        }
    }
    fn text(&self) -> String {
        match self {
            V::Text(s) => s.clone(),
            V::Number(n) => n.to_string(),
            _ => String::new(),
        }
    }
}

/// One script attached to one entity.
struct Script<'a> {
    owner: usize,
    nodes: &'a HashMap<String, Value>,
    variables: HashMap<String, V>,
}

struct Stage<'a> {
    preset: Option<&'a str>,
    entities: Vec<Entity<'a>>,
    states: HashMap<usize, Option<String>>,
}

/// The state each switcher ends up in with this camo on. A switcher shows only
/// the child named after its state.
fn states<'a>(sc2: &'a Value, root: &'a [Value], preset: Option<&'a str>, items: &[(String, String)]) -> HashMap<*const Value, Option<String>> {
    let mut stage = Stage { preset, entities: vec![Entity { name: String::new(), parent: None, children: vec![], node: None, names: vec![] }], states: HashMap::new() };
    let mut library: HashMap<String, &Value> = HashMap::new();
    let scene = sc2.get("#sceneComponents");
    let scene_list = scene.and_then(|s| Some((s, s.get("count")?.as_i64()?.clamp(0, 256))));
    for c in scene_list.into_iter().flat_map(|(s, n)| (0..n).filter_map(move |i| s.get(&format!("{i:04}")))) {
        if let ("ScenarioSingletonComponent", Some(Value::Map(m))) = (kind(c), c.get("ssc.scripts")) {
            library.extend(m.iter().map(|(k, v)| (k.clone(), v)));
        }
    }
    let mut scripts = vec![];
    let mut actions = vec![];
    for e in root {
        stage.add(e, 0, items, &library, &mut scripts, &mut actions);
    }
    for event in EVENTS {
        for (owner, a) in &actions {
            let number = |k: &str| a.get(k).map_or(0.0, |v| V::from(v).number());
            let its_turn = if event == EVENTS[0] { number("act.event") == 1.0 } else { number("act.event") == 2.0 && text(a, "act.userEventId") == event };
            if its_turn && number("act.delay") == 0.0 && [8.0, 9.0].contains(&number("act.type")) {
                let target = stage.target(*owner, text(a, "act.entityName"));
                stage.switch(target, number("act.switchIndex"));
            }
        }
        for s in &mut scripts {
            stage.run(s, event);
        }
    }
    stage.states.into_iter().filter_map(|(k, v)| Some((stage.entities[k].node? as *const Value, v))).collect()
}

impl<'a> Stage<'a> {
    fn add(
        &mut self,
        e: &'a Value,
        parent: usize,
        items: &[(String, String)],
        library: &HashMap<String, &'a Value>,
        scripts: &mut Vec<Script<'a>>,
        actions: &mut Vec<(usize, &'a Value)>,
    ) {
        let me = self.push(text(e, "name").to_string(), parent, Some(e));
        for c in components(e) {
            match kind(c) {
                "StateSwitcherComponent" => {
                    let names = state_names(c);
                    let active = c.get("ssc.activeState").and_then(Value::as_i64).unwrap_or(-1);
                    self.states.insert(me, usize::try_from(active).ok().and_then(|a| names.get(a).cloned()));
                    self.entities[me].names = names;
                }
                "NewSlotComponent" | "SlotComponent" => {
                    for (slot, _) in slots(c) {
                        for (_, item) in items.iter().filter(|i| i.0 == slot) {
                            // scripts look the extra model up by its name
                            let name = item.rsplit('/').next().unwrap_or(item).trim_end_matches(".sc2");
                            self.push(name.to_string(), me, None);
                        }
                    }
                }
                "ScenarioComponent" => {
                    let id = c.get("scenario.scriptId").map(V::from).unwrap_or(V::Nothing).text();
                    if let Some((script, nodes)) = library.get(&id).and_then(|s| match s.get("nodes") {
                        Some(Value::Map(n)) => Some((s, n)),
                        _ => None,
                    }) {
                        let variables = match script.get("variables") {
                            Some(Value::Map(m)) => m.iter().filter_map(|(k, v)| Some((k.clone(), V::from(v.get("any.value")?)))).collect(),
                            _ => HashMap::new(),
                        };
                        scripts.push(Script { owner: me, nodes, variables });
                    }
                }
                "ActionComponent" => {
                    let n = c.get("ac.actionCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 256);
                    actions.extend((0..n).filter_map(|i| Some((me, c.get(&format!("{i:04}"))?))));
                }
                _ => {}
            }
        }
        for child in e.get("#hierarchy").and_then(Value::as_array).unwrap_or(&[]) {
            self.add(child, me, items, library, scripts, actions);
        }
    }

    fn push(&mut self, name: String, parent: usize, node: Option<&'a Value>) -> usize {
        self.entities.push(Entity { name, parent: Some(parent), children: vec![], node, names: vec![] });
        let me = self.entities.len() - 1;
        self.entities[parent].children.push(me);
        me
    }

    fn find(&self, under: usize, name: &str) -> Option<usize> {
        self.entities[under].children.iter().find_map(|&c| if self.entities[c].name == name { Some(c) } else { self.find(c, name) })
    }

    /// "*** Self ***", or "a->b": the nearest `a` going outwards, then `b` inside it
    fn target(&self, owner: usize, path: &str) -> Option<usize> {
        if path == "*** Self ***" {
            return Some(owner);
        }
        let mut names = path.split("->");
        let first = names.next()?;
        let mut from = Some(owner);
        let mut hit = None;
        while let (Some(e), None) = (from, hit) {
            hit = if self.entities[e].name == first { Some(e) } else { self.find(e, first) };
            from = self.entities[e].parent;
        }
        names.fold(hit, |at, n| self.find(at?, n))
    }

    fn switch(&mut self, e: Option<usize>, state: f64) {
        if let Some(e) = e.filter(|e| self.states.contains_key(e)) {
            let name = if state >= 0.0 { self.entities[e].names.get(state as usize).cloned() } else { None };
            self.states.insert(e, name);
        }
    }

    fn shown(&self, mut e: usize) -> bool {
        while let Some(p) = self.entities[e].parent {
            let name = &self.entities[e].name;
            if self.entities[p].names.contains(name) && self.states.get(&p).cloned().flatten().as_ref() != Some(name) {
                return false;
            }
            e = p;
        }
        true
    }

    fn run(&mut self, s: &mut Script, event: &str) {
        let mut starts: Vec<&String> = s
            .nodes
            .iter()
            .filter(|(_, n)| {
                let body = n.get("node");
                let mut name = body.map_or("", |b| text(b, "ScenarioEventNode.eventName"));
                if name == "Custom" {
                    name = body.and_then(|b| b.get("defaults")?.get("Event Name")?.get("any.value")?.as_str()).unwrap_or("");
                }
                text(n, "type") == "ScenarioEventNode" && name == event
            })
            .map(|(k, _)| k)
            .collect();
        starts.sort();
        for id in starts {
            self.step(s, id, 0);
        }
    }

    fn step(&mut self, s: &mut Script, id: &str, depth: u32) {
        let Some(n) = s.nodes.get(id).filter(|_| depth < 64) else { return };
        let body = n.get("node").unwrap_or(&Value::None);
        let mut pin = "exit";
        match text(n, "type") {
            "ScenarioEventNode" => pin = "event",
            "ScenarioBranchNode" => pin = if self.input(s, id, "condition", depth).yes() { "true" } else { "false" },
            "ScenarioSetVarNode" => {
                let v = self.input(s, id, "set", depth);
                s.variables.insert(text(body, "scenarioSetVarNode.varPath").to_string(), v);
            }
            _ => {
                if text(body, "scenarioFunctionNode.functionName") == "ActivateState"
                    && let V::Entity(e) = self.input(s, id, "entity", depth)
                {
                    let state = self.input(s, id, "state", depth).number();
                    self.switch(Some(e), state);
                }
            }
        }
        for (from, _, to) in links(n) {
            if from == pin {
                self.step(s, to, depth + 1);
            }
        }
    }

    fn input(&self, s: &Script, id: &str, pin: &str, depth: u32) -> V {
        let Some(n) = s.nodes.get(id).filter(|_| depth < 64) else { return V::Nothing };
        match links(n).into_iter().find(|l| l.0 == pin) {
            Some((_, out, target)) => self.output(s, target, out, depth + 1),
            None => n.get("node").and_then(|b| b.get("defaults")?.get(pin)?.get("any.value")).map_or(V::Nothing, V::from),
        }
    }

    fn output(&self, s: &Script, id: &str, pin: &str, depth: u32) -> V {
        let Some(n) = s.nodes.get(id) else { return V::Nothing };
        let body = n.get("node").unwrap_or(&Value::None);
        let input = |pin: &str| self.input(s, id, pin, depth);
        let entity = |pin: &str| if let V::Entity(e) = input(pin) { Some(e) } else { None };
        let found = |e: Option<usize>| e.map_or(V::Nothing, V::Entity);
        match text(n, "type") {
            "ScenarioSceneInfoNode" => match text(body, "scenarioSceneInfoNode.infoKind") {
                "GetCurrentEntity" => V::Entity(s.owner),
                "GetCurrentScene" => V::Entity(0),
                _ => V::Nothing,
            },
            t @ ("ScenarioGetVarNode" | "ScenarioSetVarNode") => {
                let key = if t == "ScenarioGetVarNode" { "scenarioGetVarNode.varPath" } else { "scenarioSetVarNode.varPath" };
                s.variables.get(text(body, key)).cloned().unwrap_or(V::Nothing)
            }
            "ScenarioGetMemberNode" => {
                let e = entity("object");
                match text(body, "scenarioGetMemberNode.fieldName") {
                    "parent" if pin == "parent" => found(e.and_then(|e| self.entities[e].parent)),
                    "name" => e.map_or(V::Nothing, |e| V::Text(self.entities[e].name.clone())),
                    "stateSwitcherVisibility" => V::Bool(e.is_some_and(|e| self.shown(e))),
                    _ => V::Nothing,
                }
            }
            "ScenarioFunctionNode" => {
                let (class, name) = (text(body, "scenarioFunctionNode.className"), text(body, "scenarioFunctionNode.functionName"));
                match (class, name) {
                    ("Entity", "FindChildByName") => found(entity("entity").and_then(|e| self.find(e, &input("name").text()))),
                    ("Entity", "GetVisibility") => V::Bool(entity("arg0").is_some_and(|e| self.shown(e))),
                    ("TankComponent", "GetAppliedSkinMaterialConfigName") => self.preset.map_or(V::Nothing, |p| V::Text(p.into())),
                    ("String", "Compare") => V::Bool(input("1") == input("2")),
                    ("String", "Merge") => V::Text(["Suffix", "Separator", "Postfix"].map(|p| input(p).text()).concat()),
                    ("bool", "Or") => V::Bool(input("a").yes() || input("b").yes()),
                    (_, op) => {
                        let (a, b) = (input("a").number(), input("b").number());
                        match op {
                            "==" => V::Bool(a == b),
                            ">" => V::Bool(a > b),
                            ">=" => V::Bool(a >= b),
                            "<=" => V::Bool(a <= b),
                            _ if op.starts_with("Add") => V::Number(a + b),
                            _ if op.starts_with("Subtract") => V::Number(a - b),
                            _ => V::Nothing,
                        }
                    }
                }
            }
            _ => V::Nothing,
        }
    }
}

/// (own pin, the other node's pin, the other node)
fn links(n: &Value) -> Vec<(&str, &str, &str)> {
    let Some(Value::Map(m)) = n.get("connections") else { return vec![] };
    let mut keys: Vec<_> = m.keys().collect();
    keys.sort_by_key(|k| k.parse::<u32>().unwrap_or(u32::MAX));
    keys.into_iter().map(|k| (text(&m[k], "pinIn"), text(&m[k], "pinOut"), text(&m[k], "target"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gun_marks() {
        let m = parse_marks("a:\n    gun_01:\n        position: 9\ngunMarks:\n    gun_01:\n        gapWidth: 0.1\n        gunMark: \"StarUSSR01\"\n        isEnabled: true\n        markWidth: 0.2\n        position: 0.06\nb:\n    gun_01:\n        position: 8\n");
        assert_eq!(m["gun_01"], Mark { on: true, art: "StarUSSR01".into(), position: 0.06, width: 0.2, gap: 0.1, ..Default::default() });
        let list = "GunMarks:\n    \"A\":\n        ScenePath: \"~res:/3d/a.sc2\"\n        Type: \"TwoSided\"\n        UvOffset:\n            - 0.5\n            - 0.25\n        UvScale:\n            - 0.25\n            - 0.25\n    \"B\":\n        ScenePath: \"~res:/3d/b.sc2\"\n        Type: \"Closed\"\n";
        assert_eq!(parse_art(list, "A"), Some(Art { scene: "3d/a.sc2".into(), sides: Sides::Mirrored, at: [0.5, 0.25], size: [0.25; 2] }));
        assert_eq!(parse_art(list, "B"), Some(Art { scene: "3d/b.sc2".into(), sides: Sides::Closed, at: [0.0; 2], size: [1.0; 2] }));
        // a 2 x 2 square around (1, 1)
        let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 0.0], [2.0, 2.0], [2.0, 2.0], [0.0, 2.0], [0.0, 2.0], [0.0, 0.0]];
        assert_eq!(around(&square), ([1.0, 1.0], 1.0));
        assert_eq!(reach(&square, [1.0, 1.0], [1.0, 0.0]), Some(1.0));
    }

    /// Every gun in the install that has them gets three, on the barrel.
    #[test]
    fn gun_marks_fit() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let install = Path::new(&install);
        let db = crate::data::load(install).unwrap();
        for t in db.tanks.iter().filter(|t| available(install, t)) {
            let l = t.top_loadout();
            let id = format!("{}:{}", t.nation, t.key);
            for camo in std::iter::once(None).chain(db.camos.iter().filter(|c| c.tank == id).map(Some)) {
                if !has_marks(install, t, l, camo) {
                    continue;
                }
                let name = format!("{} {}", t.name, camo.map_or("stock", |c| &c.name));
                let (plain, with) = (load(install, t, l, camo, None, false).unwrap(), load(install, t, l, camo, None, true).unwrap());
                let marks = &with.tris[plain.tris.len()..];
                assert!(!marks.is_empty(), "{name}: none drawn");
                let tip = |list: &[Tri]| list.iter().filter(|t| t.part == Part::Barrel).flat_map(|t| t.c).map(|c| -c.at[2]).fold(f32::MIN, f32::max);
                assert!(tip(marks) < tip(&plain.tris), "{name}: past the muzzle");
                println!("{name}: {} triangles, {:.2} m from the muzzle", marks.len(), tip(&plain.tris) - tip(marks));
            }
        }
    }

    #[test]
    fn looks_and_items() {
        let l = parse_looks(
            "a:\n    customEntities:\n        Slot_1:\n            item: \"thing\"\n    preset: \"Skin\"\n    shortUserString: \"#x:y\"\nb:\n    override:\n        usa:\n            override:\n                T32:\n                    preset: \"P\"\n",
        );
        assert_eq!((l["a"].preset.as_deref(), &l["a"].items[..], &l["a"].short[..]), (Some("Skin"), &[("Slot_1".to_string(), "thing".to_string())][..], "#x:y"));
        assert_eq!(l["b"].presets["usa/T32"], "P");
        assert_eq!(parse_items("- Name: thing\n  Path: ~res:/3d/x.sc2\n  Type: t\n")["thing"], "3d/x.sc2");
    }

    #[test]
    fn turning() {
        // a quarter turn around Z takes X to Y
        let q = [0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2];
        let v = turned(q, [1.0, 0.0, 0.0]);
        assert!((v[1] - 1.0).abs() < 1e-5 && v[0].abs() < 1e-5);
    }

    #[test]
    fn who_can_wear_it() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(Path::new(&p)).unwrap();
        let tank = |k: &str| db.tanks.iter().find(|t| t.key == k).unwrap();
        let fits = |c: &str, t: &str| db.camos.iter().find(|x| x.key == c).unwrap().fits(tank(t));
        // France only, tier VI to X only, a skin for one tank, an attachment for many
        assert!(!fits("alpine_fog", "IS-7") && fits("clan_gecko", "IS-7"));
        let ranked = db.camos.iter().find(|c| c.key == "anim_rank_05").unwrap();
        assert!(ranked.fits(tank("IS-7")) && db.tanks.iter().filter(|t| t.tier < 6).all(|t| !ranked.fits(t)));
        assert!(fits("skin2_is_7", "IS-7") && !fits("skin2_is_7", "E-100"));
        let hung = db.camos.iter().find(|c| c.key == "set_festive_gatling").unwrap();
        assert!(hung.kind == Kind::Attachment && !hung.items(tank("IS-7")).is_empty());
        for kind in [Kind::Skin, Kind::Pattern, Kind::Attachment] {
            println!("{kind:?}: {}", db.camos.iter().filter(|c| c.kind == kind).count());
        }
        for word in ["veteran", "tournament", "esport", "rating"] {
            assert!(db.camos.iter().any(|c| c.key.to_lowercase().contains(word)), "{word}");
        }
    }

    /// Every camo of every tank whose model is there.
    #[test]
    fn real_camos() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let install = Path::new(&p);
        let db = crate::data::load(install).unwrap();
        println!("{} camos for {} tanks", db.camos.len(), db.camos.iter().map(|c| &c.tank).collect::<std::collections::HashSet<_>>().len());
        for t in db.tanks.iter().filter(|t| available(install, t)) {
            let id = format!("{}:{}", t.nation, t.key);
            for camo in std::iter::once(None).chain(db.camos.iter().filter(|c| c.tank == id).map(Some)) {
                let what = camo.map_or("stock".to_string(), |c| format!("{} / {} / {} parts", c.name, c.tank_name, c.items.len()));
                match load(install, t, t.top_loadout(), camo, None, false) {
                    Ok(m) => println!("{id} {what}: {} triangles, {} materials, {} textures, missing {:?}", m.tris.len(), m.materials.len(), m.textures.len(), m.missing.iter().map(|m| m.rsplit('/').next().unwrap()).collect::<Vec<_>>()),
                    Err(e) => println!("{id} {what}: ERROR {e}"),
                }
            }
        }
    }
}
