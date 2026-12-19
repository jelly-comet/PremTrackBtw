//! CS2 console commands that play a demo from a given moment and follow one
//! player: `playdemo <file> start=<tick>` starts at a tick, and once the demo
//! is playing `spec_player <name>` puts the camera on that player. (Sent in
//! the same line as `playdemo`, it would run before the demo has loaded.)

use std::path::Path;

/// Start this long before the moment, so the player gets their bearings.
pub const LEAD_IN_SECONDS: f32 = 2.0;

/// The console command that plays `demo` from `tick`.
pub fn play_command(demo: &Path, tick: i32) -> String {
    format!("playdemo {} start={}", quoted(&demo.to_string_lossy()), tick.max(0))
}

/// The console command that watches the player called `name` in a playing demo.
pub fn follow_command(name: &str) -> String {
    // The console has no way to escape a quote inside quotes.
    format!("spec_player \"{}\"", name.replace('"', ""))
}

fn quoted(path: &str) -> String {
    if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_play_from_the_tick_and_follow_by_name() {
        let demo = Path::new("/home/me/demos/match.dem");
        assert_eq!(play_command(demo, 41_000), "playdemo /home/me/demos/match.dem start=41000");
        assert_eq!(play_command(Path::new("/my demos/a.dem"), -5), "playdemo \"/my demos/a.dem\" start=0");
        assert_eq!(follow_command("drunk555"), "spec_player \"drunk555\"");
        assert_eq!(follow_command("Antonius \"Lobatus\""), "spec_player \"Antonius Lobatus\"");
    }
}
