//! Each player's matchmaking rank, which the game writes into the demo: the
//! rating going into the match, and what a win, a loss or a tie will make it.
//! The same pass reads each player's crosshair code.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use awpy::Parser;
use serde::{Deserialize, Serialize};

use crate::MatchResult;
use crate::engagements::CONTROLLER;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rank {
    /// The game's rank type: [`Rank::PREMIER`] for a Premier rating, others
    /// for the per-map Competitive and Wingman skill groups (1–18).
    pub kind: i32,
    /// Going into the match; 0 while unranked.
    pub before: i32,
    /// What the game predicted for the result the match had, when it did.
    pub after: Option<i32>,
    /// Matches won in this mode before this one; in Premier, this season.
    pub wins: i32,
    /// From a Premier season before the player's latest one, whose ratings
    /// say nothing about this one's. Not in the demo: the match database
    /// sets it as it reads matches (see [`season_start`]).
    #[serde(skip)]
    pub earlier_season: bool,
}

/// Where a player stands in Premier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Rated(i32),
    /// No rating yet this season, with this many of the
    /// [`Rank::PLACEMENT_WINS`] it takes.
    Placement(i32),
    /// The last of those wins: there is a rating, but only the next match's
    /// demo says which.
    Placed,
    /// Too long without a match: the rating is gone until the next win.
    Expired,
    /// That win: the rating is back, but only the next match's demo says
    /// which it is.
    Back,
}

/// Where the latest Premier season starts in a player's `ranks`, oldest
/// first: the wins count from 0 again. That needs no list of dates, but
/// misses a season with hardly a match saved from the one before.
pub fn season_start(ranks: &[Rank]) -> usize {
    let (mut start, mut last) = (0, 0);
    // The start a drop took the place of and the wins before it, until the
    // next rank says whether it was a season's.
    let mut dropped: Option<(usize, i32)> = None;
    for (i, r) in ranks.iter().enumerate() {
        if r.kind != Rank::PREMIER || !r.wins_known() {
            continue;
        }
        if let Some((before, wins)) = dropped.take()
            && wins >= Rank::PLACEMENT_WINS
            && r.wins >= wins
        {
            // Right back where they were: that match was out of order (an
            // imported demo goes by its file's date), not a new season's.
            start = before;
        } else if r.wins + 1 < last && (r.wins < Rank::PLACEMENT_WINS || r.wins < last / 2) {
            // Not just any drop: one win less may be a match the game took back.
            dropped = Some((start, last));
            start = i;
        }
        last = r.wins;
    }
    start
}

impl Rank {
    pub const PREMIER: i32 = 11;
    /// Wins it takes to get a rating in a new season.
    pub const PLACEMENT_WINS: i32 = 10;

    /// Some players have a prediction but neither a rating nor a win: those
    /// two weren't in the demo, for nobody in placement has a prediction.
    fn wins_known(&self) -> bool {
        self.before > 0 || self.wins > 0 || self.after.is_none()
    }

    /// Where the player stood in Premier going into the match.
    pub fn standing_before(&self) -> Option<Standing> {
        if self.kind != Rank::PREMIER || !self.wins_known() {
            return None;
        }
        Some(match (self.before, self.wins) {
            (rating, _) if rating > 0 => Standing::Rated(rating),
            (_, wins) if wins < Rank::PLACEMENT_WINS => Standing::Placement(wins),
            _ => Standing::Expired,
        })
    }

    /// Where the match, with this `result`, left the player in Premier. The
    /// win that brings a rating doesn't say which: `next`, the player's rank
    /// in the match after it, does when it is of the same season.
    pub fn standing_after(&self, result: MatchResult, next: Option<Rank>) -> Option<Standing> {
        if let Some(rating) = self.premier() {
            return Some(Standing::Rated(rating));
        }
        let before = self.standing_before()?;
        if result != MatchResult::Win {
            return Some(before);
        }
        let brought = next.filter(|next| next.earlier_season == self.earlier_season).and_then(|next| next.premier_before());
        Some(match before {
            Standing::Placement(wins) if wins + 1 < Rank::PLACEMENT_WINS => Standing::Placement(wins + 1),
            Standing::Placement(_) => brought.map_or(Standing::Placed, Standing::Rated),
            Standing::Expired => brought.map_or(Standing::Back, Standing::Rated),
            standing => standing,
        })
    }

    /// The Premier rating after the match, or going into it when the game
    /// predicted nothing.
    pub fn premier(&self) -> Option<i32> {
        (self.kind == Rank::PREMIER).then_some(self.after.unwrap_or(self.before)).filter(|r| *r > 0)
    }

    /// The same, unless it is from an earlier season: ratings start over with
    /// every season, so pooling or comparing them across seasons says nothing.
    pub fn premier_this_season(&self) -> Option<i32> {
        self.premier().filter(|_| !self.earlier_season)
    }

    /// The Premier rating going into the match, when the player had one.
    pub fn premier_before(&self) -> Option<i32> {
        (self.kind == Rank::PREMIER && self.before > 0).then_some(self.before)
    }

    /// Rating won or lost in the match.
    pub fn change(&self) -> Option<i32> {
        self.after.filter(|_| self.before > 0).map(|after| after - self.before)
    }
}

/// What a player's controller says about their rank.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Networked {
    kind: i32,
    rank: i32,
    wins: i32,
    /// After a win, a loss and a tie.
    predicted: [i32; 3],
}

impl Networked {
    pub fn rank(&self, result: MatchResult) -> Rank {
        let after = match result {
            MatchResult::Win => self.predicted[0],
            MatchResult::Loss => self.predicted[1],
            MatchResult::Tie => self.predicted[2],
        };
        Rank { kind: self.kind, before: self.rank, after: (after > 0).then_some(after), wins: self.wins, earlier_season: false }
    }
}

/// What the demo's player controllers say about each player, by SteamID64.
#[derive(Debug, Clone, Default)]
pub struct Controllers {
    /// The last rank the demo shows, leaving out players without a rank
    /// type (bots, and demos of unranked modes).
    pub ranks: HashMap<u64, Networked>,
    /// The crosshair share code the player had last in the match.
    pub crosshairs: HashMap<u64, String>,
}

impl Controllers {
    /// Add what a later part of the demo says, which wins.
    pub(crate) fn extend(&mut self, later: Controllers) {
        self.ranks.extend(later.ranks);
        self.crosshairs.extend(later.crosshairs);
    }
}

/// Picks up ranks and crosshair codes along a pass over the demo that
/// decodes [`CONTROLLER`].
#[derive(Default)]
pub(crate) struct Reader {
    keys: Option<[Option<u64>; 8]>,
    pub(crate) out: Controllers,
}

impl Reader {
    /// Read the controllers as they are at this tick.
    pub(crate) fn observe(&mut self, ctx: &awpy::Context) {
        let k = self.keys.get_or_insert_with(|| {
            let key = |name: &str| ctx.serializers().get(CONTROLLER).and_then(|s| s.resolve_field_key(name));
            [
                key("m_steamID"),
                key("m_iCompetitiveRankType"),
                key("m_iCompetitiveRanking"),
                key("m_iCompetitiveWins"),
                key("m_iCompetitiveRankingPredicted_Win"),
                key("m_iCompetitiveRankingPredicted_Loss"),
                key("m_iCompetitiveRankingPredicted_Tie"),
                key("m_szCrosshairCodes"),
            ]
        });
        let out = &mut self.out;
        for (_, e) in ctx.entities().iter() {
            if e.class_name.as_ref() != CONTROLLER {
                continue;
            }
            let Some(steamid) = e.get_u64(k[0]).filter(|id| *id != 0) else { continue };
            let n = |i: usize| e.get_i64(k[i]) as i32;
            if n(1) > 0 {
                out.ranks.insert(steamid, Networked { kind: n(1), rank: n(2), wins: n(3), predicted: [n(4), n(5), n(6)] });
            }
            if let Some(code) = e.get_str(k[7]).ok().flatten().filter(|c| !c.is_empty())
                && out.crosshairs.get(&steamid).is_none_or(|c| c != code)
            {
                out.crosshairs.insert(steamid, code.to_string());
            }
        }
    }
}

/// Read every player's rank and crosshair code from their controller, in a
/// pass of its own. [`crate::engagements::positions`] reads them along the way.
pub fn read(parser: &Parser) -> Result<Controllers> {
    let classes: HashSet<&str> = [CONTROLLER].into();
    let mut reader = Reader::default();
    parser.run_to_end_filtered(&classes, |ctx| reader.observe(ctx))?;
    Ok(reader.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_picks_the_rating_after() {
        let n = Networked { kind: Rank::PREMIER, rank: 15974, wins: 92, predicted: [16338, 15612, 15915] };
        let won = n.rank(MatchResult::Win);
        assert_eq!((won.before, won.after, won.premier(), won.change()), (15974, Some(16338), Some(16338), Some(364)));
        assert_eq!(n.rank(MatchResult::Loss).change(), Some(-362));
        // Unranked: no rating yet, and none predicted.
        let unranked = Networked { kind: Rank::PREMIER, ..Default::default() }.rank(MatchResult::Win);
        assert_eq!((unranked.premier(), unranked.change()), (None, None));
        // A Competitive skill group is not a Premier rating.
        assert_eq!(Networked { kind: 12, rank: 9, ..Default::default() }.rank(MatchResult::Tie).premier(), None);
    }

    fn premier(before: i32, after: Option<i32>, wins: i32) -> Rank {
        Rank { kind: Rank::PREMIER, before, after, wins, ..Default::default() }
    }

    #[test]
    fn no_rating_is_a_placement_or_an_expired_one() {
        use MatchResult::{Loss, Win};
        let rated = premier(15000, Some(15300), 40);
        assert_eq!(rated.standing_before(), Some(Standing::Rated(15000)));
        assert_eq!(rated.standing_after(Win, None), Some(Standing::Rated(15300)));
        let placing = premier(0, None, 3);
        assert_eq!(placing.standing_before(), Some(Standing::Placement(3)));
        assert_eq!(placing.standing_after(Loss, None), Some(Standing::Placement(3)));
        assert_eq!(placing.standing_after(Win, None), Some(Standing::Placement(4)));
        assert_eq!(premier(0, None, 9).standing_after(Win, None), Some(Standing::Placed));
        let expired = premier(0, None, 10);
        assert_eq!(expired.standing_before(), Some(Standing::Expired));
        assert_eq!(expired.standing_after(Loss, None), Some(Standing::Expired));
        assert_eq!(expired.standing_after(Win, None), Some(Standing::Back));
        // Without its wins, a rank only tells the rating after the match.
        let unknown = premier(0, Some(12498), 0);
        assert_eq!((unknown.standing_before(), unknown.standing_after(Win, None)), (None, Some(Standing::Rated(12498))));
        assert_eq!(Rank { kind: 12, before: 7, ..Default::default() }.standing_before(), None);
    }

    #[test]
    fn the_next_match_says_which_rating_a_win_brought() {
        use MatchResult::{Loss, Win};
        let earlier = |rank| Rank { earlier_season: true, ..rank };
        let tenth = premier(0, None, 9);
        assert_eq!(tenth.standing_after(Win, Some(premier(14_000, None, 10))), Some(Standing::Rated(14_000)));
        assert_eq!(tenth.standing_after(Loss, Some(premier(0, None, 9))), Some(Standing::Placement(9)));
        let back = earlier(premier(0, None, 30));
        assert_eq!(back.standing_after(Win, Some(earlier(premier(15_000, None, 31)))), Some(Standing::Rated(15_000)));
        // Not the rating of another season.
        assert_eq!(back.standing_after(Win, Some(premier(14_000, None, 10))), Some(Standing::Back));
    }

    #[test]
    fn a_season_starts_where_the_wins_do() {
        let rated = |wins| premier(15000, Some(15300), wins);
        let one = [rated(91), rated(92), rated(92)];
        assert_eq!(season_start(&[]), 0);
        assert_eq!(season_start(&one), 0);
        let next = [&one[..], &[premier(0, None, 0), premier(0, None, 1)]].concat();
        assert_eq!(season_start(&next), 3);
        // The first saved match of the season is past the placements.
        assert_eq!(season_start(&[&one[..], &[rated(15), rated(16)]].concat()), 3);
        // The latest of several.
        assert_eq!(season_start(&[&next[..], &[rated(12), premier(0, None, 2)]].concat()), 6);
        // Neither a win taken back, nor other modes, nor missing wins.
        let other = Rank { kind: 12, before: 7, wins: 3, ..Default::default() };
        assert_eq!(season_start(&[rated(92), rated(91), other, premier(0, Some(12498), 0), rated(93)]), 0);
        // Nor a win taken back during the placements or right after them.
        assert_eq!(season_start(&[premier(0, None, 5), premier(0, None, 4), premier(0, None, 5)]), 0);
        assert_eq!(season_start(&[premier(0, None, 9), rated(10), rated(9), rated(10)]), 0);
        // Nor a match out of order.
        assert_eq!(season_start(&[rated(40), rated(12), rated(41), rated(42)]), 0);
        // A season of few wins is still one when the next has more.
        assert_eq!(season_start(&[premier(0, None, 3), premier(0, None, 0), premier(0, None, 5)]), 1);
    }
}
