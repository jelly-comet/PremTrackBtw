fn main() -> anyhow::Result<()> {
    let start = std::time::Instant::now();
    let demo = cs2_analysis::replay::Demo::open(std::env::args().nth(1).unwrap().as_ref())?;
    println!("open {:?}", start.elapsed());
    let takes = cs2_film::take::Take::read_rounds(&demo, &[3, 8])?;
    println!("takes {:?}", start.elapsed());
    for t in &takes {
        let r = &t.replay;
        println!("round {} ticks {}..{} instants {} frames {} hits {} blinds {} places {:?}", r.round, r.first_tick, r.last_tick, t.instants.len(), r.frames.len(), t.hits.len(), t.blinded.len(), t.places);
        println!("{:?}", t.poses_at(f64::from(r.first_tick) + 700.5).first());
        println!("{:?}", r.states_at(f64::from(r.first_tick) + 700.5).first());
    }
    Ok(())
}
