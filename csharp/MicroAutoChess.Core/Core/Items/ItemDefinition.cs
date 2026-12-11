using System.Collections.Generic;

namespace MicroAutoChess.Core.Items
{
    /// <summary>
    /// Static definition of an item type: name, symbol, stat bonuses.
    /// </summary>
    public class ItemDefinition
    {
        public ItemType ItemType { get; set; }
        public string Name { get; set; } = "";
        public string Symbol { get; set; } = "?";
        public string Description { get; set; } = "";
        public List<ItemStatBonus> Bonuses { get; set; } = new();
        public bool IsCombined { get; set; } = false;
    }

    public class ItemStatBonus
    {
        public StatType Stat { get; set; }
        public double Value { get; set; }
        public bool IsMultiplicative { get; set; } = false;
    }
}
