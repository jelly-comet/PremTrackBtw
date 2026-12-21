//! CS2 match share codes (`CSGO-xxxxx-xxxxx-xxxxx-xxxxx-xxxxx`).
//!
//! A share code is a 144-bit number in base 57, least significant digit
//! first. Written as 18 big-endian bytes, it holds the match ID, outcome
//! (reservation) ID and token in that order, each little-endian.

use std::fmt;
use std::path::Path;

use anyhow::{Result, bail};
use num_bigint::BigUint;
use steam_vent_proto::protobuf::Message;

use crate::gc::MatchInfo;

const DICTIONARY: &[u8] = b"ABCDEFGHJKLMNOPQRSTUVWXYZabcdefhijkmnopqrstuvwxyz23456789";
const DIGITS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareCode {
    pub match_id: u64,
    pub outcome_id: u64,
    pub token: u16,
}

impl ShareCode {
    pub fn parse(code: &str) -> Result<Self> {
        let digits: Vec<u8> = code
            .trim()
            .trim_start_matches("CSGO")
            .bytes()
            .filter(|&b| b != b'-')
            .collect();
        if digits.len() != DIGITS {
            bail!("{code:?} is not a share code (expected CSGO-xxxxx-xxxxx-xxxxx-xxxxx-xxxxx)");
        }
        let mut n = BigUint::ZERO;
        for &c in digits.iter().rev() {
            let Some(value) = DICTIONARY.iter().position(|&d| d == c) else {
                bail!("{code:?} contains {:?}, which share codes never use", c as char);
            };
            n = n * 57u32 + value as u32;
        }
        let low64 = |n: &BigUint| n.iter_u64_digits().next().unwrap_or(0);
        let match_id = low64(&(&n >> 80u32)).swap_bytes();
        let outcome_id = low64(&(&n >> 16u32)).swap_bytes();
        let token = (low64(&n) as u16).swap_bytes();
        Ok(Self { match_id, outcome_id, token })
    }

    /// The code of a match, from its info: the match ID, the last round's
    /// reservation ID and the GOTV port's low 16 bits (the port is really a
    /// 32-bit token: the number at the end of the demo's file name).
    pub fn of_match(info: &MatchInfo) -> Option<Self> {
        let outcome_id = info.roundstatsall.iter().rev().find_map(|r| r.reservationid)?;
        let token = info.watchablematchinfo.as_ref()?.tv_port? as u16;
        Some(Self { match_id: info.matchid?, outcome_id, token })
    }

    /// The code of a downloaded Valve demo, from the `<demo>.info` saved
    /// next to it; `None` for demos without one (FACEIT, your own).
    pub fn of_demo(demo: &Path) -> Option<Self> {
        let mut info = demo.as_os_str().to_owned();
        info.push(".info");
        Self::of_match(&MatchInfo::parse_from_bytes(&std::fs::read(info).ok()?).ok()?)
    }
}

impl fmt::Display for ShareCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut n = BigUint::from(self.match_id.swap_bytes()) << 80u32
            | BigUint::from(self.outcome_id.swap_bytes()) << 16u32
            | BigUint::from(self.token.swap_bytes());
        let mut digits = String::with_capacity(DIGITS);
        for _ in 0..DIGITS {
            let d = (&n % 57u32).iter_u32_digits().next().unwrap_or(0) as usize;
            digits.push(DICTIONARY[d] as char);
            n /= 57u32;
        }
        write!(f, "CSGO")?;
        for chunk in digits.as_bytes().chunks(5) {
            write!(f, "-{}", std::str::from_utf8(chunk).unwrap_or_default())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The example from the widely used csgo-sharecode library.
    const EXAMPLE: &str = "CSGO-GADqf-jjyJ8-cSP2r-smZRo-TO2xK";

    #[test]
    fn decodes_known_example() {
        let code = ShareCode::parse(EXAMPLE).unwrap();
        assert_eq!(code.match_id, 3230642215713767580);
        assert_eq!(code.outcome_id, 3230647599455273103);
        assert_eq!(code.token, 55788);
    }

    #[test]
    fn encodes_back_to_the_same_code() {
        assert_eq!(ShareCode::parse(EXAMPLE).unwrap().to_string(), EXAMPLE);
        let ids = ShareCode { match_id: 3842710995680100754, outcome_id: 3842714680762040845, token: 273 };
        assert_eq!(ShareCode::parse(&ids.to_string()).unwrap(), ids);
    }

    #[test]
    fn builds_the_code_from_match_info() {
        use steam_vent_proto::csgo::cstrike15_gcmessages::CMsgGCCStrike15_v2_MatchmakingServerRoundStats as Round;
        // A real match: its demo is match730_003860560725143453705_0468679672.dem.
        let mut info = MatchInfo::new();
        info.set_matchid(3860555865387958474);
        for reservation in [1, 3860560725143453705] {
            let mut round = Round::new();
            round.set_reservationid(reservation);
            info.roundstatsall.push(round);
        }
        info.watchablematchinfo.mut_or_insert_default().set_tv_port(468679672);
        let code = ShareCode::of_match(&info).unwrap();
        assert_eq!(code.to_string(), "CSGO-yLax9-MsLw5-L2ed5-cMxVZ-NP7rN");
        info.watchablematchinfo.clear();
        assert_eq!(ShareCode::of_match(&info), None);
    }

    #[test]
    fn rejects_malformed_codes() {
        assert!(ShareCode::parse("CSGO-GADqf-jjyJ8").is_err());
        assert!(ShareCode::parse("CSGO-GADqf-jjyJ8-cSP2r-smZRo-TO2x0").is_err()); // '0' isn't used
    }
}
