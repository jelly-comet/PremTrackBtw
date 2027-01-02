//! Weapon names, categories and movement speeds.

/// Strip the `weapon_` prefix that `weapon_fire` events carry, and the
/// `_off` of a silencer taken off, so shot, damage and kill rows all use the
/// same short name (`ak47`, `hegrenade`, `m4a1_silencer`). Some platforms add
/// the name of a skin (`AK47_TXZ16`), which goes too.
pub fn short_name(weapon: &str) -> &str {
    let w = weapon.strip_prefix("weapon_").unwrap_or(weapon);
    let w = w.strip_suffix("_off").unwrap_or(w);
    let known = |name: &str| GUNS.iter().find(|g| g.0.eq_ignore_ascii_case(name)).map(|g| g.0);
    let cut = |end: usize| known(&w[..end]);
    known(w).or_else(|| w.rmatch_indices('_').find_map(|(end, _)| cut(end))).unwrap_or(w)
}

/// Every gun by its short name, and the name the game shows for it.
const GUNS: [(&str, &str); 34] = [
    ("ak47", "AK-47"),
    ("m4a1", "M4A4"),
    ("m4a1_silencer", "M4A1-S"),
    ("galilar", "Galil AR"),
    ("famas", "FAMAS"),
    ("aug", "AUG"),
    ("sg556", "SG 553"),
    ("awp", "AWP"),
    ("ssg08", "SSG 08"),
    ("g3sg1", "G3SG1"),
    ("scar20", "SCAR-20"),
    ("mp9", "MP9"),
    ("mac10", "MAC-10"),
    ("mp7", "MP7"),
    ("mp5sd", "MP5-SD"),
    ("ump45", "UMP-45"),
    ("p90", "P90"),
    ("bizon", "PP-Bizon"),
    ("m249", "M249"),
    ("negev", "Negev"),
    ("nova", "Nova"),
    ("xm1014", "XM1014"),
    ("mag7", "MAG-7"),
    ("sawedoff", "Sawed-Off"),
    ("glock", "Glock-18"),
    ("hkp2000", "P2000"),
    ("usp_silencer", "USP-S"),
    ("p250", "P250"),
    ("elite", "Dual Berettas"),
    ("fiveseven", "Five-SeveN"),
    ("tec9", "Tec-9"),
    ("cz75a", "CZ75-Auto"),
    ("deagle", "Desert Eagle"),
    ("revolver", "R8 Revolver"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Gun,
    Grenade(Grenade),
    Knife,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grenade {
    Flash,
    Smoke,
    He,
    Fire,
    Decoy,
}

pub fn kind(weapon: &str) -> Kind {
    match short_name(weapon) {
        "flashbang" => Kind::Grenade(Grenade::Flash),
        "smokegrenade" => Kind::Grenade(Grenade::Smoke),
        "hegrenade" => Kind::Grenade(Grenade::He),
        "molotov" | "incgrenade" | "incendiary" | "inferno" => Kind::Grenade(Grenade::Fire),
        "decoy" => Kind::Grenade(Grenade::Decoy),
        "taser" | "c4" | "world" | "" => Kind::Other,
        w if w.starts_with("knife") || w.contains("bayonet") => Kind::Knife,
        _ => Kind::Gun,
    }
}

/// The name the game shows for a gun's short name (`m4a1_silencer` → `M4A1-S`).
pub fn display_name(weapon: &str) -> String {
    let name = short_name(weapon);
    GUNS.iter().find(|g| g.0 == name).map_or_else(|| name.to_uppercase(), |g| g.1.to_string())
}

/// Full-auto weapons, where recoil control over a spray matters, by short name.
pub const AUTOMATIC: [&str; 17] = [
    "ak47", "m4a1", "m4a1_silencer", "galilar", "famas", "aug", "sg556", "mp9", "mac10", "mp7", "mp5sd", "ump45", "p90",
    "bizon", "m249", "negev", "cz75a",
];

pub fn is_automatic(weapon: &str) -> bool {
    AUTOMATIC.contains(&short_name(weapon))
}

/// The assault rifles, without the snipers.
pub fn is_rifle(weapon: &str) -> bool {
    cs2_engine::Primary::from_name(short_name(weapon)) == cs2_engine::Primary::Rifle
}

/// Bullets in a full magazine of an automatic gun, the longest spray it has;
/// 30 for one this doesn't know.
pub fn magazine(weapon: &str) -> usize {
    match short_name(weapon) {
        "cz75a" => 12,
        "m4a1_silencer" => 20,
        "famas" | "ump45" => 25,
        "galilar" => 35,
        "p90" => 50,
        "bizon" => 64,
        "m249" => 100,
        "negev" => 150,
        _ => 30,
    }
}

/// Maximum running speed with the weapon held, in units per second.
/// Unknown weapons fall back to 230.
pub fn max_speed(weapon: &str) -> f32 {
    match short_name(weapon) {
        "negev" => 150.0,
        "m249" => 195.0,
        "awp" => 200.0,
        "sg556" | "sawedoff" => 210.0,
        "ak47" | "galilar" | "g3sg1" | "scar20" | "xm1014" => 215.0,
        "famas" | "aug" | "mp7" | "nova" | "revolver" => 220.0,
        "m4a1" | "m4a1_silencer" | "mag7" => 225.0,
        "deagle" | "ump45" | "p90" | "ssg08" => 230.0,
        "mp5sd" => 235.0,
        "mp9" | "mac10" | "bizon" | "glock" | "hkp2000" | "usp_silencer" | "p250" | "elite"
        | "fiveseven" | "tec9" | "cz75a" => 240.0,
        _ => 230.0,
    }
}

/// A shot is fully accurate only while moving at or below this share of the
/// weapon's max speed. This is the target a good counter-strafe reaches.
pub const ACCURATE_SHARE: f64 = 0.34;

/// The fastest a player can move, in units per second, for a shot to be accurate.
pub fn accurate_speed(weapon: &str) -> f32 {
    max_speed(weapon) * ACCURATE_SHARE as f32
}

/// Price of one grenade of this type. Fire grenades cost 400 (molotov) or
/// 500 (incendiary), depending on side.
pub fn grenade_price(g: Grenade, side: Option<&str>) -> i32 {
    match g {
        Grenade::Flash => 200,
        Grenade::Smoke | Grenade::He => 300,
        Grenade::Fire if side == Some("counter-terrorist") => 500,
        Grenade::Fire => 400,
        Grenade::Decoy => 50,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_event_and_shot_names_alike() {
        assert_eq!(kind("weapon_ak47"), Kind::Gun);
        assert_eq!(kind("ak47"), Kind::Gun);
        assert_eq!(kind("weapon_knife_kukri"), Kind::Knife);
        assert_eq!(kind("weapon_bayonet"), Kind::Knife);
        assert_eq!(kind("inferno"), Kind::Grenade(Grenade::Fire));
        assert_eq!(kind("weapon_incgrenade"), Kind::Grenade(Grenade::Fire));
        assert_eq!(kind("weapon_taser"), Kind::Other);
        assert_eq!(short_name("weapon_m4a1_silencer_off"), "m4a1_silencer");
        // A platform's own skins.
        assert_eq!(["AK47_TXZ16", "m4a1_silencer_x_1", "knife_t"].map(short_name), ["ak47", "m4a1_silencer", "knife_t"]);
        assert_eq!(display_name("AK47_TXZ16"), "AK-47");
        assert!(is_automatic("weapon_m4a1_silencer_off"), "with its silencer off, still a rifle");
    }

    #[test]
    fn magazines_follow_the_gun() {
        assert_eq!(magazine("weapon_ak47"), 30);
        assert_eq!(magazine("m4a1_silencer"), 20);
        assert_eq!(magazine("weapon_galilar"), 35);
    }

    #[test]
    fn accurate_speed_is_a_third_of_max() {
        assert!((accurate_speed("weapon_ak47") - 73.1).abs() < 0.01);
    }
}
