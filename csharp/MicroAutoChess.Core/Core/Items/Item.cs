namespace MicroAutoChess.Core.Items
{
    /// <summary>
    /// A concrete item instance that can be equipped on a unit or held in player inventory.
    /// </summary>
    public class Item
    {
        private static int _counter = 0;
        public int Id { get; }
        public ItemType ItemType { get; }

        public Item(ItemType itemType)
        {
            Id = _counter++;
            ItemType = itemType;
        }

        /// <summary>Deep clone (new instance/Id, same type) for state forking (M2).</summary>
        public Item Clone() => new Item(ItemType);

        /// <summary>
        /// Look up this item's definition from GameParams or the default registry.
        /// </summary>
        public ItemDefinition GetDefinition(GameParams? gameParams = null)
        {
            if (gameParams != null && gameParams.ItemDefinitions.TryGetValue(ItemType, out var def))
                return def;
            return ItemRegistry.Definitions[ItemType];
        }
    }
}
