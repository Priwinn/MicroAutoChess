# MicroAutoChess — Rust Engine, UIs, and RL Host

Live engine, desktop UIs, benchmark, and RL bridge host for MicroAutoChess
(originally ported from the archived C# engine on branch `archive/python-csharp`
and extended with Hydra YAML config-backed registries, combat roles, PvE rounds,
carousel drafts, 44 items, 100-scale AD/SP, and painter-drawn icons).

Canonical configuration is split Hydra YAML under `configs/conf/**`
(`configs/conf/config.yaml` + `configs/conf/game/**`); `rust/build.rs` embeds
default registries from `configs/conf/game/**` at compile time and
`GameParams` supports runtime JSON/YAML overlays. Legacy C# JSON snapshots are
archived on branch `archive/python-csharp` and are not read by Rust.

## Layout

Modules are organized into domain directories under `src/` (with compatibility
re-exports at the crate root so `microautochess::params`,
`microautochess::combat`, etc. continue to work):

| Path | Contents |
|------|----------|
| `src/foundation/` | `types.rs`: gameplay enums, `DamageOrigin`, and config-backed `UnitType`; `rng.rs`: xorshift64* `DeterministicRandom` |
| `src/config/` | `params.rs`: `GameParams` (serde, camelCase config schema; defaults composed from `configs/conf/game/**` via `build.rs` + built-in YAML parser), JSON/YAML load, validate, clone, hash; `yaml.rs`: minimal Hydra YAML parser; `roles.rs`: configurable combat role definitions |
| `src/engine/` | `unit.rs`, `status.rs`, `spells.rs`, `traits.rs` (config-backed `TraitType` + trait/breakpoint mechanics), `items.rs` (config-backed `ItemType` + items/recipes/cause-effects): units/stats, damage/heal, statuses, spells, traits, items; `board.rs`: Hex/Square/DiagonalSquare boards + A* pathfinding; `combat.rs`: frame-stepped combat engine (+ `fork`) |
| `src/game/` | `player.rs`, `bag.rs`: player economy/XP/component bag, shared shop bag + matchmaker; `manager.rs`: PvP match flow/handlers/carousel/PvE rounds; `dto.rs`, `agent_api.rs`: observation/DTO/legal-action API; `agents.rs`: baseline bots + `DtoAgentPlayer`; `headless.rs`: UI-free `HeadlessMatch` + round history; `pve.rs`: PvE levels/round manager; `replay.rs`: JSONL replay write/load/verify + `ReplayPlayer` |
| `src/ui/` | `pve_game.rs`: playable PvE controller; `icons.rs`: painter-drawn trait and item glyphs |
| `src/bin/` | `rl_host.rs` (RL JSON-lines bridge); `bench.rs` (simulation-speed benchmark); `pve_ui/main.rs` + `pve_ui/tests.rs` and `pvp_ui/main.rs` + `pvp_ui/tests.rs` (egui binaries) |
| `examples/sweep.rs` | Standard-field bot sweep (`[seeds] [seed_base] [players]`, defaults `5 1000 8`) |
| `tests/` | Domain-split integration tests: `board`, `cause_effects`, `combat`, `config`, `damage_origins`, `items`, `match_flow`, `pve`, `replay`, `roles`, `roster`, `units` (shared helpers in `tests/common/`) |

### Test organization

Unit tests that need private implementation access live in sibling `tests.rs`
modules (`#[cfg(test)] mod tests;`), e.g. `engine/board.rs` + `engine/board/tests.rs`,
`engine/combat.rs` + `engine/combat/tests.rs`, and `bin/pvp_ui/main.rs` +
`bin/pvp_ui/tests.rs`. Integration tests stay split by domain in `tests/*.rs`:
Cargo compiles each file as its own test crate, so domain files can compile/run
independently, keep failures scoped, and avoid sharing process-global test
state such as static unit/item IDs. Shared helpers live in `tests/common/mod.rs`.

## Build, test & benchmarks

```powershell
cargo test --manifest-path rust\Cargo.toml
cargo run --manifest-path rust\Cargo.toml --example sweep -- 5 1000 8
cargo run --release --manifest-path rust\Cargo.toml --bin microautochess-bench -- --seeds 100 --seed-base 1000 --players 8
```

- **`microautochess-bench`** (`src/bin/bench.rs`): accepts `--seeds N` (default `100`), `--seed-base B` (default `1000`), and `--players P` (default `8`). Runs 1 untimed warmup (`seed_base - 1`) followed by `N` full matches using `HeadlessMatch::create_spread_twotrick_field` (maximally spread TwoTrick seats cycling across all shoppable unit types) up to `params.max_rounds` (`30`).
- **`examples/sweep.rs`**: positional args `[seeds] [seed_base] [players]` (defaults `5`, `1000`, `8`), running `HeadlessMatch::create_standard_field` up to `params.max_rounds` (`30`).

## Playable PvE UI (egui)

```powershell
cargo run --manifest-path rust\Cargo.toml --bin microautochess-pve-ui
```

State/logic lives in `src/ui/pve_game.rs` (`PvEGame`, tested in `rust/tests/pve.rs`);
the binary (`src/bin/pve_ui/main.rs` + `tests.rs`) renders and forwards input in a
`980×820` window (default `combat_seed = 42`, `fps = params.engine_fps = 10.0`,
speed buttons `X2 SPEED` / `X0.5 SPEED` clamped to `[1.0, max(80.0, 8 * base)]`).

- **Shop & placement:** Budget from level increments; spawn buttons are
  config-driven (`COMMON` shoppable units in `shopOrder` — 5 default units at 1g
  each showing name, cost, and traits). Click or drag-and-drop a bench or board
  unit onto a destination cell (own half) or bench slot (`Bench → Bench` is
  drag-and-drop only; your initial zone tints while dragging). Sell via drag to
  shop bar or `"Sell selected"`.
- **Combat & controls:** `"Start"` / `"Pause"` / `"Play Again"` plus
  `"Engine FPS: ..."`, `"X2 SPEED"`, `"X0.5 SPEED"` in the bottom bar; win
  advances a level, loss retries the round, clearing the last level shows the
  victory screen.
- **Board, icons & panels:** Bench placement (`1.5R` columns, `2R` above/below),
  `0.92R` drawn hexes, full `1.0R` polygon hit-testing with a `0.95R`
  nearest-center fallback, `0.45R` unit circles, and hoverable painter-drawn
  item tiles below units (with gold stack-count badges). Left panel: trait rows
  with painter-drawn trait glyphs, breakpoint pips, and hover tooltips (enemy
  snapshot in combat, yours in prep). Right panel: damage meters
  (Done/Taken/Mitigated tabs, per-team stacked bars), replaced by the pinned
  unit detail panel on right-click (left-click clears the pin and consumes the
  click). Hovering a unit shows a stat tooltip; floating damage/heal numbers
  render from the combat log.

## Playable PvP UI (egui, hotseat + AI)

```powershell
cargo run --manifest-path rust\Cargo.toml --bin microautochess-pvp-ui
```

Single-window (`1600×920`) hotseat + AI PvP client driving `HeadlessMatch`:

- **Setup:** Defaults to 4 seats (`1 Human + 3 TwoTrick AI`, seed `123`;
  configurable 2–8 players, per-seat kind cycling across `Human` / `Random` /
  `Focused` / `OneTrick` / `TwoTrick`, plus a `Roster` toggle between
  `default` and `19_2`). If all human seats are eliminated,
  remaining rounds auto-play.
- **Prep & shop:** Humans take prep turns via the right-side player list
  (shop with full-bench star-up buying, Lock Shop, Buy XP, Reroll, bench/board
  click or drag-and-drop placement, sell via button or drag-to-shop), while AI
  seats tick via `HeadlessMatch::prep_tick`.
- **Items & traits (left panel):** Permanently renders two side-by-side columns
  in the `235px` left panel — a `56px` Items icon column on the left and the
  Traits column (painter-drawn glyphs + breakpoint pips + hover tooltips) on the
  right. Equipping items is **drag-and-drop only** (drag an item icon onto one
  of your bench or board units; equipped items render as hoverable tiles with
  stack badges under units).
- **Carousel & PvE rounds:** Bottom bar displays `Round X · Stage Y · PvE/Carousel/PvP`
  and status messages even when the shop is hidden. PvE rounds preview the
  monster formation in prep; Carousel rounds show `"Start Carousel"` and open a
  dimmed draft overlay with clickable unit+item cards, turn countdown, 0.7s bot
  pick delay, pick history, and red highlight for overflow carousel units past
  the board cap.
- **Player list, spectating & meters:** Far-right player list sorts seats by
  health (`Health/MaxHealth` bar, level, `ELIMINATED` marker, combat badges).
  Clicking a Human seat takes control; clicking an AI seat inspects their board
  (viewed player rendered red on top; both bench rows always render for a stable
  board layout while own bench units appear only on your home board or active
  fight). `TEAM_1` seats mirror 180° so your units stay at the bottom. Damage
  meters (side-by-side teams) or the right-click pinned unit detail panel sit
  left of the player list; left-clicking anywhere while a tooltip is pinned
  clears the pin and consumes the click without firing buttons underneath.
  `Engine FPS` (`10.0` default), `X2 SPEED` (max `80.0`), `X0.5 SPEED` (min
  `1.0`), and Start/Pause controls sit at the bottom of the player list.

## RL env against the Rust host

```powershell
cargo build --manifest-path rust\Cargo.toml --bin microautochess-rl-host
$env:MAC_RL_HOST_BIN = "$PWD\rust\target\debug\microautochess-rl-host.exe"
python rl\test_env.py
python rl\train.py train.timesteps=30000 env.player_count=4 env.opponents=random train.envs=4 train.out=rl/runs/rust-smoke
```

> [!NOTE]
> `rl/microautochess_env.py` auto-discovers `rust/target/{release,debug}/microautochess-rl-host[.exe]`
> (or uses `MAC_RL_HOST_BIN` / `env.host_bin`). See `docs/agents/RL.md` for details.

## Historical C# parity spot-check (pre-archival snapshot)

Recorded at initial Rust-port completion (commit `79f5056`, seeds 1000–1004,
8-player standard field, 30-round cap — prior to PvE rounds in PvP, carousel,
8 basic components, 100-scale AD/SP, spell DOT crit/burn rules, and C#
archival):

| Agent | Rust mean placement | C# mean placement |
|-------|--------------------:|------------------:|
| Random | 2.90 | 3.10 |
| Focused | 3.30 | 3.00 |
| OneTrick | 7.50 | 7.50 |
| TwoTrick | 4.30 | 4.40 |

## Intentional omissions / divergences from legacy C#

- Rendering-only engine APIs (pixel coords, board printing, render callbacks)
  and Avalonia/WinForms apps are omitted; UIs live in `src/ui/` and
  `src/bin/{pve_ui,pvp_ui}/`.
- `CombatEvent` stores `spell_name: Option<String>` with no live spell object
  reference.
- Final standings at the round cap sort alive players deterministically by ID.
- Legacy unseeded `Player.GenerateShop/RerollShop/BuyUnit` helpers are omitted;
  all shop draws use `SharedUnitBag`.
