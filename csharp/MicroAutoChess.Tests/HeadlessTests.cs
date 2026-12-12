using MicroAutoChess.Core;

namespace MicroAutoChess.Tests;

public class HeadlessTests
{
    [Fact]
    public void EightBotMatch_CompletesDeterministically()
    {
        var a = HeadlessMatch.CreateAllBots(8, masterSeed: 4242);
        var standingsA = a.RunToCompletion();
        string logA = string.Join("\n", a.Manager.ActionLog);

        var b = HeadlessMatch.CreateAllBots(8, masterSeed: 4242);
        var standingsB = b.RunToCompletion();
        string logB = string.Join("\n", b.Manager.ActionLog);

        Assert.Equal(PvPGamePhase.GAME_OVER, a.Manager.Phase);
        Assert.Equal(standingsA, standingsB);
        Assert.Equal(logA, logB);
        Assert.Equal(8, standingsA.Distinct().Count());
    }

    [Fact]
    public void StandardField_VariantSeed1001_CompletesWithoutSpellCrash()
    {
        // Regression: seed 1001 with enlarged pools used to throw
        // "Invalid prepare for spell" from CombatEngine.PlanUnitAction.
        var gp = GameParams.LoadFromJson("{\"version\":1,\"interestCap\":8,\"poolSizes\":{\"COMMON\":45,\"UNCOMMON\":35,\"RARE\":18,\"EPIC\":10,\"LEGENDARY\":9}}");
        var m = HeadlessMatch.CreateStandardField(8, gp, masterSeed: 1001);
        var standings = m.RunToCompletion();
        Assert.Equal(PvPGamePhase.GAME_OVER, m.Manager.Phase);
        Assert.Equal(8, standings.Distinct().Count());
    }

    [Fact]
    public void Observation_IsConsistentSnapshot()
    {
        var m = HeadlessMatch.CreateAllBots(4, masterSeed: 77);
        m.Start();
        var obs = m.GetObservation(1);

        Assert.Equal(1, obs.Round);
        Assert.Equal(new GameParams().InitialPlayerGold, obs.Gold);
        Assert.Equal(new GameParams().BenchSize, obs.Bench.Count);
        Assert.Equal(new GameParams().ShopSize, obs.Shop.Count);
        Assert.Equal(3, obs.Opponents.Count);
        Assert.True(obs.BagRemaining.Values.Sum() > 0);
        Assert.All(obs.Bench, b => Assert.Null(b)); // round 1: bench starts empty

        // Mutating the DTO must not affect the manager.
        obs.Gold = 99999;
        Assert.NotEqual(99999, m.Manager.GetPlayer(1).Gold);
    }

    [Fact]
    public void DtoAgent_PlaysFullMatch_UsingOnlyDtoApi()
    {
        int policyCalls = 0;
        int actionsTaken = 0;
        HeadlessMatch? match = null;
        Func<Observation, PlayerActionDto?> policy = obs =>
        {
            policyCalls++;
            // Manager access is only for the DTO legal-action query; the
            // decision itself is made from the Observation + legal DTO list.
            // (match is assigned below before any call happens)
            var legal = match!.GetLegalActions(obs.PlayerId);
            var buy = legal.FirstOrDefault(d => d.Type == DtoActionType.BUY_UNIT);
            if (buy != null) { actionsTaken++; return buy; }
            if (obs.BoardUnits.Count < obs.MaxUnitsOnBoard)
            {
                var occupied = new HashSet<string>(obs.BoardUnits.Select(u => u.Position == null ? "" : $"{u.Position[0]},{u.Position[1]}"));
                var place = legal.FirstOrDefault(d => d.Type == DtoActionType.MOVE_UNIT && d.From != null && d.From[0] < 0
                    && d.To != null && !occupied.Contains($"{d.To[0]},{d.To[1]}"));
                if (place != null) { actionsTaken++; return place; }
            }
            return null;
        };
        var seats = new[]
        {
            new SeatSpec { PlayerId = 1, Kind = "DtoAgent" },
            new SeatSpec { PlayerId = 2, Kind = "Random", Seed = 5 },
        };
        match = new HeadlessMatch(2, masterSeed: 314,
            seats: seats,
            dtoPolicies: new Dictionary<int, Func<Observation, PlayerActionDto?>> { [1] = policy });

        var standings = match.RunToCompletion();
        Assert.Equal(PvPGamePhase.GAME_OVER, match.Manager.Phase);
        Assert.Equal(2, standings.Distinct().Count());
        Assert.True(policyCalls > 0);
        Assert.True(actionsTaken > 0, "DTO policy never acted");
    }

    [Fact]
    public void SubmitDtoAction_InvalidActionsFailWithReasons()
    {
        var m = HeadlessMatch.CreateAllBots(2, masterSeed: 21);
        m.Start();

        var badBuy = m.Manager.SubmitDtoAction(PlayerActionDto.Buy(1, 99));
        Assert.False(badBuy.Success);
        Assert.Contains("shop index", badBuy.Message, StringComparison.OrdinalIgnoreCase);

        var badSell = m.Manager.SubmitDtoAction(PlayerActionDto.Sell(1, (0, 0)));
        Assert.False(badSell.Success);
        Assert.False(string.IsNullOrWhiteSpace(badSell.Message));

        var badEquip = m.Manager.SubmitDtoAction(PlayerActionDto.Equip(1, 0, (0, 0)));
        Assert.False(badEquip.Success);

        var badPlayer = m.Manager.SubmitDtoAction(PlayerActionDto.Buy(99, 0));
        Assert.False(badPlayer.Success);
    }

    [Fact]
    public void LegalActions_AfterBuy_IncludeBenchToBoardMoves()
    {
        var m = HeadlessMatch.CreateAllBots(2, masterSeed: 33);
        m.Start();
        var mgr = m.Manager;

        var legal0 = mgr.GetLegalActions(1);
        Assert.Contains(legal0, d => d.Type == DtoActionType.LOCK_SHOP);
        Assert.All(legal0, d => Assert.True(mgr.TryResolveDtoAction(d, out _, out _) || d.Type == DtoActionType.DONE));

        var buy = legal0.FirstOrDefault(d => d.Type == DtoActionType.BUY_UNIT);
        if (buy != null)
        {
            var res = mgr.SubmitDtoAction(buy);
            Assert.True(res.Success, res.Message);
            var legal1 = mgr.GetLegalActions(1);
            Assert.Contains(legal1, d => d.Type == DtoActionType.MOVE_UNIT && d.From != null && d.From[0] < 0 && d.To != null && d.To[1] >= 0);
            Assert.Contains(legal1, d => d.Type == DtoActionType.SELL_UNIT);
        }
    }
}
