//! Buys: what a player bought every round, how the rounds of each kind of buy
//! went, and the buys that cost their team.
//!
//! A buy is told by the value of everything carried when the round went live,
//! so a rifle kept from the round before is a full buy too. Mistakes are
//! judged here, from the stored timeline, so changing a rule needs no new
//! analysis.

use crate::replay::Side;
use crate::timeline::{Loadout, RoundInfo, RoundPlayer, Timeline};

/// Equipment worth this much is at least a semi-eco: a pistol upgrade and armor.
pub const SEMI_ECO: i32 = 1000;
/// At least a force buy: an SMG or a cheap rifle with armor.
pub const FORCE: i32 = 2000;
/// At least a full buy: a rifle and armor (an AK-47 and helmet is $3,700).
pub const FULL_BUY: i32 = 3700;

/// Rounds in a half of regulation (MR12) and of overtime (MR3).
const HALF: i32 = 12;
const OVERTIME_HALF: i32 = 3;
/// Nobody carries more than this on a pistol round: the starting money and
/// the default pistol.
const PISTOL_MOST: i32 = 1000;

/// Cash below this after buying leaves too little for a full buy next
/// round, even with a loss bonus.
const SHORT_NEXT_ROUND: i32 = 2000;
/// Spending this much is buying, not a pistol or a grenade.
const REAL_BUY: i32 = 2000;
/// Kept this much and could have bought something that matters.
const WASTED: i32 = 1000;
const ARMOR_COST: i32 = 650;
/// Enough left after a full buy for two grenades and still a little to spare.
const UTILITY_LEFT: i32 = 600;
/// Grenades a player can carry.
const MAX_GRENADES: i32 = 4;
const KIT_COST: i32 = 400;
/// What a grenade costs, about: flashes are cheaper, a molotov dearer.
const GRENADE_COST: i32 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Buy {
    Pistol,
    Eco,
    SemiEco,
    Force,
    Full,
}

impl Buy {
    pub const ALL: [Buy; 5] = [Buy::Pistol, Buy::Eco, Buy::SemiEco, Buy::Force, Buy::Full];

    /// The buy of a round other than a pistol round, by equipment value.
    pub fn of_value(equipment: i32) -> Buy {
        match equipment {
            v if v >= FULL_BUY => Buy::Full,
            v if v >= FORCE => Buy::Force,
            v if v >= SEMI_ECO => Buy::SemiEco,
            _ => Buy::Eco,
        }
    }

    /// What the buy is called: on the Economy page, and in the facts a
    /// review is written from (each is a topic of the coaching guide).
    pub const fn name(self) -> &'static str {
        match self {
            Buy::Pistol => "Pistol round",
            Buy::Eco => "Eco",
            Buy::SemiEco => "Semi-eco",
            Buy::Force => "Force buy",
            Buy::Full => "Full buy",
        }
    }

    /// One or two letters for a round strip.
    pub fn short(self) -> &'static str {
        match self {
            Buy::Pistol => "P",
            Buy::Eco => "E",
            Buy::SemiEco => "S",
            Buy::Force => "F",
            Buy::Full => "B",
        }
    }

    /// What counts as this buy.
    pub fn what(self) -> String {
        match self {
            Buy::Pistol => "The first round of each half".into(),
            Buy::Eco => format!("Under {} of equipment", money(SEMI_ECO)),
            Buy::SemiEco => format!("{} to {}: a pistol upgrade and armor", money(SEMI_ECO), money(FORCE - 1)),
            Buy::Force => format!("{} to {}: an SMG or cheap rifle", money(FORCE), money(FULL_BUY - 1)),
            Buy::Full => format!("{} or more: a rifle and armor", money(FULL_BUY)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MistakeKind {
    /// Kept cash that was about to reset, or saved when losing ended the match.
    KeptMoney,
    /// Saved while the team bought.
    DidNotBuy,
    /// Bought while the team saved, and is short when they buy.
    BoughtAlone,
    NoArmor,
    NoUtility,
    NoKit,
}

impl MistakeKind {
    pub const ALL: [MistakeKind; 6] = [
        MistakeKind::KeptMoney,
        MistakeKind::DidNotBuy,
        MistakeKind::BoughtAlone,
        MistakeKind::NoArmor,
        MistakeKind::NoUtility,
        MistakeKind::NoKit,
    ];

    pub fn title(self) -> &'static str {
        match self {
            MistakeKind::KeptMoney => "Kept money you couldn't use",
            MistakeKind::DidNotBuy => "Saved while your team bought",
            MistakeKind::BoughtAlone => "Bought while your team saved",
            MistakeKind::NoArmor => "A gun without armor",
            MistakeKind::NoUtility => "A full buy without grenades",
            MistakeKind::NoKit => "No defuse kit",
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            MistakeKind::KeptMoney => {
                "Money resets at half time, and nothing is left to save for when the enemy is on match point: spend it all, or drop a gun for a teammate."
            }
            MistakeKind::DidNotBuy => {
                "Buy when your team buys: four rifles and a pistol lose rounds a full team would win. If you're short, ask for a drop."
            }
            MistakeKind::BoughtAlone => {
                "When your team saves, save with them, or drop for them: a lone force buy leaves you broke for the round everyone buys."
            }
            MistakeKind::NoArmor => "Armor first, then the gun: without it you die to a single headshot from most rifles and pistols.",
            MistakeKind::NoUtility => "Plan $600–$1,000 of every full buy for a smoke and flashes: utility wins more rounds than a gun upgrade.",
            MistakeKind::NoKit => "On CT, someone has to be able to defuse in five seconds: with money left, buy the kit.",
        }
    }

    /// Worth knowing, but it seldom decides a round.
    pub fn minor(self) -> bool {
        matches!(self, MistakeKind::NoUtility | MistakeKind::NoKit)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    pub kind: MistakeKind,
    /// What happened this round, in a sentence.
    pub detail: String,
}

/// One round of a player's, by their buy.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundBuy {
    pub number: i32,
    pub side: Side,
    pub buy: Buy,
    /// The buys of the player's team and of the enemy, by the average
    /// equipment of their players.
    pub team: Buy,
    pub enemy: Buy,
    pub won: bool,
    pub equipment: i32,
    /// Cash spent in freeze time, drops for teammates included: `None` when
    /// the player joined during it.
    pub spent: Option<i32>,
    pub money_left: i32,
    pub kills: u32,
    pub damage: i32,
    pub died: bool,
    pub mistakes: Vec<Mistake>,
}

impl RoundBuy {
    /// A mistake that costs rounds, not a small one.
    pub fn costly(&self) -> bool {
        self.mistakes.iter().any(|x| !x.kind.minor())
    }
}

/// Rounds of one buy added up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BuyStats {
    pub rounds: u32,
    pub won: u32,
    pub kills: u32,
    pub deaths: u32,
    pub damage: i64,
}

impl BuyStats {
    pub fn add(&mut self, r: &RoundBuy) {
        self.rounds += 1;
        self.won += u32::from(r.won);
        self.kills += r.kills;
        self.deaths += u32::from(r.died);
        self.damage += i64::from(r.damage);
    }

    fn per_round(self, n: f64) -> Option<f64> {
        (self.rounds > 0).then(|| n / f64::from(self.rounds))
    }

    /// 0–100.
    pub fn win_rate(self) -> Option<f64> {
        self.per_round(100.0 * f64::from(self.won))
    }

    pub fn kills_per_round(self) -> Option<f64> {
        self.per_round(f64::from(self.kills))
    }

    pub fn adr(self) -> Option<f64> {
        self.per_round(self.damage as f64)
    }

    /// Share of rounds lived through, 0–100.
    pub fn survival(self) -> Option<f64> {
        self.per_round(100.0 * f64::from(self.rounds - self.deaths))
    }
}

/// `$4,750`.
pub fn money(v: i32) -> String {
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("{}${out}", if v < 0 { "−" } else { "" })
}

/// Whether `round` looks like a pistol round: nobody has more than the
/// starting money's worth.
fn looks_like_pistol(round: &RoundInfo) -> bool {
    round.players.iter().all(|p| p.equipment <= PISTOL_MOST)
}

/// How a match's rounds go: how many make a half, when its round numbers
/// can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// `None` when the round numbers are off: the timeline's round 1 isn't a
    /// pistol round, so the demo missed the start of the match.
    half: Option<i32>,
}

impl Format {
    /// The format of the match `timeline` is of. A half ends where the teams
    /// swap sides into a pistol round: after 12 rounds in Premier, after 8
    /// in Wingman. A match that ended before half time is taken as MR12.
    pub fn of(timeline: &Timeline) -> Format {
        let trusted = timeline.round(1).is_none_or(looks_like_pistol);
        if !trusted {
            return Format { half: None };
        }
        let teams = timeline.teams();
        // The side of the team that holds index 0, round by round.
        let mut sides = timeline.rounds.iter().filter_map(|r| {
            let p = r.players.iter().find(|p| teams.get(&p.steamid) == Some(&0))?;
            Some((r, p.side.as_str()))
        });
        let first = sides.next().map(|(_, side)| side);
        let switch = sides.find(|(_, side)| Some(*side) != first).map(|(r, _)| r);
        let half = switch.filter(|r| r.number > 1 && looks_like_pistol(r)).map_or(HALF, |r| r.number - 1);
        Format { half: Some(half) }
    }

    /// The first round of a half of regulation: everyone starts with $800.
    /// When the round numbers can't be trusted, a round where nobody carries
    /// more than that.
    pub fn is_pistol(self, round: &RoundInfo) -> bool {
        match self.half {
            Some(half) => round.number == 1 || round.number == half + 1,
            None => looks_like_pistol(round),
        }
    }

    /// The last round before money resets: the end of a half, of regulation
    /// or of an overtime half.
    fn is_half_end(self, number: i32) -> bool {
        match self.half {
            None => false,
            Some(half) if number <= 2 * half => number % half == 0,
            Some(half) => (number - 2 * half) % OVERTIME_HALF == 0,
        }
    }

    /// The rounds a team needs to win the match, as of round `number`: one
    /// more than a half in regulation (13 in Premier), then 4 more of each
    /// overtime's 6.
    fn rounds_to_win(self, number: i32) -> Option<i32> {
        let half = self.half?;
        Some(match number {
            n if n <= 2 * half => half + 1,
            n => half + 1 + OVERTIME_HALF * (1 + (n - 2 * half - 1) / (2 * OVERTIME_HALF)),
        })
    }
}

/// The buys of the team on `side` (`T` or `CT`) and of the enemy in
/// `round` of a match of `format`, by the average equipment of their players.
pub fn team_buys(round: &RoundInfo, side: &str, format: Format) -> (Buy, Buy) {
    if format.is_pistol(round) {
        return (Buy::Pistol, Buy::Pistol);
    }
    let average = |ours: bool| {
        let (total, n) = round.players.iter().filter(|p| (p.side == side) == ours).fold((0, 0), |(t, n), p| (t + p.equipment, n + 1));
        Buy::of_value(if n == 0 { 0 } else { total / n })
    };
    (average(true), average(false))
}

/// `steamid`'s buy in every round of `timeline` they played, or `None` when
/// the timeline was saved before buys were recorded.
pub fn rounds(timeline: &Timeline, steamid: u64) -> Option<Vec<RoundBuy>> {
    let teams = timeline.teams();
    let enemy = 1 - usize::from(*teams.get(&steamid)?);
    let recorded = timeline.rounds.iter().flat_map(|r| &r.players).any(|p| p.steamid == steamid && p.loadout.is_some());
    if !recorded {
        return None;
    }
    let format = Format::of(timeline);
    let scores = timeline.scores(&teams);
    let rounds = timeline.rounds.iter().zip(scores);
    Some(
        rounds
            .filter_map(|(round, score)| {
                let enemy_on_match_point = format.rounds_to_win(round.number).is_some_and(|w| score[enemy] == w - 1);
                round_buy(round, steamid, format, enemy_on_match_point)
            })
            .collect(),
    )
}

fn round_buy(round: &RoundInfo, steamid: u64, format: Format, enemy_on_match_point: bool) -> Option<RoundBuy> {
    let me = round.players.iter().find(|p| p.steamid == steamid)?;
    let loadout = me.loadout.as_ref()?;
    let pistol = format.is_pistol(round);
    let (team, enemy) = team_buys(round, &me.side, format);
    let mut r = RoundBuy {
        number: round.number,
        side: Side::from_short(&me.side)?,
        buy: if pistol { Buy::Pistol } else { Buy::of_value(me.equipment) },
        team,
        enemy,
        won: round.winner == me.side,
        equipment: me.equipment,
        spent: loadout.money_start.map(|m| (m - loadout.money_left).max(0)),
        money_left: loadout.money_left,
        kills: me.kills,
        damage: me.damage,
        died: me.died,
        mistakes: Vec::new(),
    };
    if !pistol {
        let mates: Vec<(&RoundPlayer, &Loadout)> = round
            .players
            .iter()
            .filter(|p| p.side == me.side && p.steamid != steamid)
            .filter_map(|p| Some((p, p.loadout.as_ref()?)))
            .collect();
        let around = Around { mates: &mates, half_end: format.is_half_end(round.number), enemy_on_match_point };
        r.mistakes = mistakes(&r, loadout, &around);
    }
    Some(r)
}

/// What was around a buy: the teammates' and the round's place in the match.
struct Around<'a> {
    mates: &'a [(&'a RoundPlayer, &'a Loadout)],
    half_end: bool,
    enemy_on_match_point: bool,
}

fn mistakes(r: &RoundBuy, loadout: &Loadout, s: &Around) -> Vec<Mistake> {
    let left = r.money_left;
    let mates_with = |buy: Buy| s.mates.iter().filter(|(p, _)| Buy::of_value(p.equipment) == buy).count();
    // Teammates on an eco or a semi-eco: the ones saving.
    let saving = s.mates.iter().filter(|(p, _)| Buy::of_value(p.equipment) <= Buy::SemiEco).count();
    let could_full_buy = left + r.equipment >= FULL_BUY;
    let mut found = Vec::new();
    let mut add = |kind, detail: String| found.push(Mistake { kind, detail });

    // What the money could still have bought, about: up to a full buy,
    // armor, the grenades not carried, a kit, and drops for the teammates
    // short of a full buy.
    let short_of_full = |equipment: i32| (FULL_BUY - equipment).max(0);
    let left_to_buy = short_of_full(r.equipment)
        + if loadout.armor { 0 } else { ARMOR_COST }
        + (MAX_GRENADES - loadout.grenades).max(0) * GRENADE_COST
        + if r.side == Side::Ct && !loadout.kit { KIT_COST } else { 0 }
        + s.mates.iter().map(|(p, _)| short_of_full(p.equipment)).sum::<i32>();

    // One of the three that cost the team, the worst first.
    if s.half_end && left.min(left_to_buy) >= WASTED {
        add(MistakeKind::KeptMoney, format!("Kept {} on the last round before money resets.", money(left)));
    } else if s.enemy_on_match_point && r.buy < Buy::Full && left >= WASTED && could_full_buy {
        add(
            MistakeKind::KeptMoney,
            format!("Saved {} with the enemy on match point: losing the round ended the match.", money(left)),
        );
    } else if r.buy <= Buy::SemiEco && mates_with(Buy::Full) >= 3 && left >= FORCE && could_full_buy {
        add(
            MistakeKind::DidNotBuy,
            format!("Saved {} while {} teammates bought full.", money(left), mates_with(Buy::Full)),
        );
    } else if r.buy >= Buy::Force
        && r.spent.is_some_and(|spent| spent >= REAL_BUY)
        && saving >= 3
        && left < SHORT_NEXT_ROUND
        && !s.half_end
        && !s.enemy_on_match_point
    {
        add(
            MistakeKind::BoughtAlone,
            format!(
                "Spent {} while {} teammates saved, leaving {} for the round they buy.",
                money(r.spent.unwrap_or_default()),
                saving,
                money(left)
            ),
        );
    }

    if let Some(gun) = &loadout.primary
        && !loadout.armor
        && left >= ARMOR_COST
    {
        add(
            MistakeKind::NoArmor,
            format!("Played the {} without armor and kept {}.", crate::weapons::display_name(gun), money(left)),
        );
    }
    if r.buy == Buy::Full && loadout.grenades == 0 && left >= UTILITY_LEFT {
        add(MistakeKind::NoUtility, format!("Full buy without a grenade, with {} left.", money(left)));
    }
    let kits = s.mates.iter().filter(|(_, l)| l.kit).count();
    if r.side == Side::Ct && r.buy == Buy::Full && !loadout.kit && left >= KIT_COST && kits == 0 {
        add(MistakeKind::NoKit, format!("No kit with {} left, and no teammate had one.", money(left)));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player of team `side` with `equipment`, and cash `start` → `left`.
    fn player(steamid: u64, side: &str, equipment: i32, start: i32, left: i32) -> RoundPlayer {
        RoundPlayer {
            steamid,
            side: side.into(),
            equipment,
            loadout: Some(Loadout {
                money_start: Some(start),
                money_left: left,
                armor: equipment >= SEMI_ECO,
                grenades: i32::from(equipment >= FULL_BUY) * 2,
                primary: (equipment >= FORCE).then(|| "ak47".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Me (1) and four teammates, against five full-buying CTs.
    fn round(number: i32, me: RoundPlayer, mates: [i32; 4], winner: &str) -> RoundInfo {
        let mut players = vec![me];
        players.extend(mates.iter().enumerate().map(|(i, &e)| player(2 + i as u64, "T", e, e, 0)));
        players.extend((0..5).map(|i| player(10 + i, "CT", 4500, 4500, 0)));
        RoundInfo { number, winner: winner.into(), players, ..Default::default() }
    }

    fn only(r: RoundInfo) -> RoundBuy {
        let t = Timeline { rounds: vec![r], ..Default::default() };
        rounds(&t, 1).expect("buys recorded").remove(0)
    }

    fn kinds(r: &RoundBuy) -> Vec<MistakeKind> {
        r.mistakes.iter().map(|m| m.kind).collect()
    }

    #[test]
    fn buys_go_by_equipment_value() {
        assert_eq!(Buy::of_value(200), Buy::Eco);
        assert_eq!(Buy::of_value(999), Buy::Eco);
        assert_eq!(Buy::of_value(1350), Buy::SemiEco, "a Deagle and kevlar");
        assert_eq!(Buy::of_value(2250), Buy::Force, "an MP9 and helmet");
        assert_eq!(Buy::of_value(3700), Buy::Full, "an AK-47 and helmet");
        assert_eq!(money(4750), "$4,750");
        assert_eq!(money(800), "$800");
        assert_eq!(money(12_500), "$12,500");
    }

    /// `round` with everyone on the starting money.
    fn pistol(mut r: RoundInfo) -> RoundInfo {
        r.players.iter_mut().for_each(|p| p.equipment = 800);
        r
    }

    #[test]
    fn halves_and_match_points_follow_mr12() {
        let f = Format { half: Some(HALF) };
        let numbered = |number| RoundInfo { number, players: vec![player(1, "T", 4000, 4000, 0)], ..Default::default() };
        assert!(f.is_pistol(&numbered(1)) && f.is_pistol(&numbered(13)) && !f.is_pistol(&numbered(25)));
        let ends = [12, 24, 27, 30].map(|n| f.is_half_end(n));
        assert_eq!(ends, [true; 4]);
        assert!(!f.is_half_end(13) && !f.is_half_end(26));
        let to_win = [5, 24, 25, 30, 31].map(|n| f.rounds_to_win(n));
        assert_eq!(to_win, [13, 13, 16, 16, 19].map(Some));
    }

    #[test]
    fn the_half_is_where_the_teams_swap_sides() {
        // Wingman: 8 rounds a half, the second starting with a pistol round.
        let swapped = |mut r: RoundInfo| {
            r.players.iter_mut().for_each(|p| p.side = if p.side == "T" { "CT".into() } else { "T".into() });
            r
        };
        let me = || player(1, "T", 4000, 4000, 0);
        let mut rounds = vec![pistol(round(1, me(), [800; 4], "T"))];
        rounds.extend((2..=8).map(|n| round(n, me(), [4000; 4], "T")));
        rounds.push(swapped(pistol(round(9, me(), [800; 4], "T"))));
        rounds.push(swapped(round(10, me(), [4000; 4], "T")));
        let t = Timeline { rounds, ..Default::default() };
        let f = Format::of(&t);
        assert_eq!(f, Format { half: Some(8) });
        assert!(f.is_half_end(8) && f.is_pistol(&t.rounds[8]) && !f.is_pistol(&t.rounds[9]));
        assert_eq!(f.rounds_to_win(5), Some(9));
        // No swap seen: Premier's halves.
        assert_eq!(Format::of(&Timeline { rounds: t.rounds[..8].to_vec(), ..Default::default() }), Format { half: Some(HALF) });
    }

    #[test]
    fn a_demo_that_missed_the_start_trusts_no_round_number() {
        // The demo's round 1 is the match's round 2: a full buy, not a pistol round.
        let mut rounds = vec![round(1, player(1, "T", 4400, 7000, 2600), [4000, 4000, 4000, 1500], "T")];
        rounds.extend((2..=12).map(|n| round(n, player(1, "T", 4400, 7000, 2600), [4000, 4000, 4000, 1500], "T")));
        rounds.push(pistol(round(13, player(1, "T", 800, 800, 0), [800; 4], "T")));
        let t = Timeline { rounds, ..Default::default() };
        assert_eq!(Format::of(&t), Format { half: None });
        let buys = rounds_of(&t);
        assert_eq!(buys[0].buy, Buy::Full, "round 1 isn't taken for a pistol round");
        assert!(buys[11].mistakes.is_empty(), "the half's end isn't known");
        assert_eq!(buys[12].buy, Buy::Pistol, "a round on the starting money is one");
    }

    fn rounds_of(t: &Timeline) -> Vec<RoundBuy> {
        super::rounds(t, 1).expect("buys recorded")
    }

    #[test]
    fn a_round_knows_the_team_and_enemy_buys() {
        let r = only(round(5, player(1, "T", 4100, 4500, 400), [4000, 3900, 2400, 800], "T"));
        assert_eq!((r.buy, r.team, r.enemy, r.won), (Buy::Full, Buy::Force, Buy::Full, true), "the team's average is $3,040");
        assert_eq!(r.spent, Some(4100));
        assert!(r.mistakes.is_empty(), "{:?}", r.mistakes);

        let pistol = only(round(13, player(1, "T", 200, 800, 800), [850; 4], "CT"));
        assert_eq!((pistol.buy, pistol.team, pistol.enemy, pistol.won), (Buy::Pistol, Buy::Pistol, Buy::Pistol, false));
        assert!(pistol.mistakes.is_empty(), "no mistakes judged on pistol rounds");
    }

    #[test]
    fn saving_while_the_team_buys_is_a_mistake() {
        let r = only(round(6, player(1, "T", 200, 4300, 4300), [4000, 4100, 3900, 900], "CT"));
        assert_eq!(kinds(&r), [MistakeKind::DidNotBuy]);
        assert_eq!(r.mistakes[0].detail, "Saved $4,300 while 3 teammates bought full.");
        // Without the money for it, saving is right.
        let broke = only(round(6, player(1, "T", 200, 2000, 2000), [4000, 4100, 3900, 900], "CT"));
        assert!(broke.mistakes.is_empty());
    }

    #[test]
    fn buying_alone_is_a_mistake_unless_money_is_left() {
        let alone = only(round(6, player(1, "T", 3500, 3700, 200), [400, 200, 600, 2400], "CT"));
        assert_eq!(kinds(&alone), [MistakeKind::BoughtAlone]);
        let rich = only(round(6, player(1, "T", 3500, 9000, 5500), [400, 200, 600, 2400], "CT"));
        assert!(rich.mistakes.is_empty(), "still has a full buy left for next round");
        let kept = only(round(6, player(1, "T", 3900, 600, 300), [400, 200, 600, 2400], "CT"));
        assert!(kept.mistakes.is_empty(), "kept the gun from the round before: nothing spent");
        // Armor and a pistol is saving too.
        let semi = only(round(6, player(1, "T", 3500, 3700, 200), [1200, 1200, 1200, 2400], "CT"));
        assert_eq!(kinds(&semi), [MistakeKind::BoughtAlone]);
        assert_eq!(semi.mistakes[0].detail, "Spent $3,500 while 3 teammates saved, leaving $200 for the round they buy.");
    }

    #[test]
    fn money_left_before_a_reset_is_wasted() {
        // A teammate on $1,500 could have had a rifle dropped.
        let r = only(round(12, player(1, "T", 4400, 7000, 2600), [4000, 4000, 4000, 1500], "T"));
        assert_eq!(kinds(&r), [MistakeKind::KeptMoney]);
        assert!(r.mistakes[0].detail.contains("$2,600"));
        assert!(only(round(11, player(1, "T", 4400, 7000, 2600), [4000, 4000, 4000, 1500], "T")).mistakes.is_empty());
        // With every grenade and the whole team on a full buy, nothing was left to buy.
        let mut stocked = round(12, player(1, "T", 5800, 7000, 2600), [4000; 4], "T");
        stocked.players[0].loadout.as_mut().expect("loadout").grenades = MAX_GRENADES;
        assert!(only(stocked).mistakes.is_empty());
        // Rich, but only a grenade short: two grenades' worth of cash doesn't count.
        let mut rich = round(12, player(1, "T", 5500, 14_000, 9000), [4000; 4], "T");
        rich.players[0].loadout.as_mut().expect("loadout").grenades = MAX_GRENADES - 1;
        assert!(only(rich).mistakes.is_empty(), "only a grenade was left to buy");
    }

    #[test]
    fn saving_on_the_enemys_match_point_is_a_mistake() {
        // The CTs win the first 12 rounds and lose the next two: they are on match point from round 13.
        let winner = |n| if n <= 12 { "CT" } else { "T" };
        let mut rounds: Vec<RoundInfo> = (1..=14).map(|n| round(n, player(1, "T", 4000, 4000, 0), [4000; 4], winner(n))).collect();
        rounds[0] = pistol(rounds[0].clone());
        rounds[12] = pistol(rounds[12].clone());
        rounds.push(round(15, player(1, "T", 1200, 4000, 2800), [1000, 900, 800, 1000], "CT"));
        let t = Timeline { rounds, ..Default::default() };
        let buys = super::rounds(&t, 1).expect("buys");
        assert_eq!(kinds(&buys[14]), [MistakeKind::KeptMoney]);
        assert!(buys[14].mistakes[0].detail.contains("match point"));
        assert!(buys[..14].iter().all(|r| r.mistakes.is_empty()));
    }

    #[test]
    fn small_mistakes_come_with_the_buy() {
        let mut me = player(1, "CT", 3900, 6000, 2100);
        let l = me.loadout.as_mut().expect("loadout");
        (l.armor, l.grenades) = (false, 0);
        let mut r = round(8, me, [4000; 4], "T");
        for p in &mut r.players {
            if p.side == "T" {
                p.side = "CT".into();
            } else if p.steamid != 1 {
                p.side = "T".into();
            }
        }
        let r = only(r);
        assert_eq!(kinds(&r), [MistakeKind::NoArmor, MistakeKind::NoUtility, MistakeKind::NoKit]);
        assert_eq!(r.mistakes[0].detail, "Played the AK-47 without armor and kept $2,100.");
        assert!(r.mistakes[2].detail.contains("no teammate"));
    }

    #[test]
    fn old_timelines_have_no_buys() {
        let mut r = round(3, player(1, "T", 4000, 4000, 0), [4000; 4], "T");
        r.players.iter_mut().for_each(|p| p.loadout = None);
        assert_eq!(rounds(&Timeline { rounds: vec![r], ..Default::default() }, 1), None);
    }

    #[test]
    fn stats_add_up_by_round() {
        let mut s = BuyStats::default();
        let won = only(round(5, player(1, "T", 4100, 4500, 400), [4000; 4], "T"));
        s.add(&RoundBuy { kills: 2, damage: 150, ..won.clone() });
        s.add(&RoundBuy { won: false, died: true, damage: 50, ..won });
        assert_eq!((s.win_rate(), s.kills_per_round(), s.adr(), s.survival()), (Some(50.0), Some(1.0), Some(100.0), Some(50.0)));
        assert_eq!(BuyStats::default().win_rate(), None);
    }
}
