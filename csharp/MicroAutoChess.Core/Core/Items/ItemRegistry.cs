 
namespace MicroAutoChess.Core.Items
{ 
    /// </summary>
    public static class ItemRegistry
    {
        /// <summary>Item types that can drop from combat wins.</summary>
        public static readonly ItemType[] BasicItemTypes = new[]
        {
            ItemType.LONG_SWORD, ItemType.CHAIN_VEST, ItemType.NEGATRON_CLOAK,
            ItemType.GIANTS_BELT, ItemType.RECURVE_BOW, ItemType.NEEDLESSLY_LARGE_ROD,
        };

        /// <summary>Look up a combined item type from two component item types. Returns null if no recipe exists.</summary>
        public static ItemType? GetRecipe(ItemType a, ItemType b)
        {
            if (Recipes.TryGetValue((a, b), out var result)) return result;
            if (Recipes.TryGetValue((b, a), out result)) return result;
            return null;
        }

        /// <summary>Recipe table mapping (component1, component2) → combined item type.</summary>
        public static readonly Dictionary<(ItemType, ItemType), ItemType> Recipes = new()
        {
            { (ItemType.LONG_SWORD, ItemType.LONG_SWORD), ItemType.INFINITY_EDGE },
            { (ItemType.LONG_SWORD, ItemType.CHAIN_VEST), ItemType.GUARDIAN_ANGEL },
            { (ItemType.LONG_SWORD, ItemType.NEGATRON_CLOAK), ItemType.HEXTECH_GUNBLADE },
            { (ItemType.LONG_SWORD, ItemType.GIANTS_BELT), ItemType.BLOODTHIRSTER },
            { (ItemType.LONG_SWORD, ItemType.RECURVE_BOW), ItemType.BLADE_OF_THE_RUINED_KING },
            { (ItemType.LONG_SWORD, ItemType.NEEDLESSLY_LARGE_ROD), ItemType.SPELLBLADE },
            { (ItemType.CHAIN_VEST, ItemType.CHAIN_VEST), ItemType.BRAMBLE_VEST },
            { (ItemType.CHAIN_VEST, ItemType.NEGATRON_CLOAK), ItemType.GARGOYLE_STONEPLATE },
            { (ItemType.CHAIN_VEST, ItemType.GIANTS_BELT), ItemType.WARMOGS_ARMOR },
            { (ItemType.CHAIN_VEST, ItemType.RECURVE_BOW), ItemType.PHANTOM_DANCER },
            { (ItemType.CHAIN_VEST, ItemType.NEEDLESSLY_LARGE_ROD), ItemType.IONIC_SPARK },
            { (ItemType.NEGATRON_CLOAK, ItemType.NEGATRON_CLOAK), ItemType.DRAGONS_CLAW },
            { (ItemType.NEGATRON_CLOAK, ItemType.GIANTS_BELT), ItemType.ZEPHYR },
            { (ItemType.NEGATRON_CLOAK, ItemType.RECURVE_BOW), ItemType.WITS_END },
            { (ItemType.NEGATRON_CLOAK, ItemType.NEEDLESSLY_LARGE_ROD), ItemType.RABADONS_DEATHCAP },
            { (ItemType.GIANTS_BELT, ItemType.GIANTS_BELT), ItemType.TITANS_RESOLVE },
            { (ItemType.GIANTS_BELT, ItemType.RECURVE_BOW), ItemType.ZEKES_HERALD },
            { (ItemType.GIANTS_BELT, ItemType.NEEDLESSLY_LARGE_ROD), ItemType.MORELLONOMICON },
            { (ItemType.RECURVE_BOW, ItemType.RECURVE_BOW), ItemType.RUNAANS_HURRICANE },
            { (ItemType.RECURVE_BOW, ItemType.NEEDLESSLY_LARGE_ROD), ItemType.GUINSOOS_RAGEBLADE },
            { (ItemType.NEEDLESSLY_LARGE_ROD, ItemType.NEEDLESSLY_LARGE_ROD), ItemType.ARCHANGELS_STAFF },
        };

        public static readonly Dictionary<ItemType, ItemDefinition> Definitions = new()
        {
            // ── Basic items ──
            { ItemType.LONG_SWORD, new ItemDefinition
            {
                ItemType = ItemType.LONG_SWORD,
                Name = "Long Sword",
                Symbol = "LS",
                Description = "+15 Attack",
                Bonuses = new() { new() { Stat = StatType.ATTACK, Value = 15 } }
            }},
            { ItemType.CHAIN_VEST, new ItemDefinition
            {
                ItemType = ItemType.CHAIN_VEST,
                Name = "Chain Vest",
                Symbol = "CV",
                Description = "+20 Defense",
                Bonuses = new() { new() { Stat = StatType.DEFENSE, Value = 20 } }
            }},
            { ItemType.NEGATRON_CLOAK, new ItemDefinition
            {
                ItemType = ItemType.NEGATRON_CLOAK,
                Name = "Negatron Cloak",
                Symbol = "NC",
                Description = "+20 Resistance",
                Bonuses = new() { new() { Stat = StatType.RESISTANCE, Value = 20 } }
            }},
            { ItemType.GIANTS_BELT, new ItemDefinition
            {
                ItemType = ItemType.GIANTS_BELT,
                Name = "Giant's Belt",
                Symbol = "GB",
                Description = "+150 Health",
                Bonuses = new() { new() { Stat = StatType.HEALTH, Value = 150 } }
            }},
            { ItemType.RECURVE_BOW, new ItemDefinition
            {
                ItemType = ItemType.RECURVE_BOW,
                Name = "Recurve Bow",
                Symbol = "RB",
                Description = "+15% Attack Speed",
                Bonuses = new() { new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true } }
            }},
            { ItemType.NEEDLESSLY_LARGE_ROD, new ItemDefinition
            {
                ItemType = ItemType.NEEDLESSLY_LARGE_ROD,
                Name = "Needlessly Large Rod",
                Symbol = "NR",
                Description = "+20% Spell Power",
                Bonuses = new() { new() { Stat = StatType.SPELL_POWER, Value = 0.20, IsMultiplicative = true } }
            }},

            // ── Combined items ──
            { ItemType.INFINITY_EDGE, new ItemDefinition
            {
                ItemType = ItemType.INFINITY_EDGE, IsCombined = true,
                Name = "Infinity Edge", Symbol = "IE",
                Description = "+35 Attack",
                Bonuses = new() { new() { Stat = StatType.ATTACK, Value = 35 } }
            }},
            { ItemType.GUARDIAN_ANGEL, new ItemDefinition
            {
                ItemType = ItemType.GUARDIAN_ANGEL, IsCombined = true,
                Name = "Guardian Angel", Symbol = "GA",
                Description = "+15 Attack, +20 Defense, +50 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 15 },
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.HEALTH, Value = 50 },
                }
            }},
            { ItemType.HEXTECH_GUNBLADE, new ItemDefinition
            {
                ItemType = ItemType.HEXTECH_GUNBLADE, IsCombined = true,
                Name = "Hextech Gunblade", Symbol = "HG",
                Description = "+15 Attack, +20 Resistance, +10% Life Steal",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 15 },
                    new() { Stat = StatType.RESISTANCE, Value = 20 },
                    new() { Stat = StatType.LIFE_STEAL, Value = 0.10 },
                }
            }},
            { ItemType.BLOODTHIRSTER, new ItemDefinition
            {
                ItemType = ItemType.BLOODTHIRSTER, IsCombined = true,
                Name = "Bloodthirster", Symbol = "BT",
                Description = "+15 Attack, +150 Health, +15% Life Steal",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 15 },
                    new() { Stat = StatType.HEALTH, Value = 150 },
                    new() { Stat = StatType.LIFE_STEAL, Value = 0.15 },
                }
            }},
            { ItemType.BLADE_OF_THE_RUINED_KING, new ItemDefinition
            {
                ItemType = ItemType.BLADE_OF_THE_RUINED_KING, IsCombined = true,
                Name = "Blade of the Ruined King", Symbol = "BK",
                Description = "+20 Attack, +20% Attack Speed",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 20 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.20, IsMultiplicative = true },
                }
            }},
            { ItemType.SPELLBLADE, new ItemDefinition
            {
                ItemType = ItemType.SPELLBLADE, IsCombined = true,
                Name = "Spellblade", Symbol = "SB",
                Description = "+20 Attack, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 20 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.BRAMBLE_VEST, new ItemDefinition
            {
                ItemType = ItemType.BRAMBLE_VEST, IsCombined = true,
                Name = "Bramble Vest", Symbol = "BV",
                Description = "+45 Defense",
                Bonuses = new() { new() { Stat = StatType.DEFENSE, Value = 45 } }
            }},
            { ItemType.GARGOYLE_STONEPLATE, new ItemDefinition
            {
                ItemType = ItemType.GARGOYLE_STONEPLATE, IsCombined = true,
                Name = "Gargoyle Stoneplate", Symbol = "GS",
                Description = "+25 Defense, +25 Resistance",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 25 },
                    new() { Stat = StatType.RESISTANCE, Value = 25 },
                }
            }},
            { ItemType.WARMOGS_ARMOR, new ItemDefinition
            {
                ItemType = ItemType.WARMOGS_ARMOR, IsCombined = true,
                Name = "Warmog's Armor", Symbol = "WA",
                Description = "+20 Defense, +200 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.HEALTH, Value = 200 },
                }
            }},
            { ItemType.PHANTOM_DANCER, new ItemDefinition
            {
                ItemType = ItemType.PHANTOM_DANCER, IsCombined = true,
                Name = "Phantom Dancer", Symbol = "PD",
                Description = "+20 Defense, +15% Attack Speed, +50 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true },
                    new() { Stat = StatType.HEALTH, Value = 50 },
                }
            }},
            { ItemType.IONIC_SPARK, new ItemDefinition
            {
                ItemType = ItemType.IONIC_SPARK, IsCombined = true,
                Name = "Ionic Spark", Symbol = "IS",
                Description = "+20 Defense, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.DRAGONS_CLAW, new ItemDefinition
            {
                ItemType = ItemType.DRAGONS_CLAW, IsCombined = true,
                Name = "Dragon's Claw", Symbol = "DC",
                Description = "+45 Resistance",
                Bonuses = new() { new() { Stat = StatType.RESISTANCE, Value = 45 } }
            }},
            { ItemType.ZEPHYR, new ItemDefinition
            {
                ItemType = ItemType.ZEPHYR, IsCombined = true,
                Name = "Zephyr", Symbol = "ZP",
                Description = "+20 Resistance, +200 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.RESISTANCE, Value = 20 },
                    new() { Stat = StatType.HEALTH, Value = 200 },
                }
            }},
            { ItemType.WITS_END, new ItemDefinition
            {
                ItemType = ItemType.WITS_END, IsCombined = true,
                Name = "Wit's End", Symbol = "WE",
                Description = "+20 Resistance, +15% Attack Speed, +5 Mana Regen",
                Bonuses = new()
                {
                    new() { Stat = StatType.RESISTANCE, Value = 20 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true },
                    new() { Stat = StatType.MANA_REGEN, Value = 5 },
                }
            }},
            { ItemType.RABADONS_DEATHCAP, new ItemDefinition
            {
                ItemType = ItemType.RABADONS_DEATHCAP, IsCombined = true,
                Name = "Rabadon's Deathcap", Symbol = "RD",
                Description = "+25 Resistance, +30% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.RESISTANCE, Value = 25 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.30, IsMultiplicative = true },
                }
            }},
            { ItemType.TITANS_RESOLVE, new ItemDefinition
            {
                ItemType = ItemType.TITANS_RESOLVE, IsCombined = true,
                Name = "Titan's Resolve", Symbol = "TR",
                Description = "+350 Health",
                Bonuses = new() { new() { Stat = StatType.HEALTH, Value = 350 } }
            }},
            { ItemType.ZEKES_HERALD, new ItemDefinition
            {
                ItemType = ItemType.ZEKES_HERALD, IsCombined = true,
                Name = "Zeke's Herald", Symbol = "ZH",
                Description = "+150 Health, +15% Attack Speed, +10% Life Steal",
                Bonuses = new()
                {
                    new() { Stat = StatType.HEALTH, Value = 150 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true },
                    new() { Stat = StatType.LIFE_STEAL, Value = 0.10 },
                }
            }},
            { ItemType.MORELLONOMICON, new ItemDefinition
            {
                ItemType = ItemType.MORELLONOMICON, IsCombined = true,
                Name = "Morellonomicon", Symbol = "MN",
                Description = "+150 Health, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.HEALTH, Value = 150 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.RUNAANS_HURRICANE, new ItemDefinition
            {
                ItemType = ItemType.RUNAANS_HURRICANE, IsCombined = true,
                Name = "Runaan's Hurricane", Symbol = "RH",
                Description = "+35% Attack Speed",
                Bonuses = new() { new() { Stat = StatType.ATTACK_SPEED, Value = 0.35, IsMultiplicative = true } }
            }},
            { ItemType.GUINSOOS_RAGEBLADE, new ItemDefinition
            {
                ItemType = ItemType.GUINSOOS_RAGEBLADE, IsCombined = true,
                Name = "Guinsoo's Rageblade", Symbol = "GR",
                Description = "+20% Attack Speed, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.20, IsMultiplicative = true },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.ARCHANGELS_STAFF, new ItemDefinition
            {
                ItemType = ItemType.ARCHANGELS_STAFF, IsCombined = true,
                Name = "Archangel's Staff", Symbol = "AR",
                Description = "+45% Spell Power, +5 Mana Regen",
                Bonuses = new()
                {
                    new() { Stat = StatType.SPELL_POWER, Value = 0.45, IsMultiplicative = true },
                    new() { Stat = StatType.MANA_REGEN, Value = 5 },
                }
            }},
        };
    }
}
