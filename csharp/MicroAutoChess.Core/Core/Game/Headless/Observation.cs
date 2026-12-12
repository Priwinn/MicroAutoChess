using System.Collections.Generic;

namespace MicroAutoChess.Core
{
    /// <summary>Immutable, serializable snapshot of one unit (M1/M3).</summary>
    public class UnitSnapshot
    {
        public int UnitId { get; set; }
        public string UnitType { get; set; } = "";
        public int Level { get; set; }
        public string Rarity { get; set; } = "";
        /// <summary>[x,y] raw position; bench units are [-teamId, benchIndex].</summary>
        public int[]? Position { get; set; }
        public bool OnBench { get; set; }
        public int? BenchIndex { get; set; }
        public string[] Items { get; set; } = System.Array.Empty<string>();
        public int Cost { get; set; }
        public int SellValue { get; set; }
        public string? SpellName { get; set; }
        public double CurrentHealth { get; set; }
        public double MaxHealth { get; set; }
    }

    public class ShopSlotSnapshot
    {
        public int Index { get; set; }
        public bool IsEmpty { get; set; }
        public string? UnitType { get; set; }
        public int Level { get; set; }
        public string? Rarity { get; set; }
        public int Cost { get; set; }
    }

    /// <summary>Public information about another player (no bench/shop/gold).</summary>
    public class OpponentSnapshot
    {
        public int PlayerId { get; set; }
        public bool IsAlive { get; set; }
        public int Health { get; set; }
        public int Level { get; set; }
        public int BoardCount { get; set; }
        public int TotalBoardLevel { get; set; }
        public List<UnitSnapshot> BoardUnits { get; set; } = new();
    }

    /// <summary>
    /// Immutable, serializable observation for one player (M1). Agents built
    /// on this DTO never see live Player/Board objects.
    /// </summary>
    public class Observation
    {
        public int PlayerId { get; set; }
        public int Round { get; set; }
        public string Phase { get; set; } = "";
        public int Gold { get; set; }
        public int Health { get; set; }
        public int Level { get; set; }
        public int Experience { get; set; }
        public int XpToNextLevel { get; set; }
        public int MaxLevel { get; set; }
        public int MaxUnitsOnBoard { get; set; }
        public bool ShopLocked { get; set; }
        public bool IsAlive { get; set; }
        public int AliveCount { get; set; }
        public int PlayerCount { get; set; }
        /// <summary>Fixed length == BenchSize; null entries are empty slots.</summary>
        public List<UnitSnapshot?> Bench { get; set; } = new();
        public List<UnitSnapshot> BoardUnits { get; set; } = new();
        public List<ShopSlotSnapshot> Shop { get; set; } = new();
        /// <summary>ItemType names in inventory order.</summary>
        public List<string> ItemInventory { get; set; } = new();
        public Dictionary<string, int> BagRemaining { get; set; } = new();
        public List<OpponentSnapshot> Opponents { get; set; } = new();
    }
}
