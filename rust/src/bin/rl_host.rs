//! RL bridge host (protocol-compatible with csharp/MicroAutoChess.RlHost):
//! JSON-lines over stdin/stdout. Commands: reset / step / close.
//! stdout is protocol-only; diagnostics go to stderr.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::rc::Rc;

use microautochess::dto::{DtoActionType, PlayerActionDto};
use microautochess::headless::{create_bot, HeadlessMatch, SeatSpec};
use microautochess::params::GameParams;
use microautochess::rng::DeterministicRandom;
use microautochess::types::PvPGamePhase;
use serde_json::{json, Value};

fn compute_mask(match_: &HeadlessMatch, learner_seat: i32) -> String {
    let mgr = match_.manager();
    let mgr = mgr.borrow();
    let gp = &mgr.params;
    let shop = gp.shop_size;
    let bench = gp.bench_size;
    let max_inv = gp.max_item_inventory;
    let player = mgr.get_player(learner_seat);
    let team = player.borrow().team;
    let zone = mgr.get_board(learner_seat).borrow().get_initial_positions(team);
    let mut zone_idx: HashMap<(i32, i32), usize> = HashMap::new();
    for (i, p) in zone.iter().enumerate() {
        zone_idx.insert(*p, i);
    }
    let zone_count = zone.len() as i32;
    let unit_slots = bench + zone_count;
    let buy0 = 1;
    let sell0 = buy0 + shop;
    let move0 = sell0 + bench;
    let reroll = move0 + bench * zone_count;
    let buyxp = reroll + 1;
    let lock_idx = buyxp + 1;
    let equip0 = lock_idx + 1;
    let n = (equip0 + max_inv * unit_slots) as usize;
    let mut m = vec![b'0'; n];
    if n > 0 {
        m[0] = b'1';
    }
    let set = |idx: i32, m: &mut Vec<u8>| {
        if idx >= 0 && (idx as usize) < n {
            m[idx as usize] = b'1';
        }
    };
    for dto in mgr.get_legal_actions(learner_seat) {
        match dto.action_type {
            DtoActionType::BUY_UNIT => {
                if let Some(si) = dto.shop_index {
                    set(buy0 + si, &mut m);
                }
            }
            DtoActionType::SELL_UNIT => {
                if let Some(f) = dto.from {
                    if f[0] < 0 {
                        set(sell0 + f[1], &mut m);
                    }
                }
            }
            DtoActionType::MOVE_UNIT => {
                if let (Some(f), Some(t)) = (dto.from, dto.to) {
                    if f[0] < 0 {
                        if let Some(zi) = zone_idx.get(&(t[0], t[1])) {
                            set(move0 + f[1] * zone_count + *zi as i32, &mut m);
                        }
                    }
                }
            }
            DtoActionType::REROLL_SHOP => set(reroll, &mut m),
            DtoActionType::BUY_EXPERIENCE => set(buyxp, &mut m),
            DtoActionType::LOCK_SHOP => set(lock_idx, &mut m),
            DtoActionType::EQUIP_ITEM => {
                if let (Some(ii), Some(f)) = (dto.item_index, dto.from) {
                    let slot = if f[0] < 0 {
                        Some(f[1])
                    } else {
                        zone_idx.get(&(f[0], f[1])).map(|zi| bench + *zi as i32)
                    };
                    if let Some(slot) = slot {
                        set(equip0 + ii * unit_slots + slot, &mut m);
                    }
                }
            }
            DtoActionType::DONE | DtoActionType::PICK_CHOICE | DtoActionType::SET_MIXER => {}
        }
    }
    String::from_utf8(m).unwrap_or_default()
}

fn standings_so_far(match_: &HeadlessMatch) -> Vec<i32> {
    let mgr = match_.manager();
    let mgr = mgr.borrow();
    let mut alive: Vec<i32> = mgr.alive_player_ids().iter().copied().collect();
    alive.sort_by(|a, b| {
        let pa = mgr.get_player(*a);
        let pb = mgr.get_player(*b);
        let (ha, ga) = (pa.borrow().health, pa.borrow().gold);
        let (hb, gb) = (pb.borrow().health, pb.borrow().gold);
        hb.cmp(&ha).then(gb.cmp(&ga)).then(a.cmp(b))
    });
    alive.extend(mgr.elimination_order().iter().rev().copied());
    alive
}

fn placement_of(match_: &HeadlessMatch, learner_seat: i32) -> Option<i32> {
    standings_so_far(match_).iter().position(|x| *x == learner_seat).map(|i| i as i32 + 1)
}

struct Host {
    match_: Option<HeadlessMatch>,
    learner_seat: i32,
    player_count: i32,
    max_steps: i32,
    steps_used: i32,
    finished: bool,
}

impl Host {
    fn base_info(&self, include_legal: bool) -> Value {
        let Some(m) = &self.match_ else {
            return json!({});
        };
        let mgr = m.manager();
        let mgr = mgr.borrow();
        let mut info = json!({
            "playerCount": self.player_count,
            "learnerSeat": self.learner_seat,
            "shopSize": mgr.params.shop_size,
            "benchSize": mgr.params.bench_size,
            "boardSize": [mgr.params.board_size.0, mgr.params.board_size.1],
            "boardType": mgr.params.board_type,
            "team": mgr.get_player(self.learner_seat).borrow().team as i32,
            "maxItemInventory": mgr.params.max_item_inventory,
            "maxRounds": mgr.params.max_rounds,
            "actionMask": compute_mask(m, self.learner_seat),
            "stepsUsed": self.steps_used,
        });
        if include_legal {
            info["legalActions"] = serde_json::to_value(mgr.get_legal_actions(self.learner_seat)).unwrap_or(Value::Null);
        }
        info
    }

    fn reset(&mut self, req: &Value) -> Result<Value, String> {
        let seed = req.get("seed").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        self.player_count = req.get("players").and_then(|v| v.as_i64()).unwrap_or(4) as i32;
        self.learner_seat = req.get("learnerSeat").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
        self.max_steps = req.get("maxSteps").and_then(|v| v.as_i64()).unwrap_or(10000) as i32;
        let opponents = req
            .get("opponents")
            .and_then(|v| v.as_str())
            .unwrap_or("random")
            .to_string();

        let gp: GameParams = if let Some(cj) = req.get("configJson").and_then(|v| v.as_str()) {
            if !cj.is_empty() {
                GameParams::load_from_json_str(cj)?
            } else {
                GameParams::default()
            }
        } else if let Some(cp) = req.get("configPath").and_then(|v| v.as_str()) {
            if !cp.is_empty() {
                GameParams::load_from_file(cp)?
            } else {
                GameParams::default()
            }
        } else {
            GameParams::default()
        };

        let mut seed_rng = DeterministicRandom::new(seed);
        let kinds = ["Random", "Focused", "OneTrick", "TwoTrick"];
        let mut seats: Vec<SeatSpec> = Vec::new();
        for pid in 1..=self.player_count {
            if pid == self.learner_seat {
                seats.push(SeatSpec { player_id: pid, kind: "External".into(), seed: None });
            } else {
                let kind = match opponents.to_lowercase().as_str() {
                    "focused" => "Focused",
                    "onetrick" => "OneTrick",
                    "twotrick" => "TwoTrick",
                    "mixed" => kinds[((pid - 1) as usize) % kinds.len()],
                    _ => "Random",
                };
                let s = seed_rng.next_seed();
                seats.push(SeatSpec { player_id: pid, kind: kind.to_string(), seed: Some(s) });
            }
        }
        // Validate bot kinds eagerly (same factory the match uses).
        for s in &seats {
            if s.kind != "External" {
                let _ = create_bot(s.player_id, &s.kind, s.seed);
            }
        }

        let mut m = HeadlessMatch::new(
            self.player_count,
            Rc::new(gp),
            Some(seed),
            Some(seats),
            None,
        );
        m.start();
        m.run_preparation_to_end(None, 10000)?;
        self.steps_used = 0;
        self.finished = false;
        let obs = m.get_observation(self.learner_seat);
        self.match_ = Some(m);
        let mut info = self.base_info(true);
        info["opponents"] = json!(opponents);
        Ok(json!({
            "observation": serde_json::to_value(obs).unwrap_or(Value::Null),
            "info": info,
        }))
    }

    fn step(&mut self, req: &Value) -> Result<Value, String> {
        let Some(m) = self.match_.as_mut() else {
            return Ok(json!({
                "observation": Value::Null, "reward": 0.0,
                "terminated": true, "truncated": false, "placement": Value::Null,
                "info": {},
            }));
        };
        if self.finished {
            return Ok(json!({
                "observation": Value::Null, "reward": 0.0,
                "terminated": true, "truncated": false, "placement": Value::Null,
                "info": self.base_info(false),
            }));
        }
        self.steps_used += 1;
        let dto: PlayerActionDto = match req.get("action") {
            Some(v) if !v.is_null() => {
                serde_json::from_value(v.clone()).unwrap_or_else(|_| PlayerActionDto::done(self.learner_seat))
            }
            _ => PlayerActionDto::done(self.learner_seat),
        };
        let mut dto = dto;
        dto.player_id = self.learner_seat;

        let mut reward = 0.0f64;
        let mut components = serde_json::Map::new();
        let mut error: Option<String> = None;
        let mut terminated = false;
        let mut truncated = false;
        let mut placement: Option<i32> = None;
        let mut observation: Value;

        if dto.action_type == DtoActionType::DONE {
            let resolved = m.resolve_combat_phase()?;
            let oc = &resolved.outcomes[&self.learner_seat];
            let round_reward = (oc.outcome.unwrap_or(0) as f64) + oc.damage_dealt as f64 * 0.05 - oc.damage_taken as f64 * 0.05;
            components.insert("roundOutcome".into(), json!(oc.outcome.unwrap_or(0)));
            components.insert("damageDealt".into(), json!(oc.damage_dealt));
            components.insert("damageTaken".into(), json!(oc.damage_taken));
            reward += round_reward;
            let learner_dead = oc.eliminated_this_round || !m.manager().borrow().is_player_alive(self.learner_seat);
            let game_over = m.manager().borrow().phase == PvPGamePhase::GAME_OVER;
            if learner_dead || game_over {
                terminated = true;
                self.finished = true;
                placement = placement_of(m, self.learner_seat);
                if let Some(p) = placement {
                    let bonus = ((self.player_count - p) as f64) * 0.5;
                    components.insert("placement".into(), json!(p));
                    components.insert("terminalBonus".into(), json!(bonus));
                    reward += bonus;
                }
                observation = Value::Null;
            } else {
                m.run_preparation_to_end(None, 10000)?;
                observation = serde_json::to_value(m.get_observation(self.learner_seat)).unwrap_or(Value::Null);
            }
        } else {
            let mut ext: HashMap<i32, Option<PlayerActionDto>> = HashMap::new();
            ext.insert(self.learner_seat, Some(dto));
            let tick = m.prep_tick(Some(&ext));
            let ok = tick
                .results
                .get(&self.learner_seat)
                .and_then(|r| r.as_ref())
                .map(|r| r.success)
                .unwrap_or(false);
            if !ok {
                let msg = tick
                    .results
                    .get(&self.learner_seat)
                    .and_then(|r| r.as_ref())
                    .map(|r| r.message.clone())
                    .unwrap_or_else(|| "action not processed".to_string());
                error = Some(msg);
                reward -= 0.1;
                components.insert("invalidAction".into(), json!(1));
            }
            observation = serde_json::to_value(m.get_observation(self.learner_seat)).unwrap_or(Value::Null);
        }

        if !terminated && self.steps_used >= self.max_steps {
            truncated = true;
            self.finished = true;
            placement = placement_of(m, self.learner_seat);
            observation = Value::Null;
        }

        let mut info = self.base_info(false);
        if let Some(e) = error {
            info["error"] = json!(e);
        }
        Ok(json!({
            "observation": observation,
            "reward": reward,
            "rewardComponents": Value::Object(components),
            "terminated": terminated,
            "truncated": truncated,
            "placement": placement,
            "info": info,
        }))
    }
}

fn main() {
    let stdin = std::io::stdin();
    let mut host = Host {
        match_: None,
        learner_seat: 1,
        player_count: 4,
        max_steps: 10000,
        steps_used: 0,
        finished: false,
    };
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                println!("{}", json!({"error": format!("bad json: {e}")}));
                let _ = std::io::stdout().flush();
                continue;
            }
        };
        let cmd = req.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
        let resp: Value = match cmd {
            "reset" => match host.reset(&req) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[RlHost] reset error: {e}");
                    json!({"error": e})
                }
            },
            "step" => match host.step(&req) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[RlHost] step error: {e}");
                    json!({"error": e})
                }
            },
            "close" => {
                println!("{}", json!({"ok": true}));
                let _ = std::io::stdout().flush();
                return;
            }
            other => json!({"error": format!("unknown cmd '{other}'")}),
        };
        println!("{}", resp);
        let _ = std::io::stdout().flush();
    }
}
