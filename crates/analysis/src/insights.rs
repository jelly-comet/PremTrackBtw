//! Turn a player's numbers into "what to work on" and "what went well".
//!
//! The thresholds are rough rules of thumb.

use crate::stats::PlayerStats;
use serde::{Deserialize, Serialize};

use crate::metrics::{pct, PlayerMetrics, GOOD_PLACEMENT_DEGREES, USEFUL_BLIND_SECONDS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Aim,
    Movement,
    Utility,
    Positioning,
    Impact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Improve,
    Strength,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Insight {
    pub area: Area,
    pub verdict: Verdict,
    pub message: String,
}

pub fn evaluate(s: &PlayerStats, m: &PlayerMetrics) -> Vec<Insight> {
    let mut out = Vec::new();
    let mut add = |area, verdict, message: String| out.push(Insight { area, verdict, message });
    use Area::*;
    use Verdict::*;
    let (aim, en, an, mv, ut, de) = (&m.aim, &m.engagements, &m.angles, &m.movement, &m.utility, &m.deaths);

    // ── Movement ──
    if mv.first_shots_checked >= 15 {
        if mv.moving_first_shot_pct > 25.0 {
            add(Movement, Improve, format!(
                "{:.0}% of your first shots were fired while still moving too fast to be accurate. \
                 Counter-strafe (tap the opposite key) so you are standing still when you click.",
                mv.moving_first_shot_pct
            ));
        } else if mv.moving_first_shot_pct < 10.0 {
            add(Movement, Strength, format!(
                "Clean counter-strafing: only {:.0}% of first shots were fired while moving.",
                mv.moving_first_shot_pct
            ));
        }
    }
    if mv.shots_checked >= 20 && mv.airborne_shot_pct > 3.0 {
        add(Movement, Improve, format!(
            "{} shots ({:.0}%) were fired mid-air, where every gun except a scout is wildly inaccurate.",
            mv.airborne_shots, mv.airborne_shot_pct
        ));
    }

    // ── Aim ──
    if aim.first_shots >= 15 && aim.first_shot_accuracy_pct < 25.0 {
        add(Aim, Improve, format!(
            "Only {:.0}% of your first bullets hit. Pre-aim the spots where enemies appear \
             so the first shot needs little or no flick.",
            aim.first_shot_accuracy_pct
        ));
    }
    if aim.bullet_hits >= 15 {
        if aim.head_hit_pct < 20.0 {
            add(Aim, Improve, format!(
                "{:.0}% of your hits landed on the head. Keep your crosshair at head height \
                 while moving around the map.",
                aim.head_hit_pct
            ));
        } else if aim.head_hit_pct > 35.0 {
            add(Aim, Strength, format!(
                "Strong crosshair placement: {:.0}% of your hits were headshots.",
                aim.head_hit_pct
            ));
        }
    }

    if aim.spray_shots >= 30 {
        if aim.spray_accuracy_pct < 15.0 {
            add(Aim, Improve, format!(
                "Only {:.0}% of your bullets after the 3rd in a spray hit. Practise the \
                 recoil pattern, or burst 3–4 shots and reset at range.",
                aim.spray_accuracy_pct
            ));
        } else if aim.spray_accuracy_pct > 35.0 {
            add(Aim, Strength, format!(
                "Good spray control: {:.0}% of bullets after the 3rd in a spray hit.",
                aim.spray_accuracy_pct
            ));
        }
    }

    // ── Engagements ──
    if en.sightings >= 15 {
        if en.crosshair_median_deg > 8.0 {
            add(Aim, Improve, format!(
                "When an enemy appeared, your crosshair was a median {:.1}° away from their head. \
                 Pre-aim the angles you clear so less flicking is needed.",
                en.crosshair_median_deg
            ));
        } else if en.crosshair_median_deg < 4.0 {
            add(Aim, Strength, format!(
                "Sharp crosshair placement: a median {:.1}° from the head when enemies appeared.",
                en.crosshair_median_deg
            ));
        }
        if en.crosshair_below_median_deg > 2.0 {
            add(Aim, Improve, format!(
                "Your crosshair tends to sit {:.1}° below head height when enemies appear. \
                 Raise it to head level, especially when walking up or down slopes and stairs.",
                en.crosshair_below_median_deg
            ));
        }
    }
    if an.holds >= 8 {
        let on = pct(an.holds_on_angle, an.holds);
        if on < 50.0 {
            add(Aim, Improve, format!(
                "Enemies stepped out {} times while you held still, and your crosshair was within {GOOD_PLACEMENT_DEGREES}° of \
                 their head in {on:.0}% of them. Aim at the edge they come round, at head height, and \
                 stay on it instead of looking between two spots.",
                an.holds
            ));
        } else if on >= 80.0 {
            add(Aim, Strength, format!(
                "You held your angles well: the crosshair was within {GOOD_PLACEMENT_DEGREES}° of the head in {on:.0}% of the \
                 {} times an enemy stepped out.",
                an.holds
            ));
        }
    }
    if an.peeks >= 12 {
        let on = pct(an.peeks_on_angle, an.peeks);
        if on < 35.0 {
            add(Aim, Improve, format!(
                "You stepped out on enemies {} times, with the crosshair within {GOOD_PLACEMENT_DEGREES}° of their head in {on:.0}% \
                 of them. Put it where they will be before you swing, so you only have to stop and shoot.",
                an.peeks
            ));
        } else if on >= 65.0 {
            add(Aim, Strength, format!(
                "Your peeks were ready to shoot: the crosshair was within {GOOD_PLACEMENT_DEGREES}° of the head in {on:.0}% of {}.",
                an.peeks
            ));
        }
    }
    if en.damaged >= 8 {
        if en.ttd_median_ms > 750.0 {
            add(Aim, Improve, format!(
                "Median {:.0} ms from seeing an enemy to damaging them. Better pre-aim and \
                 counter-strafing both cut this down.",
                en.ttd_median_ms
            ));
        } else if en.ttd_median_ms < 450.0 {
            add(Aim, Strength, format!(
                "Fast to damage: a median {:.0} ms from seeing an enemy to hitting them.",
                en.ttd_median_ms
            ));
        }
    }

    // ── Positioning ──
    if s.opening_deaths >= 3 && s.opening_deaths as f32 > 1.5 * s.opening_kills as f32 {
        add(Positioning, Improve, format!(
            "You died first in the round {} times and got the opening kill {} times. \
             Take early fights only with a teammate ready to trade, or hold an off-angle.",
            s.opening_deaths, s.opening_kills
        ));
    } else if s.opening_kills >= s.opening_deaths + 3 {
        add(Positioning, Strength, format!(
            "You won the opening duel {} times and lost it {} times.",
            s.opening_kills, s.opening_deaths
        ));
    }
    if de.deaths >= 8 && de.traded_pct < 30.0 {
        add(Positioning, Improve, format!(
            "Only {:.0}% of your deaths were traded. You often die where no teammate can \
             refrag: play closer to your team or take fights they can follow up.",
            de.traded_pct
        ));
    }
    if an.fights >= 15 {
        if pct(an.unwatched, an.fights) >= 15.0 {
            add(Positioning, Improve, format!(
                "{} of your {} fights began with an enemy who wasn't on your screen. Turn your back only on \
                 what a teammate watches or what you have cleared, and look into openings as you pass them.",
                an.unwatched, an.fights
            ));
        }
        if pct(an.exposed, an.fights) >= 20.0 {
            add(Positioning, Improve, format!(
                "{} of your {} fights began in view of two or more enemies. Stand where only one entrance \
                 sees you, and clear corners one at a time so you open one line at a time.",
                an.exposed, an.fights
            ));
        }
    }
    if de.while_blind >= 2 {
        add(Positioning, Improve, format!(
            "You died while flashed {} times. Turn away from flashes, or fall back when \
             you hear one coming.",
            de.while_blind
        ));
    }

    // ── Utility ──
    if ut.flashes_thrown >= 4 && ut.enemies_flashed_per_flash < 0.5 {
        add(Utility, Improve, format!(
            "Your flashes blinded {:.1} enemies on average. Learn a few pop-flashes for \
             the spots you take most.",
            ut.enemies_flashed_per_flash
        ));
    } else if ut.flashes_thrown >= 4 && ut.enemies_flashed_per_flash >= 1.0 {
        add(Utility, Strength, format!(
            "Effective flashes: {:.1} enemies blinded per flash ({} for at least {USEFUL_BLIND_SECONDS}s).",
            ut.enemies_flashed_per_flash, ut.enemies_flashed_long
        ));
    }
    if ut.teammates_flashed >= 3 {
        add(Utility, Improve, format!(
            "You flashed teammates {} times ({:.1}s of blindness). Call your flashes, \
             or throw them where teammates aren't looking.",
            ut.teammates_flashed, ut.team_blind_seconds
        ));
    }
    if s.rounds_played >= 10 && ut.grenades_per_round < 1.0 {
        add(Utility, Improve, format!(
            "You threw {:.1} grenades per round. Buying and using more utility makes \
             entries and retakes much easier.",
            ut.grenades_per_round
        ));
    }
    if de.deaths >= 5 && ut.unused_utility_per_death > 250.0 {
        add(Utility, Improve, format!(
            "You died holding ${:.0} of grenades on average (${} in total). \
             Use utility before taking a fight you might lose.",
            ut.unused_utility_per_death, ut.unused_utility_value
        ));
    }

    // ── Impact ──
    if s.rounds_played >= 10 {
        if s.adr >= 90.0 {
            add(Impact, Strength, format!("High impact: {:.0} damage per round.", s.adr));
        } else if s.adr < 65.0 {
            add(Impact, Improve, format!(
                "{:.0} damage per round is low. Look for more fights with a teammate \
                 or utility supporting you.",
                s.adr
            ));
        }
        if s.kast >= 75.0 {
            add(Impact, Strength, format!(
                "Consistent: you contributed (kill, assist, survived or traded) in {:.0}% of rounds.",
                s.kast
            ));
        }
    }

    out
}
