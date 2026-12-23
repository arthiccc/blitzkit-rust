//! Sorting the tank list by a stat, with the number shown next to each tank.

use crate::credits::Credits;
use crate::data::Tank;
use crate::mods::Mods;
use crate::rows::{self, Better, Row};

/// Which of the gun's shells a stat is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shot {
    First,
    /// the one with the most penetration
    Best,
    /// HE or HESH
    He,
}
use Shot::*;

/// (row id, name, shell)
pub type Stat = (&'static str, &'static str, Shot);

/// The menu, by section.
pub const MENU: [(&str, &[Stat]); 4] = [
    (
        "Firepower",
        &[
            ("dpm", "DPM", First),
            ("dpm", "DPM, premium shell", Best),
            ("dpm", "DPM, HE", He),
            ("damage", "Damage", First),
            ("damage", "Damage, HE", He),
            ("clip_damage", "Clip damage", First),
            ("pen", "Penetration", First),
            ("pen", "Penetration, premium shell", Best),
            ("pen", "Penetration, HE", He),
            ("reload", "Reload", First),
            ("aim", "Aim time", First),
            ("disp", "Dispersion", First),
            ("disp_move", "Dispersion moving", First),
            ("depression", "Gun depression", First),
            ("elevation", "Gun elevation", First),
            ("velocity", "Shell velocity", First),
            ("caliber", "Caliber", First),
            ("module", "Module damage", First),
            ("ammo", "Shell capacity", First),
        ],
    ),
    (
        "Maneuverability",
        &[
            ("speed", "Top speed", First),
            ("reverse", "Reverse speed", First),
            ("pw", "Power to weight", First),
            ("power", "Engine power", First),
            ("hull_trav", "Hull traverse", First),
            ("turret_trav", "Turret traverse", First),
            ("weight", "Weight", First),
        ],
    ),
    (
        "Survivability",
        &[
            ("hp", "Health", First),
            ("view", "View range", First),
            ("camo_still", "Camo still", First),
            ("camo_move", "Camo moving", First),
            ("camo_shot", "Camo shooting", First),
            ("fire", "Fire chance", First),
            ("repair", "Track repair", First),
        ],
    ),
    ("Economy", &[("credits", "Credit coefficient", First), ("enriched", "Credits enriched", First)]),
];

/// What the list is sorted by, and every tank's number for it.
#[derive(Default)]
pub struct Sort {
    pub by: Option<Stat>,
    /// worst first
    pub flip: bool,
    ready: Option<(Stat, usize)>,
    values: Vec<Option<(f64, String)>>,
    lower_is_better: bool,
}

impl Sort {
    pub fn by(stat: Stat) -> Self {
        Sort { by: Some(stat), ..Default::default() }
    }

    /// Works the numbers out when the stat or the tank list changed.
    pub fn refresh(&mut self, tanks: &[Tank]) {
        let want = self.by.map(|by| (by, tanks.len()));
        if self.ready == want {
            return;
        }
        self.ready = want;
        self.values.clear();
        let Some(by) = self.by else { return };
        let found: Vec<_> = tanks.iter().map(|t| value(t, by)).collect();
        self.lower_is_better = found.iter().flatten().any(|v| v.2);
        self.values = found.into_iter().map(|v| v.map(|(n, text, _)| (n, text))).collect();
    }

    /// Best first. Tanks without the number go last either way, ties keep their order.
    pub fn apply(&self, list: &mut [usize]) {
        if self.values.is_empty() {
            return;
        }
        let up = self.lower_is_better != self.flip;
        let number = |i: usize| self.values.get(i).and_then(|v| v.as_ref()).map(|v| if up { v.0 } else { -v.0 }).unwrap_or(f64::INFINITY);
        list.sort_by(|a, b| number(*a).total_cmp(&number(*b)));
    }

    pub fn text(&self, tank: usize) -> Option<&str> {
        self.by?;
        Some(self.values.get(tank)?.as_ref().map_or("-", |v| v.1.as_str()))
    }
}

/// (number, as text, lower is better) with top modules and no equipment.
fn value(t: &Tank, (id, _, shot): Stat) -> Option<(f64, String, bool)> {
    if id == "credits" || id == "enriched" {
        let Credits::Known { base, enriched, .. } = Credits::of(t) else { return None };
        let v = if id == "credits" { base } else { enriched };
        return Some((v as f64, format!("{v}%"), false));
    }
    let mut l = t.top_loadout();
    let gun = t.turrets.get(l.turret)?.guns.get(l.gun)?;
    let he = |k: &usize| shot != He || matches!(gun.shells[*k].kind.as_str(), "HIGH_EXPLOSIVE" | "ARMOR_PIERCING_HE");
    if shot != First {
        l.shell = (0..gun.shells.len()).filter(he).max_by(|a, b| gun.shells[*a].pen_near.total_cmp(&gun.shells[*b].pen_near))?;
    }
    let s = t.stats(l, &Mods::default())?;
    if id == "clip_damage" {
        let shells = gun.clip.map(|c| c.count).unwrap_or(1).max(s.reloads.len() as u32);
        let v = s.damage * shells as f64;
        return Some((v, format!("{v:.0}"), false));
    }
    let row: Row = rows::rows(t, &s).into_iter().find(|r| r.id == id)?;
    Some((row.value, row.text(), row.better == Better::Lower))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_every_stat() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        for (_, stats) in MENU {
            for by in stats {
                let mut s = Sort::by(*by);
                s.refresh(&db.tanks);
                let mut v: Vec<usize> = (0..db.tanks.len()).collect();
                s.apply(&mut v);
                let show = |i: usize| format!("{} {}", db.tanks[i].name, s.text(i).unwrap());
                println!("{:<28} {} | {} | {}", by.1, show(v[0]), show(v[1]), show(v[2]));
                let known = |i: &usize| s.values[*i].is_some();
                let n = v.iter().filter(|i| known(i)).count();
                println!("    {n} of {} tanks have it", db.tanks.len());
                assert!(n > 50 && v[..n].iter().all(known), "{}", by.1);
                let first = v[0];
                s.flip = true;
                s.apply(&mut v);
                assert!(v[..n].iter().all(known) && s.values[v[0]] != s.values[first], "{}", by.1);
            }
        }
    }
}
