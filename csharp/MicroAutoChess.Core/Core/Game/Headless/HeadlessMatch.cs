using System;
using System.Collections.Generic;
using System.Linq;
using MicroAutoChess.Core.Agents;

namespace MicroAutoChess.Core
{
    /// <summary>Seat specification for HeadlessMatch (bot kind or External/DtoAgent).</summary>
    public class SeatSpec
    {
        public int PlayerId { get; set; }
        public string Kind { get; set; } = "Random";
        public int? Seed { get; set; }
    }

    public static class BotFactory
    {
        public static AIPlayer Create(int playerId, string kind, int? seed)
        {
            return kind.ToLowerInvariant() switch
            {
                "random" => new RandomAIPlayer(playerId, seed),
                "focused" => new FocusedAIPlayer(playerId,
                    Enum.GetValues(typeof(UnitType)).Cast<UnitType>().Where(t => t != UnitType.NONE), seed),
                "onetrick" => new OneTrickAIPlayer(playerId, null, seed),
                "twotrick" => new TwoTrickAIPlayer(playerId, null, null, seed),
                _ => throw new ArgumentException($"Unknown bot kind '{kind}' (expected Random/Focused/OneTrick/TwoTrick)"),
            };
        }

        public static string Normalize(string kind) => kind.ToLowerInvariant() switch
        {
            "random" => "Random",
            "focused" => "Focused",
            "onetrick" => "OneTrick",
            "twotrick" => "TwoTrick",
            "external" => "External",
            "dtoagent" => "DtoAgent",
            _ => kind,
        };
    }

    /// <summary>
    /// AIPlayer adapter that drives a seat purely from Observation DTOs and a
    /// policy function (M3 acceptance: agents implemented only against the
    /// DTO API). Invalid/unresolvable DTOs end the seat's preparation.
    /// </summary>
    public class DtoAgentPlayer : AIPlayer
    {
        private readonly PvPGameManager _manager;
        private readonly Func<Observation, PlayerActionDto?> _policy;

        public DtoAgentPlayer(int playerId, PvPGameManager manager, Func<Observation, PlayerActionDto?> policy)
            : base(playerId)
        {
            _manager = manager;
            _policy = policy;
        }

        public override void BeginPreparation(PlayerGameState state) { }

        public override PlayerAction? GetNextAction(PlayerGameState state)
        {
            var dto = _policy(_manager.GetObservationForPlayer(PlayerId));
            if (dto == null || dto.Type == DtoActionType.DONE) return null;
            dto.PlayerId = PlayerId;
            return _manager.TryResolveDtoAction(dto, out var action, out _) ? action : null;
        }
    }

    // ── History (feeds replay recording, M5) ──

    public class RecordedAction
    {
        public int Tick { get; set; }
        public PlayerActionDto Action { get; set; } = new();
    }

    public class CombatEventDto
    {
        public int Frame { get; set; }
        public string EventType { get; set; } = "";
        public string? SourceRef { get; set; }
        public string? TargetRef { get; set; }
        public string? SpellName { get; set; }
        public double Damage { get; set; }
        public double RawDamage { get; set; }
        public double DamageMitigated { get; set; }
        public bool Crit { get; set; }
        public bool IsDot { get; set; }
        public string? DmgType { get; set; }
        public int[]? Position { get; set; }
        public string Description { get; set; } = "";
    }

    public class CombatHistory
    {
        public int HostPlayerId { get; set; }
        public int Player1Id { get; set; }
        public int Player2Id { get; set; }
        public bool IsGhost { get; set; }
        public int? CombatSeed { get; set; }
        public int Winner { get; set; }
        public int DamageToLoser { get; set; }
        public int SurvivingUnits { get; set; }
        public List<CombatEventDto> Events { get; set; } = new();
    }

    public class RoundHistory
    {
        public int Round { get; set; }
        public List<RecordedAction> Actions { get; set; } = new();
        public List<MatchPairing> Pairings { get; set; } = new();
        public List<CombatResult> Results { get; set; } = new();
        public List<CombatHistory> Combats { get; set; } = new();
    }

    public class SeatRoundOutcome
    {
        public int PlayerId { get; set; }
        /// <summary>1 = won, -1 = lost, 0 = draw, null = no combat recorded.</summary>
        public int? Outcome { get; set; }
        public int DamageDealt { get; set; }
        public int DamageTaken { get; set; }
        public int HealthBefore { get; set; }
        public int HealthAfter { get; set; }
        public bool EliminatedThisRound { get; set; }
        public int? Placement { get; set; }
    }

    public class RoundResolveResult
    {
        public int Round { get; set; }
        public Dictionary<int, SeatRoundOutcome> Outcomes { get; set; } = new();
        public RoundHistory History { get; set; } = new();
    }

    public class PrepTickResult
    {
        public bool AnyAction { get; set; }
        public Dictionary<int, PlayerActionResult?> Results { get; set; } = new();
        /// <summary>Seats that submitted an action this tick.</summary>
        public List<int> ActedSeats { get; set; } = new();
    }

    /// <summary>
    /// UI-free match driver (M1): owns a PvPGameManager plus bot/external
    /// seats, drives preparation ticks and combat resolution synchronously.
    /// No Avalonia, no wall-clock timers — phases are driven explicitly.
    /// </summary>
    public class HeadlessMatch
    {
        public PvPGameManager Manager { get; }
        public IReadOnlyDictionary<int, AIPlayer> Bots { get; }
        public IReadOnlyCollection<int> ExternalSeats { get; }
        public IReadOnlyList<SeatSpec> SeatSpecs { get; }
        public List<RoundHistory> History { get; } = new();
        public int CurrentTick { get; private set; }

        private readonly List<RecordedAction> _currentActions = new();
        private bool _started;
        private bool _gameOverNotified;

        public HeadlessMatch(int playerCount, GameParams? gameParams = null, int? masterSeed = null,
            IReadOnlyList<SeatSpec>? seats = null,
            IReadOnlyDictionary<int, Func<Observation, PlayerActionDto?>>? dtoPolicies = null)
        {
            if (playerCount < 2) throw new ArgumentException("Need at least 2 players");
            Manager = new PvPGameManager(playerCount, gameParams ?? new GameParams(), masterSeed);

            var seedRng = masterSeed.HasValue ? new DeterministicRandom(masterSeed.Value) : null;
            int? NextBotSeed() => seedRng?.NextSeed();

            seats ??= Enumerable.Range(1, playerCount)
                .Select(id => new SeatSpec { PlayerId = id, Kind = "Random", Seed = NextBotSeed() }).ToList();

            var specs = new List<SeatSpec>();
            var bots = new Dictionary<int, AIPlayer>();
            var external = new HashSet<int>();
            foreach (var s in seats)
            {
                var kind = BotFactory.Normalize(s.Kind);
                specs.Add(new SeatSpec { PlayerId = s.PlayerId, Kind = kind, Seed = s.Seed });
                if (kind == "External") { external.Add(s.PlayerId); continue; }
                if (kind == "DtoAgent")
                {
                    if (dtoPolicies == null || !dtoPolicies.TryGetValue(s.PlayerId, out var pol))
                        throw new ArgumentException($"Seat {s.PlayerId} is DtoAgent but no dtoPolicy was supplied");
                    bots[s.PlayerId] = new DtoAgentPlayer(s.PlayerId, Manager, pol);
                }
                else
                {
                    bots[s.PlayerId] = BotFactory.Create(s.PlayerId, kind, s.Seed);
                }
            }

            var ids = specs.Select(s => s.PlayerId).OrderBy(id => id).ToList();
            if (!ids.SequenceEqual(Enumerable.Range(1, playerCount)))
                throw new ArgumentException("SeatSpecs must cover player ids 1..playerCount exactly once");
            if (dtoPolicies != null)
                foreach (var pid in dtoPolicies.Keys)
                    if (!specs.Any(s => s.PlayerId == pid && s.Kind == "DtoAgent"))
                        throw new ArgumentException($"dtoPolicy supplied for seat {pid} which is not a DtoAgent seat");

            SeatSpecs = specs;
            Bots = bots;
            ExternalSeats = external;
        }

        public static HeadlessMatch CreateAllBots(int playerCount, GameParams? gp = null, int? masterSeed = null, string kind = "Random")
        {
            var rng = masterSeed.HasValue ? new DeterministicRandom(masterSeed.Value) : null;
            var seats = Enumerable.Range(1, playerCount)
                .Select(id => new SeatSpec { PlayerId = id, Kind = kind, Seed = rng?.NextSeed() }).ToList();
            return new HeadlessMatch(playerCount, gp, masterSeed, seats);
        }

        /// <summary>Mixed standard field: Random/Focused/OneTrick/TwoTrick rotating.</summary>
        public static HeadlessMatch CreateStandardField(int playerCount, GameParams? gp = null, int? masterSeed = null)
        {
            var kinds = new[] { "Random", "Focused", "OneTrick", "TwoTrick" };
            var rng = masterSeed.HasValue ? new DeterministicRandom(masterSeed.Value) : null;
            var seats = Enumerable.Range(1, playerCount)
                .Select(id => new SeatSpec { PlayerId = id, Kind = kinds[(id - 1) % kinds.Length], Seed = rng?.NextSeed() }).ToList();
            return new HeadlessMatch(playerCount, gp, masterSeed, seats);
        }

        public void Start()
        {
            if (_started) return;
            Manager.StartGame();
            _started = true;
            NotifyPreparationStart();
        }

        private void NotifyPreparationStart()
        {
            foreach (var kv in Bots.OrderBy(k => k.Key))
            {
                if (!Manager.IsPlayerAlive(kv.Key)) continue;
                kv.Value.OnPreparationStart();
                kv.Value.BeginPreparation(Manager.GetGameStateForPlayer(kv.Key));
            }
        }

        private PlayerActionDto CopyDto(PlayerActionDto d) => new()
        {
            PlayerId = d.PlayerId,
            Type = d.Type,
            ShopIndex = d.ShopIndex,
            From = d.From == null ? null : (int[])d.From.Clone(),
            To = d.To == null ? null : (int[])d.To.Clone(),
            ItemIndex = d.ItemIndex,
        };

        /// <summary>
        /// One preparation tick: every bot seat may submit one action, each
        /// external action in <paramref name="externalActions"/> is submitted,
        /// then the manager processes one queued action per alive player.
        /// This mirrors PvPOrchestrator ticking without UI/timers.
        /// </summary>
        public PrepTickResult PrepTick(IReadOnlyDictionary<int, PlayerActionDto?>? externalActions = null)
        {
            if (!_started) Start();
            bool any = false;
            var acted = new List<int>();

            foreach (var kv in Bots.OrderBy(k => k.Key))
            {
                if (!Manager.IsPlayerAlive(kv.Key)) continue;
                var action = kv.Value.GetNextAction(Manager.GetGameStateForPlayer(kv.Key));
                if (action == null) continue;
                var dto = Manager.DtoFromPlayerAction(action);
                if (dto != null) _currentActions.Add(new RecordedAction { Tick = CurrentTick, Action = dto });
                Manager.EnqueueAction(action);
                acted.Add(kv.Key);
                any = true;
            }

            if (externalActions != null)
            {
                foreach (var kv in externalActions.OrderBy(k => k.Key))
                {
                    var dto = kv.Value;
                    if (dto == null || dto.Type == DtoActionType.DONE) continue;
                    _currentActions.Add(new RecordedAction { Tick = CurrentTick, Action = CopyDto(dto) });
                    acted.Add(kv.Key);
                    if (Manager.TryResolveDtoAction(dto, out var act, out _))
                    {
                        Manager.EnqueueAction(act!);
                        any = true;
                    }
                }
            }

            Manager.ProcessPendingActions();
            var results = new Dictionary<int, PlayerActionResult?>();
            foreach (var pid in Manager.AllPlayerIds) results[pid] = Manager.GetLastActionResult(pid);
            CurrentTick++;
            return new PrepTickResult { AnyAction = any, Results = results, ActedSeats = acted };
        }

        /// <summary>
        /// Tick bots (and any external provider) until nobody acts.
        /// Safety: if every submitted action fails for 3 consecutive ticks
        /// (pathological agent proposing illegal actions forever), preparation
        /// ends instead of spinning — the GUI phase timer used to mask this.
        /// </summary>
        public void RunPreparationToEnd(Func<int, IReadOnlyDictionary<int, PlayerActionDto?>?>? externalProvider = null, int maxTicks = 10000)
        {
            int stalledTicks = 0;
            for (int i = 0; i < maxTicks; i++)
            {
                var ext = externalProvider?.Invoke(CurrentTick);
                var r = PrepTick(ext);
                if (!r.AnyAction && r.ActedSeats.Count == 0) return;
                bool anySuccess = r.ActedSeats.Any(pid => r.Results.TryGetValue(pid, out var res) && res != null && res.Success);
                if (!anySuccess)
                {
                    if (++stalledTicks >= 3) return;
                }
                else stalledTicks = 0;
            }
            throw new InvalidOperationException($"Preparation did not terminate within {maxTicks} ticks (round {Manager.CurrentRound})");
        }

        /// <summary>
        /// Replay recorded preparation actions (M5): grouped by tick and
        /// processed with the same one-action-per-player-per-tick semantics.
        /// Throws InvalidOperationException naming the tick on divergence.
        /// </summary>
        public void ReplayPreparation(IReadOnlyList<RecordedAction> actions)
        {
            if (!_started) Start();
            foreach (var group in actions.GroupBy(a => a.Tick).OrderBy(g => g.Key))
            {
                if (group.Key != CurrentTick)
                    throw new InvalidOperationException($"Replay tick gap: expected tick {CurrentTick}, got {group.Key} (round {Manager.CurrentRound})");
                foreach (var rec in group)
                {
                    _currentActions.Add(new RecordedAction { Tick = rec.Tick, Action = CopyDto(rec.Action) });
                    if (!Manager.TryResolveDtoAction(rec.Action, out var act, out var err))
                        throw new InvalidOperationException($"Replay divergence at round {Manager.CurrentRound} tick {rec.Tick}: cannot resolve {rec.Action}: {err}");
                    Manager.EnqueueAction(act!);
                }
                Manager.ProcessPendingActions();
                CurrentTick++;
            }
        }

        public static string UnitRef(Unit? u)
        {
            if (u == null) return "";
            var p = u.InitialPosition ?? u.Position;
            return $"{u.Team}:{u.UnitType}:L{u.Level}@{(p.HasValue ? $"{p.Value.Item1},{p.Value.Item2}" : "?")}";
        }

        private static CombatEventDto ToEventDto(CombatEvent e) => new()
        {
            Frame = e.FrameNumber,
            EventType = e.EventType.ToString(),
            SourceRef = UnitRef(e.Source),
            TargetRef = UnitRef(e.Target),
            SpellName = e.SpellName,
            Damage = e.Damage,
            RawDamage = e.RawDamage,
            DamageMitigated = e.DamageMitigated,
            Crit = e.CritBool,
            IsDot = e.IsDot,
            DmgType = e.DmgType?.ToString(),
            Position = e.Position.HasValue ? new[] { e.Position.Value.Item1, e.Position.Value.Item2 } : null,
            Description = e.Description,
        };

        private int _roundInProgress;
        private Dictionary<int, int> _hpBeforeRound = new();
        private int _elimCountBeforeRound;

        /// <summary>Begin the combat phase without resolving it (frame-stepped playback, M5).</summary>
        public void BeginCombatPhaseOnly()
        {
            if (Manager.Phase != PvPGamePhase.PREPARATION)
                throw new InvalidOperationException($"BeginCombatPhaseOnly requires PREPARATION, got {Manager.Phase}");
            _roundInProgress = Manager.CurrentRound;
            _hpBeforeRound = Manager.AllPlayerIds.ToDictionary(id => id, id => Manager.GetPlayer(id).Health);
            _elimCountBeforeRound = Manager.EliminationOrder.Count;
            Manager.BeginCombatPhase();
            foreach (var kv in Bots.OrderBy(k => k.Key)) kv.Value.OnCombatStart();
        }

        /// <summary>Resolve combat for the current round, record history, advance phases.</summary>
        public RoundResolveResult ResolveCombatPhase()
        {
            BeginCombatPhaseOnly();
            Manager.RunAllCombats();
            return CompleteCombatAndEndRound();
        }

        /// <summary>
        /// Finish a combat phase begun via BeginCombatPhaseOnly (possibly
        /// frame-stepped): finalize results, capture history, end the round.
        /// </summary>
        public RoundResolveResult CompleteCombatAndEndRound()
        {
            if (Manager.Phase != PvPGamePhase.COMBAT)
                throw new InvalidOperationException($"CompleteCombatAndEndRound requires COMBAT, got {Manager.Phase}");
            int round = _roundInProgress;
            var hpBefore = _hpBeforeRound;
            int elimBefore = _elimCountBeforeRound;
            Manager.FinalizeAllCombats();

            var combats = new List<CombatHistory>();
            foreach (var pairing in Manager.CurrentPairings)
            {
                var engine = Manager.GetCombatEngine(pairing.Player1Id);
                var res = Manager.LastRoundResults.FirstOrDefault(r => r.Player1Id == pairing.Player1Id && r.Player2Id == pairing.Player2Id);
                combats.Add(new CombatHistory
                {
                    HostPlayerId = pairing.Player1Id,
                    Player1Id = pairing.Player1Id,
                    Player2Id = pairing.Player2Id,
                    IsGhost = pairing.IsGhostMatch,
                    CombatSeed = engine?.CombatSeed,
                    Winner = res?.Winner ?? 0,
                    DamageToLoser = res?.DamageToLoser ?? 0,
                    SurvivingUnits = res?.SurvivingUnits ?? 0,
                    Events = engine == null ? new List<CombatEventDto>() : engine.CombatLog.Select(ToEventDto).ToList(),
                });
            }

            Manager.EndRound();

            var resultsCopy = Manager.LastRoundResults.Select(r => new CombatResult
            {
                Player1Id = r.Player1Id, Player2Id = r.Player2Id, Winner = r.Winner,
                DamageToLoser = r.DamageToLoser, SurvivingUnits = r.SurvivingUnits, IsGhostMatch = r.IsGhostMatch,
            }).ToList();
            var pairingsCopy = Manager.CurrentPairings.Select(p => new MatchPairing
            {
                Player1Id = p.Player1Id, Player2Id = p.Player2Id, IsGhostMatch = p.IsGhostMatch,
            }).ToList();

            var hist = new RoundHistory
            {
                Round = round,
                Actions = new List<RecordedAction>(_currentActions),
                Pairings = pairingsCopy,
                Results = resultsCopy,
                Combats = combats,
            };
            History.Add(hist);
            _currentActions.Clear();

            var eliminatedNow = Manager.EliminationOrder.Skip(elimBefore).ToList();
            var outcomes = new Dictionary<int, SeatRoundOutcome>();
            foreach (var pid in Manager.AllPlayerIds)
            {
                var res = resultsCopy.FirstOrDefault(r => r.Player1Id == pid || r.Player2Id == pid);
                int? outcome = null;
                int dealt = 0, taken = 0;
                if (res != null)
                {
                    int winnerPid = res.Winner == 1 ? res.Player1Id : res.Winner == 2 ? res.Player2Id : -1;
                    outcome = winnerPid < 0 ? 0 : (winnerPid == pid ? 1 : -1);
                    if (outcome == 1) dealt = res.DamageToLoser;
                    if (outcome == -1) taken = res.DamageToLoser;
                }
                int? placement = null;
                if (Manager.Phase == PvPGamePhase.GAME_OVER)
                {
                    var standings = Manager.GetFinalStandings();
                    int idx = standings.IndexOf(pid);
                    placement = idx >= 0 ? idx + 1 : null;
                }
                else if (eliminatedNow.Contains(pid))
                {
                    int i = eliminatedNow.IndexOf(pid);
                    placement = Manager.AlivePlayerCount + (eliminatedNow.Count - i);
                }
                outcomes[pid] = new SeatRoundOutcome
                {
                    PlayerId = pid,
                    Outcome = outcome,
                    DamageDealt = dealt,
                    DamageTaken = taken,
                    HealthBefore = hpBefore[pid],
                    HealthAfter = Manager.GetPlayer(pid).Health,
                    EliminatedThisRound = eliminatedNow.Contains(pid),
                    Placement = placement,
                };
            }

            foreach (var kv in Bots.OrderBy(k => k.Key)) kv.Value.OnRoundEnd();
            if (Manager.Phase == PvPGamePhase.GAME_OVER && !_gameOverNotified)
            {
                _gameOverNotified = true;
                var winner = Manager.GetWinnerId();
                foreach (var kv in Bots.OrderBy(k => k.Key)) kv.Value.OnGameOver(winner);
            }
            else if (Manager.Phase == PvPGamePhase.PREPARATION)
            {
                NotifyPreparationStart();
            }

            CurrentTick = 0;
            return new RoundResolveResult { Round = round, Outcomes = outcomes, History = hist };
        }

        public RoundResolveResult RunRound()
        {
            RunPreparationToEnd();
            return ResolveCombatPhase();
        }

        /// <summary>Run a complete all-bot match. Returns final standings (1st first).</summary>
        public List<int> RunToCompletion(int maxRounds = 10000)
        {
            if (ExternalSeats.Count > 0)
                throw new InvalidOperationException("RunToCompletion requires all seats to be bots; drive External seats via PrepTick + ResolveCombatPhase");
            if (!_started) Start();
            int guard = 0;
            while (Manager.Phase != PvPGamePhase.GAME_OVER)
            {
                RunRound();
                if (++guard > maxRounds) throw new InvalidOperationException("Match did not terminate");
            }
            return Manager.GetFinalStandings();
        }

        public Observation GetObservation(int playerId) => Manager.GetObservationForPlayer(playerId);
        public List<PlayerActionDto> GetLegalActions(int playerId) => Manager.GetLegalActions(playerId);
    }
}
