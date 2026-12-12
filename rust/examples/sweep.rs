//! Behavioral-parity sweep: standard bot field over seeds, per-kind
//! placement/win-rate (mirrors csharp/MicroAutoChess.Sweep).
//! Usage: cargo run --example sweep -- [seeds] [seed_base] [players]

use std::collections::HashMap;
use std::rc::Rc;

use microautochess::headless::HeadlessMatch;
use microautochess::params::GameParams;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seeds: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed_base: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let players: i32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8);
    let gp = Rc::new(GameParams::default());

    let mut stats: HashMap<String, (i32, i32, i64)> = HashMap::new();
    let mut rounds_sum = 0usize;
    for s in 0..seeds {
        let seed = seed_base + s;
        let mut m = HeadlessMatch::create_standard_field(players, gp.clone(), Some(seed));
        let standings = m.run_to_completion(1000).expect("match completes");
        rounds_sum += m.history.len();
        let kind_of = |pid: i32| {
            m.seat_specs
                .iter()
                .find(|sp| sp.player_id == pid)
                .map(|sp| sp.kind.clone())
                .unwrap_or_default()
        };
        for (idx, pid) in standings.iter().enumerate() {
            let e = stats.entry(kind_of(*pid)).or_insert((0, 0, 0));
            e.0 += 1;
            if idx == 0 {
                e.1 += 1;
            }
            e.2 += (idx + 1) as i64;
        }
        println!("seed {seed}: standings={standings:?} rounds={}", m.history.len());
    }
    for kind in ["Random", "Focused", "OneTrick", "TwoTrick"] {
        if let Some((games, wins, placement_sum)) = stats.get(kind) {
            println!(
                "{kind:<10} games={games} wins={wins} winRate={:.3} meanPlacement={:.2}",
                *wins as f64 / *games as f64,
                *placement_sum as f64 / *games as f64
            );
        }
    }
    println!("avgRoundsPerMatch={:.1}", rounds_sum as f64 / seeds.max(1) as f64);
}
