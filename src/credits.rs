//! How much a tank earns.
//!
//! The game files don't hold a credit coefficient, but tech tree tanks have
//! `enrichmentBoost`: the coefficient after enrichment divided by the one before,
//! rounded to 4 decimals. Both are whole percents, so IS-7's 1.6625 can only be
//! 80% -> 133%. When several pairs fit, the number players measured picks one.

use crate::data::Tank;

#[derive(Clone, Debug, PartialEq)]
pub enum Credits {
    /// base and enriched coefficient in percent
    Known { base: u32, enriched: u32, measured: bool },
    /// several base values give the same boost
    OneOf { bases: Vec<u32>, boost: f64 },
    /// only the boost is certain
    Boost(f64),
    Unknown,
}

impl Credits {
    pub fn of(t: &Tank) -> Self {
        let boost = t.enrichment_boost;
        if boost <= 0.0 {
            return Credits::Unknown;
        }
        let known = |base, measured| Credits::Known { base, enriched: enriched(base, boost), measured };
        if let Some((_, base)) = MEASURED.iter().find(|m| m.0 == t.key && fits(m.1, boost)) {
            return known(*base, true);
        }
        // where measured coefficients sit. Lower tiers are too spread out to guess.
        let range = match t.tier {
            9.. => 75..=95,
            8 => 75..=110,
            _ => return Credits::Boost(boost),
        };
        let bases: Vec<u32> = range.filter(|b| fits(*b, boost)).collect();
        match bases[..] {
            [] => Credits::Boost(boost),
            [one] => known(one, false),
            _ => Credits::OneOf { bases, boost },
        }
    }

    pub fn text(&self) -> String {
        match self {
            Credits::Known { base, enriched, .. } => format!("{base}% › {enriched}% enriched"),
            Credits::OneOf { boost, .. } | Credits::Boost(boost) => format!("? › ×{boost:.2} enriched"),
            Credits::Unknown => "not in game files".into(),
        }
    }

    pub fn note(&self) -> String {
        match self {
            Credits::Known { measured: true, .. } => {
                "Worked out from the enrichment boost in the game files, and it matches the number players measured.".into()
            }
            Credits::Known { .. } => {
                "Worked out from the enrichment boost in the game files. It's the only whole percent that fits in this tier's usual range.".into()
            }
            Credits::OneOf { bases, .. } => {
                let list: Vec<String> = bases.iter().map(|b| format!("{b}%")).collect();
                format!("The enrichment boost in the game files fits more than one base value: {}.", list.join(", "))
            }
            Credits::Boost(_) => "The game files only say how much enrichment multiplies it, not the base value.".into(),
            Credits::Unknown => "This tank can't be enriched, so the game files say nothing about its credits.".into(),
        }
    }
}

fn enriched(base: u32, boost: f64) -> u32 {
    (base as f64 * boost).round() as u32
}

/// Whether `base` percent and some other whole percent give this boost.
fn fits(base: u32, boost: f64) -> bool {
    (enriched(base, boost) as f64 / base as f64 - boost).abs() <= 0.000051
}

/// Base coefficients from the player-made list at
/// steamcommunity.com/sharedfiles/filedetails/?id=3632935990 (Dec 2025).
/// Only entries that agree with the game files are here, and each one is checked
/// again when it's used, so a rebalance turns it off instead of showing old numbers.
const MEASURED: &[(&str, u32)] = &[
    ("A100_T49", 80),
    ("A116_XM551", 75),
    ("A94_T37", 102),
    ("A99_T92E1", 85),
    ("AMX50_Foch", 80),
    ("AMX_13_90", 80),
    ("AMX_50B", 80),
    ("AMX_50Fosh_155", 80),
    ("AMX_50_100", 96),
    ("AMX_50_120", 80),
    ("Bat_Chatillon25t", 75),
    ("CH38_WZ113G-FT", 80),
    ("Ch05_T34_2", 85),
    ("Ch12_111_1_2_3", 78),
    ("Ch18_WZ-120", 90),
    ("Ch37_WZ-111G_FT", 95),
    ("E-100", 78),
    ("E-50", 86),
    ("E-75", 86),
    ("E50_Ausf_M", 81),
    ("F75_Char_de_25t", 85),
    ("Ferdinand", 89),
    ("G103_RU_251", 80),
    ("G110_Mauschen", 89),
    ("G115_VK10001P", 100),
    ("G121_Grille_15_L63", 85),
    ("GB11_Caernarvon", 107),
    ("GB12_Conqueror", 77),
    ("GB13_FV215b", 80),
    ("GB23_Centurion", 107),
    ("GB24_Centurion_Mk3", 84),
    ("GB32_Tortoise", 80),
    ("GB48_FV215b_183", 77),
    ("GB70_FV4202_105", 84),
    ("GB72_AT15", 100),
    ("GB80_Charioteer", 95),
    ("GB83_4005", 80),
    ("GB_Vickers_Light_105", 84),
    ("IS", 109),
    ("IS-3", 94),
    ("IS-4", 83),
    ("IS-7", 80),
    ("IS8", 79),
    ("ISU-152", 96),
    ("Indien_Panzer", 85),
    ("It08_Progetto_M40_mod65", 80),
    ("It12_Prototipo_Standard_B", 88),
    ("J20_Ho_Ri_type3", 80),
    ("JagdPanther", 111),
    ("JagdPantherII", 90),
    ("JagdPz_E100", 84),
    ("JagdTiger", 87),
    ("KV4", 101),
    ("Leopard1", 83),
    ("M-3-Y", 90),
    ("M103", 78),
    ("M24_Chaffee", 125),
    ("MT25", 107),
    ("Maus", 89),
    ("Object263", 80),
    ("Object268", 81),
    ("Object_140", 84),
    ("Object_704", 82),
    ("Panther_II", 87),
    ("Pro_Ag_A", 87),
    ("PzVI", 104),
    ("PzVIB_Tiger_II", 102),
    ("R107_LTB", 92),
    ("S16_Kranvagn", 80),
    ("STA_1", 87),
    ("ST_B1", 81),
    ("ST_I", 84),
    ("SU-101", 95),
    ("SU100M1", 86),
    ("SU122_54", 85),
    ("T-43", 95),
    ("T-44", 81),
    ("T-54", 89),
    ("T110", 79),
    ("T57_58", 81),
    ("T62A", 85),
    ("Type_61", 82),
    ("VK4502P", 77),
    ("VK7201", 89),
    ("Waffentrager_IV", 88),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios() {
        assert!(fits(80, 1.6625) && !fits(81, 1.6625)); // IS-7
        assert!(fits(89, 1.4719) && !fits(90, 1.4719)); // Maus
        assert_eq!(enriched(83, 1.6265), 135); // IS-4
        // where only one value fits, it's the one players measured
        let mut alone = 0;
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        for t in &db.tanks {
            println!("{} {} {:?}", t.tier, t.name, Credits::of(t));
            let Some((_, base)) = MEASURED.iter().find(|m| m.0 == t.key) else { continue };
            assert!(fits(*base, t.enrichment_boost), "{}", t.name);
            if t.tier >= 8 {
                let range = if t.tier == 8 { 75..=110 } else { 75..=95 };
                let v: Vec<u32> = range.filter(|b| fits(*b, t.enrichment_boost)).collect();
                assert!(v.contains(base), "{}", t.name);
                alone += (v.len() == 1) as u32;
            }
        }
        println!("{alone} tanks pinned by the file alone");
    }
}
