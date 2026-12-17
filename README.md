# MicroAutoChess (Python & C# Archive)

> [!NOTE]
> **Archival Branch (`archive/python-csharp`)**
> This branch archives the legacy **Python** (`src/`) and **C#** (`csharp/`, `MicroAutoChess.sln`) implementations of MicroAutoChess as of `8ddd0bb` before they were removed from the active `rust-port` branch. Active engine, UI, and RL host development has moved to Rust (`rust/`) on `rust-port`.

## Archived Implementations
- **C# (.NET 10)** — `csharp/` and `MicroAutoChess.sln`:
  - `csharp/MicroAutoChess.Core`: 8-player auto-battler engine, headless match runner, RNG/forking, JSON `GameParams`, and JSONL replay.
  - `csharp/MicroAutoChess.PvP` & `csharp/MicroAutoChess.AvaloniaApp`: Avalonia/Skia local PvP and PvE visualizers.
  - `csharp/MicroAutoChess.RlHost` & `csharp/MicroAutoChess.Sweep`: RL JSON-lines bridge host and balance sweep runner.
  - `csharp/MicroAutoChess.Tests`: xUnit test suite.
  - `csharp/configs/`: frozen legacy JSON config snapshots (`default.json`, `variant-pool.json`).
- **Python** — `src/`, `setup.py`, `requirements.txt`, `build_exe.ps1`:
  - `src/core/`: original Python PvE game and combat visualizer.
  - `src/native/`: C++ pathfinding extension (`setup.py`).
  - `src/numba_classes/`: Numba-accelerated prototype classes.

## About
MicroAutoChess is a lightweight research environment and proof-of-concept for auto-battler style games, inspired by Teamfight Tactics and MicroRTS. The project aims to provide a clean-room, minimal implementation for research and experiments in game AI, strategy, and automated playtesting. 

## Current State
The live engine is the C# port (`csharp/MicroAutoChess.Core`, .NET 10): an 8-player auto-battler match loop with a shared finite shop bag, rerolls, player XP/levels, star-ups, bench, items (equip/combine/drops), traits, matchmaking with ghost pairings, and four heuristic baseline AI players. It runs as a local hotseat PvP app (Avalonia, `csharp/MicroAutoChess.PvP`) and as a PvE visualizer (`csharp/MicroAutoChess.AvaloniaApp`). The original Python PvE game (`src/core`, budget buying against 10 levels to the MOST MAGNIFICENT victory screen) is kept as a legacy reference and is no longer extended.

Agent/research infrastructure (headless runner, observation/action DTOs, state forking, config files, replays, Gymnasium env) is documented and tracked in [`docs/agents/`](docs/agents/README.md).

## Features
- Simple, seeded combat simulation suitable for reproducible experiments
- Configurable unit definitions, levels, and spells (`GameParams` in C#)
- Visualizers for playing and inspecting combat
- Headless, UI-free match runner for bots/tests (`HeadlessMatch` in Core)

## Getting Started (running the game)
If you are running windows you can access an .exe in [releases](https://github.com/Priwinn/MicroAutoChess/releases) or in the [itch page](https://priwinn.itch.io/microautochess)

## Getting Started (dev)
These instructions get you a local development environment running quickly.

### Prerequisites
- .NET SDK 10 (C# engine — recommended)
- Python 3.8+ (3.10 recommended) — only for the legacy Python game / RL env

### Quickstart (C#)
1. Clone the repository:

   git clone <repo-url>
   cd MicroAutoChess

2. Build everything:

   dotnet build MicroAutoChess.sln

3. Run a game:

   dotnet run --project csharp\MicroAutoChess.PvP          # local PvP (hotseat + bots)
   dotnet run --project csharp\MicroAutoChess.AvaloniaApp  # PvE visualizer
   dotnet run --project csharp\MicroAutoChess.App          # console combat demo

4. Run the tests:

   dotnet test csharp\MicroAutoChess.Tests\MicroAutoChess.Tests.csproj

### Quickstart (legacy Python)
1. Create and activate a virtual environment:

   python -m venv .venv

   PowerShell:  .\.venv\Scripts\Activate.ps1
   cmd:         .\.venv\Scripts\activate.bat

   If you use the provided `build` scripts they expect the venv to be at `.venv`.

2. Install runtime deps:

   pip install -r requirements.txt

3. Run the visualizer:

   python src\core\visualize_combat.py

### Running headless
C# headless play (no UI, seeded, reproducible) is available via `HeadlessMatch`
in `csharp/MicroAutoChess.Core`, used by the tests and the RL bridge host.
Python headless mode (`combat_test.py`) is legacy and its behaviour has not
been checked against `visualize_combat.py`; sorting units by position ensures
reproducibility there.


## Build (Windows)
Build the C# solution with `dotnet build MicroAutoChess.sln` (above).

For the legacy Python game, the repository includes `build_exe.ps1` at the
repo root, which packages the visualizer into a single-file Windows executable
using PyInstaller. The script expects a virtualenv at `.venv`.

PowerShell:

   .\build_exe.ps1

## Future Roadmap

Game Mechanics

- ✅ Meta game: random shop (shared finite bag), refresh, level up, local PvP (C#).
- ✅ Other core mechanics: star up, items, traits (C#).
- Remote/networked PvP.

Game AI
- Clearer separation between visualisation and game engine.
- ✅ Minimal API for external agents to query game state and submit actions (for RL and search agents): headless runner + serializable observation/action DTOs in C# Core.
- ✅ Create a forward model: state forking/cloning in C# Core.
- ✅ Parameter config files to study meta shifts and balance tuning (board types, sizes, numeric values, etc.): JSON `GameParams` load/save in C# Core.
- ✅ Integrate with RL libraries (Stable Baselines, RLlib) and provide baseline agents: heuristic baselines in C#; Gymnasium + MaskablePPO env over a bridge host (`rl/`, smoke-trained vs Random).
- ✅ Save and load replay files (JSONL, C# Core).

## Contributing
Contributions are welcome. Please:
1. Open an issue describing the feature or bug.
2. Create a branch with a descriptive name and include tests where appropriate.
3. Submit a pull request with a clear description of the change.

## License
This project is provided under the MIT License — see the `LICENSE` file for details.

## Acknowledgements
- This project would not be possible without the Hexagonal Grid Guide by Red Blob Games https://www.redblobgames.com/grids/hexagons/
