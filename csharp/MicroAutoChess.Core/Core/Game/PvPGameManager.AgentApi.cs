using System;
using System.Collections.Generic;
using System.Linq;
using MicroAutoChess.Core.Items;

namespace MicroAutoChess.Core
{
    /// <summary>
    /// External-agent surface (M1/M3): immutable observations, serializable
    /// action DTOs resolved against live state, legal-action enumeration,
    /// and a synchronous submit. See docs/agents/AGENT-API.md.
    /// </summary>
    public partial class PvPGameManager
    {
        // ── Observation ──

        public Observation GetObservationForPlayer(int playerId)
        {
            var player = _players[playerId];
            var board = _boards[playerId];

            var bench = new List<UnitSnapshot?>(Params.BenchSize);
            for (int i = 0; i < Params.BenchSize; i++)
                bench.Add(player.Bench.TryGetValue(i, out var bu) && bu != null ? UnitSnapshotOf(bu, onBench: true, i) : null);

            var boardUnits = player.UnitsOnBoard.Values
                .Where(u => u != null).Select(u => u!)
                .OrderBy(u => u.Position!.Value.Item1).ThenBy(u => u.Position!.Value.Item2)
                .Select(u => UnitSnapshotOf(u, onBench: false, null)).ToList();

            var shop = new List<ShopSlotSnapshot>(Params.ShopSize);
            for (int i = 0; i < Params.ShopSize; i++)
            {
                var su = i < player.ShopUnits.Count ? player.ShopUnits[i] : null;
                shop.Add(su == null
                    ? new ShopSlotSnapshot { Index = i, IsEmpty = true }
                    : new ShopSlotSnapshot { Index = i, IsEmpty = false, UnitType = su.UnitType.ToString(), Level = su.Level, Rarity = su.Rarity.ToString(), Cost = su.GetCost() });
            }

            var opponents = new List<OpponentSnapshot>();
            foreach (var pid in _players.Keys.OrderBy(id => id))
            {
                if (pid == playerId) continue;
                var op = _players[pid];
                var units = op.UnitsOnBoard.Values.Where(u => u != null).Select(u => u!)
                    .OrderBy(u => u.Position!.Value.Item1).ThenBy(u => u.Position!.Value.Item2)
                    .Select(u => UnitSnapshotOf(u, onBench: false, null)).ToList();
                opponents.Add(new OpponentSnapshot
                {
                    PlayerId = pid,
                    IsAlive = IsPlayerAlive(pid),
                    Health = op.Health,
                    Level = op.Level,
                    BoardCount = units.Count,
                    TotalBoardLevel = units.Sum(u => u.Level),
                    BoardUnits = units,
                });
            }

            return new Observation
            {
                PlayerId = playerId,
                Round = CurrentRound,
                Phase = Phase.ToString(),
                Gold = player.Gold,
                Health = player.Health,
                Level = player.Level,
                Experience = player.Experience,
                XpToNextLevel = player.XpToNextLevel(),
                MaxLevel = Params.MaxLevel,
                MaxUnitsOnBoard = player.MaxUnitsOnBoard,
                ShopLocked = _lockedShops.Contains(playerId),
                IsAlive = IsPlayerAlive(playerId),
                AliveCount = _alivePlayers.Count,
                PlayerCount = _players.Count,
                Bench = bench,
                BoardUnits = boardUnits,
                Shop = shop,
                ItemInventory = player.ItemInventory.Select(i => i.ItemType.ToString()).ToList(),
                BagRemaining = UnitBag.GetRemainingByType().ToDictionary(kv => kv.Key.ToString(), kv => kv.Value),
                Opponents = opponents,
            };
        }

        private static UnitSnapshot UnitSnapshotOf(Unit u, bool onBench, int? benchIndex)
        {
            return new UnitSnapshot
            {
                UnitId = u.Id,
                UnitType = u.UnitType.ToString(),
                Level = u.Level,
                Rarity = u.Rarity.ToString(),
                Position = u.Position.HasValue ? new[] { u.Position.Value.Item1, u.Position.Value.Item2 } : null,
                OnBench = onBench,
                BenchIndex = benchIndex,
                Items = u.EquippedItems.Select(i => i.ItemType.ToString()).ToArray(),
                Cost = u.GetCost(),
                SellValue = u.GetSellValue(),
                SpellName = u.BaseStats.Spell?.Name,
                CurrentHealth = u.CurrentHealth,
                MaxHealth = u.GetMaxHealth(),
            };
        }

        // ── DTO resolution ──

        internal Unit? FindUnitAtPosition(int playerId, int[]? pos)
        {
            if (pos == null || pos.Length != 2 || !_players.TryGetValue(playerId, out var player)) return null;
            var key = (pos[0], pos[1]);
            foreach (var u in player.Bench.Values)
                if (u != null && u.Position.HasValue && u.Position.Value == key) return u;
            foreach (var u in player.UnitsOnBoard.Values)
                if (u != null && u.Position.HasValue && u.Position.Value == key) return u;
            return null;
        }

        /// <summary>
        /// Resolve a DTO to a live PlayerAction. Returns false (with
        /// <paramref name="error"/> set, action null) for DONE and for any
        /// unresolvable reference — DTO entry points never throw.
        /// </summary>
        public bool TryResolveDtoAction(PlayerActionDto dto, out PlayerAction? action, out string error)
        {
            action = null;
            error = "";
            if (dto.Type == DtoActionType.DONE) return false;
            if (!_players.TryGetValue(dto.PlayerId, out var player))
            {
                error = $"Invalid player ID {dto.PlayerId}";
                return false;
            }

            switch (dto.Type)
            {
                case DtoActionType.BUY_UNIT:
                    if (!dto.ShopIndex.HasValue) { error = "ShopIndex required"; return false; }
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.BUY_UNIT) { ShopIndex = dto.ShopIndex };
                    return true;
                case DtoActionType.REROLL_SHOP:
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.REROLL_SHOP); return true;
                case DtoActionType.BUY_EXPERIENCE:
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.BUY_EXPERIENCE); return true;
                case DtoActionType.LOCK_SHOP:
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.LOCK_SHOP); return true;
                case DtoActionType.SELL_UNIT:
                {
                    var u = FindUnitAtPosition(dto.PlayerId, dto.From);
                    if (u == null) { error = $"No unit at {PlayerActionDto.Pos(dto.From)}"; return false; }
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.SELL_UNIT) { TargetUnit = u };
                    return true;
                }
                case DtoActionType.MOVE_UNIT:
                    if (dto.From == null || dto.To == null) { error = "From and To positions required"; return false; }
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.MOVE_UNIT)
                    {
                        FromPosition = (dto.From[0], dto.From[1]),
                        ToPosition = (dto.To[0], dto.To[1]),
                    };
                    return true;
                case DtoActionType.EQUIP_ITEM:
                {
                    if (!dto.ItemIndex.HasValue) { error = "ItemIndex required"; return false; }
                    if (dto.ItemIndex.Value < 0 || dto.ItemIndex.Value >= player.ItemInventory.Count)
                    {
                        error = $"ItemIndex {dto.ItemIndex.Value} out of range (inventory size {player.ItemInventory.Count})";
                        return false;
                    }
                    var u = FindUnitAtPosition(dto.PlayerId, dto.From);
                    if (u == null) { error = $"No unit at {PlayerActionDto.Pos(dto.From)}"; return false; }
                    action = new PlayerAction(dto.PlayerId, PlayerActionType.EQUIP_ITEM)
                    {
                        EquipItem = player.ItemInventory[dto.ItemIndex.Value],
                        EquipTargetUnit = u,
                    };
                    return true;
                }
                default:
                    error = $"Unknown action type {dto.Type}";
                    return false;
            }
        }

        /// <summary>Convert a live PlayerAction (e.g. from a bot) to its DTO form (recording/replay).</summary>
        public PlayerActionDto? DtoFromPlayerAction(PlayerAction action)
        {
            var dto = new PlayerActionDto { PlayerId = action.PlayerId };
            switch (action.ActionType)
            {
                case PlayerActionType.BUY_UNIT: dto.Type = DtoActionType.BUY_UNIT; dto.ShopIndex = action.ShopIndex; break;
                case PlayerActionType.REROLL_SHOP: dto.Type = DtoActionType.REROLL_SHOP; break;
                case PlayerActionType.BUY_EXPERIENCE: dto.Type = DtoActionType.BUY_EXPERIENCE; break;
                case PlayerActionType.LOCK_SHOP: dto.Type = DtoActionType.LOCK_SHOP; break;
                case PlayerActionType.SELL_UNIT:
                    dto.Type = DtoActionType.SELL_UNIT;
                    if (action.TargetUnit?.Position is { } sp) dto.From = new[] { sp.Item1, sp.Item2 };
                    break;
                case PlayerActionType.MOVE_UNIT:
                    dto.Type = DtoActionType.MOVE_UNIT;
                    if (action.FromPosition is { } f) dto.From = new[] { f.Item1, f.Item2 };
                    if (action.ToPosition is { } t) dto.To = new[] { t.Item1, t.Item2 };
                    break;
                case PlayerActionType.EQUIP_ITEM:
                {
                    dto.Type = DtoActionType.EQUIP_ITEM;
                    var player = _players[action.PlayerId];
                    dto.ItemIndex = action.EquipItem != null ? player.ItemInventory.IndexOf(action.EquipItem) : null;
                    if (dto.ItemIndex == -1) dto.ItemIndex = null;
                    if (action.EquipTargetUnit?.Position is { } tp) dto.From = new[] { tp.Item1, tp.Item2 };
                    break;
                }
                default: return null;
            }
            return dto;
        }

        /// <summary>
        /// Synchronous DTO submit: resolve (fail with reason, never throw),
        /// enqueue, process one tick. Requires an empty queue for the player.
        /// </summary>
        public PlayerActionResult SubmitDtoAction(PlayerActionDto dto)
        {
            if (dto.Type == DtoActionType.DONE) return PlayerActionResult.Ok("done");
            if (_actionQueues.TryGetValue(dto.PlayerId, out var q) && q.Count > 0)
                return PlayerActionResult.Fail("Player already has pending actions; drain the queue first (use tick-based driving)");
            if (!TryResolveDtoAction(dto, out var action, out var error))
                return PlayerActionResult.Fail(error);
            EnqueueAction(action!);
            ProcessPendingActions();
            return GetLastActionResult(dto.PlayerId) ?? PlayerActionResult.Fail("Action was not processed (player not alive or wrong phase)");
        }

        public int GetPendingActionCount(int playerId) =>
            _actionQueues.TryGetValue(playerId, out var q) ? q.Count : 0;

        // ── Legal actions ──

        /// <summary>
        /// Currently legal actions for a player, in deterministic group order
        /// (BUY, MOVE, EQUIP, SELL, REROLL, BUY_XP, LOCK). DONE is not included.
        /// Mirrors the validation in the action handlers; handlers remain the
        /// authority (a listed action can still fail if state changed since).
        /// </summary>
        public List<PlayerActionDto> GetLegalActions(int playerId)
        {
            var result = new List<PlayerActionDto>();
            if (!_players.TryGetValue(playerId, out var player)) return result;
            if (!_alivePlayers.Contains(playerId)) return result;
            if (Phase != PvPGamePhase.PREPARATION && Phase != PvPGamePhase.COMBAT) return result;

            var board = _boards[playerId];
            bool prep = Phase == PvPGamePhase.PREPARATION;

            // BUY_UNIT
            int benchUsed = player.Bench.Values.Count(u => u != null);
            if (benchUsed < Params.BenchSize)
            {
                for (int i = 0; i < player.ShopUnits.Count; i++)
                {
                    var su = player.ShopUnits[i];
                    if (su != null && player.Gold >= su.GetCost())
                        result.Add(PlayerActionDto.Buy(playerId, i));
                }
            }

            var owned = new List<Unit>();
            for (int i = 0; i < Params.BenchSize; i++)
                if (player.Bench.TryGetValue(i, out var bu) && bu != null) owned.Add(bu);
            owned.AddRange(player.UnitsOnBoard.Values.Where(u => u != null).Select(u => u!)
                .OrderBy(u => u.Position!.Value.Item1).ThenBy(u => u.Position!.Value.Item2));

            if (prep)
            {
                // MOVE_UNIT: bench->board, board->board, board->bench, bench->bench.
                var dests = new List<(int, int)>();
                dests.AddRange(board.GetInitialPositions(player.team));
                for (int i = 0; i < Params.BenchSize; i++) dests.Add((-(int)player.team, i));
                int boardUsed = player.UnitsOnBoard.Values.Count(u => u != null);
                foreach (var u in owned)
                {
                    if (!u.Position.HasValue) continue;
                    var from = u.Position.Value;
                    bool fromBench = from.Item1 < 0;
                    foreach (var to in dests)
                    {
                        if (to == from) continue;
                        if (fromBench && to.Item1 >= 0 && boardUsed >= player.MaxUnitsOnBoard && board.IsEmpty(to)) continue;
                        result.Add(PlayerActionDto.Move(playerId, from, to));
                    }
                }

                // EQUIP_ITEM
                for (int ii = 0; ii < player.ItemInventory.Count; ii++)
                    foreach (var u in owned)
                        if (u.Position.HasValue)
                            result.Add(PlayerActionDto.Equip(playerId, ii, u.Position.Value));
            }

            // SELL_UNIT (bench-only during COMBAT)
            foreach (var u in owned)
            {
                if (!u.Position.HasValue) continue;
                if (!prep && u.Position.Value.Item1 >= 0) continue;
                result.Add(PlayerActionDto.Sell(playerId, u.Position.Value));
            }

            if (player.Gold >= Params.RerollCost) result.Add(PlayerActionDto.Reroll(playerId));
            if (player.Gold >= Params.BuyXpCost && player.Level < Params.MaxLevel) result.Add(PlayerActionDto.BuyExperience(playerId));
            result.Add(PlayerActionDto.LockShop(playerId));

            return result;
        }
    }
}
