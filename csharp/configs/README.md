# Frozen legacy JSON config snapshots

These files are historical C#-era config exports kept only for reference.
They are **not** maintained or synced with the canonical Hydra YAML under
`configs/conf/**`, and the live Rust engine never reads them.

Do not edit these files. For the legacy C# sweep, pass one explicitly, e.g.
`dotnet run --project csharp\MicroAutoChess.Sweep -- --configs csharp\configs\default.json --seeds 20`.
