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
    /// Matches won in this mode before this one.
    pub wins: i32,
}

impl Rank {
    pub const PREMIER: i32 = 11;

    /// The Premier rating after the match, or going into it when the game
    /// predicted nothing.
    pub fn premier(&self) -> Option<i32> {
        (self.kind == Rank::PREMIER).then_some(self.after.unwrap_or(self.before)).filter(|r| *r > 0)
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
        Rank { kind: self.kind, before: self.rank, after: (after > 0).then_some(after), wins: self.wins }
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

/// Read every player's rank and crosshair code from their controller.
pub fn read(parser: &Parser) -> Result<Controllers> {
    let classes: HashSet<&str> = [CONTROLLER].into();
    let mut keys = None;
    let mut out = Controllers::default();
    parser.run_to_end_filtered(&classes, |ctx| {
        let k = keys.get_or_insert_with(|| {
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
    })?;
    Ok(out)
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
}
