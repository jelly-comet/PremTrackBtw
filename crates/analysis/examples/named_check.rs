//! Takes the players out of a demo's events and compares what `named` puts back:
//! `named_check DEMO...`.
use awpy::{EventDatasetSelection, Parser};

fn main() -> anyhow::Result<()> {
    for path in std::env::args().skip(1) {
        let parser = Parser::from_file(std::path::Path::new(&path))?;
        let selection = EventDatasetSelection { kills: true, shots: true, damages: true, ..Default::default() };
        let truth = parser.event_datasets_selected(selection)?;
        let mut bare = parser.event_datasets_selected(selection)?;
        for k in &mut bare.kills {
            (k.victim_steamid, k.attacker_steamid, k.assister_steamid, k.victim_x) = (None, None, None, None);
        }
        bare.damages.iter_mut().for_each(|d| (d.victim_steamid, d.attacker_steamid) = (None, None));
        bare.shots.iter_mut().for_each(|s| s.steamid = None);
        cs2_analysis::named::fill(&parser, &mut bare)?;
        let same = |a: Vec<bool>| format!("{} of {}", a.iter().filter(|x| **x).count(), a.len());
        let kills = bare.kills.iter().zip(&truth.kills).map(|(a, b)| (a.victim_steamid, a.attacker_steamid, a.victim_x) == (b.victim_steamid, b.attacker_steamid, b.victim_x));
        let hits = bare.damages.iter().zip(&truth.damages).map(|(a, b)| (a.victim_steamid, a.attacker_steamid) == (b.victim_steamid, b.attacker_steamid));
        let shots = bare.shots.iter().zip(&truth.shots).map(|(a, b)| a.steamid == b.steamid);
        println!("kills {}, hits {}, shots {}", same(kills.collect()), same(hits.collect()), same(shots.collect()));
    }
    Ok(())
}
