//! Your coaching profile: your role, maps and spots, what you are working on
//! and your strengths, as answers to a form (the app's Coaching page).
//!
//! The answers are saved in `profile.toml` in the data folder, and written
//! out as `my-profile.md` in the [knowledge folder](crate::local::knowledge_dir),
//! which full reviews read next to the match. Your stats can fill in what
//! is still empty ([`prefill`]), and a local model can draft your role and
//! focus from them ([`draft`]).
//!
//! What the stats fill in holds no numbers: a review's check flags any
//! number it writes that isn't in the match's facts, and a number from your
//! notes would be one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use cs2_analysis::PlayerReport;
use cs2_analysis::replay::Side;
use cs2_analysis::timeline::{SideRounds, Timeline};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::knowledge;
use crate::review::{Engine, map_name};
use crate::skills::{self, FamilyScore};

/// The Markdown file the profile is written to, in the knowledge folder.
pub const FILE_NAME: &str = "my-profile.md";

/// Who you queue with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Queue {
    Solo,
    Friends,
    Team,
}

impl Queue {
    pub const ALL: [Queue; 3] = [Queue::Solo, Queue::Friends, Queue::Team];

    /// For the form.
    pub fn label(self) -> &'static str {
        match self {
            Queue::Solo => "Alone",
            Queue::Friends => "With friends",
            Queue::Team => "With a set team",
        }
    }

    /// For the notes.
    fn sentence(self) -> &'static str {
        match self {
            Queue::Solo => "I queue alone, with players I don't know.",
            Queue::Friends => "I queue with friends.",
            Queue::Team => "I play with a set team.",
        }
    }
}

/// Where you usually play a map, on each side.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapNotes {
    /// As demos name it (`de_mirage`).
    pub map: String,
    pub t: String,
    pub ct: String,
}

impl MapNotes {
    /// What is written for each side ("T", "CT"), trimmed; empty sides left out.
    pub fn sides(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("T", &self.t), ("CT", &self.ct)].into_iter().map(|(side, text)| (side, text.trim())).filter(|(_, text)| !text.is_empty())
    }
}

/// The answers on the Coaching page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Roles from the game guide ([`knowledge::roles`]).
    pub roles: Vec<String>,
    pub queue: Option<Queue>,
    #[serde(rename = "map")]
    pub maps: Vec<MapNotes>,
    pub working_on: Vec<String>,
    pub strengths: Vec<String>,
    /// Anything else: callouts, line-ups, what the team calls.
    pub notes: String,
}

/// The most lines in "working on" and "strengths".
pub const MAX_LINES: usize = 3;

/// The file the answers are saved in, with a fingerprint of the Markdown
/// last written from them: a `my-profile.md` that no longer matches it was
/// edited by hand.
#[derive(Default, Serialize, Deserialize)]
struct SavedFile {
    written: Option<String>,
    #[serde(default)]
    profile: Profile,
}

/// What [`Profile::save_in`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    /// The answers are saved and the Markdown written (or removed, when
    /// there was nothing to write).
    Written(PathBuf),
    /// Nothing changed: `my-profile.md` was edited by hand since the app
    /// last wrote it. Save again with `overwrite` to replace it.
    EditedByHand(PathBuf),
}

/// `~/.local/share/prem-track-btw/profile.toml`.
pub fn answers_path() -> Result<PathBuf> {
    Ok(crate::local::data_dir()?.join("profile.toml"))
}

fn fingerprint(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The text of `path`, `None` if there is no such file.
fn read_optional(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn read_saved(path: &Path) -> Result<Option<SavedFile>> {
    read_optional(path)?
        .map(|text| toml::from_str(&text).with_context(|| format!("reading {}", path.display())))
        .transpose()
}

fn lines(items: &[String]) -> impl Iterator<Item = &str> {
    items.iter().map(|s| s.trim()).filter(|s| !s.is_empty())
}

impl Profile {
    /// The saved answers, `None` if there are none yet.
    pub fn load() -> Result<Option<Profile>> {
        Self::load_from(&answers_path()?)
    }

    pub fn load_from(path: &Path) -> Result<Option<Profile>> {
        Ok(read_saved(path)?.map(|s| s.profile))
    }

    /// The notes full reviews read, a heading per part; empty parts are left
    /// out. `None` if every part is empty.
    pub fn to_markdown(&self) -> Option<String> {
        let mut parts = Vec::new();
        let roles: Vec<&str> = lines(&self.roles).collect();
        let mut about = Vec::new();
        if !roles.is_empty() {
            about.push(format!("I play as: {}.", roles.join(", ")));
        }
        if let Some(queue) = self.queue {
            about.push(queue.sentence().into());
        }
        if !about.is_empty() {
            parts.push(format!("## My role\n\n{}", about.join(" ")));
        }
        let maps: Vec<String> = self
            .maps
            .iter()
            .filter(|m| m.sides().next().is_some())
            .map(|m| {
                let sides: String = m.sides().map(|(side, text)| format!("\n- On {side}: {text}")).collect();
                format!("### {}\n{sides}", map_name(&m.map))
            })
            .collect();
        if !maps.is_empty() {
            parts.push(format!("## Where I play\n\n{}", maps.join("\n\n")));
        }
        for (heading, items) in [("What I'm working on", &self.working_on), ("My strengths", &self.strengths)] {
            let items: Vec<String> = lines(items).map(|s| format!("- {s}")).collect();
            if !items.is_empty() {
                parts.push(format!("## {heading}\n\n{}", items.join("\n")));
            }
        }
        if !self.notes.trim().is_empty() {
            parts.push(format!("## Other notes\n\n{}", self.notes.trim()));
        }
        (!parts.is_empty()).then(|| {
            format!(
                "# My profile\n\nAbout me as a player, from the Coaching page of PremTrackBtw.\n\n{}\n",
                parts.join("\n\n")
            )
        })
    }

    /// Save the answers to the default places; see [`Profile::save_in`].
    pub fn save(&self, overwrite: bool) -> Result<Saved> {
        self.save_in(&answers_path()?, &crate::local::knowledge_dir()?, overwrite)
    }

    /// Save the answers to `answers` and write [`FILE_NAME`] in `knowledge`,
    /// unless it was edited by hand since it was last written and
    /// `overwrite` isn't set.
    pub fn save_in(&self, answers: &Path, knowledge: &Path, overwrite: bool) -> Result<Saved> {
        let md = knowledge.join(FILE_NAME);
        // Answers that can't be read are replaced: nothing is known of what
        // was last written, so a file that is there counts as edited by hand.
        let saved = read_saved(answers).ok().flatten().unwrap_or_default();
        let on_disk = read_optional(&md)?;
        let by_hand = on_disk.as_deref().is_some_and(|text| saved.written.as_deref() != Some(&fingerprint(text)));
        if by_hand && !overwrite {
            return Ok(Saved::EditedByHand(md));
        }
        let text = self.to_markdown();
        match &text {
            Some(text) => {
                std::fs::create_dir_all(knowledge).with_context(|| format!("creating {}", knowledge.display()))?;
                std::fs::write(&md, text).with_context(|| format!("writing {}", md.display()))?;
            }
            None if on_disk.is_some() => {
                std::fs::remove_file(&md).with_context(|| format!("removing {}", md.display()))?;
            }
            None => {}
        }
        let file = SavedFile { written: text.as_deref().map(fingerprint), profile: self.clone() };
        if let Some(dir) = answers.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let toml = format!(
            "# Your answers on PremTrackBtw's Coaching page. The app writes them to {FILE_NAME} in the knowledge folder.\n\n{}",
            toml::to_string(&file)?
        );
        std::fs::write(answers, toml).with_context(|| format!("writing {}", answers.display()))?;
        Ok(Saved::Written(md))
    }

    /// Leave out the maps with nothing written for either side, which say
    /// nothing and would only make two profiles differ.
    pub fn drop_empty_maps(&mut self) {
        self.maps.retain(|m| !(m.t.is_empty() && m.ct.is_empty()));
    }

    /// The notes of `map`, added if there are none.
    pub fn map_mut(&mut self, map: &str) -> &mut MapNotes {
        let i = match self.maps.iter().position(|m| m.map == map) {
            Some(i) => i,
            None => {
                self.maps.push(MapNotes { map: map.into(), ..Default::default() });
                self.maps.len() - 1
            }
        };
        &mut self.maps[i]
    }
}

/// What your matches on one map show.
#[derive(Debug, Clone, Default)]
pub struct MapRecord {
    pub map: String,
    pub matches: usize,
    pub wins: usize,
    pub t: SideRounds,
    pub ct: SideRounds,
    /// Where your kills and deaths on each side happened most, by the map's
    /// place names, most first.
    pub t_places: Vec<String>,
    pub ct_places: Vec<String>,
}

/// How often something happens per round, for you and for the other
/// players in your matches.
#[derive(Debug, Clone, Copy)]
pub struct Rate {
    pub me: f64,
    pub lobby: f64,
}

impl Rate {
    fn of(me: Option<f64>, lobby: Option<f64>) -> Option<Rate> {
        Some(Rate { me: me?, lobby: lobby? })
    }
}

/// What your saved matches say about the player you are, for filling in
/// the profile.
#[derive(Clone, Default)]
pub struct Stats {
    pub matches: usize,
    /// Most played first.
    pub maps: Vec<MapRecord>,
    /// Skill areas over your last matches, weakest first ([`skills::families`]).
    pub areas: Vec<FamilyScore>,
    /// The share of your kills made with the AWP (0–1).
    pub awp_share: Option<f64>,
    /// Opening duels: the round's first kill or death.
    pub openings: Option<Rate>,
    /// Clutches: last alive against one or more.
    pub clutches: Option<Rate>,
}

/// A place needs this many of your kills and deaths on a side to count as
/// where you play.
const MIN_PLACE_EVENTS: usize = 3;
/// Places named per side.
const PLACES: usize = 2;

fn per_round<'a>(reports: impl IntoIterator<Item = &'a PlayerReport>, count: impl Fn(&PlayerReport) -> i32) -> Option<f64> {
    let (n, rounds) = reports.into_iter().fold((0i64, 0i64), |(n, r), p| (n + count(p) as i64, r + p.stats.rounds_played as i64));
    (rounds > 0).then(|| n as f64 / rounds as f64)
}

fn opening_duels(p: &PlayerReport) -> i32 {
    p.stats.opening_kills + p.stats.opening_deaths
}

/// Kills and deaths per place, on T and on CT.
type PlaceCounts = [BTreeMap<String, usize>; 2];

/// Add `steamid`'s rounds on each side in `timeline` to `record`, and where
/// their kills and deaths on each side happened to `places`.
fn count_sides(timeline: &Timeline, steamid: u64, record: &mut MapRecord, places: &mut PlaceCounts) {
    let (t, ct) = timeline.side_rounds(steamid);
    record.t += t;
    record.ct += ct;
    for own in timeline.own(steamid) {
        let Some(place) = own.place().filter(|p| !p.is_empty()) else { continue };
        let side = match own.side {
            Side::T => 0,
            Side::Ct => 1,
        };
        *places[side].entry(place.to_string()).or_default() += 1;
    }
}

fn top_places(counts: &BTreeMap<String, usize>) -> Vec<String> {
    let mut places: Vec<(&String, &usize)> = counts.iter().filter(|(_, n)| **n >= MIN_PLACE_EVENTS).collect();
    places.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    places.into_iter().take(PLACES).map(|(p, _)| p.clone()).collect()
}

/// What `steamid`'s saved matches show, with `areas` from [`skills::report`]
/// over their last matches.
pub fn stats(store: &cs2_store::Store, steamid: u64, areas: Vec<FamilyScore>) -> Result<Stats> {
    let mine = store.player_matches(steamid, None)?;
    let lobby = store.lobby_reports(steamid)?.reports;
    let mut by_map: BTreeMap<&str, (MapRecord, PlaceCounts)> = BTreeMap::new();
    for m in &mine {
        let (record, places) = by_map.entry(&m.map).or_insert_with(|| (MapRecord { map: m.map.clone(), ..Default::default() }, Default::default()));
        record.matches += 1;
        record.wins += usize::from(m.report.result == cs2_analysis::MatchResult::Win);
        if let Some(timeline) = store.timeline(m.match_id)? {
            count_sides(&timeline, steamid, record, places);
        }
    }
    let mut maps: Vec<MapRecord> = by_map
        .into_values()
        .map(|(mut record, places)| {
            record.t_places = top_places(&places[0]);
            record.ct_places = top_places(&places[1]);
            record
        })
        .collect();
    maps.sort_by(|a, b| b.matches.cmp(&a.matches).then(a.map.cmp(&b.map)));

    let reports: Vec<&PlayerReport> = mine.iter().map(|m| &m.report).collect();
    let (awp, kills) = reports.iter().flat_map(|r| &r.metrics.aim.weapons).fold((0u32, 0u32), |(awp, all), w| {
        (awp + if w.weapon == "awp" { w.kills } else { 0 }, all + w.kills)
    });
    Ok(Stats {
        matches: mine.len(),
        maps,
        areas,
        awp_share: (kills > 0).then(|| awp as f64 / kills as f64),
        openings: Rate::of(per_round(reports.iter().copied(), opening_duels), per_round(&lobby, opening_duels)),
        clutches: Rate::of(
            per_round(reports.iter().copied(), |p| p.stats.clutches_played),
            per_round(&lobby, |p| p.stats.clutches_played),
        ),
    })
}

/// A share of kills with the AWP from which you are the team's AWPer.
const AWPER_SHARE: f64 = 0.25;
/// How far above (or below) the other players in your matches a rate must
/// be to say something about your role.
const ABOVE: f64 = 1.25;
const BELOW: f64 = 0.75;

impl Stats {
    /// The roles your stats point to, by the game guide's names: the AWP
    /// for an AWPer, many opening duels for an entry fragger and few for a
    /// support, many clutches for a closer.
    pub fn roles(&self) -> Vec<&'static str> {
        let mut roles = Vec::new();
        if self.awp_share.is_some_and(|s| s >= AWPER_SHARE) {
            roles.push("AWPer");
        }
        // Rates of zero say nothing: nobody in the few matches saved did it.
        if let Some(Rate { me, lobby }) = self.openings.filter(|r| r.lobby > 0.0) {
            if me >= ABOVE * lobby {
                roles.push("Entry fragger");
            } else if me <= BELOW * lobby && roles.is_empty() {
                roles.push("Support");
            }
        }
        if self.clutches.is_some_and(|c| c.lobby > 0.0 && c.me >= ABOVE * c.lobby) {
            roles.push("Closer");
        }
        roles
    }

    /// Your weakest skill areas below the middle, weakest first.
    pub fn weakest(&self) -> Vec<&'static str> {
        self.areas.iter().filter(|a| a.percentile < 50.0).take(2).map(|a| a.family.title).collect()
    }

    /// Your strongest skill areas above the middle, strongest first.
    pub fn strongest(&self) -> Vec<&'static str> {
        self.areas.iter().rev().filter(|a| a.percentile >= 50.0).take(2).map(|a| a.family.title).collect()
    }

    /// Your stats as facts for the model to read.
    fn facts(&self) -> Value {
        let side = |s: SideRounds| s.win_rate().map(f64::round);
        let hundredths = |x: f64| (x * 100.0).round() / 100.0;
        json!({
            "matches_saved": self.matches,
            "maps": self.maps.iter().map(|m| json!({
                "map": map_name(&m.map),
                "matches": m.matches,
                "wins": m.wins,
                "t_rounds_won_percent": side(m.t),
                "ct_rounds_won_percent": side(m.ct),
                "t_places_of_most_kills_and_deaths": m.t_places,
                "ct_places_of_most_kills_and_deaths": m.ct_places,
            })).collect::<Vec<_>>(),
            "skill_areas_weakest_first": self.areas.iter().map(|a| json!({
                "area": a.family.title,
                "measures": a.family.what,
                "verdict_against_players_in_your_matches": skills::verdict(a.percentile),
            })).collect::<Vec<_>>(),
            "awp_share_of_kills_percent": self.awp_share.map(|x| (x * 100.0).round()),
            "opening_duels_per_round": self.openings.map(|r| hundredths(r.me)),
            "opening_duels_per_round_of_players_in_your_matches": self.openings.map(|r| hundredths(r.lobby)),
            "clutches_per_round": self.clutches.map(|r| hundredths(r.me)),
            "clutches_per_round_of_players_in_your_matches": self.clutches.map(|r| hundredths(r.lobby)),
            "roles_the_stats_point_to": self.roles(),
        })
    }
}

/// Fill in what is still empty in `profile` from `stats`: your role, your
/// usual places on each map, your weakest and strongest skill areas. What
/// is already there is kept. Says whether anything was filled in.
pub fn prefill(profile: &mut Profile, stats: &Stats) -> bool {
    let mut filled = false;
    let mut fill = |field: &mut Vec<String>, with: Vec<&str>| {
        if lines(field).next().is_none() && !with.is_empty() {
            *field = with.into_iter().map(String::from).collect();
            filled = true;
        }
    };
    fill(&mut profile.roles, stats.roles());
    fill(&mut profile.working_on, stats.weakest());
    fill(&mut profile.strengths, stats.strongest());
    for record in &stats.maps {
        // A map is added only with something to say about it: an empty
        // entry would be a change to save that shows nowhere.
        if record.t_places.is_empty() && record.ct_places.is_empty() {
            continue;
        }
        let notes = profile.map_mut(&record.map);
        for (text, places) in [(&mut notes.t, &record.t_places), (&mut notes.ct, &record.ct_places)] {
            if text.trim().is_empty() && !places.is_empty() {
                *text = places.join(", ");
                filled = true;
            }
        }
    }
    profile.drop_empty_maps();
    filled
}

/// Whether `text` holds a number of its own: a word of digits without
/// letters ("34%", "12"), not a gun's name ("AK-47", "P250") or "1v1".
pub fn has_number(text: &str) -> bool {
    text.split_whitespace().any(|w| w.chars().any(|c| c.is_ascii_digit()) && !w.chars().any(|c| c.is_alphabetic()))
}

/// What the model suggests for the profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Draft {
    pub roles: Vec<String>,
    /// Why those roles, in a sentence.
    pub why: String,
    pub working_on: Vec<String>,
    pub strengths: Vec<String>,
}

impl Draft {
    /// The answer as the model wrote it, without lines holding numbers
    /// ([`has_number`]) and roles the guide doesn't have.
    pub fn parse(answer: &str) -> Result<Draft> {
        let mut draft: Draft = serde_json::from_str(answer).context("the model's answer wasn't the JSON asked for")?;
        draft.roles.retain(|r| knowledge::role_names().any(|known| known == r));
        draft.roles.dedup();
        for lines in [&mut draft.working_on, &mut draft.strengths] {
            lines.retain(|l| !l.trim().is_empty() && !has_number(l));
            lines.truncate(MAX_LINES);
        }
        if has_number(&draft.why) {
            draft.why.clear();
        }
        Ok(draft)
    }

    /// Put the suggestions in `profile`, replacing its roles, what you are
    /// working on and strengths; the rest is kept.
    pub fn apply(&self, profile: &mut Profile) {
        let fields = [
            (&mut profile.roles, &self.roles),
            (&mut profile.working_on, &self.working_on),
            (&mut profile.strengths, &self.strengths),
        ];
        for (field, suggested) in fields {
            if !suggested.is_empty() {
                field.clone_from(suggested);
            }
        }
    }

    /// As [`Draft::apply`], but only where `profile` still says what it did
    /// in `before`, when the model was asked: what was changed meanwhile is
    /// kept. Says whether every suggestion went in.
    pub fn apply_unchanged(&self, profile: &mut Profile, before: &Profile) -> bool {
        let fields = [
            (&mut profile.roles, &before.roles, &self.roles),
            (&mut profile.working_on, &before.working_on, &self.working_on),
            (&mut profile.strengths, &before.strengths, &self.strengths),
        ];
        let mut all = true;
        for (field, before, suggested) in fields {
            if suggested.is_empty() {
                continue;
            }
            if field == before {
                field.clone_from(suggested);
            } else {
                all = false;
            }
        }
        all
    }
}

/// The shape of the model's answer.
pub fn draft_schema() -> Value {
    let roles: Vec<&str> = knowledge::role_names().collect();
    let line = json!({ "type": "string", "minLength": 10, "maxLength": 160 });
    json!({
        "type": "object",
        "properties": {
            "roles": { "type": "array", "items": { "type": "string", "enum": roles }, "minItems": 1, "maxItems": 2 },
            "why": { "type": "string", "maxLength": 240 },
            "working_on": { "type": "array", "items": line, "minItems": 1, "maxItems": MAX_LINES },
            "strengths": { "type": "array", "items": line, "minItems": 1, "maxItems": MAX_LINES },
        },
        "required": ["roles", "why", "working_on", "strengths"],
        "additionalProperties": false,
    })
}

/// What the model is asked: your stats, the roles to pick from and what
/// you already said about yourself.
pub fn draft_prompt(stats: &Stats, profile: &Profile) -> String {
    let roles: String = knowledge::roles().map(|(name, what)| format!("- {name}: {what}\n")).collect();
    let said = profile.to_markdown().unwrap_or_else(|| "Nothing yet.".into());
    format!(
        "You are a Counter-Strike 2 coach helping a player fill in their coaching profile, which a coach \
         reads with every match review. From their stats below, suggest:\n\
         - roles: the one or two roles from the list that fit how they play.\n\
         - why: one sentence on what in the stats points to those roles.\n\
         - working_on: up to {MAX_LINES} things to work on, each naming a weak skill area and one concrete \
         habit to practise, in the first person (\"I ...\").\n\
         - strengths: up to {MAX_LINES} strengths, each naming a strong skill area, in the first person.\n\n\
         Write no numbers: say \"often\", \"rarely\", \"more than most\" instead. Base everything on the stats; \
         where the player already wrote something, keep to it and don't contradict it.\n\n\
         Roles:\n{roles}\n\
         Stats from their saved matches (JSON):\n{}\n\n\
         What the player already wrote:\n{said}\n",
        serde_json::to_string_pretty(&stats.facts()).expect("JSON values serialize"),
    )
}

/// The longest answer, in tokens.
const DRAFT_TOKENS: u32 = 700;

/// Have `engine`'s model suggest the profile's roles and focus from `stats`.
/// The model is loaded for this answer and freed after it. `on_text` gets
/// the answer piece by piece.
#[cfg(feature = "ai")]
pub fn draft(engine: &Engine, stats: &Stats, profile: &Profile, on_text: impl FnMut(&str)) -> Result<Draft> {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
    let options = cs2_coach::Options { seed, context: engine.context, ..Default::default() };
    let coach = cs2_coach::Coach::load(&engine.path, options)?;
    let answer = coach.generate_json(&draft_prompt(stats, profile), &draft_schema(), DRAFT_TOKENS, on_text)?;
    Draft::parse(&answer)
}

#[cfg(not(feature = "ai"))]
pub fn draft(_: &Engine, _: &Stats, _: &Profile, _: impl FnMut(&str)) -> Result<Draft> {
    anyhow::bail!("{}", crate::review::NO_LLAMA)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cs2-profile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn filled() -> Profile {
        Profile {
            roles: vec!["AWPer".into(), " ".into()],
            queue: Some(Queue::Friends),
            maps: vec![
                MapNotes { map: "de_mirage".into(), t: "Palace".into(), ct: String::new() },
                MapNotes { map: "de_nuke".into(), ..Default::default() },
            ],
            working_on: vec!["Crosshair placement".into()],
            strengths: vec![],
            notes: "We call the ramp room \"Pit\".\n".into(),
        }
    }

    #[test]
    fn markdown_leaves_empty_parts_out() {
        assert_eq!(Profile::default().to_markdown(), None);
        let md = filled().to_markdown().unwrap();
        assert!(md.starts_with("# My profile"));
        assert!(md.contains("I play as: AWPer. I queue with friends."), "{md}");
        assert!(md.contains("### Mirage\n\n- On T: Palace") && !md.contains("On CT") && !md.contains("Nuke"), "{md}");
        assert!(md.contains("## What I'm working on\n\n- Crosshair placement"));
        assert!(!md.contains("My strengths"));
        assert!(md.trim_end().ends_with("We call the ramp room \"Pit\"."));
    }

    #[test]
    fn saves_and_asks_before_overwriting_a_file_edited_by_hand() -> Result<()> {
        let dir = temp("save");
        let (answers, knowledge) = (dir.join("profile.toml"), dir.join("knowledge"));
        assert_eq!(Profile::load_from(&answers)?, None);
        let profile = filled();
        let md = knowledge.join(FILE_NAME);
        assert_eq!(profile.save_in(&answers, &knowledge, false)?, Saved::Written(md.clone()));
        assert_eq!(Profile::load_from(&answers)?, Some(profile.clone()));
        assert_eq!(std::fs::read_to_string(&md)?, profile.to_markdown().unwrap());

        // Written by the app: saved again without asking.
        let mut changed = profile.clone();
        changed.notes = "Smoke window first.".into();
        assert_eq!(changed.save_in(&answers, &knowledge, false)?, Saved::Written(md.clone()));

        // Edited by hand: kept until overwriting is asked for.
        std::fs::write(&md, "my own words")?;
        assert_eq!(profile.save_in(&answers, &knowledge, false)?, Saved::EditedByHand(md.clone()));
        assert_eq!(std::fs::read_to_string(&md)?, "my own words");
        assert_eq!(Profile::load_from(&answers)?, Some(changed));
        assert_eq!(profile.save_in(&answers, &knowledge, true)?, Saved::Written(md.clone()));
        assert!(std::fs::read_to_string(&md)?.contains("Palace"));

        // Nothing to say: the file goes.
        Profile::default().save_in(&answers, &knowledge, false)?;
        assert!(!md.exists());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn answers_that_cant_be_read_are_replaced_on_saving() -> Result<()> {
        let dir = temp("unreadable");
        let (answers, knowledge) = (dir.join("profile.toml"), dir.join("knowledge"));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&answers, "[profile]\nqueue = \"duo\"\n")?;
        assert!(Profile::load_from(&answers).is_err());
        assert!(matches!(filled().save_in(&answers, &knowledge, false)?, Saved::Written(_)));
        assert_eq!(Profile::load_from(&answers)?, Some(filled()));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_file_of_that_name_written_before_the_app_counts_as_by_hand() -> Result<()> {
        let dir = temp("before");
        let knowledge = dir.join("knowledge");
        std::fs::create_dir_all(&knowledge)?;
        std::fs::write(knowledge.join(FILE_NAME), "mine")?;
        assert!(matches!(filled().save_in(&dir.join("profile.toml"), &knowledge, false)?, Saved::EditedByHand(_)));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn area(title: &str, percentile: f64) -> FamilyScore {
        let family = skills::FAMILIES.iter().find(|f| f.title == title).expect("a skill area of that title");
        FamilyScore { family, percentile, previous_percentile: None }
    }

    fn stats() -> Stats {
        Stats {
            matches: 20,
            maps: vec![MapRecord {
                map: "de_mirage".into(),
                matches: 12,
                t_places: vec!["Palace".into()],
                ct_places: vec!["Bombsite B".into(), "Market".into()],
                ..Default::default()
            }],
            areas: vec![area("Crosshair placement", 10.0), area("Trading", 45.0), area("Utility usage", 55.0), area("Headshots", 90.0)],
            awp_share: Some(0.4),
            openings: Some(Rate { me: 0.2, lobby: 0.2 }),
            clutches: Some(Rate { me: 0.1, lobby: 0.05 }),
        }
    }

    #[test]
    fn roles_come_from_the_guide() {
        let all = Stats { awp_share: Some(0.5), openings: Some(Rate { me: 0.3, lobby: 0.2 }), ..stats() };
        assert_eq!(all.roles(), ["AWPer", "Entry fragger", "Closer"]);
        let quiet = Stats {
            awp_share: Some(0.0),
            openings: Some(Rate { me: 0.1, lobby: 0.2 }),
            clutches: Some(Rate { me: 0.05, lobby: 0.05 }),
            ..stats()
        };
        assert_eq!(quiet.roles(), ["Support"]);
        for role in all.roles().into_iter().chain(quiet.roles()) {
            assert!(knowledge::role_names().any(|k| k == role), "{role} isn't in the game guide");
        }
        assert!(Stats::default().roles().is_empty());
        let nothing = Rate { me: 0.0, lobby: 0.0 };
        let none = Stats { awp_share: None, openings: Some(nothing), clutches: Some(nothing), ..stats() };
        assert!(none.roles().is_empty(), "rates of zero point to no role");
    }

    #[test]
    fn prefill_fills_only_what_is_empty() {
        let mut profile = Profile::default();
        assert!(prefill(&mut profile, &stats()));
        assert_eq!(profile.roles, ["AWPer", "Closer"]);
        assert_eq!(profile.working_on, ["Crosshair placement", "Trading"]);
        assert_eq!(profile.strengths, ["Headshots", "Utility usage"]);
        assert_eq!(profile.maps, [MapNotes { map: "de_mirage".into(), t: "Palace".into(), ct: "Bombsite B, Market".into() }]);
        assert!(!profile.to_markdown().is_some_and(|md| has_number(&md)), "no numbers in what the stats fill in");
        assert!(!prefill(&mut profile, &stats()), "nothing left to fill");

        // A map with no usual places adds nothing to save.
        let mut unplaced = stats();
        unplaced.maps.push(MapRecord { map: "de_nuke".into(), matches: 1, ..Default::default() });
        let filled_before = profile.clone();
        assert!(!prefill(&mut profile, &unplaced));
        assert_eq!(profile, filled_before);

        let mut mine = filled();
        prefill(&mut mine, &stats());
        assert_eq!(mine.roles[0], "AWPer");
        assert_eq!(mine.working_on, ["Crosshair placement"]);
        assert_eq!(mine.maps[0], MapNotes { map: "de_mirage".into(), t: "Palace".into(), ct: "Bombsite B, Market".into() });
    }

    #[test]
    fn places_and_sides_follow_the_player() {
        let me = 7;
        let round = |number, side: &str, winner: &str| RoundInfo {
            number,
            winner: winner.into(),
            players: vec![RoundPlayer { steamid: me, side: side.into(), ..Default::default() }],
            ..Default::default()
        };
        let death = |victim, killer, victim_side: &str, place: &str, killer_place: &str| Death {
            victim,
            killer: Some(killer),
            victim_side: victim_side.into(),
            place: Some(place.into()),
            killer_place: Some(killer_place.into()),
            ..Default::default()
        };
        let mut deaths = vec![];
        for _ in 0..3 {
            deaths.push(death(1, me, "CT", "Bombsite A", "Palace")); // my kill as T, from Palace
            deaths.push(death(me, 1, "CT", "Market", "Apartments")); // my death as CT, in Market
        }
        deaths.push(death(me, 1, "T", "Ramp", "Bombsite A"));
        deaths.push(Death { teamkill: true, ..death(2, me, "T", "TSpawn", "TSpawn") });
        let timeline = Timeline { rounds: vec![round(1, "T", "T"), round(2, "T", "CT"), round(13, "CT", "CT")], deaths, ..Default::default() };
        let mut record = MapRecord::default();
        let mut places = Default::default();
        count_sides(&timeline, me, &mut record, &mut places);
        assert_eq!((record.t, record.ct), (SideRounds { won: 1, played: 2 }, SideRounds { won: 1, played: 1 }));
        assert_eq!(top_places(&places[0]), ["Palace"], "Ramp has too few, the teamkill doesn't count");
        assert_eq!(top_places(&places[1]), ["Market"]);
    }

    #[test]
    fn numbers_are_told_from_gun_names() {
        assert!(has_number("I win 34% of my duels"));
        assert!(has_number("about 12 rounds"));
        assert!(!has_number("Control the AK-47 spray and win more 1v1s"));
        assert!(!has_number("Practise P250 one-taps"));
    }

    #[test]
    fn a_draft_keeps_known_roles_and_lines_without_numbers() -> Result<()> {
        let answer = json!({
            "roles": ["AWPer", "Wizard", "AWPer"],
            "why": "Many of your kills are with the AWP.",
            "working_on": ["I will place my crosshair at head height.", "I lose 60% of opening duels."],
            "strengths": ["I win clutches more than most."],
        });
        let draft = Draft::parse(&answer.to_string())?;
        assert_eq!(draft.roles, ["AWPer"]);
        assert_eq!(draft.working_on, ["I will place my crosshair at head height."]);
        assert_eq!(draft.why, "Many of your kills are with the AWP.");
        let mut profile = filled();
        draft.apply(&mut profile);
        assert_eq!((profile.roles.clone(), profile.strengths.clone()), (draft.roles.clone(), draft.strengths.clone()));
        assert_eq!(profile.notes, filled().notes, "the rest is kept");

        // What was changed while the model wrote is kept.
        let before = filled();
        let mut edited = filled();
        edited.working_on = vec!["Stop peeking mid dry".into()];
        assert!(!draft.apply_unchanged(&mut edited, &before));
        assert_eq!(edited.working_on, ["Stop peeking mid dry"]);
        assert_eq!((edited.roles.clone(), edited.strengths.clone()), (draft.roles.clone(), draft.strengths.clone()));
        assert!(draft.apply_unchanged(&mut filled(), &before));
        assert!(Draft::parse("not json").is_err());
        Ok(())
    }

    #[test]
    fn the_prompt_carries_the_stats_and_what_was_said() {
        let prompt = draft_prompt(&stats(), &filled());
        assert!(prompt.contains("\"awp_share_of_kills_percent\": 40.0"), "{prompt}");
        assert!(prompt.contains("Crosshair placement") && prompt.contains("Palace") && prompt.contains("- Anchor: "));
        let schema = draft_schema();
        assert!(schema["properties"]["roles"]["items"]["enum"].as_array().is_some_and(|r| r.iter().any(|r| r == "AWPer")));
    }
}
