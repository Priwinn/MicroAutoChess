using System.Collections.Generic;

namespace MicroAutoChess.Core.Traits
{
    /// <summary>
    /// Default trait definitions. Single source of truth is the GameParams
    /// initializer (M4 collapse); this registry is an alias kept for display
    /// code (visualizers) that needs definitions without a GameParams instance.
    /// </summary>
    public static class TraitRegistry
    {
        public static readonly Dictionary<TraitType, TraitDefinition> Definitions =
            new GameParams().TraitDefinitions;
    }
}
