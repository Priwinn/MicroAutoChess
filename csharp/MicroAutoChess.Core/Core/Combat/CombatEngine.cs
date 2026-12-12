using System;
using System.Collections.Generic;
using System.Linq;
using MicroAutoChess.Core.Items;
using MicroAutoChess.Core.Spells;
using MicroAutoChess.Core.Traits;

namespace MicroAutoChess.Core
{
    public class PlannedAction
    {
        public Unit Unit { get; set; }
        public CombatAction ActionType { get; set; }
        public AbstractSpell? SpellInstance { get; set; }
        public Unit? Target { get; set; }
        public (int, int)? TargetPosition { get; set; }
        public int ResolutionFrame { get; set; }
        public int PlannedFrame { get; set; }
        public string Description { get; set; } = string.Empty;
        public (int, int)? StartPosition { get; set; }

        public PlannedAction(Unit unit, CombatAction action)
        {
            Unit = unit;
            ActionType = action;
        }
    }

    public class ActionTiming
    {
        public double AttackDelay { get; set; } = 10;
        public double MoveDelay { get; set; } = 4;
        public double SpellDelay { get; set; } = 10;
        public double WaitDelay { get; set; } = 2;

        public double GetDelay(CombatAction action)
        {
            return action switch
            {
                CombatAction.ATTACK => AttackDelay,
                CombatAction.MOVE => MoveDelay,
                CombatAction.CAST_SPELL => SpellDelay,
                CombatAction.WAIT => WaitDelay,
                _ => WaitDelay
            };
        }
    }

    public class CombatEngine
    {
        private Board _board;
        private Player _player1;
        private Player _player2;
        private DeterministicRandom _rng;
        public GameParams? Params { get; private set; }
        public int FrameNumber { get; private set; } = 0;
        public int MaxFrames { get; set; } = 2000;
        public List<CombatEvent> CombatLog { get; } = new List<CombatEvent>();

        public ActionTiming ActionTiming { get; set; }
        public List<PlannedAction> ActionQueue { get; set; } = new List<PlannedAction>();

        public int? CombatSeed { get; private set; }

        /// <summary>Trait summaries snapshotted at combat start (unaffected by unit deaths).</summary>
        public Dictionary<Team, List<TraitSummary>> TraitSnapshots { get; private set; } = new();

        public CombatEngine(Board board, Player p1, Player p2, int? combatSeed = null, ActionTiming? actionTiming = null, GameParams? gameParams = null)
        {
            _board = board;
            _player1 = p1;
            _player2 = p2;
            Params = gameParams;
            CombatSeed = combatSeed;
            _rng = new DeterministicRandom(combatSeed ?? 0);
            MaxFrames = gameParams?.MaxCombatFrames ?? 2000;
            ActionTiming = actionTiming ?? new ActionTiming
            {
                AttackDelay = gameParams?.AttackDelay ?? 10,
                MoveDelay = gameParams?.MoveDelay ?? 4,
                SpellDelay = gameParams?.CombatSpellDelay ?? 10,
                WaitDelay = gameParams?.WaitDelay ?? 2,
            };
            CombatLog.Clear();
            SetTeams();
            ApplyTraitBonuses();
            ApplyItemBonuses();
            SnapshotTraits();
            ResetUnitHealth();
        }

        public void SetTeams()
        {
            foreach (var u in _player1.UnitsOnBoard.Values.Where(u => u != null)) { u!.Team = Team.TEAM_1; u.CombatLog = CombatLog; }
            foreach (var u in _player2.UnitsOnBoard.Values.Where(u => u != null)) { u!.Team = Team.TEAM_2; u.CombatLog = CombatLog; }
        }

        private void ApplyTraitBonuses()
        {
            var team1Units = _player1.UnitsOnBoard.Values.Where(u => u != null).Select(u => u!);
            var team2Units = _player2.UnitsOnBoard.Values.Where(u => u != null).Select(u => u!);
            TraitManager.ApplyTraitBonuses(team1Units, Team.TEAM_1, Params);
            TraitManager.ApplyTraitBonuses(team2Units, Team.TEAM_2, Params);
        }

        private void ApplyItemBonuses()
        {
            var allUnits = _player1.UnitsOnBoard.Values
                .Concat(_player2.UnitsOnBoard.Values)
                .Where(u => u != null)
                .Select(u => u!);
            foreach (var unit in allUnits)
            {
                foreach (var item in unit.EquippedItems)
                {
                    var def = item.GetDefinition(Params);
                    foreach (var bonus in def.Bonuses)
                    {
                        var se = StatusEffect.CreateStatBuff(
                            def.Name, unit.Id, unit.Team,
                            bonus.Stat, bonus.Value, int.MaxValue, bonus.IsMultiplicative);
                        unit.ActiveStatusEffects.Add(se);
                    }
                }
            }
        }

        private void SnapshotTraits()
        {
            var team1Units = _player1.UnitsOnBoard.Values.Where(u => u != null).Select(u => u!);
            var team2Units = _player2.UnitsOnBoard.Values.Where(u => u != null).Select(u => u!);
            TraitSnapshots[Team.TEAM_1] = TraitManager.GetTraitSummary(team1Units, Params);
            TraitSnapshots[Team.TEAM_2] = TraitManager.GetTraitSummary(team2Units, Params);
        }

        private void ResetUnitHealth()
        {
            foreach (var u in _player1.UnitsOnBoard.Values.Where(u => u != null))
                u!.CurrentHealth = u.GetMaxHealth();
            foreach (var u in _player2.UnitsOnBoard.Values.Where(u => u != null))
                u!.CurrentHealth = u.GetMaxHealth();
        }

        public int SimulateCombat()
        {
            CombatLog.Clear();
            ActionQueue.Clear();
            FrameNumber = 0;

            if (CombatSeed.HasValue)
            {
                CombatLog.Add(new CombatEvent { FrameNumber = 0, EventType = CombatEventType.START_EVENT, Description = $"Combat started with seed: {CombatSeed.Value}, ActionTiming: {ActionTiming.GetDelay(CombatAction.ATTACK)}" });
            }

            while (FrameNumber < MaxFrames)
            {
                var allUnits = _player1.UnitsOnBoard.Values.Concat(_player2.UnitsOnBoard.Values).Where(u => u != null && u.IsAlive()).Select(u => u!).ToList();
                if (!allUnits.Any()) break;

                bool team1Alive = allUnits.Any(u => u.Team == Team.TEAM_1);
                bool team2Alive = allUnits.Any(u => u.Team == Team.TEAM_2);
                if (!team1Alive) return 2;
                if (!team2Alive) return 1;

                ExecuteDelayedFrame();
            }

            double team1Health = _player1.UnitsOnBoard.Values.Where(u => u != null && u.IsAlive()).Sum(u => u!.CurrentHealth);
            double team2Health = _player2.UnitsOnBoard.Values.Where(u => u != null && u.IsAlive()).Sum(u => u!.CurrentHealth);
            if (team1Health > team2Health) return 1;
            if (team2Health > team1Health) return 2;
            return 0;
        }

        // Backwards-compatible overload used by existing tests
        public int SimulateCombat(int maxFrames)
        {
            MaxFrames = maxFrames;
            return SimulateCombat();
        }

        public void ExecuteDelayedFrame()
        {
            FrameNumber += 1;

            var allUnits = _player1.UnitsOnBoard.Values.Concat(_player2.UnitsOnBoard.Values).Where(u => u != null && u.IsAlive()).Select(u => u!).ToList();
            allUnits.Sort((a, b) =>
            {
                if (!a.Position.HasValue) return 1;
                if (!b.Position.HasValue) return -1;
                return (a.Position.Value.Item1 * _board.Size.Item2 + a.Position.Value.Item2).CompareTo(b.Position.Value.Item1 * _board.Size.Item2 + b.Position.Value.Item2);
            });

            ExecuteQueuedActions();
            TickStatusEffects(allUnits);
            PlanActions(allUnits);
            CleanupDeadUnits(allUnits);
        }

        private void ExecuteQueuedActions()
        {
            var actionsToExecute = ActionQueue.Where(a => a.ResolutionFrame <= FrameNumber).ToList();
            ActionQueue = ActionQueue.Where(a => a.ResolutionFrame > FrameNumber).ToList();
            if (!actionsToExecute.Any()) return;

            var attackActions = actionsToExecute.Where(a => a.ActionType == CombatAction.ATTACK).ToList();
            var moveActions = actionsToExecute.Where(a => a.ActionType == CombatAction.MOVE).ToList();
            var spellActions = actionsToExecute.Where(a => a.ActionType == CombatAction.CAST_SPELL).ToList();

            if (attackActions.Any()) ExecuteAttacksSimultaneously(attackActions);
            if (spellActions.Any()) ExecuteSpellsSimultaneously(spellActions);
            if (moveActions.Any()) ExecuteMovesSimultaneously(moveActions);
        }

        private void TickStatusEffects(List<Unit> allUnits)
        {
            foreach (var unit in allUnits)
            {
                if (unit.ActiveStatusEffects.Count > 0)
                    unit.TickStatusEffects(FrameNumber, _rng);
            }

            // Passive mana regen tick
            int tickInterval = Params?.ManaRegenTickInterval ?? 10;
            if (tickInterval > 0 && FrameNumber % tickInterval == 0)
            {
                foreach (var unit in allUnits)
                {
                    double manaRegen = unit.GetManaRegen();
                    if (manaRegen > 0 && !unit.IsManaLocked)
                        unit.CurrentMana = Math.Min(unit.BaseStats.MaxMana, unit.CurrentMana + manaRegen);
                }
            }
        }

        private void PlanActions(List<Unit> allUnits)
        {
            var positionConflicts = new Dictionary<(int, int), List<PlannedAction>>();

            foreach (var unit in allUnits)
            {
                if (!unit.IsAlive()) continue;
                if (unit.IsStunned) continue;
                bool hasPending = ActionQueue.Any(a => a.Unit.Id == unit.Id);
                if (hasPending) continue;

                var action = PlanUnitAction(unit, allUnits);
                if (action == null || action.ActionType == CombatAction.WAIT) continue;

                double delay = ActionTiming.GetDelay(action.ActionType);
                if (action.ActionType == CombatAction.ATTACK)
                {
                    double initiativeNeeded = (delay - unit.BasicAttackOverflow);
                    double framesToWait = initiativeNeeded / unit.GetAttackSpeed();
                    int roundedFrames = (int)Math.Ceiling(framesToWait);
                    unit.BasicAttackOverflow = (roundedFrames * unit.GetAttackSpeed() - initiativeNeeded);
                    action.ResolutionFrame = FrameNumber + roundedFrames;
                }
                else if (action.ActionType == CombatAction.CAST_SPELL && action.SpellInstance != null)
                {
                    action.ResolutionFrame = FrameNumber + action.Unit.BaseStats.Spell!.SpellDelay;
                }
                else
                {
                    action.ResolutionFrame = FrameNumber + (int)delay;
                }

                action.PlannedFrame = FrameNumber;
                action.StartPosition = unit.Position;

                if (action.ActionType == CombatAction.MOVE && action.TargetPosition.HasValue)
                {
                    var pos = action.TargetPosition.Value;
                    if (!positionConflicts.ContainsKey(pos)) positionConflicts[pos] = new List<PlannedAction>();
                    positionConflicts[pos].Add(action);
                }
                else
                {
                    ActionQueue.Add(action);
                }

                CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = action.Unit, Target = action.Target, EventType = CombatEventType.ACTION_PLANNED, SpellName = action.SpellInstance?.Name, Description = $"{action.Unit.UnitType} plans {action.ActionType} to {(action.TargetPosition.HasValue ? action.TargetPosition.ToString() : action.Target?.ToString())} (resolves in frame {action.ResolutionFrame})" });
            }

            foreach (var kv in positionConflicts)
            {
                var pos = kv.Key; var actions = kv.Value;
                if (actions.Count > 1)
                {
                    var chosen = actions[_rng.Next(actions.Count)];
                    ActionQueue.Add(chosen);
                    _board.SetPlanned(chosen.TargetPosition!.Value, chosen.Unit);
                    chosen.Unit.PlannedPosition = chosen.TargetPosition;
                    foreach (var action in actions)
                    {
                        if (action != chosen)
                        {
                            action.ActionType = CombatAction.WAIT;
                            action.ResolutionFrame = FrameNumber + (int)ActionTiming.GetDelay(CombatAction.MOVE);
                            ActionQueue.Add(action);
                            CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = action.Unit, EventType = CombatEventType.CONFLICT_RESOLVED, Description = $"Movement plan conflict at {pos}: {action.Unit.UnitType} was set to WAIT." });
                        }
                    }
                    CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = chosen.Unit, EventType = CombatEventType.CONFLICT_RESOLVED, Position = pos, Description = $"Movement plan conflict at {pos}: {chosen.Unit.UnitType} was randomly chosen to be resolved." });
                }
                else
                {
                    var a = actions[0];
                    ActionQueue.Add(a);
                    _board.SetPlanned(a.TargetPosition!.Value, a.Unit);
                    a.Unit.PlannedPosition = a.TargetPosition;
                }
            }
        }

        private PlannedAction? PlanUnitAction(Unit unit, List<Unit> allUnits)
        {
            var enemies = allUnits.Where(u => u.IsAlive() && u.Team != unit.Team).ToList();
            if (!enemies.Any() || !unit.Position.HasValue) return new PlannedAction(unit, CombatAction.WAIT);

            if (unit.CurrentMana >= unit.BaseStats.MaxMana && unit.BaseStats.Spell != null && unit.BaseStats.Spell.Ranged == false)
            {
                bool valid = unit.BaseStats.Spell.Prepare(unit, _board);
                if (valid)
                {
                    unit.CurrentMana -= unit.BaseStats.MaxMana;
                    var pa = new PlannedAction(unit, CombatAction.CAST_SPELL) { SpellInstance = unit.BaseStats.Spell, Target = unit.BaseStats.Spell.Target };
                    return pa;
                }
                // No valid spell target right now: fall through to attack/move
                // instead of crashing the combat (latent bug found by M4 sweep,
                // seed 1001 variant-pool config). Mana is not deducted.
            }

            var target = FindTarget(unit, enemies);
            if (target == null || !target.Position.HasValue) return new PlannedAction(unit, CombatAction.WAIT);

            double distance = _board.L2Distance(unit.Position.Value, target.Position.Value);

            if (unit.CurrentMana >= unit.BaseStats.MaxMana && unit.BaseStats.Spell != null && unit.BaseStats.Spell.Ranged && distance <= unit.BaseStats.Spell.Range)
            {
                bool valid = unit.BaseStats.Spell.Prepare(unit, _board);
                if (valid)
                {
                    unit.CurrentMana -= unit.BaseStats.MaxMana;
                    return new PlannedAction(unit, CombatAction.CAST_SPELL) { SpellInstance = unit.BaseStats.Spell, Target = unit.BaseStats.Spell.Target };
                }
                // No valid spell target right now: fall through to attack/move.
            }

            if (distance <= unit.BaseStats.Range + _board.RangeOffset * unit.BaseStats.Range)
            {
                return new PlannedAction(unit, CombatAction.ATTACK) { Target = target };
            }
            else
            {
                var targetPos = PlanMovement(unit, target);
                if (targetPos == unit.Position) return new PlannedAction(unit, CombatAction.WAIT);
                return new PlannedAction(unit, CombatAction.MOVE) { TargetPosition = targetPos };
            }
        }

        private (int, int)? PlanMovement(Unit unit, Unit target)
        {
            if (!unit.Position.HasValue || !target.Position.HasValue) return null;
            var path = _board.FindPathToRangeGuided(unit.Position.Value, target.Position.Value, unit.BaseStats.Range + _board.RangeOffset * unit.BaseStats.Range);
            if (path != null && path.Count > 1) return path[1];
            return unit.Position;
        }

        private void ExecuteAttacksSimultaneously(List<PlannedAction> attacks)
        {
            var aliveFlags = attacks.Select(a => a.Unit.IsAlive()).ToList();
            for (int i = 0; i < attacks.Count; i++)
            {
                var action = attacks[i];
                if (!aliveFlags[i] || action.Target == null || !action.Target.IsAlive())
                {
                    CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, EventType = CombatEventType.FAILED_ATTACK, Source = action.Unit, Target = action.Target, Description = $"Attack from {action.Unit.UnitType} fails (target dead)" });
                    continue;
                }

                action.Unit.AddBasicAttackMana();
                var (premitigated, critBool) = action.Unit.GetBasicFinalDamage(_rng.NextDouble());
                var dmg = new Damage { Value = premitigated, Crit = critBool, DmgType = DamageType.PHYSICAL, FrameNumber = FrameNumber, SourceUnitId = action.Unit.Id, TargetUnitId = action.Target.Id, SpellName = "BasicAttack" };
                action.Target.TakeDamage(dmg, action.Unit, "BasicAttack");
            }
        }

        private void ExecuteSpellsSimultaneously(List<PlannedAction> spells)
        {
            foreach (var action in spells)
            {
                if (!action.Unit.IsAlive() || action.Target == null || !action.Target.IsAlive()) continue;
                var spellInstance = action.Unit.BaseStats.Spell!;
                spellInstance.Execute(action.Unit, _board, FrameNumber, critRate: action.Unit.BaseStats.CritRate, critDmg: action.Unit.BaseStats.CritDmg, canCrit: action.Unit.SpellCrit, critRoll: _rng.NextDouble());
                CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = action.Unit, Target = action.Target, EventType = CombatEventType.SPELL_EXECUTED, SpellName = spellInstance.Name, SpellInstance = spellInstance, Description = $"{action.Unit.UnitType} casts a {spellInstance.Name} spell (planned in frame {action.PlannedFrame})" });
            }
        }

        private void ExecuteMovesSimultaneously(List<PlannedAction> moves)
        {
            var validMoves = moves.Where(a => a.Unit.IsAlive()).ToList();
            foreach (var action in validMoves)
            {
                var oldPos = action.Unit.Position;
                var newPos = action.TargetPosition;
                if (oldPos.HasValue && newPos.HasValue)
                {
                    bool moved = _board.MoveUnit(oldPos.Value, newPos.Value);
                    if (moved)
                    {
                        CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = action.Unit, EventType = CombatEventType.MOVE_EXECUTED, Position = newPos, Description = $"{action.Unit.UnitType} moves to {newPos} (planned in frame {action.PlannedFrame})" });
                    }
                    else
                    {
                        CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = action.Unit, EventType = CombatEventType.FAILED_MOVE, Position = newPos, Description = $"{action.Unit.UnitType} failed to move to {newPos} (occupied); cancelling movement." });
                        foreach (var pending in ActionQueue.Where(p => p.Unit.Id == action.Unit.Id).ToList())
                        {
                            pending.ActionType = CombatAction.WAIT;
                            pending.StartPosition = null;
                            pending.Description = $"Cancelled move to {pending.TargetPosition} (tile occupied)";
                        }
                    }
                }
            }
        }

        private void CleanupDeadUnits(List<Unit> allUnits)
        {
            foreach (var unit in allUnits.ToList())
            {
                if (!unit.IsAlive() && unit.Position.HasValue)
                {
                    CombatLog.Add(new CombatEvent { FrameNumber = FrameNumber, Source = null, Target = unit, EventType = CombatEventType.UNIT_DIED, Description = $"{unit.UnitType} is defeated!" });
                    _board.RemoveUnitFromCell(unit.Position.Value);
                    if (unit.PlannedPosition.HasValue) _board.RemoveUnitFromCell(unit.PlannedPosition.Value);
                    ActionQueue = ActionQueue.Where(a => a.Unit != unit).ToList();
                }
            }
            allUnits.RemoveAll(u => !u.IsAlive());
        }

        private Unit? FindTarget(Unit unit, List<Unit> enemies)
        {
            if (!enemies.Any() || !unit.Position.HasValue) return null;

            if (unit.CurrentTarget != null && enemies.Contains(unit.CurrentTarget) && _board.PathfindDistanceToRange(unit.Position.Value, unit.CurrentTarget.Position!.Value, unit.BaseStats.Range + _board.RangeOffset * unit.BaseStats.Range) <= 1)
            {
                return unit.CurrentTarget;
            }

            Unit? closest = null;
            double minDistance = double.PositiveInfinity;
            int bestCount = 1;

            enemies.Sort((a, b) => _board.L2Distance(unit.Position.Value, a.Position!.Value).CompareTo(_board.L2Distance(unit.Position.Value, b.Position!.Value)));
            foreach (var enemy in enemies.Take(3))
            {
                if (!enemy.Position.HasValue) continue;
                double distance = _board.PathfindDistanceToRange(unit.Position.Value, enemy.Position.Value, unit.BaseStats.Range + _board.RangeOffset * unit.BaseStats.Range);
                if (double.IsPositiveInfinity(distance)) continue;
                if (distance < minDistance) { minDistance = distance; closest = enemy; bestCount = 1; }
                else if (Math.Abs(distance - minDistance) < 1e-9)
                {
                    double l2cur = _board.L2Distance(unit.Position.Value, closest!.Position!.Value);
                    double l2new = _board.L2Distance(unit.Position.Value, enemy.Position!.Value);
                    if (Math.Abs(l2new - l2cur) < 1e-9)
                    {
                        if (_rng.NextDouble() < 1.0 / bestCount) closest = enemy;
                        bestCount += 1;
                    }
                    else if (l2new <= l2cur) closest = enemy;
                }
            }

            if (closest == null)
            {
                foreach (var enemy in enemies.Skip(3))
                {
                    if (!enemy.Position.HasValue) continue;
                    double distance = _board.PathfindDistanceToRange(unit.Position.Value, enemy.Position.Value, unit.BaseStats.Range + _board.RangeOffset * unit.BaseStats.Range);
                    if (double.IsPositiveInfinity(distance)) continue;
                    if (distance < minDistance) { minDistance = distance; closest = enemy; bestCount = 1; }
                    else if (Math.Abs(distance - minDistance) < 1e-9)
                    {
                        double l2cur = _board.L2Distance(unit.Position.Value, closest!.Position!.Value);
                        double l2new = _board.L2Distance(unit.Position.Value, enemy.Position!.Value);
                        if (Math.Abs(l2new - l2cur) < 1e-9)
                        {
                            if (_rng.NextDouble() < 1.0 / bestCount) closest = enemy;
                            bestCount += 1;
                        }
                        else if (l2new <= l2cur) closest = enemy;
                    }
                }
            }

            unit.CurrentTarget = closest;
            return closest;
        }

        // ── Forking (M2 forward model) ──

        private CombatEngine(Board board, Player p1, Player p2, GameParams? gp, int? seed,
            DeterministicRandom rng, int frameNumber, int maxFrames, ActionTiming timing)
        {
            _board = board;
            _player1 = p1;
            _player2 = p2;
            Params = gp;
            CombatSeed = seed;
            _rng = rng;
            FrameNumber = frameNumber;
            MaxFrames = maxFrames;
            ActionTiming = timing;
        }

        /// <summary>
        /// Exact fork of a live engine: cloned board/players/units/spells/log/
        /// queue and RNG state. Does NOT re-apply trait/item bonuses or reset
        /// health (unlike the public constructor). Stepping the fork never
        /// mutates this engine. Unit Ids are newly allocated by clones —
        /// compare events by (team, type, initial position), not raw Id.
        /// </summary>
        public CombatEngine Fork()
        {
            var unitMap = new Dictionary<Unit, Unit>();
            var itemMap = new Dictionary<Items.Item, Items.Item>();
            var p1c = _player1.Clone(unitMap, itemMap);
            var p2c = _player2.Clone(unitMap, itemMap);

            var playerMemo = new Dictionary<Player, Player>();
            Player Remap(Player orig)
            {
                if (ReferenceEquals(orig, _player1)) return p1c;
                if (ReferenceEquals(orig, _player2)) return p2c;
                if (!playerMemo.TryGetValue(orig, out var c)) { c = orig.Clone(unitMap, itemMap); playerMemo[orig] = c; }
                return c;
            }
            var boardC = _board.Clone(Remap, unitMap, itemMap);

            var timingC = new ActionTiming
            {
                AttackDelay = ActionTiming.AttackDelay,
                MoveDelay = ActionTiming.MoveDelay,
                SpellDelay = ActionTiming.SpellDelay,
                WaitDelay = ActionTiming.WaitDelay,
            };
            var fork = new CombatEngine(boardC, p1c, p2c, Params, CombatSeed, _rng.Clone(), FrameNumber, MaxFrames, timingC);

            Unit? RemapUnit(Unit? u) => u != null && unitMap.TryGetValue(u, out var c) ? c : null;

            foreach (var ev in CombatLog)
            {
                var spellCopy = ev.SpellInstance?.ShallowCopy();
                if (spellCopy != null) spellCopy.Target = RemapUnit(ev.SpellInstance!.Target);
                fork.CombatLog.Add(new CombatEvent
                {
                    FrameNumber = ev.FrameNumber,
                    Source = RemapUnit(ev.Source),
                    Target = RemapUnit(ev.Target),
                    EventType = ev.EventType,
                    SpellName = ev.SpellName,
                    Damage = ev.Damage,
                    RawDamage = ev.RawDamage,
                    DamageMitigated = ev.DamageMitigated,
                    CritBool = ev.CritBool,
                    IsDot = ev.IsDot,
                    DmgType = ev.DmgType,
                    Position = ev.Position,
                    Description = ev.Description,
                    MatchId = ev.MatchId,
                    SpellInstance = spellCopy,
                });
            }

            foreach (var a in ActionQueue)
            {
                var unitC = RemapUnit(a.Unit)!;
                fork.ActionQueue.Add(new PlannedAction(unitC, a.ActionType)
                {
                    SpellInstance = unitC.BaseStats.Spell,
                    Target = RemapUnit(a.Target),
                    TargetPosition = a.TargetPosition,
                    ResolutionFrame = a.ResolutionFrame,
                    PlannedFrame = a.PlannedFrame,
                    Description = a.Description,
                    StartPosition = a.StartPosition,
                });
            }

            foreach (var kv in TraitSnapshots)
                fork.TraitSnapshots[kv.Key] = kv.Value.Select(s => new TraitSummary
                {
                    TraitType = s.TraitType,
                    Name = s.Name,
                    CurrentCount = s.CurrentCount,
                    ActiveBreakpoint = s.ActiveBreakpoint,
                    NextBreakpoint = s.NextBreakpoint,
                    Breakpoints = (int[])s.Breakpoints.Clone(),
                    IsActive = s.IsActive,
                }).ToList();

            foreach (var u in p1c.UnitsOnBoard.Values.Concat(p2c.UnitsOnBoard.Values))
                if (u != null) u.CombatLog = fork.CombatLog;
            foreach (var u in p1c.Bench.Values.Concat(p2c.Bench.Values))
                if (u != null) u.CombatLog = fork.CombatLog;

            return fork;
        }

        public Dictionary<string, object> GetCombatSummary()
        {
            return new Dictionary<string, object>
            {
                ["total_frames"] = FrameNumber,
                ["total_events"] = CombatLog.Count,
                ["events"] = CombatLog,
                ["combat_seed"] = CombatSeed,
                ["action_timing"] = ActionTiming,
                ["pending_actions"] = ActionQueue.Count
            };
        }

        public void SetCombatSeed(int? seed)
        {
            CombatSeed = seed;
            _rng = new DeterministicRandom(seed ?? 0);
        }

        public int? GetCombatSeed() => CombatSeed;

        public void SetActionTiming(ActionTiming at) => ActionTiming = at;

        public List<PlannedAction> GetPendingActions() => new List<PlannedAction>(ActionQueue);
    }
}
