 
namespace MicroAutoChess.Core.Items
{ 
    /// </summary>
    public static class ItemRegistry
    {
        /// <summary>Item types that can drop from combat wins.</summary>
        public static readonly ItemType[] BasicItemTypes = new[]
        {
            ItemType.WARRIORS_BLADE, ItemType.LINKED_MAIL, ItemType.WARDING_CLOAK,
            ItemType.OGRE_BELT, ItemType.HUNTSMAN_BOW, ItemType.ARCHMAGE_ROD,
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
            { (ItemType.WARRIORS_BLADE, ItemType.WARRIORS_BLADE), ItemType.LIMITLESS_EDGE },
            { (ItemType.WARRIORS_BLADE, ItemType.LINKED_MAIL), ItemType.REBIRTH_PLATE },
            { (ItemType.WARRIORS_BLADE, ItemType.WARDING_CLOAK), ItemType.RUNEBLADE_HARVESTER },
            { (ItemType.WARRIORS_BLADE, ItemType.OGRE_BELT), ItemType.CRIMSON_LIFEBLADE },
            { (ItemType.WARRIORS_BLADE, ItemType.HUNTSMAN_BOW), ItemType.BONEBREAKER_BLADE },
            { (ItemType.WARRIORS_BLADE, ItemType.ARCHMAGE_ROD), ItemType.SPELL_EDGE },
            { (ItemType.LINKED_MAIL, ItemType.LINKED_MAIL), ItemType.THORNPLATE },
            { (ItemType.LINKED_MAIL, ItemType.WARDING_CLOAK), ItemType.STONEWARD_AEGIS },
            { (ItemType.LINKED_MAIL, ItemType.OGRE_BELT), ItemType.MOUNTAINHEART },
            { (ItemType.LINKED_MAIL, ItemType.HUNTSMAN_BOW), ItemType.EVASION_CLOAK },
            { (ItemType.LINKED_MAIL, ItemType.ARCHMAGE_ROD), ItemType.STORM_IDOL },
            { (ItemType.WARDING_CLOAK, ItemType.WARDING_CLOAK), ItemType.WYRMCLAW_MANTLE },
            { (ItemType.WARDING_CLOAK, ItemType.OGRE_BELT), ItemType.GALE_CHARM },
            { (ItemType.WARDING_CLOAK, ItemType.HUNTSMAN_BOW), ItemType.WARDING_BLADE },
            { (ItemType.WARDING_CLOAK, ItemType.ARCHMAGE_ROD), ItemType.DOOMSPIRE_CROWN },
            { (ItemType.OGRE_BELT, ItemType.OGRE_BELT), ItemType.BULWARK_VALOR },
            { (ItemType.OGRE_BELT, ItemType.HUNTSMAN_BOW), ItemType.RALLY_HORN },
            { (ItemType.OGRE_BELT, ItemType.ARCHMAGE_ROD), ItemType.BLIGHT_TOME },
            { (ItemType.HUNTSMAN_BOW, ItemType.HUNTSMAN_BOW), ItemType.TWIN_SHOT_BOW },
            { (ItemType.HUNTSMAN_BOW, ItemType.ARCHMAGE_ROD), ItemType.FURYBRAND },
            { (ItemType.ARCHMAGE_ROD, ItemType.ARCHMAGE_ROD), ItemType.ARCHONS_STAFF },
        };

        public static readonly Dictionary<ItemType, ItemDefinition> Definitions = new()
        {
            // ── Basic items ──
            { ItemType.WARRIORS_BLADE, new ItemDefinition
            {
                ItemType = ItemType.WARRIORS_BLADE,
                Name = "Warrior's Blade",
                Symbol = "LS",
                Description = "+15 Attack",
                Bonuses = new() { new() { Stat = StatType.ATTACK, Value = 15 } }
            }},
            { ItemType.LINKED_MAIL, new ItemDefinition
            {
                ItemType = ItemType.LINKED_MAIL,
                Name = "Linked Mail",
                Symbol = "CV",
                Description = "+20 Defense",
                Bonuses = new() { new() { Stat = StatType.DEFENSE, Value = 20 } }
            }},
            { ItemType.WARDING_CLOAK, new ItemDefinition
            {
                ItemType = ItemType.WARDING_CLOAK,
                Name = "Warding Cloak",
                Symbol = "NC",
                Description = "+20 Resistance",
                Bonuses = new() { new() { Stat = StatType.RESISTANCE, Value = 20 } }
            }},
            { ItemType.OGRE_BELT, new ItemDefinition
            {
                ItemType = ItemType.OGRE_BELT,
                Name = "Ogre Belt",
                Symbol = "GB",
                Description = "+150 Health",
                Bonuses = new() { new() { Stat = StatType.HEALTH, Value = 150 } }
            }},
            { ItemType.HUNTSMAN_BOW, new ItemDefinition
            {
                ItemType = ItemType.HUNTSMAN_BOW,
                Name = "Huntsman Bow",
                Symbol = "RB",
                Description = "+15% Attack Speed",
                Bonuses = new() { new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true } }
            }},
            { ItemType.ARCHMAGE_ROD, new ItemDefinition
            {
                ItemType = ItemType.ARCHMAGE_ROD,
                Name = "Archmage Rod",
                Symbol = "NR",
                Description = "+20% Spell Power",
                Bonuses = new() { new() { Stat = StatType.SPELL_POWER, Value = 0.20, IsMultiplicative = true } }
            }},

            // ── Combined items ──
            { ItemType.LIMITLESS_EDGE, new ItemDefinition
            {
                ItemType = ItemType.LIMITLESS_EDGE, IsCombined = true,
                Name = "Limitless Edge", Symbol = "IE",
                Description = "+35 Attack",
                Bonuses = new() { new() { Stat = StatType.ATTACK, Value = 35 } }
            }},
            { ItemType.REBIRTH_PLATE, new ItemDefinition
            {
                ItemType = ItemType.REBIRTH_PLATE, IsCombined = true,
                Name = "Rebirth Plate", Symbol = "GA",
                Description = "+15 Attack, +20 Defense, +50 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 15 },
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.HEALTH, Value = 50 },
                }
            }},
            { ItemType.RUNEBLADE_HARVESTER, new ItemDefinition
            {
                ItemType = ItemType.RUNEBLADE_HARVESTER, IsCombined = true,
                Name = "Runeblade Harvester", Symbol = "HG",
                Description = "+15 Attack, +20 Resistance, +10% Life Steal",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 15 },
                    new() { Stat = StatType.RESISTANCE, Value = 20 },
                    new() { Stat = StatType.LIFE_STEAL, Value = 0.10 },
                }
            }},
            { ItemType.CRIMSON_LIFEBLADE, new ItemDefinition
            {
                ItemType = ItemType.CRIMSON_LIFEBLADE, IsCombined = true,
                Name = "Crimson Lifeblade", Symbol = "BT",
                Description = "+15 Attack, +150 Health, +15% Life Steal",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 15 },
                    new() { Stat = StatType.HEALTH, Value = 150 },
                    new() { Stat = StatType.LIFE_STEAL, Value = 0.15 },
                }
            }},
            { ItemType.BONEBREAKER_BLADE, new ItemDefinition
            {
                ItemType = ItemType.BONEBREAKER_BLADE, IsCombined = true,
                Name = "Bonebreaker Blade", Symbol = "BK",
                Description = "+20 Attack, +20% Attack Speed",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 20 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.20, IsMultiplicative = true },
                }
            }},
            { ItemType.SPELL_EDGE, new ItemDefinition
            {
                ItemType = ItemType.SPELL_EDGE, IsCombined = true,
                Name = "Spellblade", Symbol = "SB",
                Description = "+20 Attack, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK, Value = 20 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.THORNPLATE, new ItemDefinition
            {
                ItemType = ItemType.THORNPLATE, IsCombined = true,
                Name = "Thornplate", Symbol = "BV",
                Description = "+45 Defense",
                Bonuses = new() { new() { Stat = StatType.DEFENSE, Value = 45 } }
            }},
            { ItemType.STONEWARD_AEGIS, new ItemDefinition
            {
                ItemType = ItemType.STONEWARD_AEGIS, IsCombined = true,
                Name = "Stoneward Aegis", Symbol = "GS",
                Description = "+25 Defense, +25 Resistance",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 25 },
                    new() { Stat = StatType.RESISTANCE, Value = 25 },
                }
            }},
            { ItemType.MOUNTAINHEART, new ItemDefinition
            {
                ItemType = ItemType.MOUNTAINHEART, IsCombined = true,
                Name = "Mountainheart", Symbol = "WA",
                Description = "+20 Defense, +200 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.HEALTH, Value = 200 },
                }
            }},
            { ItemType.EVASION_CLOAK, new ItemDefinition
            {
                ItemType = ItemType.EVASION_CLOAK, IsCombined = true,
                Name = "Evasion Cloak", Symbol = "PD",
                Description = "+20 Defense, +15% Attack Speed, +50 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true },
                    new() { Stat = StatType.HEALTH, Value = 50 },
                }
            }},
            { ItemType.STORM_IDOL, new ItemDefinition
            {
                ItemType = ItemType.STORM_IDOL, IsCombined = true,
                Name = "Storm Idol", Symbol = "IS",
                Description = "+20 Defense, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.DEFENSE, Value = 20 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.WYRMCLAW_MANTLE, new ItemDefinition
            {
                ItemType = ItemType.WYRMCLAW_MANTLE, IsCombined = true,
                Name = "Wyrmclaw Mantle", Symbol = "DC",
                Description = "+45 Resistance",
                Bonuses = new() { new() { Stat = StatType.RESISTANCE, Value = 45 } }
            }},
            { ItemType.GALE_CHARM, new ItemDefinition
            {
                ItemType = ItemType.GALE_CHARM, IsCombined = true,
                Name = "Zephyr", Symbol = "ZP",
                Description = "+20 Resistance, +200 Health",
                Bonuses = new()
                {
                    new() { Stat = StatType.RESISTANCE, Value = 20 },
                    new() { Stat = StatType.HEALTH, Value = 200 },
                }
            }},
            { ItemType.WARDING_BLADE, new ItemDefinition
            {
                ItemType = ItemType.WARDING_BLADE, IsCombined = true,
                Name = "Warding Blade", Symbol = "WE",
                Description = "+20 Resistance, +15% Attack Speed, +5 Mana Regen",
                Bonuses = new()
                {
                    new() { Stat = StatType.RESISTANCE, Value = 20 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true },
                    new() { Stat = StatType.MANA_REGEN, Value = 5 },
                }
            }},
            { ItemType.DOOMSPIRE_CROWN, new ItemDefinition
            {
                ItemType = ItemType.DOOMSPIRE_CROWN, IsCombined = true,
                Name = "Doomspire Crown", Symbol = "RD",
                Description = "+25 Resistance, +30% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.RESISTANCE, Value = 25 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.30, IsMultiplicative = true },
                }
            }},
            { ItemType.BULWARK_VALOR, new ItemDefinition
            {
                ItemType = ItemType.BULWARK_VALOR, IsCombined = true,
                Name = "Bulwark Valor", Symbol = "TR",
                Description = "+350 Health",
                Bonuses = new() { new() { Stat = StatType.HEALTH, Value = 350 } }
            }},
            { ItemType.RALLY_HORN, new ItemDefinition
            {
                ItemType = ItemType.RALLY_HORN, IsCombined = true,
                Name = "Rally Horn", Symbol = "ZH",
                Description = "+150 Health, +15% Attack Speed, +10% Life Steal",
                Bonuses = new()
                {
                    new() { Stat = StatType.HEALTH, Value = 150 },
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.15, IsMultiplicative = true },
                    new() { Stat = StatType.LIFE_STEAL, Value = 0.10 },
                }
            }},
            { ItemType.BLIGHT_TOME, new ItemDefinition
            {
                ItemType = ItemType.BLIGHT_TOME, IsCombined = true,
                Name = "Blight Tome", Symbol = "MN",
                Description = "+150 Health, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.HEALTH, Value = 150 },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.TWIN_SHOT_BOW, new ItemDefinition
            {
                ItemType = ItemType.TWIN_SHOT_BOW, IsCombined = true,
                Name = "Twin Shot Bow", Symbol = "RH",
                Description = "+35% Attack Speed",
                Bonuses = new() { new() { Stat = StatType.ATTACK_SPEED, Value = 0.35, IsMultiplicative = true } }
            }},
            { ItemType.FURYBRAND, new ItemDefinition
            {
                ItemType = ItemType.FURYBRAND, IsCombined = true,
                Name = "Furybrand", Symbol = "GR",
                Description = "+20% Attack Speed, +25% Spell Power",
                Bonuses = new()
                {
                    new() { Stat = StatType.ATTACK_SPEED, Value = 0.20, IsMultiplicative = true },
                    new() { Stat = StatType.SPELL_POWER, Value = 0.25, IsMultiplicative = true },
                }
            }},
            { ItemType.ARCHONS_STAFF, new ItemDefinition
            {
                ItemType = ItemType.ARCHONS_STAFF, IsCombined = true,
                Name = "Archon's Staff", Symbol = "AR",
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
