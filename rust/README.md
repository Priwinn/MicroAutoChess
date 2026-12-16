# MicroAutoChess — Rust port

Behavioral-parity port of the C# engine (`csharp/MicroAutoChess.Core`) plus
the RL bridge host and headless/replay infrastructure. Same mechanics,
numbers, Hydra YAML config schema (`configs/conf/config.yaml` + split
`configs/conf/game/**` groups), and host JSON-lines protocol as the C#
implementation; seeded traces are **not** bit-identical (agents use the owned
`DeterministicRandom` here vs `System.Random` in C#). Legacy C# JSON config
snapshots are frozen under `csharp/configs/` and are not read by Rust.

## Layout

Modules are organized into domain directories under `src/` (with compatibility
re-exports at the crate root so existing `microautochess::params`,
`microautochess::combat`, etc. paths keep working):

| Path | Contents |
|------|----------|
| `src/foundation/` | `types.rs`: gameplay enums and config-backed `UnitType`; `rng.rs`: xorshift64* `DeterministicRandom` (same algorithm as C# M2) |
| `src/config/` | `params.rs`: `GameParams` (serde, camelCase config schema; defaults composed from split Hydra `configs/conf/game/**` YAML fragments via built-in YAML parser), load JSON/YAML/validate/clone/hash; `yaml.rs`: minimal Hydra YAML parser; `roles.rs`: configurable role definitions |
| `src/engine/` | `unit.rs`, `status.rs`, `spells.rs`, `traits.rs` (config-backed `TraitType` + trait/breakpoint mechanics), `items.rs` (config-backed `ItemType` + items/recipes): units/stats, damage/heal, statuses, spells, traits, items; `board.rs`: Hex/Square/DiagonalSquare boards + A* pathfinding; `combat.rs`: frame-stepped combat engine (+ fork) |
| `src/game/` | `player.rs`, `bag.rs`: player economy/XP, shared shop bag + matchmaker; `manager.rs`: PvP match flow/handlers; `dto.rs`, `agent_api.rs`: observation/DTO/legal-action API; `agents.rs`: baseline bots; `headless.rs`: UI-free `HeadlessMatch` + round history; `pve.rs`: PvE levels/round manager; `replay.rs`: JSONL replay write/load/verify + playback |
| `src/ui/` | `pve_game.rs`: playable PvE controller; `icons.rs`: painter-drawn trait/item glyphs |
| `src/bin/` | `rl_host.rs` (RL JSON-lines bridge); `bench.rs` (simulation-speed benchmark); `pve_ui/main.rs` + `pve_ui/tests.rs` and `pvp_ui/main.rs` + `pvp_ui/tests.rs` (egui binaries) |
| `examples/sweep.rs` | Standard-field bot sweep (parity spot-checks vs `csharp/MicroAutoChess.Sweep`) |
| `tests/` | Domain-split integration tests: `config`, `units`, `board`, `combat`, `items`, `cause_effects`, `roles`, `roster`, `pve`, `match_flow`, `replay` (shared helpers in `tests/common/`) |

### Test organization

Unit tests that need private implementation access live in sibling `tests.rs`
modules (`#[cfg(test)] mod tests;`), e.g. `engine/board.rs` + `engine/board/tests.rs`
and `bin/pvp_ui/main.rs` + `bin/pvp_ui/tests.rs`. Integration tests stay split
by domain in `tests/*.rs`: Cargo compiles each file as its own test crate, so
domain files can compile/run independently, keep failures scoped, and avoid
sharing process-global test state such as static unit/item IDs. Shared helpers
live in `tests/common/mod.rs`.

## Build & test

```powershell
cargo test --manifest-path rust\Cargo.toml
cargo run  --manifest-path rust\Cargo.toml --example sweep -- 5 1000 8
```

## Playable PvE UI (egui)

```powershell
cargo run --manifest-path rust\Cargo.toml --bin microautochess-pve-ui
```

State/logic lives in `src/ui/pve_game.rs` (`PvEGame`, unit-tested); the binary
(`src/bin/pve_ui/main.rs` + `tests.rs`) only renders and forwards input. Flow mirrors the C#
Avalonia PvE app: budget from level increments, 5 spawn buttons (Warrior /
Archer / Mage / Tank / Assassin with costs), click or drag-and-drop a bench
or board unit onto a destination cell (own half) / bench slot to place or
bench it (your initial zone tints while dragging), drag onto the shop bar
(or Sell button) to sell, Start Combat → pause/resume + speed in the bottom
bar, win advances a level, loss retries the round, clearing the last level
shows the victory screen. Board/bench coordinates, hex pixel math, bench
placement (1.5R columns, 2R above/below), full-radius polygon hit-testing
and 0.45R unit circles follow the C# visualizer formulas. Left panel:
trait summaries with breakpoint pips + hover tooltips (enemy snapshot in
combat, yours in prep). Right panel: damage meters (Done/Taken/Mitigated
tabs, per-team stacked bars), replaced by the pinned unit detail panel on
right-click (left-click clears and consumes). Hovering a unit shows the
condensed tooltip; damage/heal numbers float from the combat log.
Cell hit-testing uses point-in-hexagon containment (matching the drawn
cells) with a nearest-centre fallback in the gaps.

## Playable PvP UI (egui, hotseat)

```powershell
cargo run --manifest-path rust\Cargo.toml --bin microautochess-pvp-ui
```

Single-window equivalent of the C# PvP app (one window per human there);
screen regions follow the C# Skia layout (bare canvas, no top bar): setup
screen mirrors C# defaults (4 seats: 1 Human + 3 TwoTrick AI, seed 123;
player count 2–8, per-seat kind cycling). Humans take prep turns via the
right-side player list (shop/bench/board, click or drag-and-drop placement,
equip by clicking an inventory item then a unit, sell via button or
drag-to-shop), with bot seats ticking along through
`HeadlessMatch::prep_tick` like `PvPOrchestrator`. The far-right player
list (C# `DrawPlayerListPanel`) shows every player sorted by health with a
health bar (`Health/MaxHealth`), level, ELIMINATED marker and combat
badges; clicking a Human entry takes control of that seat, clicking an AI
entry inspects their board (spectating puts the viewed player red on top
with their bench units on top; both bench cell rows always render for a
stable board size, but your bench units show only on your home board or in
a combat you are fighting in, and the bottom shop row keeps a fixed-height
invisible placeholder while hidden), and in combat clicking an entry views that
player's fight (viewed fighter red on top when spectating). Hover a
unit for a stat tooltip, right-click to pin full details; the drag ghost
uses the same renderer as static units. Layout: Items tab + traits in the
left column (items replace traits while open), Gold/BuyXP/Reroll/Lv stack
left of the bottom shop row, damage meters (side-by-side teams) or pinned
detail in the panel left of the player list, and Engine FPS / X2 / X0.5 /
Start-Pause controls at the bottom of the player list. Start ends prep for
everyone; combats play back per-pairing with the same planned-action
animations as the PvE UI. TEAM_1 seats are mirrored 180° (C# `CellPixel`
mirror) so your units are always at the bottom. If every human is
eliminated, remaining rounds auto-play. Divergences from C#: one shared
window instead of per-player windows; TwoTrick AI picks come from the seat
seed instead of forced Tank/Mage; meter headings keep viewer-relative team
colors instead of C#'s hardcoded "(Blue)/(Red)" text; Lock Shop/Sell
buttons and the game-over overlay are Rust extras (C# has neither in PvP);
left-clicking a shop/action button while a tooltip is pinned still fires
that button (C# consumes the whole click).

## RL env against the Rust host

```powershell
cargo build --manifest-path rust\Cargo.toml
$env:MAC_RL_HOST_BIN = "$PWD\rust\target\debug\microautochess-rl-host.exe"
python rl\test_env.py
python rl\train.py train.timesteps=30000 env.player_count=4 env.opponents=random train.envs=4 train.out=rl/runs/rust-smoke
```

Without `MAC_RL_HOST_BIN`, the Python env uses the C# host DLL as before.

## Parity spot-check (seeds 1000–1004, 8-player standard field)

| Agent | Rust mean placement | C# mean placement |
|-------|--------------------:|------------------:|
| Random | 2.90 | 3.10 |
| Focused | 3.30 | 3.00 |
| OneTrick | 7.50 | 7.50 |
| TwoTrick | 4.30 | 4.40 |

(Matches run to the 30-round cap in both engines; placement ordering and
means track closely.)

## Intentional omissions / divergences

- Rendering-only APIs (pixel coords, board printing, render callbacks) and
  the Avalonia/WinForms UI apps are not ported.
- `CombatEvent` has no live `SpellInstance` reference (visualizer-only in C#).
- Final standings at the round cap sort alive players by id (C# used
  HashSet bucket order) — deterministic in both, different tie order.
- C# legacy `Player.GenerateShop/RerollShop/BuyUnit` helpers (static unseeded
  RNG paths bypassing the bag) are omitted; shop flow uses `SharedUnitBag`.
