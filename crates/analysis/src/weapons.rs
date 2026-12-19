//! Weapon names, categories and movement speeds.

/// Strip the `weapon_` prefix that `weapon_fire` events carry, so shot,
/// damage and kill rows all use the same short name (`ak47`, `hegrenade`).
pub fn short_name(weapon: &str) -> &str {
    weapon.strip_prefix("weapon_").unwrap_or(weapon)
}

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
        "molotov" | "incgrenade" | "inferno" => Kind::Grenade(Grenade::Fire),
        "decoy" => Kind::Grenade(Grenade::Decoy),
        "taser" | "c4" | "world" | "" => Kind::Other,
        w if w.starts_with("knife") || w.contains("bayonet") => Kind::Knife,
        _ => Kind::Gun,
    }
}

/// Full-auto weapons, where recoil control over a spray matters.
pub fn is_automatic(weapon: &str) -> bool {
    matches!(
        short_name(weapon),
        "ak47" | "m4a1" | "m4a1_silencer" | "galilar" | "famas" | "aug" | "sg556" | "mp9"
            | "mac10" | "mp7" | "mp5sd" | "ump45" | "p90" | "bizon" | "m249" | "negev" | "cz75a"
    )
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

/// A shot is fully accurate only while moving at or below 34% of the
/// weapon's max speed. This is the target a good counter-strafe reaches.
pub fn accurate_speed(weapon: &str) -> f32 {
    max_speed(weapon) * 0.34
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
    }

    #[test]
    fn accurate_speed_is_a_third_of_max() {
        assert!((accurate_speed("weapon_ak47") - 73.1).abs() < 0.01);
    }
}
