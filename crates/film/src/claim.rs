//! What a sentence says about the match, in a form a program can check.

use serde::{Deserialize, Serialize};

/// One checkable fact. Players are Steam IDs, times are demo ticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "says", rename_all = "snake_case")]
pub enum Claim {
    Killed { round: i32, tick: i32, killer: u64, victim: u64 },
}
