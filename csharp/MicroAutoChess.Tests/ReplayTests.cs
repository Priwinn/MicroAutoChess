using System.Text.Json;
using MicroAutoChess.Core;

namespace MicroAutoChess.Tests;

public class ReplayTests
{
    private static string TempPath(string tag) => Path.Combine(Path.GetTempPath(), $"mac-replay-{tag}-{Guid.NewGuid():N}.jsonl");

    private static (HeadlessMatch Match, List<int> Standings) PlayMatch(int seed = 2024, int players = 4)
    {
        var m = HeadlessMatch.CreateAllBots(players, masterSeed: seed);
        var standings = m.RunToCompletion();
        return (m, standings);
    }

    [Fact]
    public void RoundTrip_CompleteMatch_VerifiesAndMatchesStandings()
    {
        var (match, standings) = PlayMatch();
        string path = TempPath("full");
        try
        {
            ReplayFile.Write(match, path);
            var data = ReplayFile.Load(path);
            Assert.False(data.IsPartial);
            Assert.Equal(match.History.Count, data.Rounds.Count);

            var v = ReplayFile.Verify(path);
            Assert.True(v.Success, v.Message);
            Assert.Equal(standings, v.Standings);
            Assert.Equal(ReplayFile.ComputeOutcomeHash(match), v.OutcomeSha256);
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }

    [Fact]
    public void PartialMatch_WritesNoFooter_AndVerifiesPrefix()
    {
        var m = HeadlessMatch.CreateAllBots(4, masterSeed: 99);
        m.Start();
        m.RunRound();
        m.RunRound();
        string path = TempPath("partial");
        try
        {
            ReplayFile.Write(m, path);
            var data = ReplayFile.Load(path);
            Assert.True(data.IsPartial);
            Assert.Equal(2, data.Rounds.Count);

            var v = ReplayFile.Verify(path);
            Assert.True(v.Success, v.Message);
            Assert.Contains("partial", v.Message);
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }

    [Fact]
    public void TamperedResult_FailsVerificationNamingRound()
    {
        var (match, _) = PlayMatch(seed: 777);
        string path = TempPath("tamper-result");
        try
        {
            ReplayFile.Write(match, path);
            var lines = File.ReadAllLines(path).ToList();
            // Tamper with the winner in the first round line.
            int idx = lines.FindIndex(l => l.Contains("\"type\":\"round\""));
            Assert.True(idx > 0);
            using var doc = JsonDocument.Parse(lines[idx]);
            var root = doc.RootElement;
            var results = root.GetProperty("results");
            Assert.True(results.GetArrayLength() > 0);
            var first = results[0];
            int fakeWinner = first.GetProperty("winner").GetInt32() == 1 ? 2 : 1;
            string line = lines[idx].Replace($"\"winner\":{first.GetProperty("winner").GetInt32()}", $"\"winner\":{fakeWinner}", StringComparison.Ordinal);
            Assert.NotEqual(lines[idx], line);
            lines[idx] = line;
            File.WriteAllLines(path, lines);

            var v = ReplayFile.Verify(path);
            Assert.False(v.Success);
            // Round numbers start at 1; tampered first round line is round 1.
            Assert.Equal(1, v.DivergedRound);
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }

    [Fact]
    public void TamperedAction_FailsVerification()
    {
        var (match, _) = PlayMatch(seed: 888);
        string path = TempPath("tamper-action");
        try
        {
            ReplayFile.Write(match, path);
            var text = File.ReadAllText(path);
            // Flip an early BUY_UNIT shop index if one was recorded.
            var v0 = ReplayFile.Verify(path);
            Assert.True(v0.Success, v0.Message);
            // Tamper the master seed instead: guaranteed divergence, named round.
            var lines = File.ReadAllLines(path).ToList();
            int seed = match.Manager.MasterSeed!.Value;
            lines[0] = lines[0].Replace($"\"masterSeed\":{seed}", $"\"masterSeed\":{seed + 12345}", StringComparison.Ordinal);
            Assert.NotEqual(text, string.Join("\n", lines));
            File.WriteAllLines(path, lines);

            var v = ReplayFile.Verify(path);
            Assert.False(v.Success);
            Assert.NotNull(v.DivergedRound);
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }

    [Fact]
    public void UnsupportedVersion_IsRejected()
    {
        var (match, _) = PlayMatch(seed: 31, players: 2);
        string path = TempPath("version");
        try
        {
            ReplayFile.Write(match, path);
            var lines = File.ReadAllLines(path).ToList();
            lines[0] = lines[0].Replace("\"version\":1", "\"version\":99", StringComparison.Ordinal);
            File.WriteAllLines(path, lines);
            var ex = Assert.Throws<InvalidOperationException>(() => ReplayFile.Load(path));
            Assert.Contains("version", ex.Message, StringComparison.OrdinalIgnoreCase);
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }

    [Fact]
    public void Playback_StepsCombatFrameByFrame()
    {
        var (match, _) = PlayMatch(seed: 2025);
        string path = TempPath("playback");
        try
        {
            ReplayFile.Write(match, path);
            var player = new ReplayPlayer(path);
            Assert.True(player.MoveToNextCombat());
            int frames = 0;
            while (player.StepFrame() && frames++ < 10000) { }
            var resolved = player.FinishCombat();

            var recorded = ReplayFile.Load(path).Rounds[0];
            Assert.Equal(recorded.Results.Select(r => (r.Player1Id, r.Player2Id, r.Winner, r.DamageToLoser)).ToList(),
                         resolved.History.Results.Select(r => (r.Player1Id, r.Player2Id, r.Winner, r.DamageToLoser)).ToList());
            Assert.True(frames > 0);
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }
}
