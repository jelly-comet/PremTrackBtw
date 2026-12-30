//! What is said, a few words at a time, as it is written in the script: the
//! voice is timed by what it says ("A K", "twenty-three"), the captions show
//! what was written ("AK", "23").

use crate::plan::{Line, Shape};
use crate::voice::pronounce;

/// `(start, end, word)`, as in [`Line::words`].
type Timed = (f32, f32, String);

/// Some words shown at once, from `start` to `end`.
#[derive(Debug)]
pub struct Caption {
    pub start: f32,
    pub end: f32,
    /// In one or two rows.
    pub rows: Vec<Vec<CaptionWord>>,
}

#[derive(Debug)]
pub struct CaptionWord {
    pub start: f32,
    pub text: String,
    pub key: bool,
}

impl Caption {
    pub fn text(&self) -> String {
        self.rows.iter().flatten().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Words worth the marker. Numbers always are.
const KEY_WORDS: &[&str] = &[
    "ace", "alone", "bomb", "clutch", "dead", "deadly", "defuse", "defused", "exposed", "flash", "gone", "headshot", "lost", "mistake",
    "never", "nobody", "opening", "planted", "smoke", "stop", "trade", "traded", "wait", "win", "won",
];

const NUMBERS: &[&str] = &[
    "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen",
    "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred",
];

/// Words that lean on the next one: no caption ends with them.
const LEANING: &[&str] = &[
    "a", "about", "an", "and", "are", "at", "by", "for", "from", "i", "in", "inside", "into", "is", "my", "of", "on", "the", "their", "to", "under",
    "up", "with", "you", "you're", "your",
];

/// The letters and digits alone, small.
pub fn bare(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn is_key(word: &str) -> bool {
    let bare = bare(word);
    let number = |part: &str| NUMBERS.contains(&part);
    bare.chars().any(|c| c.is_ascii_digit()) || word.to_lowercase().split(|c: char| !c.is_alphabetic()).any(number) || KEY_WORDS.contains(&bare.as_str())
}

/// The line's written words, each timed by the words heard for it.
pub fn written(line: &Line) -> Vec<Timed> {
    let heard: Vec<&Timed> = line.words.iter().filter(|w| !w.2.trim().is_empty()).collect();
    let mut shown: Vec<String> = Vec::new();
    for word in line.text.split_whitespace() {
        match shown.last_mut() {
            // A dash standing alone belongs to the word before.
            Some(last) if bare(word).is_empty() => *last = format!("{last} {word}"),
            _ => shown.push(word.to_string()),
        }
    }
    if shown.is_empty() || heard.is_empty() {
        return heard.into_iter().cloned().collect();
    }
    let mut out: Vec<Timed> = Vec::with_capacity(shown.len());
    let (mut i, mut j) = (0, 0);
    for (words, sounds) in matched(&shown, &heard) {
        let before = out.last().map_or(heard[0].0, |w| w.1);
        let (start, end) = match &heard[j..j + sounds] {
            [] => (before, before),
            part => (part[0].0, part[sounds - 1].1),
        };
        let part = &shown[i..i + words];
        let letters: usize = part.iter().map(|w| w.len()).sum();
        let mut at = 0;
        for word in part {
            let when = |letters_: usize| start + (end - start) * letters_ as f32 / letters.max(1) as f32;
            out.push((when(at), when(at + word.len()), word.clone()));
            at += word.len();
        }
        (i, j) = (i + words, j + sounds);
    }
    out
}

/// Which written words belong to which heard ones: pairs of counts, in order,
/// that use up both. The dearest is a word without a partner; one that is
/// written as it is said costs nothing, so those hold the others in place.
fn matched(shown: &[String], heard: &[&Timed]) -> Vec<(usize, usize)> {
    const PAIRS: [(usize, usize); 10] = [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (2, 1), (3, 1), (4, 1), (1, 0), (0, 1)];
    let heard: Vec<String> = heard.iter().map(|w| w.2.clone()).collect();
    let mut best = vec![vec![(f32::MAX, (0, 0)); heard.len() + 1]; shown.len() + 1];
    best[0][0].0 = 0.0;
    for i in 0..=shown.len() {
        for j in 0..=heard.len() {
            for (a, b) in PAIRS {
                if a > i || b > j || best[i - a][j - b].0 == f32::MAX {
                    continue;
                }
                let cost = best[i - a][j - b].0 + apart(&shown[i - a..i], &heard[j - b..j]);
                if cost < best[i][j].0 {
                    best[i][j] = (cost, (a, b));
                }
            }
        }
    }
    let (mut i, mut j) = (shown.len(), heard.len());
    let mut pairs = Vec::new();
    while (i, j) != (0, 0) {
        let (a, b) = best[i][j].1;
        pairs.push((a, b));
        (i, j) = (i - a, j - b);
    }
    pairs.reverse();
    pairs
}

/// How unlike written and heard words are: 0 when they are the same said aloud.
fn apart(shown: &[String], heard: &[String]) -> f32 {
    if shown.is_empty() || heard.is_empty() {
        return 1.0;
    }
    let ways = |words: &[String]| {
        let said = pronounce::words(&words.join(" ")).into_iter().map(|w| w.said).collect::<String>();
        [bare(&words.concat()), bare(&said)]
    };
    let (shown_ways, heard_ways) = (ways(shown), ways(heard));
    if shown_ways.iter().any(|w| heard_ways.contains(w)) {
        return 0.0;
    }
    let closest = shown_ways.iter().flat_map(|a| heard_ways.iter().map(move |b| unlike(a, b))).fold(1.0, f32::min);
    0.3 + 1.5 * closest + 0.1 * (shown.len() + heard.len() - 2) as f32
}

/// The share of letters to change to get from one word to the other.
fn unlike(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

/// How much is shown at once.
struct Fit {
    words: usize,
    letters: usize,
    /// Marks that always end a caption.
    ends: &'static [char],
}

impl Fit {
    fn of(shape: Shape) -> Fit {
        match shape {
            Shape::Wide => Fit { words: 9, letters: 46, ends: &['.', '!', '?'] },
            Shape::Tall => Fit { words: 4, letters: 21, ends: &['.', ',', '!', '?', ':', ';'] },
        }
    }

    /// `words` in groups that read well: near the same length, no word alone,
    /// and cut where one would breathe.
    fn groups<'w>(&self, words: &'w [Timed]) -> Vec<&'w [Timed]> {
        let letters = |words: &[Timed]| words.iter().map(|w| w.2.chars().count() + 1).sum::<usize>();
        let mut groups = Vec::new();
        for phrase in words.split_inclusive(|w| w.2.ends_with(self.ends)) {
            let most = self.letters + 1;
            let aim = match letters(phrase) {
                all if self.words > 4 => all / all.div_ceil(most),
                _ => self.letters * 2 / 3,
            };
            let cost = |group: &[Timed], rest: bool| {
                let long = letters(group);
                let last = &group[group.len() - 1].2;
                let cut = match () {
                    _ if !rest || self.words <= 4 => 0,
                    _ if last.ends_with([',', ':', ';']) => 0,
                    _ if LEANING.contains(&last.to_lowercase().as_str()) => 500,
                    _ => 250,
                };
                long.saturating_sub(most) * 100 + long.abs_diff(aim).pow(2) + if group.len() == 1 { 150 } else { 0 } + cut
            };
            // The best way to split the first `n` words: its cost, and where
            // its last group starts.
            let mut best: Vec<(usize, usize)> = vec![(0, 0)];
            for n in 1..=phrase.len() {
                let last = (n.saturating_sub(self.words)..n).map(|from| (best[from].0 + cost(&phrase[from..n], n < phrase.len()), from));
                best.push(last.min().expect("a word is there"));
            }
            let (mut end, first) = (phrase.len(), groups.len());
            while end > 0 {
                groups.insert(first, &phrase[best[end].1..end]);
                end = best[end].1;
            }
        }
        groups
    }
}

pub fn captions(lines: &[Line], shape: Shape) -> Vec<Caption> {
    /// Letters in a tall picture's row.
    const ROW: usize = 13;
    let mut all: Vec<Caption> = Vec::new();
    for line in lines {
        let words = written(line);
        for group in Fit::of(shape).groups(&words) {
            let digits = group.iter().rposition(|w| w.2.chars().any(|c| c.is_ascii_digit()));
            let key = digits.or(group.iter().rposition(|w| is_key(&w.2)));
            let letters: usize = group.iter().map(|w| w.2.chars().count() + 1).sum();
            let mut rows: Vec<Vec<CaptionWord>> = vec![vec![]];
            let mut row = 0;
            for (i, word) in group.iter().enumerate() {
                let long = word.2.chars().count();
                if shape == Shape::Tall && letters > ROW + 1 && rows.len() == 1 && row > 0 && row + long > ROW.min(letters / 2 + 2) {
                    rows.push(vec![]);
                }
                row += long + 1;
                let text = match shape {
                    Shape::Wide => word.2.clone(),
                    Shape::Tall => word.2.trim_end_matches([',', '.', ';', ':']).to_uppercase(),
                };
                rows.last_mut().expect("has one").push(CaptionWord { start: word.0, text, key: key == Some(i) });
            }
            all.push(Caption { start: group[0].0, end: group[group.len() - 1].1 + 0.45, rows });
        }
    }
    for i in 1..all.len() {
        all[i - 1].end = all[i - 1].end.min(all[i].start);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line whose words are heard a third of a second each.
    fn line(text: &str, heard: &str) -> Line {
        let words = heard.split(' ').enumerate().map(|(i, w)| (i as f32 * 0.3, i as f32 * 0.3 + 0.28, w.to_owned()));
        Line { text: text.into(), words: words.collect(), ..Default::default() }
    }

    fn said(text: &str) -> Line {
        line(text, text)
    }

    /// Each written word, and the heard words from its start to its end.
    fn timed(text: &str, heard: &str) -> Vec<String> {
        let line = line(text, heard);
        let covered = |(start, end, word): Timed| {
            let of = line.words.iter().filter(|w| w.0 >= start - 0.01 && w.1 <= end + 0.01).map(|w| w.2.as_str()).collect::<Vec<_>>();
            format!("{word}={}", of.join(" "))
        };
        written(&line).into_iter().map(covered).collect()
    }

    #[test]
    fn captions_show_what_is_written_when_it_is_heard() {
        assert_eq!(timed("Seven metres away there's an AK, and that's that.", "Seven metres away there's an A K, and that's that.")[4..7], [
            "an=an", "AK,=A K,", "and=and"
        ]);
        assert_eq!(timed("The M4 gets one.", "The M four gets one."), ["The=The", "M4=M four", "gets=gets", "one.=one."]);
        assert_eq!(timed("A MAC-10, 23 metres off.", "A Mack ten, twenty-three metres off.")[1..3], ["MAC-10,=Mack ten,", "23=twenty-three"]);
        assert_eq!(timed("From 45% to 5%.", "From forty-five percent to five percent."), ["From=From", "45%=forty-five percent", "to=to", "5%.=five percent."]);
        assert_eq!(timed("1v3 with an auto-sniper.", "One against three with an auto sniper.")[..2], ["1v3=One against three", "with=with"]);
        assert_eq!(timed("The Tec-9 and a P2000.", "The Teck nine and a P two thousand.")[1], "Tec-9=Teck nine");
    }

    #[test]
    fn a_word_nobody_said_does_not_move_the_others() {
        let words = written(&line("Then the very last one falls.", "Then the last one falls."));
        assert_eq!(words.iter().map(|w| w.2.as_str()).collect::<Vec<_>>(), ["Then", "the", "very", "last", "one", "falls."]);
        assert_eq!((words[3].0, words[5].0), (0.6, 1.2));
        assert!(words.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    /// Every weapon's written and spoken name, and every number the script writes.
    #[test]
    fn every_weapon_stays_one_word() {
        for short in [
            "ak47", "m4a1", "galilar", "famas", "aug", "sg556", "awp", "ssg08", "scar20", "mp9", "mac10", "mp7", "mp5sd", "ump45", "p90", "bizon",
            "negev", "nova", "xm1014", "mag7", "sawedoff", "glock", "hkp2000", "usp_silencer", "p250", "elite", "fiveseven", "tec9", "cz75a",
            "deagle", "revolver", "hegrenade", "inferno", "knife",
        ] {
            let (text, spoken) = crate::words::weapon(short).expect("a weapon");
            let shown = timed(&format!("One {text} in window, and done."), &format!("One {spoken} in window, and done."));
            assert_eq!(shown[1], format!("{text}={spoken}"));
        }
    }

    #[test]
    fn captions_show_a_few_words_at_a_time_and_never_two_at_once() {
        let all = captions(&[said("You peek alone, with nobody close enough to trade you. That costs 57 percent.")], Shape::Tall);
        assert!(all.iter().all(|c| c.rows.iter().map(Vec::len).sum::<usize>() <= 4 && c.rows.len() <= 2));
        assert!(all.windows(2).all(|w| w[0].end <= w[1].start));
        assert_eq!(all[0].text(), "YOU PEEK ALONE");
        assert!(all.iter().any(|c| c.rows.iter().flatten().any(|w| w.key && w.text == "57")));
    }

    #[test]
    fn a_wide_picture_has_one_row_cut_where_one_would_breathe() {
        let texts = |text: &str| captions(&[said(text)], Shape::Wide).iter().map(Caption::text).collect::<Vec<_>>();
        assert_eq!(texts("Round thirty, up fifteen to fourteen. Watch closely."), ["Round thirty, up fifteen to fourteen.", "Watch closely."]);
        assert_eq!(texts("Seven metres away there's an AK, and that's that."), ["Seven metres away there's an AK,", "and that's that."]);
        for text in ["That's about ninety percent turning into about seventy.", "One thing for next time. Before you step out, find your nearest teammate. Too far? Wait."] {
            let all = captions(&[said(text)], Shape::Wide);
            assert!(all.iter().all(|c| c.rows.len() == 1 && c.text().chars().count() <= 46), "{all:?}");
            assert_eq!(all.iter().map(Caption::text).collect::<Vec<_>>().join(" "), text, "every word, as written");
        }
    }

    #[test]
    fn no_word_of_a_phrase_is_left_over_alone() {
        for text in ["And your nearest teammate is twenty-three metres off.", "The clock is on your side."] {
            let all = captions(&[said(text)], Shape::Tall);
            assert!(all.iter().all(|c| c.text().contains(' ')), "{text}");
        }
    }
}
