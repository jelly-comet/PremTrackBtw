//! Writes every command of a demo as fixed-size rows, to hold against another
//! reader, and says how long reading took. usage: inputs <demo.dem> [<out dir>]
use std::io::Write;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let start = std::time::Instant::now();
    let seats = cs2_analysis::inputs::read(std::path::Path::new(&a[1]))?;
    let commands: usize = seats.iter().map(|s| s.commands.len()).sum();
    let unread: u32 = seats.iter().map(|s| s.unread).sum();
    println!("{commands} commands, {unread} unread, {} players, {:.2?}", seats.len(), start.elapsed());
    let Some(dir) = a.get(2) else { return Ok(()) };
    let file = |name: &str| anyhow::Ok(std::io::BufWriter::new(std::fs::File::create(format!("{dir}/{name}"))?));
    let (mut commands, mut steps, mut moments) = (file("commands.f64")?, file("steps.f64")?, file("moments.f64")?);
    let write = |out: &mut std::io::BufWriter<std::fs::File>, row: &[f64]| row.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()));
    for s in &seats {
        for c in &s.commands {
            let at = [f64::from(s.slot), f64::from(c.tick)];
            let (st, mo) = (s.steps(c), s.moments(c));
            let row = [
                at[0], at[1], c.pitch.into(), c.yaw.into(), c.roll.into(), c.mouse_dx.into(), c.mouse_dy.into(),
                c.buttons[0] as f64, c.buttons[1] as f64, c.buttons[2] as f64, c.forward.into(), c.left.into(),
                c.impulse.into(), c.weapon_select.into(), c.left_hand.into(), c.server_turns.into(), (c.pawn & 0x3fff).into(),
                c.number.into(), c.client_tick.into(), c.attack.into(), st.len() as f64, mo.len() as f64,
            ];
            write(&mut commands, &row)?;
            for x in st {
                write(&mut steps, &[x.when.into(), x.button as f64, x.pressed.into(), x.forward.into(), x.left.into(), x.pitch.into(), x.yaw.into()])?;
            }
            for x in mo {
                write(&mut moments, &[
                    x.player_tick.into(), x.player_fraction.into(), x.render_tick.into(), x.render_fraction.into(),
                    x.pitch.into(), x.yaw.into(), x.roll.into(),
                ])?;
            }
        }
    }
    Ok(())
}
