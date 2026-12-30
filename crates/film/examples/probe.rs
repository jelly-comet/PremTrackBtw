use cs2_film::world::*;
fn main() {
    let w = World::read(std::env::args().nth(1).unwrap().as_ref()).unwrap();
    let demo = cs2_analysis::replay::Demo::open(std::env::args().nth(2).unwrap().as_ref()).unwrap();
    println!("tris {}", w.triangles.len());
    let r = demo.round(5).unwrap();
    let mut ways = vec![];
    for i in 0..64 { let z = 1.0 - (i as f32 + 0.5) / 32.0; let a = i as f32 * 2.399963; let q=(1.0-z*z).sqrt(); ways.push([q*a.cos(), q*a.sin(), z]); }
    let vote = |p: V3| { let (mut f, mut b, mut o) = (0,0,0); for way in &ways { match w.ray(p, *way, 1e5) { None => o+=1, Some(s) => { let [a,bb,c]=w.corners(s.triangle); let n = cross(sub(bb,a),sub(c,a)); if dot(n,*way) < 0.0 {f+=1} else {b+=1} } } } (f,b,o) };
    let mut worst=(0,0,0); let (mut roof, mut n, mut sum, mut near)=(0,0,[0;3],vec![]);
    for f in r.frames.iter().step_by(40) { for s in &f.states { let p=[s.x,s.y,s.z+60.0]; let v=vote(p); if v.1>worst.1{worst=v;} sum[0]+=v.0;sum[1]+=v.1;sum[2]+=v.2; n+=1; if w.ray(p,[0.0,0.0,1.0],1e5).is_some(){roof+=1} near.push(w.room(p,100.0)); } }
    near.sort_by(f32::total_cmp);
    println!("n {n} worst {worst:?} sum {sum:?} roofed {roof} room p0 {} p5 {} p50 {}", near[0], near[n/20], near[n/2]);
    // random points: vote histogram
    let mut h=[0;9]; let f=&r.frames[100].states;
    for i in 0..4000 { let s=&f[i%f.len()]; let k=i as f32; let p=[s.x+((k*12.9898).sin()*43758.5).fract()*600.0, s.y+((k*78.233).sin()*43758.5).fract()*600.0, s.z+60.0+((k*39.4).sin()*43758.5).fract()*200.0]; let v=vote(p); h[v.1*8/64]+=1; }
    println!("backface share histogram {h:?}");
}
