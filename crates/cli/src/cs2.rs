//! CS2 console commands that play a demo from a given moment and follow one
//! player: `playdemo <file> start=<tick>` starts at a tick, and once the demo
//! is playing `spec_player <name>` puts the camera on that player. (Sent in
//! the same line as `playdemo`, it would run before the demo has loaded.)

use std::path::Path;

use anyhow::{Result, bail};

/// Start this long before the moment, so the player gets their bearings.
pub const LEAD_IN_SECONDS: f32 = 2.0;

/// The console command that plays `demo` from `tick`.
///
/// The path is always quoted: outside quotes the console also splits at
/// `{}()':`, so at the colon of `C:\`. Backslashes are plain characters to it
/// and aren't escaped.
///
/// Fails for a path with a double quote or a line break in it: that would end
/// the quotes, and the console would run the rest of the name as commands.
pub fn play_command(demo: &Path, tick: i32) -> Result<String> {
    let path = demo.to_string_lossy();
    if path.contains(|c: char| c == '"' || c.is_control()) {
        bail!(
            "CS2's console can't open a demo with a double quote or a line break in its path. Rename the file or \
             folder, then run `prem-track-btw import --force` on it."
        );
    }
    Ok(format!("playdemo \"{path}\" start={}", tick.max(0)))
}

/// The console command that watches the player called `name` in a playing demo.
pub fn follow_command(name: &str) -> String {
    // The console has no way to escape a quote inside quotes.
    format!("spec_player \"{}\"", name.replace('"', ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_play_from_the_tick_and_follow_by_name() {
        let play = |demo: &str, tick| play_command(Path::new(demo), tick).unwrap();
        assert_eq!(play("/home/me/demos/match.dem", 41_000), "playdemo \"/home/me/demos/match.dem\" start=41000");
        assert_eq!(play("/my demos/a.dem", -5), "playdemo \"/my demos/a.dem\" start=0");
        assert_eq!(follow_command("drunk555"), "spec_player \"drunk555\"");
        assert_eq!(follow_command("Antonius \"Lobatus\""), "spec_player \"Antonius Lobatus\"");
        assert_eq!(play(r"C:\demos\a.dem", 0), r#"playdemo "C:\demos\a.dem" start=0"#);
    }

    #[test]
    fn a_path_cannot_add_commands() {
        assert!(play_command(Path::new("/demos/a\"; quit; \".dem"), 0).is_err());
        assert!(play_command(Path::new("/demos/a\nquit\n.dem"), 0).is_err());
        assert!(play_command(Path::new("/demos/it's; {fine}.dem"), 0).is_ok(), "plain characters inside quotes");
    }
}
