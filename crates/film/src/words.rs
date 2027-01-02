//! Numbers, weapons and places as people say them.

const SMALL: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen",
    "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

/// "twenty-two", up to 199.
pub fn number(n: usize) -> String {
    match n {
        0..20 => SMALL[n].to_string(),
        20..100 if n.is_multiple_of(10) => TENS[n / 10].to_string(),
        20..100 => format!("{}-{}", TENS[n / 10], SMALL[n % 10]),
        100 => "a hundred".to_string(),
        101..200 => format!("a hundred and {}", number(n - 100)),
        _ => n.to_string(),
    }
}

/// "one second", "two seconds".
pub fn counted(n: usize, what: &str) -> String {
    format!("{} {what}{}", number(n), if n == 1 { "" } else { "s" })
}

/// A chance from 0 to 1 in percent, to the nearest five: "about thirty-five".
pub fn percent(chance: f64) -> String {
    match (chance * 20.0).round() as usize * 5 {
        _ if chance <= 0.0 => "zero".to_string(),
        0 => "under five".to_string(),
        100 => "over ninety-five".to_string(),
        n => format!("about {}", number(n)),
    }
}

/// "a flash", "two flashes", joined: "two flashes and a smoke". The demo's count
/// of fires doesn't tell a molotov from an incendiary.
pub fn grenades(flashes: u8, smokes: u8, hes: u8, fires: u8) -> String {
    let some = |n: u8, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("a {one}")),
        n => Some(format!("{} {many}", number(n.into()))),
    };
    let all = [some(flashes, "flash", "flashes"), some(smokes, "smoke", "smokes"), some(hes, "grenade", "grenades"), some(fires, "fire grenade", "fire grenades")];
    let all: Vec<String> = all.into_iter().flatten().collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.join(""),
    }
}

/// A weapon by its short name, as written in the captions and as said.
pub fn weapon(short: &str) -> Option<(&'static str, &'static str)> {
    Some(match cs2_analysis::weapons::short_name(short) {
        "ak47" => ("AK", "A K"),
        "m4a1" | "m4a1_silencer" => ("M4", "M four"),
        "galilar" => ("Galil", "Galil"),
        "famas" => ("FAMAS", "Famas"),
        "aug" => ("AUG", "Awg"),
        "sg556" => ("Krieg", "Krieg"),
        "awp" => ("AWP", "Awp"),
        "ssg08" => ("Scout", "Scout"),
        "g3sg1" | "scar20" => ("auto-sniper", "auto sniper"),
        "mp9" => ("MP9", "M P nine"),
        "mac10" => ("MAC-10", "Mack ten"),
        "mp7" => ("MP7", "M P seven"),
        "mp5sd" => ("MP5", "M P five"),
        "ump45" => ("UMP", "Ump"),
        "p90" => ("P90", "P ninety"),
        "bizon" => ("Bizon", "Bizon"),
        "negev" => ("Negev", "Negev"),
        "nova" => ("Nova", "Nova"),
        "xm1014" => ("auto-shotgun", "auto shotgun"),
        "mag7" => ("MAG-7", "Mag seven"),
        "sawedoff" => ("sawed-off", "sawed off"),
        "glock" => ("Glock", "Glock"),
        "hkp2000" => ("P2000", "P two thousand"),
        "usp_silencer" => ("USP", "U S P"),
        "p250" => ("P250", "P two fifty"),
        // "The Dualies gets one": they are the one gun that is two, so they go without a name.
        "elite" => return None,
        "fiveseven" => ("Five-SeveN", "five seven"),
        "tec9" => ("Tec-9", "Teck nine"),
        "cz75a" => ("CZ", "C Z"),
        "deagle" => ("Deagle", "Deagle"),
        "revolver" => ("Revolver", "Revolver"),
        "hegrenade" => ("grenade", "grenade"),
        "inferno" | "molotov" | "incgrenade" => ("fire", "fire"),
        knife if cs2_analysis::weapons::kind(knife) == cs2_analysis::weapons::Kind::Knife => ("knife", "knife"),
        _ => return None,
    })
}

/// Where someone is, from the map's own name: "in connector". `None` for
/// names players would not know by ear.
pub fn place(map: &str, name: &str) -> Option<String> {
    let said = match (map, name) {
        ("de_mirage", "Snipers Nest") => "in window",
        ("de_mirage", "TRamp") => "on A ramp",
        ("de_mirage", "Shop") => "in market",
        ("de_mirage", "House") => "in the house",
        ("de_mirage", "Catwalk") => "on catwalk",
        ("de_mirage", "Truck") => "by the truck",
        ("de_inferno", "Ruins" | "Deck" | "Bridge" | "Upstairs" | "Kitchen") => return None,
        ("de_dust2", "Long A") => "on long",
        ("de_dust2", "ARamp") => "on A ramp",
        ("de_dust2", "Catwalk") => "on catwalk",
        ("de_dust2", "Short Stairs") => "on short",
        ("de_dust2", "BDoors") => "at B doors",
        ("de_dust2", "Mid Doors") => "at mid doors",
        ("de_dust2", "Long Doors") => "at long doors",
        ("de_dust2", "Outside Long") => "outside long",
        ("de_dust2", "Pit") => "in the pit",
        ("de_nuke", "Ramp") => "on ramp",
        ("de_nuke", "Outside") => "outside",
        (_, "Bombsite A") => "on A site",
        (_, "Bombsite B") => "on B site",
        (_, "Middle") => "in mid",
        (_, "Top of Mid") => "at top mid",
        (_, "Second Mid") => "in second mid",
        (_, "Lower Mid") => "in lower mid",
        (_, "Connector") => "in connector",
        (_, "Jungle") => "in jungle",
        (_, "Stairs") => "on stairs",
        (_, "Palace Interior") => "in palace",
        (_, "Underpass") => "in underpass",
        (_, "Apartments") => "in apartments",
        (_, "Banana") => "in banana",
        (_, "Arch") => "in arch",
        (_, "Library") => "in library",
        (_, "Balcony") => "on balcony",
        (_, "Pit") => "in pit",
        (_, "Upper Tunnel") => "in upper tunnels",
        (_, "Lower Tunnel") => "in lower tunnels",
        (_, "Outside Tunnel") => "outside tunnels",
        (_, "Heaven") => "in heaven",
        (_, "Hell") => "in hell",
        (_, "Lobby") => "in lobby",
        (_, "Garage") => "in garage",
        (_, "Hut") => "in hut",
        (_, "Squeaky") => "at squeaky",
        (_, "Secret") => "in secret",
        (_, "Trophy") => "in trophy",
        (_, "Rafters") => "in rafters",
        (_, "Decon") => "in decon",
        (_, "Canal") => "in canal",
        (_, "Water") => "in water",
        (_, "Long") => "on long",
        (_, "Cave") => "in cave",
        (_, "Donut") => "in donut",
        (_, "Elbow") => "in elbow",
        _ => return None,
    };
    Some(said.to_string())
}

/// The first letter of every sentence as a capital.
pub fn sentences(text: &str) -> String {
    let mut start = true;
    let capital = |c: char| {
        let out = if start && c.is_alphabetic() { c.to_uppercase().next().unwrap_or(c) } else { c };
        start = matches!(c, '.' | '!' | '?') || (start && !c.is_alphanumeric());
        out
    };
    text.chars().map(capital).collect()
}

/// How many words a voice says.
pub fn count(spoken: &str) -> usize {
    spoken.split([' ', '-']).filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_said_as_words() {
        assert_eq!([0, 7, 13, 20, 35, 100, 115].map(number), ["zero", "seven", "thirteen", "twenty", "thirty-five", "a hundred", "a hundred and fifteen"]);
        assert_eq!(counted(1, "second"), "one second");
        assert_eq!([0.01, 0.12, 0.375, 0.99].map(percent), ["under five", "about ten", "about forty", "over ninety-five"]);
        assert_eq!(grenades(2, 1, 0, 0), "two flashes and a smoke");
        assert_eq!(grenades(1, 1, 1, 0), "a flash, a smoke and a grenade");
    }

    #[test]
    fn sentences_start_with_a_capital() {
        assert_eq!(sentences("three down. in connector. and? yes"), "Three down. In connector. And? Yes");
        assert_eq!(count("The A K, twenty-two metres. Done."), 7);
    }
}
