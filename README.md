# MicroAutoChess

## About
MicroAutoChess is a lightweight research environment and proof-of-concept for auto-battler style games, inspired by Teamfight Tactics and MicroRTS. The project provides a clean-room, deterministic, config-driven implementation for research and experiments in game AI, strategy, balance sweeps, and reinforcement learning.

## Current State
The live engine, interactive UIs, benchmark, and RL bridge host are written in **Rust** (`rust/`, crate `microautochess`) with canonical **Hydra YAML** configuration under `configs/conf/**` and a Python Gymnasium/MaskablePPO RL harness under `rl/`.

Implemented systems include:
- 8-player (configurable 2–8) auto-battler match loop with shared finite shop bag, rerolls, shop locking, player XP/levels, 3-copy star-ups (including full-bench star-up purchases), bench/board swaps, and elimination standings.
- Carousel draft rounds, PvE monster rounds with per-player component bags, and PvP matchmaking with ghost pairings.
- Config-backed registries (auto-discovered from `configs/conf/game/**` at build time and overridable via YAML/JSON at runtime): 15 default units (9 shoppable + 6 PvE monsters, plus 79 playable roster units under `configs/conf/game/units/19_2/` via the `19_2` overlay), 90 configurable spells (with spell-attached passives and live caster-scaled descriptions), 10 default traits (plus 34 `19_2` overlay traits), 44 items (8 basic components + 36 combined recipes with cause/effect triggers), and 6 combat roles.
- Deterministic combat simulation (`DeterministicRandom`), mid-combat and prep-phase state forking, headless match execution (`HeadlessMatch`), serializable observation/action DTOs, JSONL replay recording/verification, and heuristic baseline bots (`Random`, `Focused`, `OneTrick`, `TwoTrick`, `DtoAgent`).
- Playable egui desktop UIs for PvE (`microautochess-pve-ui`) and hotseat/AI PvP (`microautochess-pvp-ui`), plus a simulation benchmark (`microautochess-bench`) and bot sweep example (`examples/sweep.rs`).

> [!NOTE]
> The legacy **Python** (`src/`) and **C#** (`csharp/`, `MicroAutoChess.sln`) implementations have been removed from `rust-port` and archived on branch `archive/python-csharp`.

Detailed Rust architecture and UI notes live in [rust/README.md](rust/README.md).

## Getting Started (dev)

### Prerequisites
- Rust toolchain (`rustc` / `cargo`, edition 2021)
- Python 3.10+ (only required for the RL training/evaluation harness under `rl/`)

### Quickstart (Rust)
1. Clone the repository:

   ```powershell
   git clone <repo-url>
   cd MicroAutoChess
   ```

2. Run the test suite:

   ```powershell
   cargo test --manifest-path rust\Cargo.toml
   ```

3. Run the playable UIs:

   ```powershell
   cargo run --manifest-path rust\Cargo.toml --bin microautochess-pvp-ui   # local PvP (hotseat + AI)
   cargo run --manifest-path rust\Cargo.toml --bin microautochess-pve-ui   # PvE ladder visualizer
   ```

4. Run headless benchmarks and bot sweeps:

   ```powershell
   cargo run --release --manifest-path rust\Cargo.toml --bin microautochess-bench -- --seeds 100 --seed-base 1000 --players 8
   cargo run --manifest-path rust\Cargo.toml --example sweep -- 5 1000 8
   ```

### Quickstart (RL harness)
1. Build the Rust RL bridge host:

   ```powershell
   cargo build --manifest-path rust\Cargo.toml --bin microautochess-rl-host
   ```

2. Install Python RL dependencies (`rl/requirements.txt`) in a virtual environment and point `MAC_RL_HOST_BIN` at the Rust binary:

   ```powershell
   pip install -r rl\requirements.txt
   $env:MAC_RL_HOST_BIN = "$PWD\rust\target\debug\microautochess-rl-host.exe"
   python rl\test_env.py
   python rl\train.py train.timesteps=30000 env.player_count=4 env.opponents=random train.envs=4 train.out=rl/runs/rust-smoke
   ```

## Roadmap

### Game Mechanics
- ✅ Meta game: random shop (shared finite bag), refresh, shop lock, level up, local PvP, PvE rounds, carousel drafts.
- ✅ Core mechanics: star up, 44 items (equip/combine/component bag/special effects), 10 config-backed traits, 6 combat roles, configurable spells & unit passives.
- ⬜ Remote/networked PvP.

### Game AI
- ✅ Clear separation between visualization (`rust/src/bin/*_ui/`, `rust/src/ui/`) and headless engine (`rust/src/{foundation,config,engine,game}/`).
- ✅ Minimal API for external agents: `HeadlessMatch`, serializable `Observation` / `PlayerActionDto`, and `get_legal_actions`.
- ✅ Forward model: owned copyable `DeterministicRandom` + `fork()`/`clone` across engine and manager types.
- ✅ Parameter config files: Hydra YAML groups under `configs/conf/**` with JSON/YAML overlay loading, validation, and hashing.
- ✅ RL integration & baselines: JSON-lines `microautochess-rl-host` + Gymnasium/MaskablePPO env (`rl/`) + 4 heuristic baselines.
- ✅ Save and load replay files: JSONL recording, verification, and `ReplayPlayer` library API (`rust/src/game/replay.rs`).

## Contributing
Contributions are welcome. Please:
1. Open an issue describing the feature or bug.
2. Create a branch with a descriptive name and include tests where appropriate.
3. Submit a pull request with a clear description of the change.

## License
This project is provided under the MIT License — see the `LICENSE` file for details.

## Acknowledgements
- This project would not be possible without the Hexagonal Grid Guide by Red Blob Games https://www.redblobgames.com/grids/hexagons/
