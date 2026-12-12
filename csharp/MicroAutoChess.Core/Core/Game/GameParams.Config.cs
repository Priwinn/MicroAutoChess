using System;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using MicroAutoChess.Core.Items;
using MicroAutoChess.Core.Spells;
using MicroAutoChess.Core.Traits;

namespace MicroAutoChess.Core
{
    /// <summary>Serializes BoardSize as a two-element JSON array [width, height].</summary>
    public class BoardSizeJsonConverter : JsonConverter<(int, int)>
    {
        public override (int, int) Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options)
        {
            if (reader.TokenType != JsonTokenType.StartArray) throw new JsonException("boardSize must be [width, height]");
            reader.Read(); int w = reader.GetInt32();
            reader.Read(); int h = reader.GetInt32();
            reader.Read(); // end array
            return (w, h);
        }

        public override void Write(Utf8JsonWriter writer, (int, int) value, JsonSerializerOptions options)
        {
            writer.WriteStartArray();
            writer.WriteNumberValue(value.Item1);
            writer.WriteNumberValue(value.Item2);
            writer.WriteEndArray();
        }
    }

    /// <summary>
    /// JSON config file support for GameParams (M4). File layout mirrors the
    /// C# property groups with camelCase keys and enum names as strings;
    /// include "version": 1. Loading starts from code defaults and applies
    /// file overrides, so missing top-level keys keep their defaults.
    /// Rules and rationale: docs/agents/CONFIG.md.
    /// </summary>
    public partial class GameParams
    {
        public static readonly JsonSerializerOptions JsonOptions = new()
        {
            WriteIndented = true,
            PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
            Converters = { new JsonStringEnumConverter() },
        };

        public string ToJson() => JsonSerializer.Serialize(this, JsonOptions);

        public void Save(string path) => File.WriteAllText(path, ToJson());

        public static GameParams Load(string path)
        {
            var gp = LoadFromJson(File.ReadAllText(path));
            return gp;
        }

        public static GameParams LoadFromJson(string json)
        {
            var gp = JsonSerializer.Deserialize<GameParams>(json, JsonOptions)
                ?? throw new ArgumentException("gameParams: JSON deserialized to null");
            gp.Validate();
            return gp;
        }

        /// <summary>Deep copy via JSON round-trip (safe for sweeps/forks).</summary>
        public GameParams Clone() => LoadFromJson(ToJson());

        /// <summary>SHA256 (hex) of the canonical serialized form.</summary>
        public string ComputeHash()
        {
            var bytes = SHA256.HashData(Encoding.UTF8.GetBytes(ToJson()));
            return Convert.ToHexString(bytes).ToLowerInvariant();
        }

        /// <summary>
        /// Fail-fast validation with the offending key named in the message.
        /// Called by Load/LoadFromJson; callers constructing GameParams in code
        /// should validate explicitly if they mutated tables.
        /// </summary>
        public void Validate()
        {
            if (ConfigVersion < 1) throw new ArgumentException($"version: unsupported config version {ConfigVersion}");
            if (BoardSize.Item1 <= 0 || BoardSize.Item2 <= 0) throw new ArgumentException($"boardSize: must be positive, got {BoardSize}");
            if (BenchSize <= 0) throw new ArgumentException($"benchSize: must be positive, got {BenchSize}");
            if (ShopSize <= 0) throw new ArgumentException($"shopSize: must be positive, got {ShopSize}");
            if (MaxRounds <= 0) throw new ArgumentException($"maxRounds: must be positive, got {MaxRounds}");
            if (PlayerCount < 2) throw new ArgumentException($"playerCount: must be >= 2, got {PlayerCount}");

            if (XpPerLevel == null || XpPerLevel.Length < 2)
                throw new ArgumentException("xpPerLevel: must contain at least the unused index 0 and level 1->2 entry");
            if (XpPerLevel.Any(v => v < 0)) throw new ArgumentException("xpPerLevel: values must be >= 0");

            if (RarityProbabilities == null || RarityProbabilities.Length == 0)
                throw new ArgumentException("rarityProbabilities: must contain at least one row (higher levels clamp to the last row)");
            for (int i = 0; i < RarityProbabilities.Length; i++)
            {
                var row = RarityProbabilities[i];
                if (row == null || row.Length != 5)
                    throw new ArgumentException($"rarityProbabilities[{i}]: must have exactly 5 entries (COMMON..LEGENDARY)");
                double sum = row.Sum();
                if (Math.Abs(sum - 1.0) > 1e-6)
                    throw new ArgumentException($"rarityProbabilities[{i}]: row sums to {sum}, expected 1.0");
            }

            if (PoolSizes == null) throw new ArgumentException("poolSizes: missing");
            foreach (var rarity in UnitTypeRarities.Values.Distinct())
                if (!PoolSizes.ContainsKey(rarity))
                    throw new ArgumentException($"poolSizes: missing entry for rarity {rarity} (used by UnitTypeRarities)");
            foreach (var kv in PoolSizes)
                if (kv.Value < 0) throw new ArgumentException($"poolSizes[{kv.Key}]: must be >= 0, got {kv.Value}");

            foreach (var kv in UnitBaseStats)
            {
                var cfg = kv.Value;
                if (string.IsNullOrWhiteSpace(cfg.SpellName))
                    throw new ArgumentException($"unitBaseStats[{kv.Key}].spellName: must not be empty");
                if (!SpellParams.ContainsKey(cfg.SpellName))
                    throw new ArgumentException($"unitBaseStats[{kv.Key}].spellName: '{cfg.SpellName}' not present in spellParams");
                if (SpellsFactory.GetSpellInstanceByName(cfg.SpellName, this) == null)
                    throw new ArgumentException($"unitBaseStats[{kv.Key}].spellName: '{cfg.SpellName}' has no spell implementation in SpellsFactory");
            }

            foreach (var kv in UnitTraits)
                foreach (var t in kv.Value)
                    if (!TraitDefinitions.ContainsKey(t))
                        throw new ArgumentException($"unitTraits[{kv.Key}]: trait {t} has no entry in traitDefinitions");

            foreach (var kv in TraitDefinitions)
                foreach (var bp in kv.Value.Breakpoints)
                    if (bp.RequiredCount <= 0)
                        throw new ArgumentException($"traitDefinitions[{kv.Key}]: breakpoint RequiredCount must be > 0, got {bp.RequiredCount}");

            if (ItemDefinitions == null) throw new ArgumentException("itemDefinitions: missing");
            foreach (var it in Enum.GetValues<ItemType>())
                if (!ItemDefinitions.ContainsKey(it))
                    throw new ArgumentException($"itemDefinitions: missing entry for item type {it}");
        }
    }
}
