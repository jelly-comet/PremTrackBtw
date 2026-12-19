//! The CS2 console command that plays a demo from a given moment, watching
//! through one player's eyes: `playdemo <file> start=<tick>` starts at a
//! tick and `spec_lock_to_accountid` keeps the camera on one player.

use std::path::Path;

/// SteamID64 of account ID 0.
const STEAMID64_BASE: u64 = 76_561_197_960_265_728;
/// Start this long before the moment, so the player gets their bearings.
pub const LEAD_IN_SECONDS: f32 = 2.0;

/// The console command that plays `demo` from `tick`, following `steamid` if given.
pub fn console_command(demo: &Path, tick: i32, steamid: Option<u64>) -> String {
    let mut out = Vec::new();
    if let Some(account) = steamid.and_then(|s| s.checked_sub(STEAMID64_BASE)) {
        out.push(format!("spec_lock_to_accountid {account}"));
    }
    out.push(format!("playdemo {} start={}", quoted(&demo.to_string_lossy()), tick.max(0)));
    out.join("; ")
}

fn quoted(path: &str) -> String {
    if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_locks_onto_the_player_then_plays_from_the_tick() {
        let demo = Path::new("/home/me/demos/match.dem");
        assert_eq!(
            console_command(demo, 41_000, Some(76_561_197_960_265_728 + 1234)),
            "spec_lock_to_accountid 1234; playdemo /home/me/demos/match.dem start=41000"
        );
        assert_eq!(console_command(Path::new("/my demos/a.dem"), -5, None), "playdemo \"/my demos/a.dem\" start=0");
    }
}
