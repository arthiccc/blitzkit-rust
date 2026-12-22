//! Works out a setup and a short how-to-play for a tank from its own numbers:
//! its rank among tanks of its tier, and how often the tier's average gun gets
//! through its armor model. No win-rate or player data is involved.

use std::collections::HashMap;

use crate::armor::{self, Part, RawModel, ShotShell};
use crate::data::{Class, Db, GunType, Loadout, Shell, Stats, Tank};
use crate::mods::{Item, Mods, Setup};
use crate::raster::{self, Camera, ColorMode};
use crate::rows::{self, Better};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goal {
    AllRound,
    Damage,
    Survival,
}

impl Goal {
    pub const ALL: [Goal; 3] = [Goal::AllRound, Goal::Damage, Goal::Survival];
    pub fn label(self) -> &'static str {
        match self {
            Goal::AllRound => "All-round",
            Goal::Damage => "Max damage",
            Goal::Survival => "Max survival",
        }
    }
}

pub struct Plan {
    pub setup: Setup,
    pub role: &'static str,
    pub good: Vec<String>,
    pub bad: Vec<String>,
    pub tips: Vec<String>,
    /// item key -> why it was picked
    pub why: HashMap<String, String>,
}

/// Share of frontal shots that get through, 0..1.
#[derive(Clone, Copy, Debug)]
pub struct Front {
    pub whole: f64,
    pub turret: f64,
    /// how many times fewer pens Enhanced Armor gives (1.05 = 5% fewer)
    pub armor_gain: f64,
    /// best hull angle in degrees and the share there
    pub best_angle: (u32, f64),
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

fn solid(s: &Shell) -> bool {
    s.kind == "ARMOR_PIERCING" || s.kind == "ARMOR_PIERCING_CR"
}

/// (whole tank, turret only) share of visible area the shell gets through.
fn share(plates: &[armor::Plate], angle: f32, s: &ShotShell) -> (f64, f64) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in plates.iter().filter(|p| p.part != Part::Gun).flat_map(|p| p.v) {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let d = armor::sub(hi, lo);
    let radius = armor::dot(d, d).sqrt() / 2.0;
    let cam = Camera {
        yaw: (180.0 + angle).to_radians(),
        pitch: 0.02,
        dist: 60.0,
        target: armor::scale(armor::add(lo, hi), 0.5),
        fov: 2.0 * (radius / 60.0).atan(),
    };
    let f = raster::render(plates, &cam, 180, 180, s, ColorMode::Penetration, true);
    let (mut all, mut tur) = ((0.0, 0u32), (0.0, 0u32));
    for y in 0..f.h {
        for x in 0..f.w {
            let Some((Some(p), sp, gap)) = f.pick(x, y) else { continue };
            if plates[p].part == Part::Gun {
                continue;
            }
            let (chance, _) = armor::shot(&f.hits[p], plates[p].thickness, sp.map(|k| (&f.hits[k], gap)), s);
            all = (all.0 + chance as f64, all.1 + 1);
            if plates[p].part == Part::Turret {
                tur = (tur.0 + chance as f64, tur.1 + 1);
            }
        }
    }
    let avg = |(sum, n): (f64, u32)| if n == 0 { 1.0 } else { sum / n as f64 };
    (avg(all), avg(tur))
}

pub fn front(raw: &RawModel, t: &Tank, l: Loadout, s: &ShotShell) -> Option<Front> {
    let plain = armor::assemble(raw, t, l, 1.0);
    if plain.is_empty() {
        return None;
    }
    let thick = armor::assemble(raw, t, l, 1.04);
    let (mut before, mut after, mut turret) = (0.0, 0.0, 0.0);
    let mut best = (0, f64::MAX);
    for a in [0u32, 10, 20, 30, 40] {
        let (w, tu) = share(&plain, a as f32, s);
        if w < best.1 - 0.005 {
            best = (a, w);
        }
        if a <= 20 {
            before += w / 3.0;
            turret += tu / 3.0;
            after += share(&thick, a as f32, s).0 / 3.0;
        }
    }
    Some(Front { whole: before, turret, armor_gain: before / after.max(0.001), best_angle: best })
}

/// The middle standard shell of the tier: what this tank usually gets shot with.
pub fn usual_shell(db: &Db, t: &Tank) -> Option<ShotShell> {
    let mut v: Vec<&Shell> = db
        .tanks
        .iter()
        .filter(|p| !p.hidden && p.tier == t.tier)
        .filter_map(|p| {
            let l = p.top_loadout();
            p.turrets.get(l.turret)?.guns.get(l.gun)?.shells.first()
        })
        .filter(|s| solid(s))
        .collect();
    v.sort_by(|a, b| a.pen_near.total_cmp(&b.pen_near));
    v.get(v.len() / 2).map(|s| ShotShell::from(s, s.pen_near))
}

struct Ctx<'a> {
    t: &'a Tank,
    s: Stats<'a>,
    fitted: Stats<'a>,
    goal: Goal,
    front: Option<Front>,
    /// medians over the tier
    pen: f64,
    velocity: f64,
    camo: f64,
    /// median ammo rack HP over the same class
    ammo_hp: f64,
    /// 0 = best in class, 1 = worst
    pw_rank: f64,
    turn_rank: f64,
    /// buffs with a duration among the picked consumables
    timed: usize,
}

impl Ctx<'_> {
    fn exposed(&self) -> bool {
        self.front.map(|f| f.whole > 0.6).unwrap_or(self.t.class != Class::Heavy)
    }
    fn no_turret(&self) -> bool {
        self.s.gun.yaw < 359.0
    }

    /// How much this tank wants a piece of equipment, against 1.0, and why.
    fn device(&self, key: &str) -> (f64, String) {
        let (s, t) = (&self.s, self.t);
        let td = t.class == Class::TankDestroyer;
        let hit = |c: bool| if c { 1.1 } else { 0.9 };
        match key {
            "rammer" => (1.0, format!("Your {:.0} mm pen is fine for the tier, so faster reload is worth more.", s.pen_near)),
            "improvedVentilation" => {
                (1.0, format!("Your {:.0} mm pen is fine for the tier, so take the crew boost: reload, aim, view and turning all improve.", s.pen_near))
            }
            "calibratedShells" => {
                let limit = if self.goal == Goal::Damage { 0.92 } else { 0.98 };
                (hit(s.pen_near < self.pen * limit), format!("Your {:.0} mm pen is below the tier's middle ({:.0} mm). A bounce costs more than a slower reload.", s.pen_near, self.pen))
            }
            "enhancedAimDrives" => (1.0, format!("Takes {:.2} s aim time down, so shots go off sooner after you stop.", s.aim_time)),
            "increasedPowderCharge" => (
                hit(s.shell_speed < self.velocity * 0.8 || (td && self.exposed() && s.shell_speed < self.velocity)),
                format!("Shells are slow ({:.0} m/s, tier's middle is {:.0}). Less lead at range and less pen lost.", s.shell_speed, self.velocity),
            ),
            "aimingStabilizer" => (1.0, "You shoot on the move and right after peeking, where it cuts the most spread.".into()),
            "barrelPrecisionChannel" => (hit(td), "You mostly shoot standing still and fully aimed, where only base spread counts.".into()),
            "protectedModules" => (1.0, "Tougher tracks, and 40% less damage when rammed.".into()),
            "HEprotectedModules" => (hit(true), "This tank is a known HE target: big-gun HE hurts 10% less, and tracks are tougher.".into()),
            "improvedBattleCompartment" | "HEimprovedBattleCompartment" => {
                let weak = self.ammo_hp > 0.0 && t.ammo_hp < self.ammo_hp * 0.95;
                let fire = s.fire_chance >= 0.2;
                let why = if weak {
                    format!("Fragile ammo rack ({:.0} HP, class middle is {:.0}). This cuts explosions by 25%.", t.ammo_hp, self.ammo_hp)
                } else {
                    format!("Burns easily ({:.0}% fire chance). Fewer engine, crew and ammo rack hits.", s.fire_chance * 100.0)
                };
                (if key.starts_with("HE") { 1.0 } else { hit(weak || fire) }, why)
            }
            "multiLayerArmor" => match self.front {
                Some(f) => (
                    f.armor_gain,
                    format!("+4% armor stops {:.0}% of the frontal hits that used to go in. That beats 5% more HP.", (1.0 - 1.0 / f.armor_gain) * 100.0),
                ),
                None => (0.9, "Thicker plates.".into()),
            },
            "highQualityAssembly" => (
                1.05,
                match self.front {
                    Some(f) => format!("5% more HP. +4% armor would only stop {:.0}% of frontal pens here.", (1.0 - 1.0 / f.armor_gain).max(0.0) * 100.0),
                    None => "5% more HP always helps.".into(),
                },
            ),
            "reinforcedCaterpillars" => (hit(self.no_turret()), "The gun can't turn all the way round, so a lost track means you can't aim. This fixes tracks on its own.".into()),
            "toolbox" => (1.0, "Repairs everything 20% faster, tracks included.".into()),
            "coatedOptics" => (1.0, format!("See enemies sooner than {:.0} m.", s.view_range)),
            "camouflageNet" => (
                hit(self.exposed() && s.camo_still > self.camo && (td || self.goal == Goal::Survival)),
                format!("Good base camo ({:.0}% still) and thin armor: staying unseen is your armor.", s.camo_still * 100.0),
            ),
            "grousers" => (1.0, format!("Better grip: soft ground resistance is {:.2}.", s.terrain[2])),
            "improvedPitchLimitsSystem" => (hit(s.depression < 8.0), format!("Only {:.0}° gun depression. +3° opens up a lot of ridges.", s.depression)),
            "improvedControls" => (1.0 + self.turn_rank * 0.1, "Turning is the weaker side of its mobility. Harder to circle, quicker to angle.".into()),
            "recycledEngineSpeed" => (1.0 + self.pw_rank * 0.1 + 0.001, format!("Acceleration is the weaker side of its mobility ({:.1} hp/t).", s.power_to_weight)),
            "equipmentStorageSystem" => (1.05, "Mostly instant consumables here, so getting them back sooner is what counts.".into()),
            "perfectEquipment" => (hit(self.timed >= 2), "Several timed boosts fitted, and each lasts 33% longer.".into()),
            _ => (0.0, String::new()),
        }
    }
}

fn frac(v: f64, all: &[f64]) -> f64 {
    all.iter().filter(|x| **x > v + 1e-9).count() as f64 / all.len().max(1) as f64
}

pub fn plan(db: &Db, i: usize, l: Loadout, goal: Goal, front: Option<Front>) -> Option<Plan> {
    let t = &db.tanks[i];
    let l = Loadout { shell: 0, ..l };
    let none = Mods::default();
    let peers: Vec<(&Tank, Stats)> = db
        .tanks
        .iter()
        .enumerate()
        .filter(|(j, p)| *j != i && !p.hidden && p.tier == t.tier)
        .filter_map(|(_, p)| Some((p, p.stats(p.top_loadout(), &none)?)))
        .collect();
    let tier = |f: &dyn Fn(&Stats) -> f64| median(peers.iter().map(|(_, s)| f(s)).collect());
    let class: Vec<&(&Tank, Stats)> = peers.iter().filter(|(p, _)| p.class == t.class).collect();

    let mut why: HashMap<String, String> = HashMap::new();
    let mut setup = Setup::default();
    let ext = t.extended_tags(l);
    let cat = &db.catalog;
    let s = t.stats(l, &none)?;
    let mobile = matches!(t.class, Class::Light | Class::Medium);

    // ------------------------------------------------ consumables
    let have = cat.consumables_for(t, &ext);
    let slots = t.consumable_slots as usize;
    let mut take = |keys: &[(&str, &str)], setup: &mut Setup| {
        if setup.consumables.len() >= slots {
            return;
        }
        let found = keys.iter().find(|(k, _)| have.iter().any(|c| &c.key == k) && !setup.consumables.iter().any(|c| c == k));
        if let Some((k, reason)) = found {
            setup.consumables.push(k.to_string());
            why.insert(k.to_string(), reason.to_string());
        }
    };
    let recover = [("largeRecoverkit", "Fixes modules, crew and fire at once. The one to never leave out.")];
    let repair = [("largeRepairkit", "A second repair, so one lost track doesn't end the game.")];
    let burst = [
        ("newAutoloader", "Reloads the magazine 30% faster. Use it as the empty reload starts."),
        ("berserk", "17% faster loading for 20 s. Use it when you know you can keep shooting."),
        ("fireControlSystem", "30% better aim time and spread for 20 s."),
        ("improvedAfterburning", "Get to the first good spot sooner, or out of a bad one."),
        ("afterburning", "Get to the first good spot sooner, or out of a bad one."),
    ];
    match goal {
        Goal::AllRound => {
            take(&recover, &mut setup);
            take(&burst, &mut setup);
            take(&repair, &mut setup);
        }
        Goal::Damage => {
            take(&recover, &mut setup);
            take(&burst, &mut setup);
            take(&[("tungstenTip", "Higher damage rolls for 15 s."), burst[2], burst[3], repair[0], burst[4]], &mut setup);
        }
        Goal::Survival => {
            take(&recover, &mut setup);
            take(&repair, &mut setup);
            take(
                &[
                    ("shieldKit", "27% less damage for 10 s. Pop it right before you trade."),
                    ("armorMover", "10% less damage while it is up."),
                    burst[3],
                    burst[4],
                ],
                &mut setup,
            );
        }
    }
    let rest: Vec<(&str, &str)> = [repair[0]].into_iter().chain(burst).chain([("autoExtinguisher", "Puts fires out for you.")]).collect();
    while setup.consumables.len() < slots {
        let n = setup.consumables.len();
        take(&rest, &mut setup);
        if setup.consumables.len() == n {
            break;
        }
    }
    let timed = setup.consumables.iter().filter(|k| cat.consumables.iter().any(|c| &c.key == *k && c.duration.is_some())).count();

    // ------------------------------------------------ provisions
    let have = cat.provisions_for(t, &ext);
    let mut foods: Vec<&Item> = have.iter().copied().filter(|p| p.script == "Stimulator").collect();
    foods.sort_by(|a, b| b.vals["crewLevelIncrease"].total_cmp(&a.vals["crewLevelIncrease"]));
    let velocity = tier(&|s| s.shell_speed);
    let hp = [("largeHPStock", "6% more HP."), ("smallHPStock", "3% more HP.")];
    let kit = [("safety_set", "Safer ammo rack, crew and fuel, and 10% faster repairs.")];
    let fuel = [
        ("improved_fuel", "10% more engine power and turret speed."),
        ("regular_fuel", "3% more engine power and turret speed."),
    ];
    let powder = [("gunPowder", "Slow shells: 35% more velocity makes moving targets much easier.")];
    let slow = s.shell_speed < velocity * 0.9;
    let mut order: Vec<(String, String)> = vec![];
    let mut add = |list: &[(&str, &str)]| {
        if let Some((k, r)) = list.iter().find(|(k, _)| have.iter().any(|p| &p.key == k)) {
            order.push((k.to_string(), r.to_string()));
        }
    };
    let food = |n: usize| -> Vec<(&str, String)> {
        foods.get(n).map(|f| (f.key.as_str(), format!("+{:.0}% crew: reload, aim, view and handling all get better.", f.vals["crewLevelIncrease"]))).into_iter().collect()
    };
    let (f0, f1) = (food(0), food(1));
    let f0: Vec<(&str, &str)> = f0.iter().map(|(a, b)| (*a, b.as_str())).collect();
    let f1: Vec<(&str, &str)> = f1.iter().map(|(a, b)| (*a, b.as_str())).collect();
    add(&f0);
    match goal {
        Goal::AllRound if mobile => {
            add(&fuel);
            add(&f1);
        }
        Goal::AllRound => {
            add(&hp);
            add(&f1);
        }
        Goal::Damage => {
            add(&f1);
            if slow {
                add(&powder);
            }
        }
        Goal::Survival => {
            add(&hp);
            add(&kit);
        }
    }
    add(&fuel);
    add(&kit);
    add(&f1);
    for (k, r) in order {
        if setup.provisions.len() < t.provision_slots as usize && !setup.provisions.contains(&k) {
            why.insert(k.clone(), r);
            setup.provisions.push(k);
        }
    }

    // ------------------------------------------------ equipment
    let pws: Vec<f64> = class.iter().map(|(_, p)| p.power_to_weight).collect();
    let turns: Vec<f64> = class.iter().map(|(_, p)| p.hull_traverse).collect();
    let mut c = Ctx {
        t,
        goal,
        front,
        pen: tier(&|s| s.pen_near),
        velocity,
        camo: tier(&|s| s.camo_still),
        ammo_hp: median(class.iter().map(|(p, _)| p.ammo_hp).collect()),
        pw_rank: frac(s.power_to_weight, &pws),
        turn_rank: frac(s.hull_traverse, &turns),
        timed,
        fitted: t.stats(l, &none)?,
        s,
    };
    if let Some(preset) = cat.preset_for(t) {
        for (lvl, row) in preset.iter().enumerate().take(3) {
            for (k, pair) in row.iter().enumerate() {
                let (a, b) = (c.device(&pair[0]), c.device(&pair[1]));
                if !cat.devices.contains_key(&pair[0]) && !cat.devices.contains_key(&pair[1]) {
                    continue;
                }
                let second = b.0 > a.0;
                setup.equipment[lvl][k] = 1 + second as u8;
                why.insert(pair[second as usize].clone(), if second { b.1 } else { a.1 });
            }
        }
    }
    // consumables are left out: the tips should hold without a boost running
    c.fitted = t.stats(l, &cat.build(t, &Setup { consumables: vec![], ..setup.clone() }))?;

    // ------------------------------------------------ strengths and weaknesses
    const SHOWN: [(&str, &str); 14] = [
        ("dpm", "DPM"), ("damage", "alpha"), ("pen", "pen"), ("aim", "aim time"), ("disp", "accuracy"), ("depression", "gun depression"),
        ("speed", "top speed"), ("pw", "acceleration"), ("hull_trav", "hull turning"), ("turret_trav", "turret speed"),
        ("hp", "HP"), ("view", "view range"), ("camo_still", "camo"), ("velocity", "shell speed"),
    ];
    let peer_rows: Vec<Vec<rows::Row>> = class.iter().map(|(p, s)| rows::rows(p, s)).collect();
    let mut ranked: Vec<(f64, &str)> = rows::rows(t, &c.s)
        .iter()
        .filter(|r| r.better != Better::Neither)
        .filter_map(|r| {
            let name = SHOWN.iter().find(|x| x.0 == r.id)?.1;
            let vals: Vec<f64> = peer_rows.iter().filter_map(|p| p.iter().find(|x| x.id == r.id)).map(|x| x.value).collect();
            // middle of a tie, so a stat everyone shares is neither good nor bad
            let worse = |a: f64, b: f64| if r.better == Better::Higher { a < b - 1e-9 } else { a > b + 1e-9 };
            let above = vals.iter().filter(|v| worse(r.value, **v)).count() as f64;
            let below = vals.iter().filter(|v| worse(**v, r.value)).count() as f64;
            (!vals.is_empty()).then(|| ((above - below) / vals.len() as f64, name))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let good = ranked.iter().take(3).filter(|x| x.0 < -0.3).map(|x| x.1.to_string()).collect();
    let bad = ranked.iter().rev().take(3).filter(|x| x.0 > 0.3).map(|x| x.1.to_string()).collect();

    Some(Plan { role: role(&c), tips: tips(&c), setup, good, bad, why })
}

fn role(c: &Ctx) -> &'static str {
    let turret_holds = c.front.is_some_and(|f| f.turret < 0.4) && !c.no_turret();
    match (c.t.class, c.s.gun_type) {
        (Class::TankDestroyer, _) if c.exposed() => "Sniper",
        (Class::TankDestroyer, _) => "Assault gun",
        (_, GunType::Clip | GunType::Autoreloader) => "Burst damage",
        (Class::Light, _) => "Scout and flanker",
        (Class::Heavy, _) if !c.exposed() => "Frontline brawler",
        _ if turret_holds && c.s.depression >= 7.0 => "Ridge fighter",
        (Class::Heavy, _) => "Second-line heavy",
        _ => "Flanker",
    }
}

fn tips(c: &Ctx) -> Vec<String> {
    let mut out = vec![];
    let (s, f) = (&c.s, &c.fitted);
    let pct = |v: f64| format!("{:.0}%", v * 100.0);

    // ---- how to trade
    out.push(match (s.gun_type, s.gun.clip) {
        (GunType::Clip, Some(clip)) => {
            let burst = (clip.count - 1) as f64 * 60.0 / clip.rate.max(1.0);
            format!(
                "Dump all {} shells ({:.0} damage in {burst:.1} s), then stay hidden for the {:.0} s reload.",
                clip.count, f.damage * clip.count as f64, f.reload
            )
        }
        (GunType::Autoreloader, _) => format!(
            "Keep {} shells ready for a {:.0} damage burst. Single shots are fine while waiting.",
            f.reloads.len(), f.damage * f.reloads.len() as f64
        ),
        _ if f.reload >= 11.0 => format!("Peek, fire one {:.0} damage shot, back up. Hide for the {:.0} s reload.", f.damage, f.reload),
        _ => format!("One {:.0} damage shot every {:.1} s. Long fights suit you better than single peeks.", f.damage, f.reload),
    });

    // ---- where to put the armor
    if let Some(fr) = c.front {
        let (angle, at) = fr.best_angle;
        if fr.turret < 0.4 && !c.no_turret() && s.depression >= 6.0 {
            out.push(format!(
                "Go hull-down: only {} of shots at your turret front get in. You have {:.0}° of gun depression for ridges.",
                pct(fr.turret), f.depression
            ));
        } else if at > 0.7 {
            let how_many = if fr.whole > 0.97 { "nearly every frontal shot goes in".into() } else { format!("about {} of frontal shots go in", pct(fr.whole)) };
            out.push(format!("Don't count on armor: {how_many}. Use cover, bushes and speed."));
        }
        if at <= 0.7 && angle > 0 && fr.whole - at > 0.03 {
            out.push(format!("Turn the whole tank about {angle}° off straight-on: shots going in drop from {} to {}.", pct(fr.whole), pct(at)));
        } else if at <= 0.7 {
            out.push(format!("Face enemies straight on. Turning more shows weaker sides ({} of frontal shots go in).", pct(fr.whole)));
        }
    }
    if s.depression < 6.0 {
        out.push(format!("Only {:.0}° of gun depression: fight on flat ground or round corners, not over ridges.", s.depression));
    }

    // ---- which shell
    let main = s.shell.filter(|m| solid(m));
    if let (Some(main), Some(best)) = (main, s.gun.shells.iter().max_by(|a, b| a.pen_near.total_cmp(&b.pen_near))) {
        if best.pen_near > main.pen_near * 1.05 {
            let cost = 1.0 - best.damage / main.damage.max(1.0);
            let price = if cost > 0.02 { format!(", but costs {} damage", pct(cost)) } else { String::new() };
            out.push(format!(
                "Shoot {} by default. {} ({:.0} mm) is for armored fronts{price}.",
                main.kind_short(), best.kind_short(), best.pen_near
            ));
        }
    }
    if let (Some(main), Some(he)) = (main, s.gun.shells.iter().find(|x| x.kind == "HIGH_EXPLOSIVE" || x.kind == "ARMOR_PIERCING_HE")) {
        if he.damage > main.damage * 1.1 {
            out.push(format!("Swap to {} on thin sides and rears under {:.0} mm: {:.0} damage a hit.", he.kind_short(), he.pen_near * 0.9, he.damage));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every tank of a real install gets a full, legal setup for every goal.
    #[test]
    fn plans_fit_the_slots() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let path = std::path::PathBuf::from(p);
        let db = crate::data::load(&path).unwrap();
        for (i, t) in db.tanks.iter().enumerate() {
            let l = t.top_loadout();
            let raw = armor::load_raw(&path, t).ok();
            let fr = raw.zip(usual_shell(&db, t)).and_then(|(r, s)| front(&r, t, l, &s));
            for goal in Goal::ALL {
                let p = plan(&db, i, l, goal, fr).unwrap();
                let ext = t.extended_tags(l);
                assert!(p.setup.consumables.len() <= t.consumable_slots as usize);
                assert!(p.setup.provisions.len() <= t.provision_slots as usize);
                assert!(p.setup.equipment.iter().flatten().all(|x| *x > 0));
                for k in &p.setup.provisions {
                    assert!(db.catalog.provisions.iter().any(|x| &x.key == k && x.available_for(t, &ext)));
                }
                for k in &p.setup.consumables {
                    assert!(db.catalog.consumables.iter().any(|x| &x.key == k && x.available_for(t, &ext)));
                }
                if fr.is_some() || goal == Goal::AllRound {
                    println!("{} T{} {goal:?} [{}] {:?} {:?} {:?}\n  + {:?} - {:?} {fr:?}", t.name, t.tier, p.role, p.setup.equipment, p.setup.provisions, p.setup.consumables, p.good, p.bad);
                    p.tips.iter().for_each(|x| println!("  * {x}"));
                }
            }
        }
    }
}
