using System.Collections.Generic;

namespace MicroAutoChess.Core.Traits
{
    /// <summary>
    /// Central registry of all trait definitions and their breakpoints.
    /// </summary>
    public static class TraitRegistry
    {
        public static readonly Dictionary<TraitType, TraitDefinition> Definitions = new()
        {
            // ── Bulwark (Warrior, Tank, Ice Tank, Earth Tank) ──
            // Frontline synergy: grants defense and resistance to Bulwark units
            {
                TraitType.Bulwark, new TraitDefinition
                {
                    TraitType = TraitType.Bulwark,
                    Name = "Bulwark",
                    Breakpoints = new List<TraitBreakpoint>
                    {
                        new() { RequiredCount = 2, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.DEFENSE,    Value = 15 },
                            new() { Stat = TraitBonusStat.RESISTANCE, Value = 15 },
                        }},
                        new() { RequiredCount = 4, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.DEFENSE,    Value = 35 },
                            new() { Stat = TraitBonusStat.RESISTANCE, Value = 35 },
                        }},
                    }
                }
            },

            // ── Quickblade (Warrior, Archer, Assassin) ──
            // Aggressive melee/ranged hybrids: grants attack speed
            {
                TraitType.Quickblade, new TraitDefinition
                {
                    TraitType = TraitType.Quickblade,
                    Name = "Quickblade",
                    Breakpoints = new List<TraitBreakpoint>
                    {
                        new() { RequiredCount = 2, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.ATTACK_SPEED, Value = 0.15, IsMultiplicative = false },
                        }},
                        new() { RequiredCount = 3, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.ATTACK_SPEED, Value = 0.30, IsMultiplicative = false },
                        }},
                    }
                }
            },

            // ── Farshot (Archer, Forest Archer) ──
            // Ranged specialists: grants attack to Farshot units
            {
                TraitType.Farshot, new TraitDefinition
                {
                    TraitType = TraitType.Farshot,
                    Name = "Farshot",
                    Breakpoints = new List<TraitBreakpoint>
                    {
                        new() { RequiredCount = 2, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.ATTACK, Value = 20 },
                        }},
                    }
                }
            },

            // ── Spellweave (Mage, chain_magic_damage Mage) ──
            // Spell casters: grants spell power to all team
            {
                TraitType.Spellweave, new TraitDefinition
                {
                    TraitType = TraitType.Spellweave,
                    Name = "Spellweave",
                    Breakpoints = new List<TraitBreakpoint>
                    {
                        new() { RequiredCount = 2, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.SPELL_POWER, Value = 0.30, IsMultiplicative = false, Scope = TraitBonusScope.ALL_TEAM },
                        }},
                    }
                }
            },

            // ── Vitality (Assassin, Earth Tank, Forest Archer) ──
            // Nature synergy: grants bonus health to the whole team
            {
                TraitType.Vitality, new TraitDefinition
                {
                    TraitType = TraitType.Vitality,
                    Name = "Vitality",
                    Breakpoints = new List<TraitBreakpoint>
                    {
                        new() { RequiredCount = 2, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.HEALTH, Value = 150, Scope = TraitBonusScope.ALL_TEAM },
                        }},
                        new() { RequiredCount = 3, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.HEALTH, Value = 300, Scope = TraitBonusScope.ALL_TEAM },
                        }},
                    }
                }
            },

            // ── Aegis Aura (Mage, Tank, chain_magic_damage Mage, Ice Tank) ──
            // Aegis Aura affinity: grants magic resistance to the whole team
            {
                TraitType.Aegis Aura, new TraitDefinition
                {
                    TraitType = TraitType.Aegis Aura,
                    Name = "Aegis Aura",
                    Breakpoints = new List<TraitBreakpoint>
                    {
                        new() { RequiredCount = 2, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.RESISTANCE, Value = 15, Scope = TraitBonusScope.ALL_TEAM },
                        }},
                        new() { RequiredCount = 3, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.RESISTANCE, Value = 25, Scope = TraitBonusScope.ALL_TEAM },
                        }},
                        new() { RequiredCount = 4, Bonuses = new()
                        {
                            new() { Stat = TraitBonusStat.RESISTANCE, Value = 40, Scope = TraitBonusScope.ALL_TEAM },
                        }},
                    }
                }
            },
        };
    }
}
