//! Tank mechanics, the special traits the game lists on a tank's page
//! (Phantom Crew, Concealment in Movement...). The files don't list them per tank,
//! so each one is recognised by the data that makes it work.

use roxmltree::Node;

use crate::data::{Strings, Tank, Turret, child, elems, num};

/// Name in the game's strings, icon, and a text for the ones the game leaves without.
const ALL: [(&str, &str, &str); 15] = [
    ("DoubleShot", "double-shot/icon_double-shot", ""),
    ("TripleShot", "triple-shot/icon_triple-shot", ""),
    ("ATGM", "atgm/icon_atgm", ""),
    ("ReserveAmmo", "reserve-ammo/icon_reserve_shell", ""),
    ("TrayShell", "tray-shell/icon_tray-shell", "Damage depends on the distance to the target: the closer, the more."),
    ("ImprovedDetection", "improved-detection/icon_tank-machanic_light", ""),
    ("ReducedSpotDuration", "reduced-spot-duration/icon_reduced-spot-duration", ""),
    ("LTCamo", "lt-camo/icon_lt-camo", ""),
    ("ShotDispersionStabilizator", "shot-dispersion-stabilizator/icon_shot-dispersion-stabilizator", ""),
    ("MovableArmor", "movable-armor/icon_movable-armor", "Parts of its armor change during battle, so the armor tab only shows one state of it."),
    ("InternalTrack", "internal-track/icon_tank-machanic_internal-track", ""),
    ("DraculaTrack", "dracula-track/icon_dracula_track", ""),
    ("DesertPower", "desert-power/icon_tank-machanic_desert-power", ""),
    ("WithoutCrew", "without-crew/icon_without-crew", ""),
    ("NotDamageModuls", "not-damage-moduls/icon_not-damage-moduls", ""),
];

#[derive(Clone, Debug)]
pub struct Mechanic {
    pub key: &'static str,
    pub name: String,
    pub description: String,
    pub icon: String,
    /// how many listed tanks have it
    pub tanks: usize,
}

/// Names, texts and icons, in the order they're shown.
pub fn texts(strings: &Strings, tanks: &[Tank]) -> Vec<Mechanic> {
    ALL.iter()
        .map(|(key, icon, own)| Mechanic {
            key,
            name: strings.get(&format!("TankMechanics/{key}"), key),
            description: plain(&strings.get(&format!("TankMechanics/{key}Description"), own)),
            icon: format!("Gfx/Lobby/icons/tank-mechanics/{icon}_m@2x"),
            tanks: tanks.iter().filter(|t| !t.hidden && t.mechanics.contains(key)).count(),
        })
        .collect()
}

/// Drops the game's markup.
fn plain(s: &str) -> String {
    let s = s.replace("%(highlight_start)", "").replace("%(highlight_end)", "").replace("<br/>", "\n").replace("%%", "%");
    let s = s.replace("\\n", "\n");
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.join("\n")
}

/// The mechanics of one tank, from its file.
pub fn find(key: &str, tier: u32, root: Node, turrets: &[Turret], camo: (f64, f64)) -> Vec<&'static str> {
    let guns = || turrets.iter().flat_map(|t| &t.guns);
    // extras sit on the tank or on one of its guns
    let extra = |name: &str| root.descendants().any(|n| n.has_tag_name(name) && n.parent().is_some_and(|p| p.has_tag_name("extras")));
    let has = |k: &str| match k {
        "DoubleShot" => guns().any(|g| g.burst == 2),
        "TripleShot" => guns().any(|g| g.burst == 3),
        "ATGM" => guns().flat_map(|g| &g.shells).any(|s| s.guided),
        // an autoreloader whose empty magazine takes at least twice as long as its other shells
        "ReserveAmmo" => guns().any(|g| g.reloads.len() > 1 && g.reloads[0] >= 2.0 * g.reloads[1]),
        "TrayShell" => guns().any(|g| g.assault.is_some()),
        "ImprovedDetection" => extra("improvedDetection"),
        "ReducedSpotDuration" => extra("alteredSpotDuration"),
        "LTCamo" => camo.0 > 0.0 && camo.0 == camo.1,
        "ShotDispersionStabilizator" => extra("shotDispersionStabilizator"),
        "MovableArmor" => extra("armorsStatesController"),
        "InternalTrack" => root.descendants().any(|n| n.has_tag_name("internalTrack")),
        "DesertPower" => extra("desertPower"),
        // tiers I to III protect every crew, that's for new players
        "WithoutCrew" => tier > 3 && crew_is_safe(root),
        // nothing in the files marks these two, they belong to the tank they're named after
        "DraculaTrack" => key == "AMX_dracula",
        "NotDamageModuls" => key == "Oth23_Werewolf",
        _ => false,
    };
    ALL.iter().map(|m| m.0).filter(|k| has(k)).collect()
}

/// Every crew member is set to never be hit.
fn crew_is_safe(root: Node) -> bool {
    let roles = ["commander", "gunner", "driver", "loader", "radioman"];
    let mut seats = root
        .descendants()
        .filter(|n| n.has_tag_name("armor"))
        .flat_map(elems)
        .filter(|n| roles.iter().any(|r| n.tag_name().name().starts_with(r)))
        .peekable();
    seats.peek().is_some() && seats.all(|n| child(n, "chanceToHitByProjectile").is_some() && num(n, "chanceToHitByProjectile") == Some(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup() {
        assert_eq!(plain("%(highlight_start)+50%%(highlight_end) to repair"), "+50% to repair");
        assert_eq!(plain("a<br/><br/>b"), "a\nb");
    }

    #[test]
    fn known_tanks() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        for m in &db.catalog.mechanics {
            let who: Vec<&str> = db.tanks.iter().filter(|t| t.mechanics.contains(&m.key)).map(|t| t.name.as_str()).collect();
            println!("{} ({}): {}\n    {}", m.name, m.key, who.join(", "), m.description.replace('\n', " | "));
        }
        let check = |key: &str, want: &[&str]| {
            if let Some(t) = db.tanks.iter().find(|t| t.key == key) {
                assert_eq!(t.mechanics, want, "{key}");
            }
        };
        check("A116_XM551", &["LTCamo"]);
        check("A116_XM551_Exp", &["ATGM", "LTCamo"]);
        check("Cz17_Vz_55", &["ShotDispersionStabilizator"]);
        check("Pl21_CS_63", &["ReducedSpotDuration"]);
        check("G126_HWK_12", &["ImprovedDetection", "ReducedSpotDuration", "LTCamo"]);
        check("Oth85_Ghoul", &["WithoutCrew"]);
        check("Object263", &[]);
        check("Pl29_NC_Wz_70T", &["TrayShell"]);
        if let Some(t) = db.tanks.iter().find(|t| t.key == "Pl29_NC_Wz_70T") {
            let g = &t.turrets[0].guns[0];
            let a = g.assault.as_ref().unwrap();
            assert_eq!(a.ranges, [(50.0, 1.4), (120.0, 1.2), (200.0, 1.0), (720.0, 0.8)]);
            println!("{}", a.text(&g.shells));
            assert!(a.text(&g.shells).contains("50 m or less: damage x 140% = 700"));
            assert!(!a.works_with(g.shells.last().unwrap()));
        }
        for t in &db.tanks {
            for g in t.turrets.iter().flat_map(|t| &t.guns).filter(|_| t.mechanics.contains(&"TrayShell")) {
                println!("{} {} {}", t.name, g.name, g.assault.is_some());
            }
        }
        check("S16_Kranvagn", &[]);
        check("M103", &[]);
        check("R217_Object_Kust", &["ReserveAmmo"]);
        // autoreloaders are read as such, with the time per shell
        for t in &db.tanks {
            for g in t.turrets.iter().flat_map(|t| &t.guns).filter(|g| g.reloads.len() > 1) {
                println!("autoreloader {} {:?}", t.name, g.reloads);
                assert_eq!(g.clip.unwrap().count as usize, g.reloads.len(), "{}", t.name);
            }
        }
        if let Some(t) = db.tanks.iter().find(|t| t.key == "S16_Kranvagn") {
            assert_eq!(t.turrets[0].guns[0].reloads, [14.0, 10.0, 7.0]);
        }
    }
}
