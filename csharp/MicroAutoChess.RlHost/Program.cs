using System.Text.Json;
using System.Text.Json.Serialization;
using MicroAutoChess.Core;

// RL bridge host (M6): one headless match per process, JSON-lines protocol
// over stdin/stdout. See docs/agents/RL.md and rl/microautochess_env.py.
//
// reset {seed, configPath?, configJson?, players?, opponents?, learnerSeat?, maxSteps?}
//   -> {observation, legalActions, info}
// step {action: PlayerActionDto | {"type":"DONE"}}
//   -> {observation|null, reward, rewardComponents, terminated, truncated, placement, info{legalActions,error?}}
// close -> {ok:true} and exit
//
// stdout is protocol-only; diagnostics go to stderr.

var options = new JsonSerializerOptions
{
    PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
    Converters = { new JsonStringEnumConverter() },
};

HeadlessMatch? match = null;
int learnerSeat = 1;
int playerCount = 4;
int maxSteps = 10000;
int stepsUsed = 0;
bool finished = false;

void Send(object payload)
{
    Console.WriteLine(JsonSerializer.Serialize(payload, options));
    Console.Out.Flush();
}

List<object> LegalDtos() => match!.GetLegalActions(learnerSeat)
    .Select(d => (object)d).ToList();

// Compact action mask (string of '0'/'1') using the same fixed encoding as
// rl/microautochess_env.py. Sending this instead of 600+ legal DTOs per
// step was the main throughput bottleneck (M6 optimization).
string ComputeMask()
{
    var gp = match!.Manager.Params;
    int shop = gp.ShopSize, bench = gp.BenchSize, maxInv = gp.MaxItemInventory;
    var player = match.Manager.GetPlayer(learnerSeat);
    var zone = match.Manager.GetBoard(learnerSeat).GetInitialPositions(player.team);
    var zoneIdx = new Dictionary<(int, int), int>();
    for (int i = 0; i < zone.Count; i++) zoneIdx[zone[i]] = i;
    int zoneCount = zone.Count;
    int unitSlots = bench + zoneCount;
    int buy0 = 1, sell0 = buy0 + shop, move0 = sell0 + bench;
    int reroll = move0 + bench * zoneCount, buyxp = reroll + 1, lockIdx = buyxp + 1, equip0 = lockIdx + 1;
    int n = equip0 + maxInv * unitSlots;
    var m = new char[n];
    Array.Fill(m, '0');
    m[0] = '1';
    void Set(int i) { if (i >= 0 && i < n) m[i] = '1'; }
    foreach (var dto in match.GetLegalActions(learnerSeat))
    {
        switch (dto.Type)
        {
            case DtoActionType.BUY_UNIT when dto.ShopIndex.HasValue: Set(buy0 + dto.ShopIndex.Value); break;
            case DtoActionType.SELL_UNIT when dto.From != null && dto.From[0] < 0: Set(sell0 + dto.From[1]); break;
            case DtoActionType.MOVE_UNIT when dto.From != null && dto.To != null && dto.From[0] < 0
                && zoneIdx.TryGetValue((dto.To[0], dto.To[1]), out var zi):
                Set(move0 + dto.From[1] * zoneCount + zi); break;
            case DtoActionType.REROLL_SHOP: Set(reroll); break;
            case DtoActionType.BUY_EXPERIENCE: Set(buyxp); break;
            case DtoActionType.LOCK_SHOP: Set(lockIdx); break;
            case DtoActionType.EQUIP_ITEM when dto.ItemIndex.HasValue && dto.From != null:
            {
                int slot;
                if (dto.From[0] < 0) slot = dto.From[1];
                else if (zoneIdx.TryGetValue((dto.From[0], dto.From[1]), out var z2)) slot = bench + z2;
                else break;
                Set(equip0 + dto.ItemIndex.Value * unitSlots + slot);
                break;
            }
        }
    }
    return new string(m);
}

Dictionary<string, object?> BaseInfo(bool includeLegal = false)
{
    var info = new Dictionary<string, object?>
    {
        ["playerCount"] = playerCount,
        ["learnerSeat"] = learnerSeat,
        ["shopSize"] = match!.Manager.Params.ShopSize,
        ["benchSize"] = match.Manager.Params.BenchSize,
        ["boardSize"] = new[] { match.Manager.Params.BoardSize.Item1, match.Manager.Params.BoardSize.Item2 },
        ["boardType"] = match.Manager.Params.BoardType,
        ["team"] = (int)match.Manager.GetPlayer(learnerSeat).team,
        ["maxItemInventory"] = match.Manager.Params.MaxItemInventory,
        ["maxRounds"] = match.Manager.Params.MaxRounds,
        ["actionMask"] = match == null ? "" : ComputeMask(),
        ["stepsUsed"] = stepsUsed,
    };
    if (includeLegal) info["legalActions"] = LegalDtos();
    return info;
}

int? ComputePlacement()
{
    if (match == null) return null;
    var standings = StandingsSoFar(match);
    int idx = standings.IndexOf(learnerSeat);
    return idx >= 0 ? idx + 1 : null;
}

static List<int> StandingsSoFar(HeadlessMatch m)
{
    var alive = m.Manager.AlivePlayerIds
        .OrderByDescending(pid => m.Manager.GetPlayer(pid).Health)
        .ThenByDescending(pid => m.Manager.GetPlayer(pid).Gold)
        .ThenBy(pid => pid).ToList();
    // EliminationOrder[0] is the first eliminated (worst); standings tail is reverse order.
    var tail = m.Manager.EliminationOrder.Reverse().ToList();
    return alive.Concat(tail).ToList();
}

string? line;
while ((line = Console.ReadLine()) != null)
{
    if (string.IsNullOrWhiteSpace(line)) continue;
    JsonDocument doc;
    try { doc = JsonDocument.Parse(line); }
    catch (Exception ex) { Send(new { error = $"bad json: {ex.Message}" }); continue; }
    var root = doc.RootElement;
    string cmd = root.TryGetProperty("cmd", out var cmdProp) ? cmdProp.GetString() ?? "" : "";

    try
    {
        switch (cmd)
        {
            case "reset":
            {
                int seed = root.TryGetProperty("seed", out var sp) ? sp.GetInt32() : 0;
                playerCount = root.TryGetProperty("players", out var pp) ? pp.GetInt32() : 4;
                learnerSeat = root.TryGetProperty("learnerSeat", out var lp) ? lp.GetInt32() : 1;
                maxSteps = root.TryGetProperty("maxSteps", out var mp) ? mp.GetInt32() : 10000;
                string opponents = root.TryGetProperty("opponents", out var op) ? op.GetString() ?? "random" : "random";

                GameParams gp;
                if (root.TryGetProperty("configJson", out var cj) && cj.ValueKind == JsonValueKind.String && !string.IsNullOrEmpty(cj.GetString()))
                    gp = GameParams.LoadFromJson(cj.GetString()!);
                else if (root.TryGetProperty("configPath", out var cp) && cp.ValueKind == JsonValueKind.String && !string.IsNullOrEmpty(cp.GetString()))
                    gp = GameParams.Load(cp.GetString()!);
                else
                    gp = new GameParams();

                var seedRng = new DeterministicRandom(seed);
                var kinds = new[] { "Random", "Focused", "OneTrick", "TwoTrick" };
                var seats = new List<SeatSpec>();
                for (int pid = 1; pid <= playerCount; pid++)
                {
                    if (pid == learnerSeat) seats.Add(new SeatSpec { PlayerId = pid, Kind = "External" });
                    else
                    {
                        string kind = opponents.ToLowerInvariant() switch
                        {
                            "random" => "Random",
                            "focused" => "Focused",
                            "onetrick" => "OneTrick",
                            "twotrick" => "TwoTrick",
                            "mixed" => kinds[(pid - 1) % kinds.Length],
                            _ => "Random",
                        };
                        seats.Add(new SeatSpec { PlayerId = pid, Kind = kind, Seed = seedRng.NextSeed() });
                    }
                }

                match = new HeadlessMatch(playerCount, gp, seed, seats);
                match.Start();
                stepsUsed = 0;
                finished = false;
                // Bots complete their prep first this round (documented fairness choice;
                // the learner then acts with full information about its own shop/state).
                match.RunPreparationToEnd();

                var info = BaseInfo(includeLegal: true);
                info["opponents"] = opponents;
                Send(new { observation = match.GetObservation(learnerSeat), info });
                break;
            }
            case "step":
            {
                if (match == null || finished)
                {
                    Send(new { observation = (Observation?)null, reward = 0.0, terminated = true, truncated = false, placement = (int?)null, info = BaseInfo() });
                    break;
                }
                stepsUsed++;
                PlayerActionDto dto = root.TryGetProperty("action", out var ap)
                    ? JsonSerializer.Deserialize<PlayerActionDto>(ap.GetRawText(), options) ?? PlayerActionDto.Done(learnerSeat)
                    : PlayerActionDto.Done(learnerSeat);
                dto.PlayerId = learnerSeat;

                double reward = 0.0;
                var components = new Dictionary<string, double>();
                string? error = null;
                bool terminated = false, truncated = false;
                int? placement = null;
                Observation? observation;

                if (dto.Type == DtoActionType.DONE)
                {
                    var resolved = match.ResolveCombatPhase();
                    var oc = resolved.Outcomes[learnerSeat];
                    double roundReward = (oc.Outcome ?? 0) * 1.0 + oc.DamageDealt * 0.05 - oc.DamageTaken * 0.05;
                    components["roundOutcome"] = oc.Outcome ?? 0;
                    components["damageDealt"] = oc.DamageDealt;
                    components["damageTaken"] = oc.DamageTaken;
                    reward += roundReward;

                    bool learnerDead = oc.EliminatedThisRound || !match.Manager.IsPlayerAlive(learnerSeat);
                    bool gameOver = match.Manager.Phase == PvPGamePhase.GAME_OVER;
                    if (learnerDead || gameOver)
                    {
                        terminated = true;
                        finished = true;
                        placement = ComputePlacement();
                        if (placement.HasValue)
                        {
                            double terminalBonus = (playerCount - placement.Value) * 0.5;
                            components["placement"] = placement.Value;
                            components["terminalBonus"] = terminalBonus;
                            reward += terminalBonus;
                        }
                        observation = null;
                    }
                    else
                    {
                        match.RunPreparationToEnd();
                        observation = match.GetObservation(learnerSeat);
                    }
                }
                else
                {
                    var tick = match.PrepTick(new Dictionary<int, PlayerActionDto?> { [learnerSeat] = dto });
                    var res = tick.Results.TryGetValue(learnerSeat, out var r) ? r : null;
                    if (res == null || !res.Success)
                    {
                        error = res?.Message ?? "action not processed";
                        reward -= 0.1;
                        components["invalidAction"] = 1;
                    }
                    observation = match.GetObservation(learnerSeat);
                }

                if (!terminated && stepsUsed >= maxSteps)
                {
                    truncated = true;
                    finished = true;
                    placement = ComputePlacement();
                    observation = null;
                }

                var info = BaseInfo();
                if (error != null) info["error"] = error;
                Send(new
                {
                    observation,
                    reward,
                    rewardComponents = components,
                    terminated,
                    truncated,
                    placement,
                    info,
                });
                break;
            }
            case "close":
                Send(new { ok = true });
                return 0;
            default:
                Send(new { error = $"unknown cmd '{cmd}'" });
                break;
        }
    }
    catch (Exception ex)
    {
        Console.Error.WriteLine($"[RlHost] {ex}");
        Send(new { error = ex.Message });
    }
}
return 0;
