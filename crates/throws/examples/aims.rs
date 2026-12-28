//! Where a standing smoke lands for many aims around one:
//! `aims CSGO_FOLDER MAP X Y Z PITCH YAW AROUND STEP TARGET_X TARGET_Y TARGET_Z`.
//! Prints a row for each pitch: `#` within 40 units of the target, `.` elsewhere.
use anyhow::Result;
use cs2_throws::flight::Kind;
use cs2_throws::ground::Ground;
use cs2_throws::release::Technique;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n: Vec<f64> = args[2..].iter().map(|a| a.parse()).collect::<Result<_, _>>()?;
    let ground = Ground::load(args[0].as_ref(), &args[1])?;
    let (feet, around, step) = ([n[0], n[1], n[2]], n[5], n[6]);
    let dip = ground.dip(feet);
    let steps = (around / step).round() as i32;
    let mut hits = 0;
    println!("across: yaw {:.2} to {:.2}, {step} apart", n[4] - around, n[4] + around);
    for i in -steps..=steps {
        let pitch = n[3] + f64::from(i) * step;
        let row: String = (-steps..=steps)
            .map(|j| {
                let t = Technique::Stand.thrower(feet, dip, pitch, n[4] + f64::from(j) * step);
                let hit = ground.throw(&t, 1.0, Kind::Smoke).is_some_and(|l| (0..3).map(|k| (l.at[k] - n[7 + k]).powi(2)).sum::<f64>() < 1600.0);
                hits += u32::from(hit);
                if hit { '#' } else { '.' }
            })
            .collect();
        println!("{pitch:7.2} {row}");
    }
    println!("{hits} of {} aims", (2 * steps + 1).pow(2));
    Ok(())
}
