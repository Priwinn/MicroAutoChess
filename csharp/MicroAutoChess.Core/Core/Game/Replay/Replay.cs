using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace MicroAutoChess.Core
{
    /// <summary>JSONL replay format (M5). See docs/agents/REPLAY.md.</summary>
    public class ReplaySeat
    {
        public int PlayerId { get; set; }
        public string Kind { get; set; } = "";
        public int? Seed { get; set; }
    }

    public class ReplayHeader
    {
        public int Version { get; set; } = 1;
        public int? MasterSeed { get; set; }
        public int PlayerCount { get; set; }
        public string GameParamsJson { get; set; } = "";
        public List<ReplaySeat> Players { get; set; } = new();
    }

    public class ReplayFooter
    {
        public int? Winner { get; set; }
        public List<int> Standings { get; set; } = new();
        public string OutcomeSha256 { get; set; } = "";
    }

    public class ReplayData
    {
        public ReplayHeader Header { get; set; } = new();
        public List<RoundHistory> Rounds { get; set; } = new();
        public ReplayFooter? Footer { get; set; }
        public bool IsPartial => Footer == null;
    }

    public class ReplayVerification
    {
        public bool Success { get; set; }
        public int? DivergedRound { get; set; }
        public string Message { get; set; } = "";
        public List<int>? Standings { get; set; }
        public string? OutcomeSha256 { get; set; }
    }

    internal class ReplayHeaderLine
    {
        public string Type { get; set; } = "header";
        public int Version { get; set; }
        public int? MasterSeed { get; set; }
        public int PlayerCount { get; set; }
        public string GameParamsJson { get; set; } = "";
        public List<ReplaySeat> Players { get; set; } = new();
    }

    internal class ReplayRoundLine
    {
        public string Type { get; set; } = "round";
        public int Round { get; set; }
        public List<RecordedAction> Actions { get; set; } = new();
        public List<MatchPairing> Pairings { get; set; } = new();
        public List<CombatResult> Results { get; set; } = new();
        public List<CombatHistory> Combats { get; set; } = new();
    }

    internal class ReplayFooterLine
    {
        public string Type { get; set; } = "footer";
        public int? Winner { get; set; }
        public List<int> Standings { get; set; } = new();
        public string OutcomeSha256 { get; set; } = "";
    }

    public static class ReplayFile
    {
        private static readonly JsonSerializerOptions LineOptions = new()
        {
            PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
            Converters = { new JsonStringEnumConverter() },
        };

        public const int SupportedVersion = 1;

        /// <summary>Canonical outcome hash over a fully-played match (standings + rounds + final state).</summary>
        public static string ComputeOutcomeHash(HeadlessMatch match)
        {
            var sb = new StringBuilder();
            sb.Append($"seed={match.Manager.MasterSeed};players={match.Manager.PlayerCount}\n");
            foreach (var h in match.History)
            {
                sb.Append($"R{h.Round}:");
                foreach (var r in h.Results)
                    sb.Append($"[{r.Player1Id}v{r.Player2Id}w{r.Winner}d{r.DamageToLoser}s{r.SurvivingUnits}{((r.IsGhostMatch) ? "g" : "")}]");
                foreach (var c in h.Combats)
                {
                    sb.Append($"{{host{c.HostPlayerId}w{c.Winner}d{c.DamageToLoser}s{c.SurvivingUnits}ev{c.Events.Count}:");
                    foreach (var e in c.Events)
                        sb.Append($"({e.Frame},{e.EventType},{e.SourceRef}>{e.TargetRef},{e.Damage:R},{e.SpellName})");
                    sb.Append('}');
                }
                sb.Append('\n');
            }
            sb.Append("standings=");
            sb.Append(string.Join(",", match.Manager.GetFinalStandings()));
            foreach (var pid in match.Manager.AllPlayerIds.OrderBy(id => id))
            {
                var p = match.Manager.GetPlayer(pid);
                sb.Append($";p{pid}:hp{p.Health},g{p.Gold},l{p.Level},xp{p.Experience}");
            }
            var bytes = SHA256.HashData(Encoding.UTF8.GetBytes(sb.ToString()));
            return Convert.ToHexString(bytes).ToLowerInvariant();
        }

        /// <summary>Write header + recorded rounds (+ footer if the match is complete).</summary>
        public static void Write(HeadlessMatch match, string path)
        {
            var lines = new List<string>();
            var header = new ReplayHeaderLine
            {
                Version = SupportedVersion,
                MasterSeed = match.Manager.MasterSeed,
                PlayerCount = match.Manager.PlayerCount,
                GameParamsJson = match.Manager.Params.ToJson(),
                Players = match.SeatSpecs.Select(s => new ReplaySeat { PlayerId = s.PlayerId, Kind = s.Kind, Seed = s.Seed }).ToList(),
            };
            lines.Add(JsonSerializer.Serialize(header, LineOptions));

            foreach (var h in match.History)
            {
                var line = new ReplayRoundLine
                {
                    Round = h.Round,
                    Actions = h.Actions,
                    Pairings = h.Pairings,
                    Results = h.Results,
                    Combats = h.Combats,
                };
                lines.Add(JsonSerializer.Serialize(line, LineOptions));
            }

            if (match.Manager.Phase == PvPGamePhase.GAME_OVER)
            {
                var footer = new ReplayFooterLine
                {
                    Winner = match.Manager.GetWinnerId(),
                    Standings = match.Manager.GetFinalStandings(),
                    OutcomeSha256 = ComputeOutcomeHash(match),
                };
                lines.Add(JsonSerializer.Serialize(footer, LineOptions));
            }

            File.WriteAllLines(path, lines);
        }

        public static ReplayData Load(string path)
        {
            var allLines = File.ReadAllLines(path).Where(l => !string.IsNullOrWhiteSpace(l)).ToList();
            if (allLines.Count == 0) throw new InvalidOperationException("Replay file is empty");

            var headProbe = JsonDocument.Parse(allLines[0]).RootElement;
            string headType = headProbe.TryGetProperty("type", out var typeProp) ? typeProp.GetString() ?? "?" : "?";
            if (headType != "header")
                throw new InvalidOperationException($"Replay: first line must be a header, got '{headType}'");
            var headerLine = JsonSerializer.Deserialize<ReplayHeaderLine>(allLines[0], LineOptions)
                ?? throw new InvalidOperationException("Replay: unreadable header");
            if (headerLine.Version != SupportedVersion)
                throw new InvalidOperationException($"Replay: unsupported version {headerLine.Version} (loader supports {SupportedVersion})");

            var data = new ReplayData
            {
                Header = new ReplayHeader
                {
                    Version = headerLine.Version,
                    MasterSeed = headerLine.MasterSeed,
                    PlayerCount = headerLine.PlayerCount,
                    GameParamsJson = headerLine.GameParamsJson,
                    Players = headerLine.Players,
                },
            };

            for (int i = 1; i < allLines.Count; i++)
            {
                var root = JsonDocument.Parse(allLines[i]).RootElement;
                string type = root.TryGetProperty("type", out var tp) ? tp.GetString() ?? "" : "";
                switch (type)
                {
                    case "round":
                    {
                        var rl = JsonSerializer.Deserialize<ReplayRoundLine>(allLines[i], LineOptions)!;
                        data.Rounds.Add(new RoundHistory { Round = rl.Round, Actions = rl.Actions, Pairings = rl.Pairings, Results = rl.Results, Combats = rl.Combats });
                        break;
                    }
                    case "footer":
                    {
                        var fl = JsonSerializer.Deserialize<ReplayFooterLine>(allLines[i], LineOptions)!;
                        data.Footer = new ReplayFooter { Winner = fl.Winner, Standings = fl.Standings, OutcomeSha256 = fl.OutcomeSha256 };
                        break;
                    }
                    default:
                        throw new InvalidOperationException($"Replay: unknown line type '{type}' at line {i + 1}");
                }
            }
            return data;
        }

        private static string? CompareRound(RoundHistory recorded, RoundResolveResult resolved)
        {
            var got = resolved.History;
            if (recorded.Pairings.Count != got.Pairings.Count)
                return $"pairing count recorded={recorded.Pairings.Count} replay={got.Pairings.Count}";
            for (int i = 0; i < recorded.Pairings.Count; i++)
            {
                var a = recorded.Pairings[i]; var b = got.Pairings[i];
                if (a.Player1Id != b.Player1Id || a.Player2Id != b.Player2Id || a.IsGhostMatch != b.IsGhostMatch)
                    return $"pairing[{i}] recorded=({a.Player1Id},{a.Player2Id},ghost={a.IsGhostMatch}) replay=({b.Player1Id},{b.Player2Id},ghost={b.IsGhostMatch})";
            }
            if (recorded.Results.Count != got.Results.Count)
                return $"result count recorded={recorded.Results.Count} replay={got.Results.Count}";
            for (int i = 0; i < recorded.Results.Count; i++)
            {
                var a = recorded.Results[i]; var b = got.Results[i];
                if (a.Player1Id != b.Player1Id || a.Player2Id != b.Player2Id || a.Winner != b.Winner || a.DamageToLoser != b.DamageToLoser || a.SurvivingUnits != b.SurvivingUnits || a.IsGhostMatch != b.IsGhostMatch)
                    return $"result[{i}] recorded=(p{a.Player1Id},p{a.Player2Id},w{a.Winner},d{a.DamageToLoser},s{a.SurvivingUnits}) replay=(p{b.Player1Id},p{b.Player2Id},w{b.Winner},d{b.DamageToLoser},s{b.SurvivingUnits})";
            }
            if (recorded.Combats.Count != got.Combats.Count)
                return $"combat count recorded={recorded.Combats.Count} replay={got.Combats.Count}";
            for (int i = 0; i < recorded.Combats.Count; i++)
            {
                var a = recorded.Combats[i]; var b = got.Combats[i];
                if (a.Winner != b.Winner || a.DamageToLoser != b.DamageToLoser || a.SurvivingUnits != b.SurvivingUnits || a.CombatSeed != b.CombatSeed)
                    return $"combat[{i}] recorded=(w{a.Winner},d{a.DamageToLoser},s{a.SurvivingUnits},seed{a.CombatSeed}) replay=(w{b.Winner},d{b.DamageToLoser},s{b.SurvivingUnits},seed{b.CombatSeed})";
                if (a.Events.Count != b.Events.Count)
                    return $"combat[{i}] event count recorded={a.Events.Count} replay={b.Events.Count}";
                for (int j = 0; j < a.Events.Count; j++)
                {
                    var ea = a.Events[j]; var eb = b.Events[j];
                    if (ea.Frame != eb.Frame || ea.EventType != eb.EventType || ea.SourceRef != eb.SourceRef || ea.TargetRef != eb.TargetRef || ea.SpellName != eb.SpellName || Math.Abs(ea.Damage - eb.Damage) > 1e-9)
                        return $"combat[{i}] event[{j}] recorded=(f{ea.Frame},{ea.EventType},{ea.SourceRef}>{ea.TargetRef},{ea.Damage},{ea.SpellName}) replay=(f{eb.Frame},{eb.EventType},{eb.SourceRef}>{eb.TargetRef},{eb.Damage},{eb.SpellName})";
                }
            }
            return null;
        }

        /// <summary>
        /// Reconstruct the match from recorded actions in a fresh HeadlessMatch
        /// (all seats External) and verify every round + footer outcome hash.
        /// Partial replays (no footer) verify the rounds present.
        /// </summary>
        public static ReplayVerification Verify(string path)
        {
            ReplayData data;
            try { data = Load(path); }
            catch (Exception ex) { return new ReplayVerification { Success = false, Message = $"load failed: {ex.Message}" }; }

            var gp = GameParams.LoadFromJson(data.Header.GameParamsJson);
            var seats = Enumerable.Range(1, data.Header.PlayerCount)
                .Select(id => new SeatSpec { PlayerId = id, Kind = "External" }).ToList();
            var match = new HeadlessMatch(data.Header.PlayerCount, gp, data.Header.MasterSeed, seats);
            match.Start();

            foreach (var recorded in data.Rounds)
            {
                try
                {
                    match.ReplayPreparation(recorded.Actions);
                }
                catch (Exception ex)
                {
                    return new ReplayVerification { Success = false, DivergedRound = recorded.Round, Message = ex.Message };
                }
                var resolved = match.ResolveCombatPhase();
                var diff = CompareRound(recorded, resolved);
                if (diff != null)
                    return new ReplayVerification { Success = false, DivergedRound = recorded.Round, Message = $"round {recorded.Round} diverged: {diff}" };
            }

            if (data.Footer != null)
            {
                if (match.Manager.Phase != PvPGamePhase.GAME_OVER)
                    return new ReplayVerification { Success = false, Message = $"replay ended but reconstructed match is at phase {match.Manager.Phase} round {match.Manager.CurrentRound}" };
                var standings = match.Manager.GetFinalStandings();
                var hash = ComputeOutcomeHash(match);
                if (!standings.SequenceEqual(data.Footer.Standings))
                    return new ReplayVerification { Success = false, Message = $"standings diverged: recorded=[{string.Join(",", data.Footer.Standings)}] replay=[{string.Join(",", standings)}]" };
                if (hash != data.Footer.OutcomeSha256)
                    return new ReplayVerification { Success = false, Message = $"outcome hash diverged: recorded={data.Footer.OutcomeSha256} replay={hash}" };
                return new ReplayVerification { Success = true, Message = $"verified {data.Rounds.Count} rounds", Standings = standings, OutcomeSha256 = hash };
            }

            return new ReplayVerification { Success = true, Message = $"partial replay verified ({data.Rounds.Count} rounds)", Standings = null };
        }

        /// <summary>Create an external-seat HeadlessMatch for playback from loaded data.</summary>
        public static HeadlessMatch CreateReplayMatch(ReplayData data)
        {
            var gp = GameParams.LoadFromJson(data.Header.GameParamsJson);
            var seats = Enumerable.Range(1, data.Header.PlayerCount)
                .Select(id => new SeatSpec { PlayerId = id, Kind = "External" }).ToList();
            var match = new HeadlessMatch(data.Header.PlayerCount, gp, data.Header.MasterSeed, seats);
            match.Start();
            return match;
        }
    }

    /// <summary>
    /// Frame-stepped playback (M5 acceptance 3): replay prep from the
    /// recording, then step combats frame-by-frame for a visualizer.
    /// </summary>
    public class ReplayPlayer
    {
        public ReplayData Data { get; }
        public HeadlessMatch Match { get; }
        private int _nextRound;

        public ReplayPlayer(string path) : this(ReplayFile.Load(path)) { }

        public ReplayPlayer(ReplayData data)
        {
            Data = data;
            Match = ReplayFile.CreateReplayMatch(data);
        }

        /// <summary>Replay the recorded prep actions for the next round and begin its combat phase.</summary>
        public bool MoveToNextCombat()
        {
            if (_nextRound >= Data.Rounds.Count) return false;
            Match.ReplayPreparation(Data.Rounds[_nextRound].Actions);
            Match.BeginCombatPhaseOnly();
            return true;
        }

        /// <summary>Advance all combats by one frame. False when every combat is done.</summary>
        public bool StepFrame() => Match.Manager.StepAllCombats();

        /// <summary>Finalize the stepped combat and end the round.</summary>
        public RoundResolveResult FinishCombat()
        {
            var result = Match.CompleteCombatAndEndRound();
            _nextRound++;
            return result;
        }
    }
}
