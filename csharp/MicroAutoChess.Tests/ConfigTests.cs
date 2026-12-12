using MicroAutoChess.Core;
using MicroAutoChess.Core.Items;
using MicroAutoChess.Core.Traits;

namespace MicroAutoChess.Tests;

public class ConfigTests
{
    [Fact]
    public void Json_RoundTrip_PreservesValues()
    {
        var gp = new GameParams();
        var loaded = GameParams.LoadFromJson(gp.ToJson());

        Assert.Equal(gp.MaxRounds, loaded.MaxRounds);
        Assert.Equal(gp.BoardSize, loaded.BoardSize);
        Assert.Equal(gp.BenchSize, loaded.BenchSize);
        Assert.Equal(gp.XpPerLevel, loaded.XpPerLevel);
        Assert.Equal(gp.PoolSizes[UnitRarity.COMMON], loaded.PoolSizes[UnitRarity.COMMON]);
        Assert.Equal(gp.UnitBaseStats[UnitType.WARRIOR].Health, loaded.UnitBaseStats[UnitType.WARRIOR].Health);
        Assert.Equal(gp.UnitBaseStats[UnitType.ASSASSIN].SpellName, loaded.UnitBaseStats[UnitType.ASSASSIN].SpellName);
        Assert.Equal(gp.SpellParams["single_target_magic_damage_splash"].BaseDamage, loaded.SpellParams["single_target_magic_damage_splash"].BaseDamage);
        Assert.Equal(2, loaded.TraitDefinitions[TraitType.Bulwark].Breakpoints[0].RequiredCount);
        Assert.Equal(gp.UnitTraits[UnitType.MAGE], loaded.UnitTraits[UnitType.MAGE]);
        Assert.Equal(gp.ItemDefinitions[ItemType.WARRIORS_BLADE].Name, loaded.ItemDefinitions[ItemType.WARRIORS_BLADE].Name);
        Assert.Equal(gp.RarityProbabilities.Select(r => r.ToList()), loaded.RarityProbabilities.Select(r => r.ToList()));
        gp.Validate(); // defaults must be valid
    }

    [Fact]
    public void Json_PartialOverride_KeepsDefaults()
    {
        var gp = GameParams.LoadFromJson("{\"version\":1,\"maxRounds\":7}");
        Assert.Equal(7, gp.MaxRounds);
        Assert.Equal(new GameParams().BenchSize, gp.BenchSize);
        Assert.Equal(new GameParams().PoolSizes[UnitRarity.COMMON], gp.PoolSizes[UnitRarity.COMMON]);
    }

    [Fact]
    public void Json_SaveLoad_FileRoundTrip()
    {
        string path = Path.Combine(Path.GetTempPath(), $"mac-gp-{Guid.NewGuid():N}.json");
        try
        {
            var gp = new GameParams { MaxRounds = 12, InterestCap = 9 };
            gp.Save(path);
            var loaded = GameParams.Load(path);
            Assert.Equal(12, loaded.MaxRounds);
            Assert.Equal(9, loaded.InterestCap);
            Assert.Equal(gp.ComputeHash(), loaded.ComputeHash());
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }

    [Fact]
    public void Validate_RejectsBadRarityRow()
    {
        var gp = new GameParams();
        gp.RarityProbabilities[1] = new[] { 0.5, 0.5, 0.5, 0.0, 0.0 };
        var ex = Assert.Throws<ArgumentException>(() => gp.Validate());
        Assert.Contains("rarityProbabilities", ex.Message);
    }

    [Fact]
    public void Validate_RejectsUnknownSpellName()
    {
        var gp = new GameParams();
        gp.UnitBaseStats[UnitType.WARRIOR].SpellName = "NoSuchSpell";
        var ex = Assert.Throws<ArgumentException>(() => gp.Validate());
        Assert.Contains("spellName", ex.Message);
    }

    [Fact]
    public void Validate_RejectsMissingItemDefinition()
    {
        var gp = new GameParams();
        gp.ItemDefinitions.Remove(ItemType.WARRIORS_BLADE);
        var ex = Assert.Throws<ArgumentException>(() => gp.Validate());
        Assert.Contains("itemDefinitions", ex.Message);
    }

    [Fact]
    public void Clone_IsDeepCopy()
    {
        var gp = new GameParams();
        var clone = gp.Clone();
        clone.PoolSizes[UnitRarity.COMMON] = 999;
        clone.UnitBaseStats[UnitType.WARRIOR].Health = 1;
        Assert.NotEqual(999, gp.PoolSizes[UnitRarity.COMMON]);
        Assert.NotEqual(1, gp.UnitBaseStats[UnitType.WARRIOR].Health);
    }

    [Fact]
    public void Match_FromConfigFile_ReproducesHardcodedDefaults()
    {
        string path = Path.Combine(Path.GetTempPath(), $"mac-cfg-{Guid.NewGuid():N}.json");
        try
        {
            new GameParams().Save(path);
            var fromFile = GameParams.Load(path);

            var a = HeadlessMatch.CreateAllBots(4, new GameParams(), masterSeed: 555);
            var sa = a.RunToCompletion();
            var b = HeadlessMatch.CreateAllBots(4, fromFile, masterSeed: 555);
            var sb = b.RunToCompletion();

            Assert.Equal(sa, sb);
            Assert.Equal(string.Join("\n", a.Manager.ActionLog), string.Join("\n", b.Manager.ActionLog));
        }
        finally { if (File.Exists(path)) File.Delete(path); }
    }
}
