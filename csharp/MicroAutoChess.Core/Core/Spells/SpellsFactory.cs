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
                "Fireball" => new FireballSpell(),
                "Spin Slash" => new SpinSlashSpell(),
                "Heal" => new SelfHealSpell(),
                "Assassin Blink" => new AssassinBlinkSpell(),
                "Attack Speed Buff" => new AttackSpeedBuffSpell(),
                "Lightning" => new LightningSpell(),
                "Self Shield" => new SelfShieldSpell(),
                "Bash" => new SingleTargetStunSpell(),
                "Shockwave" => new AoEStunSpell(),
                "Plague" => new SingleTargetDotSpell(),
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
