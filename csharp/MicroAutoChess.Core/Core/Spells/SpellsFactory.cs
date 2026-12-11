using System;
using System.Collections.Generic;

namespace MicroAutoChess.Core.Spells
{
    public static class SpellsFactory
    {
        public static AbstractSpell? GetSpellInstanceByName(string name, GameParams? gp = null)
        {
            AbstractSpell? spell = name switch
            {
                "single_target_magic_damage_splash" => new FireballSpell(),
                "adjacent_physical_damage" => new SpinSlashSpell(),
                "self_heal" => new SelfHealSpell(),
                "blink_lowest_health_physical_damage" => new AssassinBlinkSpell(),
                "self_attack_speed_buff" => new AttackSpeedBuffSpell(),
                "chain_magic_damage" => new LightningSpell(),
                "self_shield" => new SelfShieldSpell(),
                "single_target_physical_damage_stun" => new SingleTargetStunSpell(),
                "aoe_magic_damage_stun" => new AoEStunSpell(),
                "single_target_magic_damage_dot" => new SingleTargetDotSpell(),
                _ => null
            };
            if (spell != null && gp != null && gp.SpellParams.TryGetValue(name, out var cfg))
            {
                spell.Config = cfg;
                spell.InitFromConfig();
            }
            return spell;
        }
    }
}
