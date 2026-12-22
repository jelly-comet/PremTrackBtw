//! Every line that opens between two enemies in some demos, one row per
//! player, with how they stood and who won the fight: to check what the
//! angle metrics are worth.
//! usage: angles <maps dir> <demo.dem>... > contacts.tsv
use cs2_analysis::{angles, engagements, timeline};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    println!("demo\tmap\ttick\tplayer\tenemy\tholding\tpeeking\tmoving\tcrosshair_off\ton_screen\tother_enemies\tkill\tdeath");
    for path in &args[2..] {
        let p = awpy::Parser::from_file(std::path::Path::new(path))?;
        let map = p.file_header()?.map_name.unwrap_or_default();
        let Some(mesh) = engagements::load_mesh(std::path::Path::new(&args[1]), &map)? else { continue };
        let (frames, _) = engagements::frames(&p)?;
        let rounds = p.rounds()?;
        let live: Vec<(i32, i32)> = rounds
            .iter()
            .filter(|r| !r.is_knife_round)
            .map(|r| (timeline::live_tick(r), r.end_tick))
            .collect();
        let starts: Vec<i32> = rounds.iter().filter_map(|r| r.start_tick).collect();
        let smokes = engagements::smokes(&p.events_shared()?, &starts);
        let lines = engagements::lines(&frames, &mesh, &smokes, &live);
        let kills = p.kills()?;
        let demo = path.rsplit('/').next().unwrap_or(path);
        for c in angles::contacts(&lines, p.tickrate()) {
            // Ticks from the line opening to the kill, each way; -1 for none.
            let kill = |a: u64, v: u64| {
                let after = kills.iter().filter(|k| k.attacker_steamid == Some(a) && k.victim_steamid == Some(v) && k.tick >= c.tick);
                after.map(|k| k.tick - c.tick).min().unwrap_or(-1)
            };
            let o = c.opened;
            println!(
                "{demo}\t{map}\t{}\t{}\t{}\t{}\t{}\t{:?}\t{:.1}\t{}\t{}\t{}\t{}",
                c.tick, c.player, c.enemy, o.holding(), o.peeking, o.moving, o.crosshair_off, o.on_screen, o.other_enemies,
                kill(c.player, c.enemy), kill(c.enemy, c.player)
            );
        }
    }
    Ok(())
}
