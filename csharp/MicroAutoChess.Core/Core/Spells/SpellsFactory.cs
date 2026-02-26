using System;
using System.Collections.Generic;

namespace MicroAutoChess.Core.Spells
{
    public static class SpellsFactory
    {
        public static AbstractSpell? GetSpellInstanceByName(string name)
        {
            return name switch
            {
                "single_target_magic_damage_splash" => new FireballSpell(),
                "adjacent_physical_damage" => new SpinSlashSpell(),
                "self_heal" => new SelfHealSpell(),
                "blink_lowest_health_physical_damage" => new AssassinBlinkSpell(),
                "self_attack_speed_buff" => new AttackSpeedBuffSpell(),
                _ => null
            };
        }
    }
}
