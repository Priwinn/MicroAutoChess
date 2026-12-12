using System.Diagnostics;
using MicroAutoChess.Core;

// Balance sweep harness (M4): run headless matches per config x seed and
// report per-agent-kind placement/win-rate. See docs/agents/CONFIG.md.
//
// Usage:
//   dotnet run --project csharp/MicroAutoChess.Sweep -- \
//     --configs configs/default.json configs/variant-pool.json \
//     --seeds 20 --seed-base 1000 --players 8 --out sweep-results.csv
//   dotnet run --project csharp/MicroAutoChess.Sweep -- --emit-default configs/default.json

var raw = Environment.GetCommandLineArgs().Skip(1).ToList();
var kv = new Dictionary<string, List<string>>();
for (int i = 0; i < raw.Count; i++)
{
    if (raw[i].StartsWith("--"))
    {
        var key = raw[i].TrimStart('-');
        var vals = new List<string>();
        while (i + 1 < raw.Count && !raw[i + 1].StartsWith("--")) vals.Add(raw[++i]);
        kv[key] = vals;
    }
}

string Get1(string key, string fallback) => kv.TryGetValue(key, out var v) && v.Count > 0 ? v[0] : fallback;

if (kv.TryGetValue("record-replay", out var rr) && rr.Count > 0)
{
    int seed = int.Parse(Get1("seed", "42"));
    var m = HeadlessMatch.CreateAllBots(int.Parse(Get1("players", "4")), masterSeed: seed);
    var standings = m.RunToCompletion();
    ReplayFile.Write(m, rr[0]);
    Console.WriteLine($"Recorded replay to {rr[0]}: standings=[{string.Join(",", standings)}] hash={ReplayFile.ComputeOutcomeHash(m)}");
    return 0;
}

if (kv.TryGetValue("verify-replay", out var vr) && vr.Count > 0)
{
    var v = ReplayFile.Verify(vr[0]);
    Console.WriteLine(v.Success ? $"REPLAY OK: {v.Message} standings=[{string.Join(",", v.Standings ?? new List<int>())}] hash={v.OutcomeSha256}" : $"REPLAY FAILED (round {v.DivergedRound}): {v.Message}");
    return v.Success ? 0 : 1;
}

if (kv.TryGetValue("emit-default", out var emit) && emit.Count > 0)
{
    Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(emit[0]))!);
    new GameParams().Save(emit[0]);
    Console.WriteLine($"Wrote default GameParams to {emit[0]}");
    return 0;
}

var configPaths = kv.TryGetValue("configs", out var cfg) ? cfg : new List<string> { "configs/default.json" };
int seeds = int.Parse(Get1("seeds", "20"));
int seedBase = int.Parse(Get1("seed-base", "1000"));
int players = int.Parse(Get1("players", "8"));
string outCsv = Get1("out", "sweep-results.csv");

bool bench = kv.ContainsKey("bench");
var benchSw = Stopwatch.StartNew();
long benchRounds = 0;
var kinds = new[] { "Random", "Focused", "OneTrick", "TwoTrick" };
var rows = new List<string> { "config,configHash,kind,games,wins,winRate,meanPlacement,avgRoundsPerMatch" };
Console.WriteLine($"Sweep: {configPaths.Count} config(s) x {seeds} seeds x {players} players (standard field)");

foreach (var configPath in configPaths)
{
    var gp = GameParams.Load(configPath);
    var stats = kinds.ToDictionary(k => k, _ => (Games: 0, Wins: 0, PlacementSum: 0.0));
    double roundsSum = 0;
    for (int s = 0; s < seeds; s++)
    {
        int seed = seedBase + s;
        var match = HeadlessMatch.CreateStandardField(players, gp.Clone(), masterSeed: seed);
        var standings = match.RunToCompletion();
        benchRounds += match.History.Count;
        roundsSum += match.History.Count;
        for (int placementIdx = 0; placementIdx < standings.Count; placementIdx++)
        {
            int pid = standings[placementIdx];
            string kind = match.SeatSpecs.First(sp => sp.PlayerId == pid).Kind;
            var cur = stats[kind];
            stats[kind] = (cur.Games + 1, cur.Wins + (placementIdx == 0 ? 1 : 0), cur.PlacementSum + (placementIdx + 1));
        }
        Console.Write($"\r  {Path.GetFileName(configPath)} seed {s + 1}/{seeds} (match seed {seed}, {match.History.Count} rounds)   ");
    }
    Console.WriteLine();

    foreach (var kind in kinds)
    {
        var st = stats[kind];
        if (st.Games == 0) continue;
        double winRate = (double)st.Wins / st.Games;
        double meanPlacement = st.PlacementSum / st.Games;
        double avgRounds = roundsSum / seeds;
        rows.Add($"{Path.GetFileName(configPath)},{gp.ComputeHash()},{kind},{st.Games},{st.Wins},{winRate:F3},{meanPlacement:F2},{avgRounds:F1}");
        Console.WriteLine($"  {kind,-10} games={st.Games} wins={st.Wins} winRate={winRate:F3} meanPlacement={meanPlacement:F2}");
    }
}

File.WriteAllLines(outCsv, rows);
Console.WriteLine($"Wrote {outCsv} ({rows.Count - 1} rows)");
if (bench)
{
    benchSw.Stop();
    long matches = (long)seeds * configPaths.Count;
    double secs = benchSw.Elapsed.TotalSeconds;
    Console.WriteLine($"BENCH matches={matches} players={players} rounds={benchRounds} elapsed_ms={benchSw.Elapsed.TotalMilliseconds:F3} matches_per_sec={matches / secs:F2} rounds_per_sec={benchRounds / secs:F1}");
}
return 0;
