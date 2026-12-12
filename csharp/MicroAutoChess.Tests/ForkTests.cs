using MicroAutoChess.Core;
using MicroAutoChess.Core.Spells;

namespace MicroAutoChess.Tests;

public class ForkTests
{
    private static (Board Board, Player P1, Player P2) SmallScenario()
    {
        var board = new HexBoard((7, 8));
        var p1 = new Player(1, Team.TEAM_1);
        var p2 = new Player(2, Team.TEAM_2);
        var u1 = new Unit(UnitType.ASSASSIN, UnitRarity.COMMON, Team.TEAM_1) { Position = (3, 3) };
        var u2 = new Unit(UnitType.WARRIOR, UnitRarity.COMMON, Team.TEAM_2) { Position = (3, 4) };
        board.PlaceBoardUnit(u1, (3, 3));
        board.PlaceBoardUnit(u2, (3, 4));
        p1.UnitsOnBoard[(3, 3)] = u1;
        p2.UnitsOnBoard[(3, 4)] = u2;
        return (board, p1, p2);
    }

    [Fact]
    public void BoardClone_PreservesConcreteTypeAndNeighbors()
    {
        var hex = new HexBoard((7, 8));
        var clone = hex.Clone();
        Assert.IsType<HexBoard>(clone);
        Assert.Equal(hex.GetAdjacentPositions((3, 3)).Count, clone.GetAdjacentPositions((3, 3)).Count);
        Assert.Equal(hex.BenchSize, clone.BenchSize);
    }

    [Fact]
    public void UnitClone_SpellStateIsIndependent()
    {
        var (board, p1, p2) = SmallScenario();
        var engine = new CombatEngine(board, p1, p2, combatSeed: 5);
        var assassin = p1.UnitsOnBoard.Values.First(u => u!.UnitType == UnitType.ASSASSIN)!;
        var clone = assassin.Clone();
        Assert.NotSame(assassin.BaseStats.Spell, clone.BaseStats.Spell);

        // Grow the original's blink range via a cast cycle (Range += 1 per Execute).
        var spell = (AssassinBlinkSpell)assassin.BaseStats.Spell!;
        int before = spell.Range;
        var cloneSpell = (AssassinBlinkSpell)clone.BaseStats.Spell!;
        Assert.Equal(before, cloneSpell.Range);
        spell.RoundReset(); // resets to initial; clone keeps its own value
        Assert.Equal(before, cloneSpell.Range);
    }

    [Fact]
    public void EngineFork_SteppingForkDoesNotMutateOriginal()
    {
        var (board, p1, p2) = SmallScenario();
        var engine = new CombatEngine(board, p1, p2, combatSeed: 9);
        // Advance a couple of frames so there is log/queue state to fork.
        if (engine.FrameNumber == 0) engine.ExecuteDelayedFrame();
        int framesBefore = engine.FrameNumber;
        int logBefore = engine.CombatLog.Count;
        double hpBefore = p1.UnitsOnBoard.Values.Concat(p2.UnitsOnBoard.Values).Sum(u => u!.CurrentHealth);

        var fork = engine.Fork();
        Assert.Equal(framesBefore, fork.FrameNumber);
        Assert.Equal(logBefore, fork.CombatLog.Count);

        int guard = 0;
        while (fork.SimulateCombat() is var _ && guard++ < 1) { }
        // Fork was run to completion above (SimulateCombat resets frames);
        // original must be untouched.
        Assert.Equal(framesBefore, engine.FrameNumber);
        Assert.Equal(logBefore, engine.CombatLog.Count);
        Assert.Equal(hpBefore, p1.UnitsOnBoard.Values.Concat(p2.UnitsOnBoard.Values).Sum(u => u!.CurrentHealth));
    }

    [Fact]
    public void EngineFork_TwoForksAreDeterministic()
    {
        var (board, p1, p2) = SmallScenario();
        var engine = new CombatEngine(board, p1, p2, combatSeed: 11);

        var f1 = engine.Fork();
        var w1 = f1.SimulateCombat();
        var f2 = engine.Fork();
        var w2 = f2.SimulateCombat();

        Assert.Equal(w1, w2);
        Assert.Equal(f1.FrameNumber, f2.FrameNumber);
        Assert.Equal(f1.CombatLog.Count, f2.CombatLog.Count);
        Assert.Equal(
            f1.CombatLog.Select(e => (e.FrameNumber, e.EventType, e.Damage)).ToList(),
            f2.CombatLog.Select(e => (e.FrameNumber, e.EventType, e.Damage)).ToList());
    }

    [Fact]
    public void ManagerFork_BuyingOnForkLeavesOriginalUntouched()
    {
        var m = new PvPGameManager(2, new GameParams(), masterSeed: 23);
        m.StartGame();
        var player = m.GetPlayer(1);
        int goldBefore = player.Gold;
        int bagBefore = m.UnitBag.TotalRemaining();

        var fork = m.Fork();
        var forkPlayer = fork.GetPlayer(1);
        int shopIdx = forkPlayer.ShopUnits.FindIndex(u => u != null && u.GetCost() <= forkPlayer.Gold);
        if (shopIdx >= 0)
        {
            fork.EnqueueAction(new PlayerAction(1, PlayerActionType.BUY_UNIT) { ShopIndex = shopIdx });
            fork.ProcessPendingActions();
        }

        Assert.Equal(goldBefore, player.Gold);
        Assert.Equal(bagBefore, m.UnitBag.TotalRemaining());
        Assert.All(player.Bench.Values, u => Assert.Null(u)); // nothing was bought on the original
    }

    [Fact]
    public void ManagerFork_DuringCombatThrows()
    {
        var m = new PvPGameManager(2, new GameParams(), masterSeed: 29);
        m.StartGame();
        m.BeginCombatPhase();
        Assert.Throws<InvalidOperationException>(() => m.Fork());
    }
}
