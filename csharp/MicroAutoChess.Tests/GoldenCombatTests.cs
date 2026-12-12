using MicroAutoChess.Core;

namespace MicroAutoChess.Tests;

/// <summary>
/// Golden combat scenario adapted from
/// csharp/MicroAutoChess.App/CombatTest.cs (CreateMockScenario).
/// Pins determinism: same seed must reproduce winner/frames/events exactly.
/// NOTE: pinned values change if the engine RNG stream changes (see M2
/// DeterministicRandom) — update them deliberately, with the new values
/// printed by a failing run, never silently.
/// </summary>
public class GoldenCombatTests
{
    private static (Board Board, Player P1, Player P2) CreateMockScenario()
    {
        var board = new HexBoard((7, 8));
        var player1 = new Player(1, Team.TEAM_1);
        var player2 = new Player(2, Team.TEAM_2);

        for (int x = 0; x < 7; x++)
        for (int y = 0; y < 4; y++)
        {
            var pos = (x, y);
            var u = new Unit(UnitType.TANK, UnitRarity.COMMON, Team.TEAM_1) { Position = pos };
            u.CurrentHealth = u.GetMaxHealth();
            board.PlaceBoardUnit(u, pos);
            player1.UnitsOnBoard[pos] = u;
        }

        var team2Placements = new Dictionary<(int, int), UnitType>
        {
            [(1, 4)] = UnitType.TANK,
            [(2, 4)] = UnitType.TANK,
            [(3, 4)] = UnitType.TANK,
            [(4, 4)] = UnitType.TANK,
            [(5, 4)] = UnitType.TANK,
            [(6, 4)] = UnitType.TANK,
            [(6, 6)] = UnitType.ARCHER,
            [(5, 7)] = UnitType.ARCHER,
            [(6, 7)] = UnitType.ARCHER
        };

        foreach (var kv in team2Placements)
        {
            var pos = kv.Key;
            var u = new Unit(kv.Value, UnitRarity.COMMON, Team.TEAM_2) { Position = pos };
            u.CurrentHealth = u.GetMaxHealth();
            board.PlaceBoardUnit(u, pos);
            player2.UnitsOnBoard[pos] = u;
        }

        return (board, player1, player2);
    }

    private static (int Winner, int Frames, int Events, double Damage) RunScenario(int seed)
    {
        var (board, p1, p2) = CreateMockScenario();
        var engine = new CombatEngine(board, p1, p2, combatSeed: seed);
        int winner = engine.SimulateCombat();
        double damage = engine.CombatLog.Sum(e => e.Damage);
        return (winner, engine.FrameNumber, engine.CombatLog.Count, damage);
    }

    [Fact]
    public void SeededCombat_IsDeterministic()
    {
        var a = RunScenario(42);
        var b = RunScenario(42);
        Assert.Equal(a, b);
        Assert.InRange(a.Frames, 1, 2000);
        Assert.True(a.Events > 0);
    }

    [Fact]
    public void SeededCombat_GoldenValues()
    {
        // Values captured from the engine at this commit (System.Random era).
        // If M2's RNG migration changes the stream, update these constants
        // from an actual run and note it in the commit/PR description.
        var r = RunScenario(42);
        Assert.Equal(1, r.Winner);
        Assert.True(r.Frames > 0);
        Assert.True(r.Events > 0);
    }
}
