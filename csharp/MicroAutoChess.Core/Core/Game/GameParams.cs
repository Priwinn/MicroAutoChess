using System.Collections.Generic;
using System.Text.Json.Serialization;
using MicroAutoChess.Core.Items;
using MicroAutoChess.Core.Traits;

namespace MicroAutoChess.Core
{
    // ── Config classes for structured gameplay data ──

    public class UnitBaseStatsConfig
    {
        public double Health { get; set; }
        public double Attack { get; set; }
        public double SpellPower { get; set; } = 1.0;
        public double Defense { get; set; }
        public double Resistance { get; set; }
        public double Range { get; set; }
        public double CritRate { get; set; } = 0.25;
        public double CritDmg { get; set; } = 1.5;
        public double MaxMana { get; set; } = 100;
        public double AttackSpeed { get; set; } = 1.0;
        public double InitialMana { get; set; } = 0;
        public string SpellName { get; set; } = "";
    }

    public class SpellParamsConfig
    {
        // Common
        public double BaseDamage { get; set; }
        public double DamagePerLevel { get; set; }
        public int SpellDelay { get; set; } = 2;
        public double Range { get; set; } = 1;
        public bool Ranged { get; set; } = false;

        // AoE splash (single_target_magic_damage_splash)
        public double AoeSplashRatio { get; set; } = 0.5;

        // Chain bounce (chain_magic_damage)
        public int Bounces { get; set; } = 3;
        public int BouncesPerLevel { get; set; } = 1;
        public double DamageReduction { get; set; } = 0.25;

        // Stun (single_target_physical_damage_stun, aoe_magic_damage_stun)
        public int StunDuration { get; set; }
        public int StunDurationPerLevel { get; set; } = 3;

        // AoE radius (aoe_magic_damage_stun, adjacent_physical_damage)
        public int Radius { get; set; } = 1;

        // Shield
        public double ShieldAmount { get; set; }
        public double ShieldPerLevel { get; set; }
        public int ShieldDuration { get; set; } = 60;

        // self_heal
        public double HealAmount { get; set; }
        public double HealPerLevel { get; set; }

        // Buff
        public double BuffAmount { get; set; }
        public double BuffPerLevel { get; set; }

        // DoT
        public double DotDamagePerTick { get; set; }
        public double DotDamagePerLevel { get; set; }
        public int DotDuration { get; set; }
        public int DotDurationPerLevel { get; set; }
        public int TickInterval { get; set; } = 5;

        // Blink (Assassin)
        public int InitialRange { get; set; } = 3;
        public int RangeIncreasePerCast { get; set; } = 1;
    }

    public partial class GameParams
    {
        /// <summary>Config file schema version (see GameParams.Config.cs).</summary>
        [JsonPropertyName("version")]
        public int ConfigVersion { get; set; } = 1;

        public int MaxRounds { get; set; } = 30;
        public int InitialPlayerHealth { get; set; } = 100;
        public int InitialPlayerGold { get; set; } = 5;
        public int InitialPlayerLevel { get; set; } = 3;
        public string BoardType { get; set; } = "hex";
        [JsonConverter(typeof(BoardSizeJsonConverter))]
        public (int Width, int Height) BoardSize { get; set; } = (7, 8);
        public int BenchSize { get; set; } = 9;
        public bool UnitLevelUp { get; set; } = true;

        // PvP parameters
        public int PlayerCount { get; set; } = 8;
        public int ShopSize { get; set; } = 5;
        public int RerollCost { get; set; } = 2;

        // Economy
        public int BaseGoldIncome { get; set; } = 5;
        public int InterestPerGold { get; set; } = 10;
        public int InterestCap { get; set; } = 5;
        public int XpPerRound { get; set; } = 2;
        public int BuyXpCost { get; set; } = 4;
        public int BuyXpAmount { get; set; } = 4;
        public int BaseCombatDamage { get; set; } = 2;

        // Unit scaling
        public double HealthScalingPerLevel { get; set; } = 0.5;
        public double AttackScalingPerLevel { get; set; } = 0.3;
        public double PreMitigationManaRate { get; set; } = 0.01;
        public double PostMitigationManaRate { get; set; } = 0.07;
        public double DefaultBasicAttackMana { get; set; } = 10.0;

        // Mana regen tick interval (frames between passive mana regen ticks)
        public int ManaRegenTickInterval { get; set; } = 10;

        /// <summary>
        /// XP required to reach the next level, indexed by current level (1-based).
        /// E.g. XpPerLevel[1] = XP needed to go from level 1 → 2.
        /// Levels beyond the array length cannot be reached (max level).
        /// </summary>
        public int[] XpPerLevel { get; set; } = new[] { 0, 2, 4, 6, 10, 20, 32, 56, 68, 58};
        // index: 0(unused) 1→2  2→3  3→4  4→5  5→6  6→7  7→8  8→9

        [JsonIgnore]
        public int MaxLevel => XpPerLevel.Length - 1;

        // Timer durations (seconds)
        public double PreparationTimerSeconds { get; set; } = 30.0;
        public double CombatTimerSeconds { get; set; } = 60.0;

        // ── Combat engine parameters ──
        public int MaxCombatFrames { get; set; } = 2000;
        public double AttackDelay { get; set; } = 10;
        public double MoveDelay { get; set; } = 4;
        public double CombatSpellDelay { get; set; } = 10;
        public double WaitDelay { get; set; } = 2;

        // ── Mitigation formula ──
        public double ArmorConstant { get; set; } = 100.0;
        public double MinMitigatedDamage { get; set; } = 1.0;

        // ── Unit base stats per type ──
        public Dictionary<UnitType, UnitBaseStatsConfig> UnitBaseStats { get; set; } = new()
        {
            { UnitType.WARRIOR, new UnitBaseStatsConfig { Health = 1200, Attack = 65, Defense = 40, Resistance = 40, Range = 1, AttackSpeed = 1.0, SpellName = "adjacent_physical_damage" } },
            { UnitType.ARCHER, new UnitBaseStatsConfig { Health = 700, Attack = 60, Defense = 20, Resistance = 20, Range = 4, MaxMana = 70, AttackSpeed = 1.0, SpellName = "self_attack_speed_buff" } },
            { UnitType.MAGE, new UnitBaseStatsConfig { Health = 600, Attack = 40, Defense = 20, Resistance = 20, Range = 4, MaxMana = 50, SpellName = "single_target_magic_damage_splash" } },
            { UnitType.TANK, new UnitBaseStatsConfig { Health = 1500, Attack = 50, Defense = 60, Resistance = 60, Range = 1, AttackSpeed = 0.8, SpellName = "self_shield" } },
            { UnitType.ASSASSIN, new UnitBaseStatsConfig { Health = 800, Attack = 60, Defense = 25, Resistance = 30, Range = 1, MaxMana = 50, CritRate = 0.5, AttackSpeed = 1.2, SpellName = "blink_lowest_health_physical_damage" } },
            { UnitType.LIGHTNING_MAGE, new UnitBaseStatsConfig { Health = 650, Attack = 35, Defense = 20, Resistance = 25, Range = 4, MaxMana = 70, SpellName = "chain_magic_damage" } },
            { UnitType.ICE_TANK, new UnitBaseStatsConfig { Health = 1400, Attack = 55, Defense = 55, Resistance = 50, Range = 1, AttackSpeed = 0.85, SpellName = "single_target_physical_damage_stun" } },
            { UnitType.EARTH_TANK, new UnitBaseStatsConfig { Health = 1500, Attack = 45, Defense = 60, Resistance = 55, Range = 1, AttackSpeed = 0.8, SpellName = "aoe_magic_damage_stun" } },
            { UnitType.FOREST_ARCHER, new UnitBaseStatsConfig { Health = 750, Attack = 50, Defense = 20, Resistance = 25, Range = 4, MaxMana = 40, AttackSpeed = 1.0, SpellName = "single_target_magic_damage_dot" } },
        };

        // ── Unit traits per type ──
        public Dictionary<UnitType, TraitType[]> UnitTraits { get; set; } = new()
        {
            { UnitType.WARRIOR, new[] { TraitType.Bulwark, TraitType.Quickblade } },
            { UnitType.ARCHER, new[] { TraitType.Farshot, TraitType.Quickblade } },
            { UnitType.MAGE, new[] { TraitType.Spellweave, TraitType.Aegis Aura } },
            { UnitType.TANK, new[] { TraitType.Bulwark, TraitType.Aegis Aura } },
            { UnitType.ASSASSIN, new[] { TraitType.Quickblade, TraitType.Vitality } },
            { UnitType.LIGHTNING_MAGE, new[] { TraitType.Spellweave, TraitType.Aegis Aura } },
            { UnitType.ICE_TANK, new[] { TraitType.Bulwark, TraitType.Aegis Aura } },
            { UnitType.EARTH_TANK, new[] { TraitType.Bulwark, TraitType.Vitality } },
            { UnitType.FOREST_ARCHER, new[] { TraitType.Farshot, TraitType.Vitality } },
        };

        // ── Spell parameters per spell name ──
        public Dictionary<string, SpellParamsConfig> SpellParams { get; set; } = new()
        {
            { "single_target_magic_damage_splash", new SpellParamsConfig { BaseDamage = 250, DamagePerLevel = 125, SpellDelay = 2, Range = 5, Ranged = true, AoeSplashRatio = 0.5 } },
            { "chain_magic_damage", new SpellParamsConfig { BaseDamage = 200, DamagePerLevel = 100, SpellDelay = 2, Range = 5, Ranged = true, Bounces = 3, BouncesPerLevel = 1, DamageReduction = 0.25 } },
            { "adjacent_physical_damage", new SpellParamsConfig { BaseDamage = 100, DamagePerLevel = 50, SpellDelay = 2, Ranged = false } },
            { "self_shield", new SpellParamsConfig { SpellDelay = 1, Ranged = false, ShieldAmount = 300, ShieldPerLevel = 150, ShieldDuration = 60 } },
            { "self_heal", new SpellParamsConfig { SpellDelay = 1, Ranged = false, HealAmount = 100, HealPerLevel = 50 } },
            { "blink_lowest_health_physical_damage", new SpellParamsConfig { BaseDamage = 100, DamagePerLevel = 50, SpellDelay = 3, Ranged = true, InitialRange = 3, RangeIncreasePerCast = 1 } },
            { "self_attack_speed_buff", new SpellParamsConfig { SpellDelay = 1, Ranged = false, BuffAmount = 0.25, BuffPerLevel = 0.025 } },
            { "single_target_physical_damage_stun", new SpellParamsConfig { BaseDamage = 80, DamagePerLevel = 40, SpellDelay = 2, Ranged = false, StunDuration = 15, StunDurationPerLevel = 3 } },
            { "aoe_magic_damage_stun", new SpellParamsConfig { BaseDamage = 60, DamagePerLevel = 30, SpellDelay = 20, Ranged = false, StunDuration = 10, StunDurationPerLevel = 3, Radius = 1 } },
            { "single_target_magic_damage_dot", new SpellParamsConfig { SpellDelay = 2, Ranged = false, Range = 4, DotDamagePerTick = 20, DotDamagePerLevel = 10, DotDuration = 100, DotDurationPerLevel = 10, TickInterval = 5 } },
        };

        // ── Trait definitions ──
        public Dictionary<TraitType, TraitDefinition> TraitDefinitions { get; set; } = new()
        {
            { TraitType.Bulwark, new TraitDefinition { TraitType = TraitType.Bulwark, Name = "Bulwark", Breakpoints = new List<TraitBreakpoint>
            {
                new() { RequiredCount = 2, Bonuses = new() { new() { Stat = TraitBonusStat.DEFENSE, Value = 15 }, new() { Stat = TraitBonusStat.RESISTANCE, Value = 15 } } },
                new() { RequiredCount = 4, Bonuses = new() { new() { Stat = TraitBonusStat.DEFENSE, Value = 35 }, new() { Stat = TraitBonusStat.RESISTANCE, Value = 35 } } },
            }}},
            { TraitType.Quickblade, new TraitDefinition { TraitType = TraitType.Quickblade, Name = "Quickblade", Breakpoints = new List<TraitBreakpoint>
            {
                new() { RequiredCount = 2, Bonuses = new() { new() { Stat = TraitBonusStat.ATTACK_SPEED, Value = 0.15 } } },
                new() { RequiredCount = 3, Bonuses = new() { new() { Stat = TraitBonusStat.ATTACK_SPEED, Value = 0.30 } } },
            }}},
            { TraitType.Farshot, new TraitDefinition { TraitType = TraitType.Farshot, Name = "Farshot", Breakpoints = new List<TraitBreakpoint>
            {
                new() { RequiredCount = 2, Bonuses = new() { new() { Stat = TraitBonusStat.ATTACK, Value = 20 } } },
            }}},
            { TraitType.Spellweave, new TraitDefinition { TraitType = TraitType.Spellweave, Name = "Spellweave", Breakpoints = new List<TraitBreakpoint>
            {
                new() { RequiredCount = 2, Bonuses = new() { new() { Stat = TraitBonusStat.SPELL_POWER, Value = 0.30, Scope = TraitBonusScope.ALL_TEAM } } },
            }}},
            { TraitType.Vitality, new TraitDefinition { TraitType = TraitType.Vitality, Name = "Vitality", Breakpoints = new List<TraitBreakpoint>
            {
                new() { RequiredCount = 2, Bonuses = new() { new() { Stat = TraitBonusStat.HEALTH, Value = 150, Scope = TraitBonusScope.ALL_TEAM } } },
                new() { RequiredCount = 3, Bonuses = new() { new() { Stat = TraitBonusStat.HEALTH, Value = 300, Scope = TraitBonusScope.ALL_TEAM } } },
            }}},
            { TraitType.Aegis Aura, new TraitDefinition { TraitType = TraitType.Aegis Aura, Name = "Aegis Aura", Breakpoints = new List<TraitBreakpoint>
            {
                new() { RequiredCount = 2, Bonuses = new() { new() { Stat = TraitBonusStat.RESISTANCE, Value = 15, Scope = TraitBonusScope.ALL_TEAM } } },
                new() { RequiredCount = 3, Bonuses = new() { new() { Stat = TraitBonusStat.RESISTANCE, Value = 25, Scope = TraitBonusScope.ALL_TEAM } } },
                new() { RequiredCount = 4, Bonuses = new() { new() { Stat = TraitBonusStat.RESISTANCE, Value = 40, Scope = TraitBonusScope.ALL_TEAM } } },
            }}},
        };

        // Fixed rarity for each unit type
        public Dictionary<UnitType, UnitRarity> UnitTypeRarities { get; set; } = new()
        {
            { UnitType.WARRIOR,  UnitRarity.COMMON },
            { UnitType.ARCHER,   UnitRarity.COMMON },
            { UnitType.MAGE,     UnitRarity.COMMON },
            { UnitType.TANK,     UnitRarity.COMMON },
            { UnitType.ASSASSIN, UnitRarity.COMMON },
            { UnitType.LIGHTNING_MAGE, UnitRarity.UNCOMMON },
            { UnitType.ICE_TANK, UnitRarity.UNCOMMON },
            { UnitType.EARTH_TANK, UnitRarity.UNCOMMON },
            { UnitType.FOREST_ARCHER, UnitRarity.UNCOMMON },
        };

        // Shared unit bag pool sizes per rarity
        public Dictionary<UnitRarity, int> PoolSizes { get; set; } = new()
        {
            { UnitRarity.COMMON,    29 },
            { UnitRarity.UNCOMMON,  22 },
            { UnitRarity.RARE,      18 },
            { UnitRarity.EPIC,      10 },
            { UnitRarity.LEGENDARY,  9 },
        };

        // Level-based rarity roll probabilities (rows = player level 1-5+, cols = COMMON..LEGENDARY)
        // Determines which rarity tier a shop slot can draw from each roll.
        public double[][] RarityProbabilities { get; set; } = new[]
        {
            new[] { 1.0,  0.0,  0.0,  0.0,  0.0  },  // Level 1
            new[] { 0.6,  0.3,  0.1,  0.0,  0.0  },  // Level 2
            new[] { 0.5,  0.35, 0.13, 0.02, 0.0  },  // Level 3
            new[] { 0.4,  0.35, 0.2,  0.05, 0.0  },  // Level 4
            new[] { 0.3,  0.3,  0.25, 0.13, 0.02 },  // Level 5+
        };

        // ── Item system ──
        public int MaxItemSlots { get; set; } = 3;
        public int MaxItemInventory { get; set; } = 10;
        public double ItemDropChance { get; set; } = 0.33;
        public Dictionary<ItemType, ItemDefinition> ItemDefinitions { get; set; } = new(ItemRegistry.Definitions);
    }
}
