//! The list of numbers shown on a tank page, shared by the details view,
//! peer ranking and the compare table.

use crate::data::{GunType, Stats, Tank};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Better {
    Higher,
    Lower,
    Neither,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Firepower,
    Maneuverability,
    Survivability,
}

#[derive(Clone)]
pub struct Row {
    pub section: Section,
    /// stable id used to line rows up between tanks
    pub id: &'static str,
    pub label: &'static str,
    pub value: f64,
    pub decimals: usize,
    pub unit: &'static str,
    pub better: Better,
    /// indent under the previous row (sub-stat)
    pub sub: bool,
}

impl Row {
    pub fn text(&self) -> String {
        let v = format!("{:.*}", self.decimals, self.value);
        if self.unit.is_empty() { v } else { format!("{v}{}", self.unit) }
    }
}

pub fn rows(t: &Tank, s: &Stats) -> Vec<Row> {
    use Better::*;
    use Section::*;
    let mut r: Vec<Row> = vec![];
    let mut push = |section, id, label, value: f64, decimals, unit, better, sub| {
        r.push(Row { section, id, label, value, decimals, unit, better, sub });
    };

    // ---------------- firepower
    push(Firepower, "dpm", "DPM", s.dpm, 0, "", Higher, false);
    push(Firepower, "damage", "Damage", s.damage, 0, "", Higher, false);
    push(Firepower, "module", "Module damage", s.shell.map(|x| x.module_damage).unwrap_or(0.0), 0, "", Higher, false);
    push(Firepower, "pen", "Penetration", s.pen_near, 0, " mm", Higher, false);
    for (id, label, d) in [("pen50", "at 50 m", 50), ("pen100", "at 100 m", 100), ("pen200", "at 200 m", 200), ("pen300", "at 300 m", 300)] {
        push(Firepower, id, label, crate::data::pen_at(s.pen_near, s.pen_far, d), 0, " mm", Higher, true);
    }
    match s.gun_type {
        GunType::Regular => push(Firepower, "reload", "Reload", s.reload, 2, " s", Lower, false),
        GunType::Clip => {
            push(Firepower, "reload", "Clip reload", s.reload, 2, " s", Lower, false);
            if let Some(c) = s.gun.clip {
                push(Firepower, "clip", "Shells per clip", c.count as f64, 0, "", Higher, true);
            }
            if let Some(i) = s.intra_clip {
                push(Firepower, "intra", "Between shells", i, 2, " s", Lower, true);
            }
        }
        GunType::Autoreloader => {
            push(Firepower, "reload", "Avg reload", s.reload, 2, " s", Lower, false);
            let ids = ["shell1", "shell2", "shell3", "shell4", "shell5", "shell6"];
            let labels = ["from empty", "shell 2", "shell 3", "shell 4", "shell 5", "shell 6"];
            for (k, r) in s.reloads.iter().enumerate().take(6) {
                push(Firepower, ids[k], labels[k], *r, 2, " s", Lower, true);
            }
            if let Some(i) = s.intra_clip {
                push(Firepower, "intra", "Between shells", i, 2, " s", Lower, true);
            }
            push(Firepower, "clip", "Shells per clip", s.reloads.len() as f64, 0, "", Higher, true);
        }
    }
    let sh = s.shell;
    push(Firepower, "caliber", "Caliber", sh.map(|x| x.caliber).unwrap_or(0.0), 0, " mm", Neither, false);
    push(Firepower, "norm", "Normalization", sh.map(|x| x.normalization).unwrap_or(0.0), 0, "°", Higher, false);
    push(Firepower, "ricochet", "Ricochet", sh.map(|x| x.ricochet).unwrap_or(0.0), 0, "°", Higher, false);
    push(Firepower, "velocity", "Shell velocity", s.shell_speed, 0, " m/s", Higher, false);
    push(Firepower, "range", "Shell range", sh.map(|x| x.max_distance).unwrap_or(0.0), 0, " m", Higher, false);
    push(Firepower, "ammo", "Shell capacity", s.gun.max_ammo as f64, 0, "", Higher, false);
    push(Firepower, "aim", "Aim time", s.aim_time, 2, " s", Lower, false);
    push(Firepower, "disp", "Dispersion at 100 m", s.dispersion, 3, "", Lower, false);
    push(Firepower, "disp_move", "+ moving", s.disp_move, 3, "", Lower, true);
    push(Firepower, "disp_hull", "+ hull traversing", s.disp_rotation, 3, "", Lower, true);
    push(Firepower, "disp_turret", "+ turret traversing", s.disp_turret, 3, "", Lower, true);
    push(Firepower, "disp_shot", "+ after shooting", s.disp_after_shot, 2, "", Lower, true);
    push(Firepower, "disp_dmg", "× gun damaged", s.disp_damaged, 1, "", Lower, true);
    push(Firepower, "depression", "Gun depression", s.depression, 1, "°", Higher, false);
    push(Firepower, "elevation", "Gun elevation", s.elevation, 1, "°", Higher, false);
    if let Some(rear) = s.rear {
        push(Firepower, "rear_dep", "Rear depression", rear.depression, 1, "°", Higher, true);
        push(Firepower, "rear_elev", "Rear elevation", rear.elevation, 1, "°", Higher, true);
        push(Firepower, "rear_arc", "Rear zone (each side)", rear.arc, 0, "°", Neither, true);
    }

    // ---------------- maneuverability
    push(Maneuverability, "speed", "Top speed", s.speed_forward, 1, " km/h", Higher, false);
    push(Maneuverability, "reverse", "Reverse speed", s.speed_backward, 1, " km/h", Higher, false);
    push(Maneuverability, "power", "Engine power", s.power, 0, " hp", Higher, false);
    push(Maneuverability, "weight", "Weight", s.weight_t, 2, " t", Neither, false);
    push(Maneuverability, "pw", "Power to weight", s.power_to_weight, 1, " hp/t", Higher, false);
    let names = ["hard", "medium", "soft"];
    let ids_pw = ["pw_hard", "pw_med", "pw_soft"];
    let ids_tr = ["terr_hard", "terr_med", "terr_soft"];
    let ids_ht = ["trav_hard", "trav_med", "trav_soft"];
    let lbl_pw = ["  on hard ground", "  on medium ground", "  on soft ground"];
    let lbl_tr = ["Terrain resistance hard", "  medium", "  soft"];
    let lbl_ht = ["Hull traverse hard", "  medium", "  soft"];
    let _ = names;
    for k in 0..3 {
        push(Maneuverability, ids_pw[k], lbl_pw[k], s.power_to_weight / s.terrain[k].max(0.01), 1, " hp/t", Higher, true);
    }
    for k in 0..3 {
        push(Maneuverability, ids_tr[k], lbl_tr[k], s.terrain[k], 2, "", Lower, k > 0);
    }
    push(Maneuverability, "turret_trav", "Turret traverse", s.turret_traverse, 1, "°/s", Higher, false);
    push(Maneuverability, "hull_trav", "Hull traverse", s.hull_traverse, 1, "°/s", Higher, false);
    for k in 0..3 {
        push(Maneuverability, ids_ht[k], lbl_ht[k], s.hull_traverse / s.terrain[k].max(0.01), 1, "°/s", Higher, true);
    }

    // ---------------- survivability
    push(Survivability, "hp", "Health", s.hp, 0, "", Higher, false);
    push(Survivability, "hull_hp", "Hull", t.hull_hp, 0, "", Higher, true);
    push(Survivability, "turret_hp", "Turret", s.turret.hp, 0, "", Higher, true);
    push(Survivability, "fire", "Fire chance", s.fire_chance * 100.0, 0, "%", Lower, false);
    if s.track_repair > 0.0 {
        push(Survivability, "repair", "Track repair", s.track_repair, 2, " s", Lower, false);
        if let Some(r) = s.track_repair_skilled {
            push(Survivability, "repair_skill", "Repairs skill maxed", r, 2, " s", Lower, true);
        }
    }
    push(Survivability, "view", "View range", s.view_range, 0, " m", Higher, false);
    push(Survivability, "camo_still", "Camo still", s.camo_still * 100.0, 2, "%", Higher, false);
    push(Survivability, "camo_move", "Camo moving", s.camo_moving * 100.0, 2, "%", Higher, false);
    push(Survivability, "camo_shot", "Shooting while still", s.camo_shot_still * 100.0, 2, "%", Higher, true);
    push(Survivability, "camo_shot_move", "Shooting while moving", s.camo_shot_moving * 100.0, 2, "%", Higher, true);
    push(Survivability, "crew", "Crew count", t.crew.len() as f64, 0, "", Neither, false);
    r
}

/// Rank (1 = best) of the row's value among `peers` (other tanks, not this one).
pub fn rank(row: &Row, peers: &[f64]) -> Option<(usize, usize)> {
    if row.better == Better::Neither {
        return None;
    }
    let better_count = peers
        .iter()
        .filter(|p| match row.better {
            Better::Higher => **p > row.value + 1e-9,
            Better::Lower => **p < row.value - 1e-9,
            Better::Neither => false,
        })
        .count();
    Some((better_count + 1, peers.len() + 1))
}
