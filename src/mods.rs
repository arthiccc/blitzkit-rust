//! Equipment, provisions and consumables, read from the game's common files,
//! and how they change a tank's stats.

use std::collections::HashMap;
use std::path::Path;

use roxmltree::{Document, Node};

use crate::data::{Class, Strings, Tank, child, child_text, elems, nums, text};
use crate::dvpl;
use crate::mechanics::Mechanic;

// every bonus in the game, in one struct, screaming.
// yes, the chocolate makes the tank shoot faster. no, i will not be taking questions.
/// Multipliers and additions applied on top of the base stats.
#[derive(Clone, Debug)]
pub struct Mods {
    pub reload_f: f64,
    /// berserk-style "loading speed +x%"
    pub reload_speed_pct: f64,
    pub clip_reload_f: f64,
    pub aim_f: f64,
    pub dispersion_f: f64,
    /// moving / rotating / turret-traverse dispersion
    pub disp_factor_f: f64,
    pub pen: HashMap<String, f64>,
    /// how much of the pen lost at range is kept (powder charge lowers it)
    pub pen_drop_f: f64,
    pub shell_speed_f: f64,
    pub hp_f: f64,
    pub view: HashMap<String, f64>,
    pub camo_still: HashMap<String, f64>,
    pub camo_moving: HashMap<String, f64>,
    pub hull_traverse_f: f64,
    pub turret_traverse_f: f64,
    pub power_f: f64,
    pub pitch_up: f64,
    pub pitch_down: f64,
    /// divides terrain resistance (hard, medium, soft)
    pub terrain_f: [f64; 3],
    pub speed_fwd_add: f64,
    pub speed_bwd_add: f64,
    /// own armor thickness multiplier (Enhanced Armor)
    pub armor_f: f64,
    /// crew level bonus from food and ventilation, in percent
    pub crew_pct: f64,
    /// average shell damage (Tungsten Rounds)
    pub damage_f: f64,
    /// consumables: cooldown divider and duration multiplier
    pub cooldown_speed: f64,
    pub duration_f: f64,
    /// how much faster modules get fixed (Toolbox, Protective Kit)
    pub repair_f: f64,
    /// what the Repairs crew skill adds to that when maxed, 0.28 = +28%
    pub repair_skill: f64,
}

impl Default for Mods {
    fn default() -> Self {
        Mods {
            reload_f: 1.0,
            reload_speed_pct: 0.0,
            clip_reload_f: 1.0,
            aim_f: 1.0,
            dispersion_f: 1.0,
            disp_factor_f: 1.0,
            pen: HashMap::new(),
            pen_drop_f: 1.0,
            shell_speed_f: 1.0,
            hp_f: 1.0,
            view: HashMap::new(),
            camo_still: HashMap::new(),
            camo_moving: HashMap::new(),
            hull_traverse_f: 1.0,
            turret_traverse_f: 1.0,
            power_f: 1.0,
            pitch_up: 0.0,
            pitch_down: 0.0,
            terrain_f: [1.0; 3],
            speed_fwd_add: 0.0,
            speed_bwd_add: 0.0,
            armor_f: 1.0,
            crew_pct: 0.0,
            damage_f: 1.0,
            cooldown_speed: 1.0,
            duration_f: 1.0,
            repair_f: 1.0,
            repair_skill: 0.0,
        }
    }
}

impl Mods {
    pub fn pen_pct(&self, kind: &str) -> f64 {
        self.pen.get(kind).copied().unwrap_or(0.0)
    }
    pub fn view_pct(&self, class: &str) -> f64 {
        self.view.get(class).copied().unwrap_or(0.0)
    }
    pub fn camo_still_add(&self, class: &str) -> f64 {
        self.camo_still.get(class).copied().unwrap_or(0.0)
    }
    pub fn camo_moving_add(&self, class: &str) -> f64 {
        self.camo_moving.get(class).copied().unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rule {
    pub min: Option<u32>,
    pub max: Option<u32>,
    pub names: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub include: Vec<Rule>,
    pub include_nations: Vec<String>,
    pub exclude: Vec<Rule>,
    pub exclude_nations: Vec<String>,
}

impl Rule {
    fn matches(&self, t: &Tank, ext_tags: &[String]) -> bool {
        if self.min.is_some_and(|m| t.tier < m) || self.max.is_some_and(|m| t.tier > m) {
            return false;
        }
        if !self.names.is_empty() {
            let full = format!("{}:{}", t.nation, t.key);
            if !self.names.iter().any(|n| *n == full) {
                return false;
            }
        }
        if !self.tags.is_empty() && !self.tags.iter().any(|tag| ext_tags.contains(tag)) {
            return false;
        }
        true
    }
}

impl Filter {
    pub fn allows(&self, t: &Tank, ext_tags: &[String]) -> bool {
        let inc_vehicle = self.include.is_empty() || self.include.iter().any(|r| r.matches(t, ext_tags));
        let inc_nation = self.include_nations.is_empty() || self.include_nations.contains(&t.nation);
        let excluded = self.exclude.iter().any(|r| r.matches(t, ext_tags)) || self.exclude_nations.contains(&t.nation);
        inc_vehicle && inc_nation && !excluded
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    /// name of its picture in the game's UI style sheets
    pub icon: String,
    pub name: String,
    pub description: String,
    /// script name from the game file, e.g. "StaticFactorDevice"
    pub script: String,
    /// attribute for Static*Device scripts
    pub attribute: String,
    /// every numeric leaf under <script>, by tag name
    pub vals: HashMap<String, f64>,
    pub filter: Option<Filter>,
    pub cooldown: Option<f64>,
    pub duration: Option<f64>,
    /// file it came from, e.g. "madgames"
    pub source: String,
    /// the description per class, for items whose numbers depend on it
    by_class: Vec<String>,
}

impl Item {
    /// The description with the numbers for this tank's class.
    pub fn text(&self, class: Class) -> &str {
        let k = Class::ALL.iter().position(|c| *c == class);
        k.and_then(|k| self.by_class.get(k)).unwrap_or(&self.description)
    }
}

impl Item {
    fn v(&self, k: &str) -> f64 {
        self.vals.get(k).copied().unwrap_or(0.0)
    }

    /// Items with no vehicle filter at all are event-only in current data, so they are hidden.
    pub fn available_for(&self, t: &Tank, ext_tags: &[String]) -> bool {
        self.filter.as_ref().is_some_and(|f| f.allows(t, ext_tags))
    }

    pub fn apply(&self, m: &mut Mods) {
        let class_map = |prefix_keys: &[&str]| -> HashMap<String, f64> {
            prefix_keys
                .iter()
                .filter_map(|k| self.vals.get(*k).map(|v| (k.to_string(), *v)))
                .collect()
        };
        const CLASSES: [&str; 5] = ["lightTank", "mediumTank", "heavyTank", "AT-SPG", "SPG"];
        match self.script.as_str() {
            "StaticFactorDevice" => {
                let f = 1.0 + self.v("percent") / 100.0;
                match self.attribute.as_str() {
                    "gunReloadTimeFactor" => m.reload_f *= f,
                    "gunAimingTimeFactor" => m.aim_f *= f,
                    "additiveShotDispersionFactor" => m.disp_factor_f *= f,
                    "shotDispersionAngleFactor" => m.dispersion_f *= f,
                    "armorHomogenizationFactor" => m.armor_f *= f,
                    "equipmentDurationFactor" => m.duration_f *= f,
                    "repairSpeedFactor" => m.repair_f *= f,
                    _ => {}
                }
            }
            "SafetySet" => m.repair_f *= 1.0 + self.v("repairSpeedIncrease") / 100.0,
            "Stimulator" => m.crew_pct += self.v("crewLevelIncrease"),
            "StaticAdditiveDevice" if self.attribute == "crewLevelIncrease" => m.crew_pct += self.v("value"),
            "StaticAdditiveDevice" if self.attribute == "equipmentReloadBoost" => m.cooldown_speed += self.v("value"),
            // rolls land between the two factors instead of the usual spread around 1
            "TungstenTip" => m.damage_f *= (self.v("minDamageFactor") + self.v("maxDamageFactor")) / 2.0,
            "CalibratedShells" => {
                for kind in ["ARMOR_PIERCING", "ARMOR_PIERCING_CR", "HOLLOW_CHARGE", "HIGH_EXPLOSIVE", "ARMOR_PIERCING_HE"] {
                    *m.pen.entry(kind.into()).or_default() += self.v(kind);
                }
            }
            "StaticMiscAttrsModifier" => {
                m.shell_speed_f *= 1.0 + self.v("projectileSpeedFactor") / 100.0;
                m.pen_drop_f *= 1.0 + self.v("piercingPenaltyFactor500m") / 100.0;
            }
            "HighQualityAssembly" => m.hp_f *= 1.0 + self.v("maxHpBonusPercent") / 100.0,
            "SmallHPStock" => m.hp_f *= 1.0 + self.v("hpStockPercent") / 100.0,
            "CoatedOptics" => {
                for (k, v) in class_map(&CLASSES) {
                    *m.view.entry(k).or_default() += v;
                }
            }
            "CamouflageNet" => {
                let still_f = self.vals.get("activateBonusFactor").copied().unwrap_or(1.0);
                for (k, v) in class_map(&CLASSES) {
                    *m.camo_moving.entry(k.clone()).or_default() += v;
                    *m.camo_still.entry(k).or_default() += v * still_f;
                }
            }
            "StaticPhysicsAttrsModifier" => m.hull_traverse_f *= 1.0 + self.v("rotationSpeedFactor") / 100.0,
            "RecycledEngine" => {
                // same value for every class in current data; take the max to be safe
                let pct = CLASSES.iter().map(|c| self.v(c)).fold(0.0, f64::max);
                m.power_f *= 1.0 + pct / 100.0;
            }
            "ImprovedPitchLimitsSystem" => {
                m.pitch_up += self.v("upperPitchLimitIncrease");
                m.pitch_down += self.v("lowerPitchLimitIncrease");
            }
            "Grousers" | "AttributesModifier" => {
                m.terrain_f[0] *= 1.0 + self.v("firmGroundPassabilityIncrease") / 100.0;
                m.terrain_f[1] *= 1.0 + self.v("mediumGroundPassabilityIncrease") / 100.0;
                m.terrain_f[2] *= 1.0 + self.v("softGroundPassabilityIncrease") / 100.0;
            }
            "Fuel" => {
                m.power_f *= 1.0 + self.v("enginePowerIncrease") / 100.0;
                m.turret_traverse_f *= 1.0 + self.v("turretRotationSpeedIncrease") / 100.0;
            }
            "GearOil" => {
                m.power_f *= 1.0 + self.v("enginePowerIncrease") / 100.0;
                m.speed_fwd_add += self.v("fwdSpeedLimitBias");
                m.speed_bwd_add += self.v("bkwdSpeedLimitBias");
            }
            "GunPowder" => m.shell_speed_f *= 1.0 + self.v("projectileSpeedFactor") / 100.0,
            "Afterburning" => m.power_f *= 1.0 + self.v("enginePowerIncrease") / 100.0,
            "ImprovedAfterburning" => {
                // here the values are plain multipliers (1.35 = +35%)
                m.power_f *= self.vals.get("enginePowerIncrease").copied().unwrap_or(1.0);
                m.hull_traverse_f *= self.vals.get("rotationSpeedFactor").copied().unwrap_or(1.0);
                m.speed_fwd_add += self.v("fwdSpeedLimitBias");
                m.speed_bwd_add += self.v("bkwdSpeedLimitBias");
            }
            "Berserk" => m.reload_speed_pct += self.v("gunReloadSpeedIncrease"),
            "FireControlSystem" => {
                m.dispersion_f *= self.vals.get("shotDispersionAngleFactor").copied().unwrap_or(1.0);
                m.aim_f *= self.vals.get("aimingTimeFactor").copied().unwrap_or(1.0);
            }
            "NewAutoloader" => m.clip_reload_f *= self.vals.get("clipReloadTimeFactor").copied().unwrap_or(1.0),
            _ => {}
        }
    }
}

/// One equipment slot: two options to pick from.
pub type SlotPair = [String; 2];
/// A preset: 3 levels × (attack, defence, specialization).
pub type Preset = Vec<[SlotPair; 3]>;

pub const CATEGORIES: [&str; 3] = ["COMBAT POWER", "VITALITY", "SPECIALIZATION"];

#[derive(Default)]
pub struct Catalog {
    pub devices: HashMap<String, Item>,
    pub presets: HashMap<String, Preset>,
    pub consumables: Vec<Item>,
    pub provisions: Vec<Item>,
    /// module or crew member -> chance that a shell passing through damages it
    pub hit_chance: HashMap<String, f64>,
    /// extra repair speed from the maxed Repairs skill
    pub repair_skill: f64,
    /// extra camo from each level of the Camouflage skill, 0.03 = +3%
    pub camo_skill: f64,
    /// what each level of the other crew skills does, by key, 0.01 = 1%
    pub crew_skills: HashMap<&'static str, f64>,
    /// class -> what a camo paint adds, weakest first. Which one a paint gives depends on the paint.
    pub paints: HashMap<String, Vec<f64>>,
    /// skills tanks get in special modes, by key
    pub skills: HashMap<String, Item>,
    /// combat role -> the skills it brings
    pub roles: HashMap<String, Vec<String>>,
    /// tank mechanics, in display order
    pub mechanics: Vec<Mechanic>,
}

/// Special modes where each tank has its own skills: (name in the files, name in game).
pub const MODES: [(&str, &str); 2] = [("arcade", "Mad Games"), ("hellgames", "Uprising")];

/// User choices for one tank.
#[derive(Clone, Default, PartialEq)]
pub struct Setup {
    /// [level][category] = 0 none, 1 first option, 2 second option
    pub equipment: [[u8; 3]; 3],
    pub provisions: Vec<String>,
    pub consumables: Vec<String>,
}

impl Catalog {
    /// (mode, skill) for every special mode this tank has a role in.
    pub fn skills_of(&self, t: &Tank) -> Vec<(&'static str, &Item)> {
        let mut out = vec![];
        for (mode, title) in MODES {
            let keys = t.roles.iter().find(|r| r.0 == mode).and_then(|r| self.roles.get(&r.1));
            for k in keys.into_iter().flatten() {
                if let Some(i) = self.skills.get(k) {
                    out.push((title, i));
                }
            }
        }
        out
    }

    /// The skills handed out in a mode, by name. Test roles are left out.
    pub fn skills_in(&self, mode: &str) -> Vec<&Item> {
        let file = if mode == "arcade" { "madgames" } else { mode };
        let mut v: Vec<&Item> = self
            .skills
            .values()
            .filter(|i| i.source == file && self.roles.values().flatten().any(|k| k == &i.key))
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    pub fn preset_for(&self, t: &Tank) -> Option<&Preset> {
        self.presets.get(&t.equipment_preset).or_else(|| self.presets.get("defaultPreset"))
    }

    pub fn consumables_for(&self, t: &Tank, ext: &[String]) -> Vec<&Item> {
        self.consumables.iter().filter(|c| c.available_for(t, ext)).collect()
    }

    pub fn provisions_for(&self, t: &Tank, ext: &[String]) -> Vec<&Item> {
        self.provisions.iter().filter(|c| c.available_for(t, ext)).collect()
    }

    pub fn build(&self, t: &Tank, setup: &Setup) -> Mods {
        let mut m = Mods { repair_skill: self.repair_skill, ..Mods::default() };
        if let Some(preset) = self.preset_for(t) {
            for (lvl, row) in preset.iter().enumerate() {
                for (cat, pair) in row.iter().enumerate() {
                    let pick = setup.equipment.get(lvl).map(|r| r[cat]).unwrap_or(0);
                    if pick == 0 {
                        continue;
                    }
                    if let Some(d) = self.devices.get(&pair[(pick - 1) as usize]) {
                        d.apply(&mut m);
                    }
                }
            }
        }
        for key in &setup.provisions {
            if let Some(p) = self.provisions.iter().find(|p| &p.key == key) {
                p.apply(&mut m);
            }
        }
        for key in &setup.consumables {
            if let Some(c) = self.consumables.iter().find(|c| &c.key == key) {
                c.apply(&mut m);
            }
        }
        m
    }
}

// ---------------------------------------------------------------- loading

pub fn load_catalog(common: &Path, strings: &Strings) -> (Catalog, Vec<String>) {
    let mut cat = Catalog::default();
    let mut warn = vec![];
    let mut read = |rel: &str| -> Option<String> {
        match dvpl::read_string(&common.join(format!("{rel}.dvpl"))) {
            Ok(s) => Some(s),
            Err(e) => {
                warn.push(e);
                None
            }
        }
    };

    if let Some(src) = read("optional_devices.xml") {
        if let Ok(doc) = Document::parse(&src) {
            for d in elems(doc.root_element()).filter(|d| child(*d, "script").is_some()) {
                let it = parse_item(d, strings);
                cat.devices.insert(it.key.clone(), it);
            }
        }
    }
    if let Some(src) = read("optional_device_slots.xml") {
        if let Ok(doc) = Document::parse(&src) {
            if let Some(presets) = child(doc.root_element(), "presets") {
                for p in elems(presets) {
                    let mut levels: Preset = vec![];
                    for lvl in elems(p) {
                        let pick = |cat: &str| -> SlotPair {
                            let c = child(lvl, cat);
                            let get = |i: &str| c.and_then(|c| child_text(c, i)).unwrap_or("").to_string();
                            [get("device0"), get("device1")]
                        };
                        levels.push([pick("attack"), pick("defence"), pick("specialization")]);
                    }
                    cat.presets.insert(p.tag_name().name().to_string(), levels);
                }
            }
        }
    }
    if let Some(src) = read("vehicle.xml") {
        if let Ok(doc) = Document::parse(&src) {
            if let Some(m) = child(doc.root_element(), "materials") {
                for k in elems(m) {
                    if let Some(c) = child_text(k, "chanceToHitByProjectile").and_then(|c| c.parse().ok()) {
                        cat.hit_chance.insert(k.tag_name().name().to_string(), c);
                    }
                }
            }
        }
    }
    // crew skills go up to level 7
    if let Some(src) = common.parent().and_then(Path::parent).and_then(|p| dvpl::read_string(&p.join("tankmen").join("avatar.xml.dvpl")).ok()) {
        if let Ok(doc) = Document::parse(&src) {
            let level = |tag: &str| doc.descendants().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()?.trim().parse::<f64>().ok());
            cat.repair_skill = 7.0 * level("repairSpeedFactorPerLevel").unwrap_or(0.0);
            cat.camo_skill = level("camouflageFactorPerLevel").unwrap_or(0.0);
            // several skills use the same tag, so these go by the skill they're in
            for (skill, tag) in [
                ("soft_recoil", "shotDispersionFactorPerLevel"),
                ("smooth_driving", "shotDispersionFactorPerLevel"),
                ("smooth_turret", "shotDispersionFactorPerLevel"),
                ("smooth_turn", "shotDispersionFactorPerLevel"),
                ("virtuoso", "rotationSpeedFactorPerLevel"),
                ("close_combat_master", "turretRotationSpeedFactorPerLevel"),
                ("deadly_accuracy", "visionRadiusFactorPerLevel"),
                ("repair", "repairSpeedFactorPerLevel"),
            ] {
                let v = doc.descendants().find(|n| n.has_tag_name(skill)).and_then(|n| child_text(n, tag)).and_then(|t| t.trim().parse().ok());
                if let Some(v) = v {
                    cat.crew_skills.insert(skill, v);
                }
            }
        }
    }
    if let Some(src) = read("camouflages.xml") {
        if let Ok(doc) = Document::parse(&src) {
            let categories = child(doc.root_element(), "invisibility").and_then(|c| child(c, "categories"));
            // one category in the list is stronger, but no paint uses it
            let used: std::collections::HashSet<&str> = doc.descendants().filter(|n| n.has_tag_name("category")).filter_map(|n| n.text()).map(str::trim).collect();
            for class in categories.into_iter().flat_map(elems).filter(|c| used.contains(c.tag_name().name())).flat_map(elems) {
                let Some(v) = class.text().and_then(|t| t.trim().parse::<f64>().ok()).filter(|v| *v > 0.0) else { continue };
                let all = cat.paints.entry(class.tag_name().name().to_string()).or_default();
                if !all.contains(&v) {
                    all.push(v);
                    all.sort_by(f64::total_cmp);
                }
            }
        }
    }
    // only the regular-battle lists; event modes have their own files
    if let Some(src) = read("consumables/common.xml") {
        if let Ok(doc) = Document::parse(&src) {
            cat.consumables = elems(doc.root_element())
                .filter(|d| child(*d, "script").is_some())
                .map(|d| parse_item(d, strings))
                .collect();
        }
    }
    if let Some(src) = read("provisions/common.xml") {
        if let Ok(doc) = Document::parse(&src) {
            cat.provisions = elems(doc.root_element())
                .filter(|d| child(*d, "script").is_some())
                .map(|d| parse_item(d, strings))
                .collect();
        }
    }
    // special modes: their skills, and which role has which
    for group in ["consumables", "provisions"] {
        for file in ["madgames", "hellgames"] {
            let Some(src) = read(&format!("{group}/{file}.xml")) else { continue };
            let Ok(doc) = Document::parse(&src) else { continue };
            for d in elems(doc.root_element()).filter(|d| child(*d, "script").is_some()) {
                let it = Item { source: file.into(), ..parse_item(d, strings) };
                cat.skills.insert(it.key.clone(), it);
            }
        }
    }
    if let Some(src) = read("combat_roles.yaml") {
        cat.roles = parse_roles(&src);
    }
    (cat, warn)
}

/// `role:` followed by `default_abilities: ['a', 'b']`
fn parse_roles(src: &str) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    let mut role = String::new();
    for line in src.lines() {
        if let Some(list) = line.trim().strip_prefix("default_abilities:") {
            let keys = list.split(',').map(|k| k.trim_matches(|c: char| " []'\"".contains(c)).to_string());
            out.insert(role.clone(), keys.filter(|k| !k.is_empty()).collect());
        } else if !line.starts_with(' ') {
            role = line.trim().trim_end_matches(':').to_string();
        }
    }
    out
}

fn parse_item(d: Node, strings: &Strings) -> Item {
    let key = d.tag_name().name().to_string();
    let script = child(d, "script").unwrap();
    let mut vals = HashMap::new();
    for n in script.descendants().filter(|n| n.is_element() && *n != script) {
        if let Some(v) = n.text().and_then(|t| nums(t).first().copied()) {
            if elems(n).next().is_none() || n.has_tag_name("attribute") {
                vals.insert(n.tag_name().name().to_string(), v);
            }
        }
    }
    let attribute = child_text(script, "attribute").unwrap_or("").trim_start_matches("miscAttrs/").to_string();

    // values for %(name) placeholders in the description
    let params: HashMap<String, String> = vals.iter().map(|(k, v)| (k.clone(), fmt_num(*v))).collect();
    let mut shown = HashMap::new();
    if let Some(dp) = child(d, "display_params") {
        for n in dp.descendants().filter(|n| n.is_element() && elems(*n).next().is_none()) {
            let t = text(n);
            if !t.is_empty() {
                let name = n.tag_name().name();
                // <enginePower><Light>6</Light>...: one number per class
                let parent = n.parent().filter(|p| *p != dp).map(|p| p.tag_name().name());
                let key = parent.map(|p| format!("{p}/{name}")).unwrap_or_else(|| name.to_string());
                shown.insert(key, t.to_string());
            }
        }
    }

    let name = child_text(d, "userString").map(|k| strings.get(k, &key)).unwrap_or_else(|| key.clone());
    let raw = child_text(d, "description").map(|k| strings.get(k, "")).unwrap_or_default();
    let mut description = fill(&raw, &params, &shown, "");
    let per_class = shown.keys().any(|k| k.contains('/'));
    let by_class = if per_class { CLASSES.map(|c| fill(&raw, &params, &shown, c)).to_vec() } else { vec![] };
    if description.is_empty() && vals.contains_key("maxDamageFactor") {
        // the client's text files don't have this one; wording from its numbers
        let pct = |k: &str| (vals.get(k).copied().unwrap_or(1.0) * 100.0).round();
        description = format!("Every shot deals {}–{}% of average damage.", pct("minDamageFactor"), pct("maxDamageFactor"));
    }

    Item {
        name,
        description,
        script: script.text().map(str::trim).unwrap_or("").to_string(),
        attribute,
        icon: child_text(d, "icon").unwrap_or("").to_string(),
        filter: child(d, "vehicleFilter").map(parse_filter),
        cooldown: vals.get("cooldown").copied(),
        duration: vals.get("duration").copied(),
        source: String::new(),
        by_class,
        vals,
        key,
    }
}

fn parse_filter(f: Node) -> Filter {
    let rules = |sec: Option<Node>| -> (Vec<Rule>, Vec<String>) {
        let Some(sec) = sec else { return (vec![], vec![]) };
        let rules = elems(sec)
            .filter(|n| n.has_tag_name("vehicle"))
            .map(|v| Rule {
                min: child_text(v, "minLevel").and_then(|s| s.parse().ok()),
                max: child_text(v, "maxLevel").and_then(|s| s.parse().ok()),
                names: child_text(v, "name").unwrap_or("").split_whitespace().map(String::from).collect(),
                tags: child_text(v, "extendedTags")
                    .or_else(|| child_text(v, "tags"))
                    .unwrap_or("")
                    .split_whitespace()
                    .map(String::from)
                    .collect(),
            })
            .collect();
        let nations = elems(sec)
            .filter(|n| n.has_tag_name("nations"))
            .flat_map(|n| text(n).split_whitespace().map(String::from).collect::<Vec<_>>())
            .collect();
        (rules, nations)
    };
    let (include, include_nations) = rules(child(f, "include"));
    let (exclude, exclude_nations) = rules(child(f, "exclude"));
    Filter { include, include_nations, exclude, exclude_nations }
}

// light, medium, heavy, and camping
/// Class names in the display numbers, in the order of `Class::ALL`.
const CLASSES: [&str; 4] = ["Light", "Medium", "Heavy", "AT_SPG"];

/// Replaces `%(name)` placeholders, drops highlight markers, turns `%%` into `%`.
/// `shown` holds the numbers the game displays, which are percents, so they get
/// their sign and unit here. `class` picks the number that depends on the tank's class.
fn fill(s: &str, vals: &HashMap<String, String>, shown: &HashMap<String, String>, class: &str) -> String {
    let s = s.replace("%(highlight_start)", "").replace("%(highlight_end)", "");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find("%(") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find(')') else {
            rest = after;
            continue;
        };
        let name = &after[..j];
        rest = &after[j + 1..];
        let by_class = || shown.get(&format!("{name}/{class}"));
        let number = shown.get(name).or_else(by_class).filter(|v| !name.ends_with("Sec") && v.parse::<f64>().is_ok());
        if let Some(v) = number.filter(|_| !rest.starts_with(['%', '°'])) {
            // "+6% for AP", but "30% of your HP" and "25%/15%/10%"
            let part = rest.starts_with('/') || rest.starts_with(" of ") || out.ends_with(['/', '+', '-']);
            if !part && !v.starts_with(['-', '+']) {
                out.push('+');
            }
            out.push_str(v);
            out.push('%');
        } else if let Some(v) = shown.get(name).or_else(|| vals.get(name)) {
            out.push_str(v);
        }
    }
    out.push_str(rest);
    out.replace("%%", "%").replace('\u{FEFF}', "")
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions() {
        let map = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<HashMap<_, _>>();
        let shown = map(&[("AP", "6"), ("reload", "-5"), ("a", "25"), ("b", "15"), ("power/Light", "7"), ("stillSec", "3.0")]);
        let f = |s| fill(s, &HashMap::new(), &shown, "Light");
        assert_eq!(f("%(AP) for AP, %(reload) to reload"), "+6% for AP, -5% to reload");
        assert_eq!(f("%(highlight_start)%(a)%(highlight_end)/%(b) of damage"), "25%/15% of damage");
        assert_eq!(f("%(power) to power after %(stillSec)s"), "+7% to power after 3.0s");
        assert_eq!(f("+10%% and by %(a)%%"), "+10% and by 25%");
        assert_eq!(f("+%(a)° up"), "+25° up");

        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(Path::new(&p)).unwrap();
        let c = &db.catalog;
        for i in c.devices.values().chain(&c.provisions).chain(&c.consumables).chain(c.skills.values()) {
            println!("@@{} :: {}", i.key, i.text(Class::Light).replace('\n', " | "));
        }
        let text = |k: &str, class| c.devices[k].text(class).to_string();
        assert!(text("calibratedShells", Class::Heavy).contains("+7% for High-Explosive Anti-Tank"));
        assert!(text("coatedOptics", Class::Light).contains("+11% to view range"));
        assert!(text("coatedOptics", Class::TankDestroyer).contains("+4% to view range"));
    }
}
