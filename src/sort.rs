//! Sorting the tank list by a stat, with the number shown next to each tank.

use crate::credits::Credits;
use crate::data::Tank;
use crate::mods::Mods;
use crate::rows::{self, Better, Row};

/// (row id, name, use the gun's best penetrating shell)
pub type Stat = (&'static str, &'static str, bool);

/// The menu, by section.
pub const MENU: [(&str, &[Stat]); 4] = [
    (
        "Firepower",
        &[
            ("dpm", "DPM", false),
            ("dpm", "DPM, premium shell", true),
            ("damage", "Damage", false),
            ("clip_damage", "Clip damage", false),
            ("pen", "Penetration", false),
            ("pen", "Penetration, premium shell", true),
            ("reload", "Reload", false),
            ("aim", "Aim time", false),
            ("disp", "Dispersion", false),
            ("disp_move", "Dispersion moving", false),
            ("depression", "Gun depression", false),
            ("elevation", "Gun elevation", false),
            ("velocity", "Shell velocity", false),
            ("caliber", "Caliber", false),
            ("module", "Module damage", false),
            ("ammo", "Shell capacity", false),
        ],
    ),
    (
        "Maneuverability",
        &[
            ("speed", "Top speed", false),
            ("reverse", "Reverse speed", false),
            ("pw", "Power to weight", false),
            ("power", "Engine power", false),
            ("hull_trav", "Hull traverse", false),
            ("turret_trav", "Turret traverse", false),
            ("weight", "Weight", false),
        ],
    ),
    (
        "Survivability",
        &[
            ("hp", "Health", false),
            ("view", "View range", false),
            ("camo_still", "Camo still", false),
            ("camo_move", "Camo moving", false),
            ("camo_shot", "Camo shooting", false),
            ("fire", "Fire chance", false),
        ],
    ),
    ("Economy", &[("credits", "Credit coefficient", false), ("enriched", "Credits enriched", false)]),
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
fn value(t: &Tank, (id, _, premium): Stat) -> Option<(f64, String, bool)> {
    if id == "credits" || id == "enriched" {
        let Credits::Known { base, enriched, .. } = Credits::of(t) else { return None };
        let v = if id == "credits" { base } else { enriched };
        return Some((v as f64, format!("{v}%"), false));
    }
    let mut l = t.top_loadout();
    let gun = t.turrets.get(l.turret)?.guns.get(l.gun)?;
    if premium {
        l.shell = (0..gun.shells.len()).max_by(|a, b| gun.shells[*a].pen_near.total_cmp(&gun.shells[*b].pen_near))?;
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
                assert!(n > 50 && v[..n].iter().all(known), "{}", by.1);
                let first = v[0];
                s.flip = true;
                s.apply(&mut v);
                assert!(v[..n].iter().all(known) && s.values[v[0]] != s.values[first], "{}", by.1);
            }
        }
    }
}
