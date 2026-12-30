//! How words are said: weapons, callouts and numbers, spelled out the way
//! players say them. The voice reads ordinary words well by itself.

/// One written word, and what is said for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub written: String,
    pub said: String,
}

/// Written (lower case, without marks around it) and said.
#[rustfmt::skip]
const LEXICON: &[(&str, &str)] = &[
    // Weapons and gear. "Awp" said as a word is heard as "up" or "op".
    ("ak", "A K"), ("aks", "A Ks"), ("ak-47", "A K forty-seven"), ("ak47", "A K forty-seven"),
    ("awp", "A W P"), ("awps", "A W Ps"), ("awper", "awper"), ("awping", "awping"),
    ("m4", "M four"), ("m4s", "M fours"), ("m4a4", "M four A four"), ("m4a1", "M four A one"), ("m4a1-s", "M four A one S"),
    ("usp", "U S P"), ("usp-s", "U S P"), ("p250", "P two fifty"), ("p2000", "P two thousand"), ("p90", "P ninety"),
    ("mp5", "M P five"), ("mp5-sd", "M P five"), ("mp7", "M P seven"), ("mp9", "M P nine"),
    ("mac-10", "mac ten"), ("mac10", "mac ten"), ("ump", "ump"), ("ump-45", "ump forty-five"),
    ("tec-9", "tech nine"), ("cz", "C Z"), ("cz75", "C Z seventy-five"), ("r8", "R eight"), ("deag", "deeg"),
    ("ssg", "scout"), ("ssg-08", "scout"), ("scar-20", "scar twenty"), ("g3sg1", "auto sniper"),
    ("aug", "awg"), ("five-seven", "five seven"), ("sg", "S G"), ("sg-553", "S G five fifty-three"), ("galil", "Galeal"), ("famas", "fah-mahss"),
    ("xm1014", "X M ten fourteen"), ("mag-7", "mag seven"), ("m249", "M two forty-nine"),
    ("molly", "molly"), ("mollies", "mollies"), ("nade", "nade"), ("nades", "nades"), ("c4", "C four"),
    // Sides, stats and shorthand.
    ("ct", "C T"), ("cts", "C Ts"), ("hp", "H P"), ("adr", "A D R"), ("igl", "I G L"), ("kd", "K D"), ("k/d", "K D"),
    ("vs", "versus"), ("vs.", "versus"), ("mvp", "M V P"), ("ot", "overtime"), ("fps", "F P S"),
    ("cs2", "C S two"), ("cs", "C S"),
    // Maps and callouts.
    ("metre", "meter"), ("metres", "meters"),
    ("dust2", "dust two"), ("dust", "dust"), ("de_dust2", "dust two"), ("aps", "apps"), ("lurker", "lurker"),
];

/// Words that are only these when written in capitals: "HE" is a grenade,
/// "he" is a player.
const CAPITALS: &[(&str, &str)] = &[("HE", "H E"), ("T", "T"), ("Ts", "Ts"), ("T's", "T's")];

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

/// The words of `text`, each with what is said for it.
pub fn words(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for written in text.split_whitespace() {
        let said = said(written);
        match words.last_mut() {
            // A dash or an ellipsis standing alone belongs to the word before.
            Some(last) if !said.contains(char::is_alphanumeric) => {
                last.written = format!("{} {written}", last.written);
                if !last.said.ends_with(['.', ',', '!', '?']) {
                    last.said.push(',');
                }
            }
            _ if !said.contains(char::is_alphanumeric) => {}
            _ => words.push(Word { written: written.to_string(), said }),
        }
    }
    words
}

/// What is said for one written word, with its closing marks.
fn said(written: &str) -> String {
    let plain: String = written
        .chars()
        .map(|c| match c {
            '’' | '‘' => '\'',
            '–' | '—' => '-',
            '…' => '.',
            c => c,
        })
        .filter(|c| !matches!(c, '"' | '“' | '”' | '(' | ')' | '*' | '_'))
        .collect();
    let core = plain.trim_end_matches(['.', ',', '!', '?', ';', ':', '-']);
    let marks = match &plain[core.len()..] {
        ";" | ":" | "-" => ",",
        marks => marks,
    };
    // "AK's" is "AK" and an ending.
    let (word, ending) = match core.strip_suffix("'s") {
        Some(word) if looked_up(word).is_some() => (word, "'s"),
        _ => (core, ""),
    };
    let said = looked_up(word)
        .or_else(|| number(word))
        .or_else(|| letters(word))
        .unwrap_or_else(|| word.to_string());
    format!("{said}{ending}{marks}")
}

fn looked_up(word: &str) -> Option<String> {
    let lower = word.to_lowercase();
    let exact = CAPITALS.iter().find(|(w, _)| *w == word);
    exact.or_else(|| LEXICON.iter().find(|(w, _)| *w == lower)).map(|(_, said)| said.to_string())
}

/// An abbreviation nobody taught us, spelled out: "IGLX".
fn letters(word: &str) -> Option<String> {
    let abbreviation = (2..=5).contains(&word.len())
        && word.chars().all(|c| c.is_ascii_uppercase())
        && !word.contains(['A', 'E', 'I', 'O', 'U']);
    abbreviation.then(|| word.chars().map(String::from).collect::<Vec<_>>().join(" "))
}

/// Numbers as a coach says them: "1v3", "13-9", "$2,900", "43%", "1.5s",
/// "0:09", "2nd", "300".
fn number(word: &str) -> Option<String> {
    if !word.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if let Some(dollars) = word.strip_prefix('$') {
        let said = whole(dollars)?;
        return Some(format!("{said} dollar{}", if said == "one" { "" } else { "s" }));
    }
    for (unit, said) in [("%", "percent"), ("hp", "H P"), ("HP", "H P"), ("ms", "milliseconds"), ("s", "seconds")] {
        if let Some(count) = word.strip_suffix(unit) {
            return Some(format!("{} {said}", decimal(count)?));
        }
    }
    if let Some((a, b)) = word.split_once(['v', 'V', 'x']) {
        return Some(format!("{} versus {}", whole(a)?, whole(b)?));
    }
    if let Some((a, b)) = word.split_once(['-', '/']) {
        return Some(format!("{} {}", whole(a)?, whole(b)?));
    }
    if let Some((minutes, seconds)) = word.split_once(':') {
        return clock(minutes, seconds);
    }
    ordinal(word).or_else(|| decimal(word))
}

/// "1:45" and "0:09".
fn clock(minutes: &str, seconds: &str) -> Option<String> {
    let (m, s): (u32, u32) = (minutes.parse().ok()?, seconds.parse().ok()?);
    Some(match (m, s) {
        (0, s) => format!("{} seconds", count(s)),
        (m, 0) => format!("{} minute{}", count(m), if m == 1 { "" } else { "s" }),
        (m, s @ 1..=9) => format!("{} oh {}", count(m), count(s)),
        (m, s) => format!("{} {}", count(m), count(s)),
    })
}

fn ordinal(word: &str) -> Option<String> {
    let digits = ["st", "nd", "rd", "th"].iter().find_map(|end| word.strip_suffix(end))?;
    let said = whole(digits)?;
    let cut = said.rfind([' ', '-']).map_or(0, |i| i + 1);
    let (before, last) = said.split_at(cut);
    let last = match last {
        "one" => "first".to_string(),
        "two" => "second".to_string(),
        "three" => "third".to_string(),
        "five" => "fifth".to_string(),
        "eight" => "eighth".to_string(),
        "nine" => "ninth".to_string(),
        "twelve" => "twelfth".to_string(),
        last => last.strip_suffix('y').map_or_else(|| format!("{last}th"), |stem| format!("{stem}ieth")),
    };
    Some(format!("{before}{last}"))
}

fn decimal(word: &str) -> Option<String> {
    let Some((before, after)) = word.split_once('.') else { return whole(word) };
    let digits: Option<Vec<&str>> = after.chars().map(|c| Some(ONES[c.to_digit(10)? as usize])).collect();
    Some(format!("{} point {}", whole(before)?, digits?.join(" ")))
}

fn whole(word: &str) -> Option<String> {
    word.replace(',', "").parse().ok().map(count)
}

/// A number in words. Round hundreds up to 9,900 the way prices are said:
/// "twenty-nine hundred".
fn count(n: u32) -> String {
    let and_rest = |head: String, rest: u32| if rest == 0 { head } else { format!("{head} {}", count(rest)) };
    match n {
        0..=19 => ONES[n as usize].to_string(),
        20..=99 if n % 10 == 0 => TENS[(n / 10) as usize].to_string(),
        20..=99 => format!("{}-{}", TENS[(n / 10) as usize], ONES[(n % 10) as usize]),
        100..=999 => and_rest(format!("{} hundred", ONES[(n / 100) as usize]), n % 100),
        1000..=9999 if n % 100 == 0 && n % 1000 != 0 => format!("{} hundred", count(n / 100)),
        1000..=999_999 => and_rest(format!("{} thousand", count(n / 1000)), n % 1000),
        _ => and_rest(format!("{} million", count(n / 1_000_000)), n % 1_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spoken(text: &str) -> String {
        words(text).into_iter().map(|w| w.said).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn weapons_and_sides_are_said_the_way_players_do() {
        assert_eq!(spoken("Your AK, his M4A1-S."), "Your A K, his M four A one S.");
        assert_eq!(spoken("The CT's AWP"), "The C T's A W P");
        assert_eq!(spoken("He has an HE."), "He has an H E.", "only capitals are the grenade");
        assert_eq!(spoken("Dust2 on LAN"), "dust two on LAN");
    }

    #[test]
    fn numbers_are_spelled_out() {
        for (written, said) in [
            ("1v3", "one versus three"),
            ("13–9", "thirteen nine"),
            ("$2,900.", "twenty-nine hundred dollars."),
            ("$16,000", "sixteen thousand dollars"),
            ("43%", "forty-three percent"),
            ("1.5s", "one point five seconds"),
            ("0:09", "nine seconds"),
            ("1:45", "one forty-five"),
            ("1:05", "one oh five"),
            ("22nd", "twenty-second"),
            ("20th", "twentieth"),
            ("2,415", "two thousand four hundred fifteen"),
            ("100", "one hundred"),
        ] {
            assert_eq!(spoken(written), said, "{written}");
        }
    }

    #[test]
    fn each_written_word_stays_one_word() {
        let words = words("Bomb’s down — 1v3, “save” it …");
        let written: Vec<&str> = words.iter().map(|w| w.written.as_str()).collect();
        assert_eq!(written, ["Bomb’s", "down —", "1v3,", "“save”", "it …"]);
        assert_eq!(words[1].said, "down,");
        assert_eq!(words[0].said, "Bomb's");
    }

    #[test]
    fn nothing_to_say_is_no_words() {
        assert!(words(" … — ").is_empty());
    }
}
