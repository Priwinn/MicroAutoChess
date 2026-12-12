namespace MicroAutoChess.Core
{
    /// <summary>
    /// Owned, copyable RNG (xorshift64*) used by engine systems whose state
    /// must be captured for forking/replay (CombatEngine, SharedUnitBag,
    /// PvPMatchmaker, PvPGameManager). Unlike System.Random, the full state
    /// is a single ulong that can be cloned exactly — see
    /// docs/agents/FORWARD-MODEL.md (M2 RNG decision: owned RNG).
    ///
    /// Deterministic across processes/runtimes for a given seed sequence.
    /// Not cryptographically secure; modulo reduction bias is negligible for
    /// game-scale ranges.
    /// </summary>
    public sealed class DeterministicRandom
    {
        private ulong _state;

        public DeterministicRandom(int seed)
        {
            unchecked
            {
                _state = ((ulong)(uint)seed * 0x9E3779B97F4A7C15UL) + 0x2545F4914F6CDD1DUL;
            }
            if (_state == 0) _state = 0x9E3779B97F4A7C15UL;
            NextULong(); // warm up so adjacent seeds don't produce correlated first draws
        }

        private DeterministicRandom(ulong state)
        {
            _state = state == 0 ? 0x9E3779B97F4A7C15UL : state;
        }

        /// <summary>Raw state; settable to restore a previously captured state.</summary>
        public ulong State
        {
            get => _state;
            set => _state = value == 0 ? 0x9E3779B97F4A7C15UL : value;
        }

        public DeterministicRandom Clone() => new DeterministicRandom(_state);

        public ulong NextULong()
        {
            ulong x = _state;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            _state = x;
            return x * 0x2545F4914F6CDD1DUL;
        }

        /// <summary>Non-negative int in [0, int.MaxValue] (seed-derivation friendly).</summary>
        public int Next() => NextInt(int.MaxValue);

        public int Next(int maxExclusive) => NextInt(maxExclusive);

        public int NextInt(int maxExclusive)
        {
            if (maxExclusive <= 0) throw new System.ArgumentOutOfRangeException(nameof(maxExclusive));
            return (int)(NextULong() % (ulong)maxExclusive);
        }

        public double NextDouble() => (NextULong() >> 11) * (1.0 / 9007199254740992.0);

        /// <summary>Any int (may be negative) suitable for seeding subsystems.</summary>
        public int NextSeed() => unchecked((int)(NextULong() >> 32));
    }
}
