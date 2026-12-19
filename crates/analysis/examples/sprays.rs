//! Prints each spray (4+ bullets) for players matching a name: weapon, bullet
//! count, and which bullets hit. usage: sprays <demo.dem> <name>
use cs2_analysis::weapons;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let p = awpy::Parser::from_file(std::path::Path::new(&a[1]))?;
    let ev = p.event_datasets()?;
    let who = |n: &Option<String>| n.as_deref().is_some_and(|n| n.to_lowercase().contains(&a[2].to_lowercase()));
    let mut shots: Vec<_> = ev.shots.iter().filter(|s| who(&s.name) && weapons::kind(&s.weapon) == weapons::Kind::Gun).collect();
    shots.sort_by_key(|s| s.tick);
    let dmg: Vec<_> = ev.damages.iter().filter(|d| who(&d.attacker_name) && weapons::kind(&d.weapon) == weapons::Kind::Gun).map(|d| d.tick).collect();
    let mut run: Vec<&awpy::Shot> = vec![];
    let flush = |run: &Vec<&awpy::Shot>| if run.len() >= 4 {
        let marks: String = run.iter().map(|s| if dmg.iter().any(|&t| t >= s.tick && t - s.tick <= 6) { 'X' } else { '.' }).collect();
        let gaps: Vec<i32> = run.windows(2).map(|w| w[1].tick - w[0].tick).collect();
        println!("{} {:>2} bullets {marks}  gaps {:?}", run[0].weapon, run.len(), gaps);
    };
    for s in shots {
        if run.last().is_some_and(|l| s.tick - l.tick > 16 || s.weapon != l.weapon) { flush(&run); run.clear(); }
        run.push(s);
    }
    flush(&run);
    println!("damage ticks: {}", dmg.len());
    Ok(())
}
