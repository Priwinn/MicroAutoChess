using System;
using System.Collections.Generic;

namespace MicroAutoChess.Core.Spells
{
    public class SelfHealSpell : AbstractSpell
    {
        public double HealAmount { get; private set; } = 100.0;

        public SelfHealSpell() : base("self_heal")
        {
            SpellDelay = 1;
            Ranged = false;
        }

        public override void InitFromConfig()
        {
            if (Config == null) return;
            HealAmount = Config.HealAmount;
            SpellDelay = Config.SpellDelay;
            Ranged = Config.Ranged;
        }

        public override bool Prepare(Core.Unit source, Core.Board board)
        {
            Target = source;
            return true;
        }

        public override void Execute(Core.Unit source, Core.Board board, int frameNumber, double critRate = 0.0, double critDmg = 0.0, bool canCrit = false, double critRoll = 0.0)
        {
            if (Target == null) return;
            var t = Target;
            if (t.IsAlive())
            {
                double healAmount = HealAmount * SpellPower;
                var dmg = new MicroAutoChess.Core.Damage { Value = healAmount, self_heal = true, FrameNumber = frameNumber, SpellName = Name };
                try { t.self_heal(dmg, source); } catch { }
            }
        }

        public override string Description() => $"Heals the caster for {(int)(HealAmount * SpellPower)} health.";

        public override void UpdateLevel(int newLevel)
        {
            double baseAmt = Config?.HealAmount ?? 100.0;
            double perLevel = Config?.HealPerLevel ?? 50.0;
            HealAmount = baseAmt + (newLevel - 1) * perLevel;
        }

        public override Dictionary<string, object?> ToJson()
        {
            var d = base.ToJson();
            d["heal_amount"] = HealAmount;
            return d;
        }
    }
}
