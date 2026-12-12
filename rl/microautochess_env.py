"""Gymnasium env for MicroAutoChess over the C# RL bridge host (M6).

Protocol: one C# host process (csharp/MicroAutoChess.RlHost) speaking
JSON-lines on stdin/stdout. Episode = one match; the learner occupies one
seat (External) and acts once per preparation tick; bots complete their
prep before the learner each round. See docs/agents/RL.md.

Action encoding (fixed Discrete with legal-action mask):
  0 DONE
  1..SHOP                    BUY_UNIT slot
  ..+BENCH                   SELL_UNIT bench slot
  ..+BENCH*ZONE_CELLS        MOVE_UNIT bench -> board cell (own zone)
  REROLL, BUY_XP, LOCK
  ..+MAX_INV*UNIT_SLOTS      EQUIP_ITEM (inventory idx x bench/board unit slot)
Board->board moves and board sells are not offered in v1 (legal DTOs for
them are simply unmapped in the mask).
"""

import json
import os
import subprocess
from pathlib import Path

import gymnasium as gym
import numpy as np
from gymnasium import spaces

UNIT_TYPES = [
    "WARRIOR", "ARCHER", "MAGE", "TANK", "ASSASSIN",
    "LIGHTNING_MAGE", "ICE_TANK", "EARTH_TANK", "FOREST_ARCHER",
]
RARITY_IDX = {"COMMON": 0, "UNCOMMON": 1, "RARE": 2, "EPIC": 3, "LEGENDARY": 4}
ITEM_TYPES = [
    "WARRIORS_BLADE", "LINKED_MAIL", "WARDING_CLOAK", "OGRE_BELT", "HUNTSMAN_BOW",
    "ARCHMAGE_ROD",
    "LIMITLESS_EDGE", "REBIRTH_PLATE", "RUNEBLADE_HARVESTER", "CRIMSON_LIFEBLADE",
    "BONEBREAKER_BLADE", "SPELL_EDGE", "THORNPLATE", "STONEWARD_AEGIS",
    "MOUNTAINHEART", "EVASION_CLOAK", "STORM_IDOL", "WYRMCLAW_MANTLE", "GALE_CHARM",
    "WARDING_BLADE", "DOOMSPIRE_CROWN", "BULWARK_VALOR", "RALLY_HORN",
    "BLIGHT_TOME", "TWIN_SHOT_BOW", "FURYBRAND", "ARCHONS_STAFF",
]


def _find_host_dll(explicit=None):
    if explicit:
        return Path(explicit)
    env = os.environ.get("MAC_RL_HOST_DLL")
    if env:
        return Path(env)
    root = Path(__file__).resolve().parents[1]
    for cfg in ("Debug", "Release"):
        dll = root / "csharp" / "MicroAutoChess.RlHost" / "bin" / cfg / "net10.0" / "MicroAutoChess.RlHost.dll"
        if dll.exists():
            return dll
    raise RuntimeError(
        "RL host DLL not found. Build it first:\n"
        "  dotnet build csharp/MicroAutoChess.RlHost/MicroAutoChess.RlHost.csproj\n"
        "or set MAC_RL_HOST_DLL to the built MicroAutoChess.RlHost.dll."
    )


class MicroAutoChessEnv(gym.Env):
    metadata = {"render_modes": []}

    def __init__(
        self,
        player_count=4,
        opponents="random",
        learner_seat=1,
        config_path=None,
        config_json=None,
        max_episode_steps=10000,
        host_dll=None,
    ):
        super().__init__()
        self.player_count = int(player_count)
        self.opponents = opponents
        self.learner_seat = int(learner_seat)
        self.config_path = config_path
        self.config_json = config_json
        self.max_episode_steps = int(max_episode_steps)
        self._host_dll = None if os.environ.get("MAC_RL_HOST_BIN") else _find_host_dll(host_dll)
        self._proc = None

        cfg = {}
        if config_path:
            cfg = json.loads(Path(config_path).read_text())
        elif config_json:
            cfg = json.loads(config_json)
        board = cfg.get("boardSize", [7, 8])
        self.board_w, self.board_h = int(board[0]), int(board[1])
        self.bench_size = int(cfg.get("benchSize", 9))
        self.shop_size = int(cfg.get("shopSize", 5))
        self.max_item_inventory = int(cfg.get("maxItemInventory", 10))
        self.max_rounds = int(cfg.get("maxRounds", 30))

        self.zone_cells = self._zone_cells(team=1)
        self.zone_index = {tuple(c): i for i, c in enumerate(self.zone_cells)}
        self.unit_slots = self.bench_size + len(self.zone_cells)

        # Action layout offsets.
        self._buy0 = 1
        self._sell0 = self._buy0 + self.shop_size
        self._move0 = self._sell0 + self.bench_size
        self._reroll = self._move0 + self.bench_size * len(self.zone_cells)
        self._buyxp = self._reroll + 1
        self._lock = self._buyxp + 1
        self._equip0 = self._lock + 1
        n_actions = self._equip0 + self.max_item_inventory * self.unit_slots

        self.action_space = spaces.Discrete(n_actions)
        obs_dim = 12 + self.bench_size * 14 + self.board_w * self.board_h * 14 \
            + self.shop_size * 14 + len(ITEM_TYPES) + len(UNIT_TYPES) + 7 * 5
        self.observation_space = spaces.Box(low=0.0, high=1.0, shape=(obs_dim,), dtype=np.float32)

        self._mask = np.zeros(n_actions, dtype=np.int8)
        self._mask[0] = 1
        self._last_obs = None
        self._legal = []
        self._finished = True
        self._team = 1

    # -- host process ------------------------------------------------------
    def _ensure_host(self):
        if self._proc is None or self._proc.poll() is not None:
            host_bin = os.environ.get("MAC_RL_HOST_BIN")
            if host_bin:
                cmd = [host_bin]
            else:
                cmd = ["dotnet", str(self._host_dll)]
            self._proc = subprocess.Popen(
                cmd,
                stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                text=True, bufsize=1,
            )

    def _call(self, payload):
        self._ensure_host()
        self._proc.stdin.write(json.dumps(payload) + "\n")
        self._proc.stdin.flush()
        line = self._proc.stdout.readline()
        if not line:
            raise RuntimeError("RL host exited unexpectedly")
        resp = json.loads(line)
        if "error" in resp and "observation" not in resp:
            raise RuntimeError(f"RL host error: {resp['error']}")
        return resp

    def close(self):
        if self._proc is not None and self._proc.poll() is None:
            try:
                self._call({"cmd": "close"})
            except Exception:
                pass
            try:
                self._proc.wait(timeout=5)
            except Exception:
                self._proc.kill()
        self._proc = None

    def __del__(self):
        try:
            self.close()
        except Exception:
            pass

    # -- geometry ------------------------------------------------------------
    def _zone_cells(self, team):
        mid = self.board_h // 2
        if team == 1:
            return [(x, y) for x in range(self.board_w) for y in range(mid)]
        return [(x, y) for x in range(self.board_w) for y in range(mid, self.board_h)]

    # -- observation encoding --------------------------------------------------
    def _unit_features(self, unit, gold):
        f = [0.0] * 14
        if unit is None:
            return f
        f[0] = 1.0
        ut = unit.get("unitType", "")
        if ut in UNIT_TYPES:
            f[1 + UNIT_TYPES.index(ut)] = 1.0
        f[10] = unit.get("level", 1) / 3.0
        f[11] = RARITY_IDX.get(unit.get("rarity", "COMMON"), 0) / 4.0
        f[12] = unit.get("cost", 0) / 6.0
        f[13] = len(unit.get("items", [])) / 3.0
        return f

    def _vectorize(self, obs):
        gold = obs.get("gold", 0)
        out = []
        xp_next = obs.get("xpToNextLevel", 0)
        out += [
            obs.get("round", 0) / max(1, self.max_rounds),
            1.0 if obs.get("phase") == "PREPARATION" else 0.0,
            gold / 100.0,
            obs.get("health", 0) / 100.0,
            obs.get("level", 1) / 10.0,
            1.0 if xp_next == 0 else min(1.0, xp_next / 70.0),
            obs.get("maxUnitsOnBoard", 0) / 10.0,
            obs.get("aliveCount", 0) / 8.0,
            obs.get("playerCount", 0) / 8.0,
            1.0 if obs.get("shopLocked") else 0.0,
            1.0 if obs.get("isAlive") else 0.0,
            sum(1 for b in obs.get("bench", []) if b) / max(1, self.bench_size),
        ]
        bench = list(obs.get("bench", [])) + [None] * self.bench_size
        for i in range(self.bench_size):
            out += self._unit_features(bench[i], gold)
        by_pos = {}
        for u in obs.get("boardUnits", []):
            p = u.get("position")
            if p:
                by_pos[(p[0], p[1])] = u
        for x in range(self.board_w):
            for y in range(self.board_h):
                out += self._unit_features(by_pos.get((x, y)), gold)
        shop = list(obs.get("shop", [])) + [None] * self.shop_size
        for i in range(self.shop_size):
            slot = shop[i]
            f = [0.0] * 14
            if slot and not slot.get("isEmpty", True):
                f[0] = 1.0
                ut = slot.get("unitType", "")
                if ut in UNIT_TYPES:
                    f[1 + UNIT_TYPES.index(ut)] = 1.0
                f[10] = slot.get("level", 1) / 3.0
                f[11] = RARITY_IDX.get(slot.get("rarity", "COMMON"), 0) / 4.0
                f[12] = slot.get("cost", 0) / 6.0
                f[13] = 1.0 if gold >= slot.get("cost", 0) else 0.0
            out += f
        inv_counts = {t: 0 for t in ITEM_TYPES}
        for name in obs.get("itemInventory", []):
            if name in inv_counts:
                inv_counts[name] += 1
        out += [min(1.0, inv_counts[t] / 10.0) for t in ITEM_TYPES]
        bag = obs.get("bagRemaining", {})
        out += [min(1.0, bag.get(t, 0) / 50.0) for t in UNIT_TYPES]
        opponents = list(obs.get("opponents", []))
        for i in range(7):
            if i < len(opponents):
                o = opponents[i]
                out += [
                    1.0 if o.get("isAlive") else 0.0,
                    o.get("health", 0) / 100.0,
                    o.get("level", 1) / 10.0,
                    o.get("boardCount", 0) / 10.0,
                    o.get("totalBoardLevel", 0) / 30.0,
                ]
            else:
                out += [0.0] * 5
        return np.clip(np.array(out, dtype=np.float32), 0.0, 1.0)

    # -- mask / decoding ---------------------------------------------------------
    def _index_for_dto(self, dto):
        t = dto.get("type", "")
        if t == "DONE":
            return 0
        if t == "BUY_UNIT" and dto.get("shopIndex") is not None:
            i = self._buy0 + int(dto["shopIndex"])
            return i if i < self._sell0 else None
        if t == "SELL_UNIT":
            frm = dto.get("from") or []
            if len(frm) == 2 and frm[0] < 0 and 0 <= frm[1] < self.bench_size:
                return self._sell0 + int(frm[1])
            return None
        if t == "MOVE_UNIT":
            frm, to = dto.get("from") or [], dto.get("to") or []
            if len(frm) == 2 and len(to) == 2 and frm[0] < 0 and (to[0], to[1]) in self.zone_index:
                return self._move0 + int(frm[1]) * len(self.zone_cells) + self.zone_index[(to[0], to[1])]
            return None
        if t == "REROLL_SHOP":
            return self._reroll
        if t == "BUY_EXPERIENCE":
            return self._buyxp
        if t == "LOCK_SHOP":
            return self._lock
        if t == "EQUIP_ITEM":
            inv, frm = dto.get("itemIndex"), dto.get("from") or []
            if inv is None or len(frm) != 2:
                return None
            if frm[0] < 0:
                slot = int(frm[1])
            elif (frm[0], frm[1]) in self.zone_index:
                slot = self.bench_size + self.zone_index[(frm[0], frm[1])]
            else:
                return None
            return self._equip0 + int(inv) * self.unit_slots + slot
        return None

    def _update_mask(self, legal):
        self._legal = legal or []
        self._mask[:] = 0
        self._mask[0] = 1
        for dto in self._legal:
            idx = self._index_for_dto(dto)
            if idx is not None and 0 <= idx < len(self._mask):
                self._mask[idx] = 1

    def _update_mask_from_info(self, info):
        """Prefer the host-computed compact mask; fall back to legal DTOs."""
        mask_str = (info or {}).get("actionMask")
        if mask_str:
            arr = np.fromiter((1 if c == "1" else 0 for c in str(mask_str)), dtype=np.int8, count=len(str(mask_str)))
            if len(arr) == len(self._mask):
                self._mask[:] = arr
                self._mask[0] = 1
                return
        self._update_mask(info.get("legalActions", []) if info else [])

    def action_masks(self):
        return self._mask.copy()

    def _decode(self, action):
        a = int(action)
        seat = self.learner_seat
        if a == 0 or self._last_obs is None:
            return {"playerId": seat, "type": "DONE"}
        if self._buy0 <= a < self._sell0:
            return {"playerId": seat, "type": "BUY_UNIT", "shopIndex": a - self._buy0}
        if self._sell0 <= a < self._move0:
            pos = self._bench_pos(a - self._sell0)
            return {"playerId": seat, "type": "SELL_UNIT", "from": pos} if pos else {"playerId": seat, "type": "DONE"}
        if self._move0 <= a < self._reroll:
            span = len(self.zone_cells)
            bench_i, cell_i = divmod(a - self._move0, span)
            pos = self._bench_pos(bench_i)
            if pos is None:
                return {"playerId": seat, "type": "DONE"}
            cell = self.zone_cells[cell_i]
            return {"playerId": seat, "type": "MOVE_UNIT", "from": pos, "to": [cell[0], cell[1]]}
        if a == self._reroll:
            return {"playerId": seat, "type": "REROLL_SHOP"}
        if a == self._buyxp:
            return {"playerId": seat, "type": "BUY_EXPERIENCE"}
        if a == self._lock:
            return {"playerId": seat, "type": "LOCK_SHOP"}
        if self._equip0 <= a:
            inv, slot = divmod(a - self._equip0, self.unit_slots)
            if slot < self.bench_size:
                pos = self._bench_pos(slot)
            else:
                cell = self.zone_cells[slot - self.bench_size]
                pos = [cell[0], cell[1]]
            return {"playerId": seat, "type": "EQUIP_ITEM", "itemIndex": int(inv), "from": pos} if pos else {"playerId": seat, "type": "DONE"}
        return {"playerId": seat, "type": "DONE"}

    def _bench_pos(self, i):
        bench = (self._last_obs or {}).get("bench", [])
        if 0 <= i < len(bench) and bench[i]:
            return bench[i].get("position")
        return None

    # -- gym API -------------------------------------------------------------------
    def reset(self, *, seed=None, options=None):
        super().reset(seed=seed)
        host_seed = int(seed) if seed is not None else int(self.np_random.integers(0, 2**31 - 1))
        resp = self._call({
            "cmd": "reset",
            "seed": host_seed,
            "players": self.player_count,
            "opponents": self.opponents,
            "learnerSeat": self.learner_seat,
            "maxSteps": self.max_episode_steps,
            "configPath": self.config_path,
            "configJson": self.config_json,
        })
        if "error" in resp:
            raise RuntimeError(f"RL host reset failed: {resp['error']}")
        info = resp.get("info", {})
        self._team = int(info.get("team", self._team))
        self.zone_cells = self._zone_cells(team=self._team)
        self.zone_index = {tuple(c): i for i, c in enumerate(self.zone_cells)}
        self._last_obs = resp["observation"]
        self._update_mask_from_info(info)
        self._finished = False
        return self._vectorize(self._last_obs), {}

    def step(self, action):
        if self._finished:
            obs, _ = self.reset()
            return obs, 0.0, False, False, {"autoReset": True}
        resp = self._call({"cmd": "step", "action": self._decode(action)})
        terminated = bool(resp.get("terminated", False))
        truncated = bool(resp.get("truncated", False))
        reward = float(resp.get("reward", 0.0))
        info = dict(resp.get("info", {}))
        info["rewardComponents"] = resp.get("rewardComponents", {})
        info["placement"] = resp.get("placement")
        obs_dict = resp.get("observation")
        if resp.get("info", {}).get("error"):
            info["invalidAction"] = True
        if terminated or truncated or obs_dict is None:
            self._finished = True
            return np.zeros(self.observation_space.shape, dtype=np.float32), reward, terminated, truncated, info
        self._last_obs = obs_dict
        self._update_mask_from_info(info)
        return self._vectorize(obs_dict), reward, False, False, info

    def render(self):
        return None
