namespace MicroAutoChess.Core
{
    /// <summary>Serializable action types for external agents (M3).</summary>
    public enum DtoActionType
    {
        DONE,
        BUY_UNIT,
        SELL_UNIT,
        REROLL_SHOP,
        MOVE_UNIT,
        BUY_EXPERIENCE,
        LOCK_SHOP,
        EQUIP_ITEM,
    }

    /// <summary>
    /// Serializable player action. Units are referenced by board/bench
    /// position <c>[x, y]</c> (bench: <c>[-teamId, benchIndex]</c>, board:
    /// <c>[x, y&gt;=0]</c> — the existing MOVE_UNIT convention) and items by
    /// inventory index, never by live object references, so DTOs cross
    /// process boundaries (RL host) and into replay files.
    /// </summary>
    public class PlayerActionDto
    {
        public int PlayerId { get; set; }
        public DtoActionType Type { get; set; }
        public int? ShopIndex { get; set; }
        /// <summary>Source/target unit position [x,y]: MOVE from, SELL unit, EQUIP target unit.</summary>
        public int[]? From { get; set; }
        /// <summary>MOVE destination [x,y].</summary>
        public int[]? To { get; set; }
        /// <summary>EQUIP: index into the player's item inventory.</summary>
        public int? ItemIndex { get; set; }

        public static PlayerActionDto Done(int playerId) => new() { PlayerId = playerId, Type = DtoActionType.DONE };
        public static PlayerActionDto Buy(int playerId, int shopIndex) => new() { PlayerId = playerId, Type = DtoActionType.BUY_UNIT, ShopIndex = shopIndex };
        public static PlayerActionDto Reroll(int playerId) => new() { PlayerId = playerId, Type = DtoActionType.REROLL_SHOP };
        public static PlayerActionDto BuyExperience(int playerId) => new() { PlayerId = playerId, Type = DtoActionType.BUY_EXPERIENCE };
        public static PlayerActionDto LockShop(int playerId) => new() { PlayerId = playerId, Type = DtoActionType.LOCK_SHOP };
        public static PlayerActionDto Sell(int playerId, (int, int) unitPos) => new() { PlayerId = playerId, Type = DtoActionType.SELL_UNIT, From = new[] { unitPos.Item1, unitPos.Item2 } };
        public static PlayerActionDto Move(int playerId, (int, int) from, (int, int) to) => new() { PlayerId = playerId, Type = DtoActionType.MOVE_UNIT, From = new[] { from.Item1, from.Item2 }, To = new[] { to.Item1, to.Item2 } };
        public static PlayerActionDto Equip(int playerId, int inventoryIndex, (int, int) unitPos) => new() { PlayerId = playerId, Type = DtoActionType.EQUIP_ITEM, ItemIndex = inventoryIndex, From = new[] { unitPos.Item1, unitPos.Item2 } };

        public override string ToString() => Type switch
        {
            DtoActionType.BUY_UNIT => $"P{PlayerId} BUY_UNIT slot={ShopIndex}",
            DtoActionType.SELL_UNIT => $"P{PlayerId} SELL_UNIT at={Pos(From)}",
            DtoActionType.MOVE_UNIT => $"P{PlayerId} MOVE_UNIT {Pos(From)}->{Pos(To)}",
            DtoActionType.EQUIP_ITEM => $"P{PlayerId} EQUIP_ITEM inv={ItemIndex} at={Pos(From)}",
            _ => $"P{PlayerId} {Type}",
        };

        internal static string Pos(int[]? p) => p == null ? "null" : $"[{p[0]},{p[1]}]";
    }
}
