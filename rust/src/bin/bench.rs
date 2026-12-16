//! Simulation-speed bench: full headless matches, 8 TwoTrick AI players by
//! default with maximally spread unit pairs (all shoppable types used with
//! minimal repeats), mirroring the C# MicroAutoChess.Sweep loop's seeds and
//! default params.
//! Usage: microautochess-bench [--seeds N] [--seed-base B] [--players P]

use std::rc::Rc;
use std::time::Instant;

use microautochess::headless::HeadlessMatch;
use microautochess::params::GameParams;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |key: &str, fallback: i32| -> i32 {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(fallback)
    };
    let seeds = get("--seeds", 100);
    let seed_base = get("--seed-base", 1000);
    let players = get("--players", 8);

    let params = Rc::new(GameParams::default());
    let max_rounds = params.max_rounds;

    // One warmup match (untimed) so lazy/static init is out of the timing.
    let mut warm = HeadlessMatch::create_spread_twotrick_field(players, params.clone(), Some(seed_base - 1));
    warm.run_to_completion(max_rounds).expect("warmup match");

    let start = Instant::now();
    let mut total_rounds = 0usize;
    for s in 0..seeds {
        let mut m = HeadlessMatch::create_spread_twotrick_field(players, params.clone(), Some(seed_base + s));
        m.run_to_completion(max_rounds).expect("match completes");
        total_rounds += m.history.len();
    }
    let elapsed = start.elapsed();

    println!(
        "BENCH matches={seeds} players={players} rounds={total_rounds} elapsed_ms={:.3} matches_per_sec={:.2} rounds_per_sec={:.1}",
        elapsed.as_secs_f64() * 1000.0,
        seeds as f64 / elapsed.as_secs_f64(),
        total_rounds as f64 / elapsed.as_secs_f64(),
    );
}
