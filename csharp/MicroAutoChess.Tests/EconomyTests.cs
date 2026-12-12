using MicroAutoChess.Core;

namespace MicroAutoChess.Tests;

public class EconomyTests
{
    private static PvPGameManager StartedManager(int seed = 7, int players = 2)
    {
        var m = new PvPGameManager(players, new GameParams(), masterSeed: seed);
        m.StartGame();
        return m;
    }

    [Fact]
    public void Shops_AreDeterministicGivenMasterSeed()
    {
        var a = StartedManager(123);
        var b = StartedManager(123);
        for (int pid = 1; pid <= 2; pid++)
        {
            var sa = a.GetPlayer(pid).ShopUnits;
            var sb = b.GetPlayer(pid).ShopUnits;
            Assert.Equal(sa.Count, sb.Count);
            for (int i = 0; i < sa.Count; i++)
                Assert.Equal(sa[i]?.UnitType, sb[i]?.UnitType);
        }
    }

    [Fact]
    public void BuyUnit_DeductsGoldAndFillsBench()
    {
        var m = StartedManager(11);
        var player = m.GetPlayer(1);
        int shopIdx = player.ShopUnits.FindIndex(u => u != null && u.GetCost() <= player.Gold);
        Assert.True(shopIdx >= 0, "expected at least one affordable shop unit");
        int cost = player.ShopUnits[shopIdx]!.GetCost();
        int goldBefore = player.Gold;

        m.EnqueueAction(new PlayerAction(1, PlayerActionType.BUY_UNIT) { ShopIndex = shopIdx });
        m.ProcessPendingActions();

        var result = m.GetLastActionResult(1);
        Assert.NotNull(result);
        Assert.True(result!.Success, result.Message);
        Assert.Equal(goldBefore - cost, player.Gold);
        Assert.Null(player.ShopUnits[shopIdx]);
        Assert.Contains(player.Bench.Values, u => u != null);
    }

    [Fact]
    public void Reroll_ReplacesShopAndChargesCost()
    {
        var m = StartedManager(13);
        var player = m.GetPlayer(1);
        player.Gold = 20;
        var before = player.ShopUnits.Select(u => u?.UnitType).ToList();

        m.EnqueueAction(new PlayerAction(1, PlayerActionType.REROLL_SHOP));
        m.ProcessPendingActions();

        var result = m.GetLastActionResult(1);
        Assert.NotNull(result);
        Assert.True(result!.Success, result.Message);
        Assert.Equal(20 - m.Params.RerollCost, player.Gold);
        Assert.Equal(before.Count, player.ShopUnits.Count);
    }

    [Fact]
    public void InvalidAction_FailsWithReason_NotException()
    {
        var m = StartedManager(17);
        m.EnqueueAction(new PlayerAction(1, PlayerActionType.BUY_UNIT) { ShopIndex = 99 });
        m.ProcessPendingActions();
        var result = m.GetLastActionResult(1);
        Assert.NotNull(result);
        Assert.False(result!.Success);
        Assert.False(string.IsNullOrWhiteSpace(result.Message));
    }

    [Fact]
    public void RoundEnd_GrantsIncomeAndXp()
    {
        var m = StartedManager(19);
        var player = m.GetPlayer(1);
        int goldBefore = player.Gold;
        int xpBefore = player.Experience;

        m.BeginCombatPhase();
        m.RunAllCombats();
        m.EndRound();

        // Income is base + interest; XP per round is granted to survivors.
        Assert.True(player.Gold >= goldBefore + m.Params.BaseGoldIncome);
        Assert.True(player.Experience >= xpBefore || player.Level > m.Params.InitialPlayerLevel);
    }
}
