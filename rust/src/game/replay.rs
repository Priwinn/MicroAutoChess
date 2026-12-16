use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::dto::CombatResult;
use crate::headless::{HeadlessMatch, RecordedAction, RoundHistory, RoundResolveResult, SeatSpec};
use crate::params::GameParams;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySeat {
    pub player_id: i32,
    pub kind: String,
    pub seed: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct ReplayHeader {
    pub version: i32,
    pub master_seed: Option<i32>,
    pub player_count: i32,
    pub game_params_json: String,
    pub players: Vec<ReplaySeat>,
}

#[derive(Clone, Debug)]
pub struct ReplayFooter {
    pub winner: Option<i32>,
    pub standings: Vec<i32>,
    pub outcome_sha256: String,
}

#[derive(Clone, Debug)]
pub struct ReplayData {
    pub header: ReplayHeader,
    pub rounds: Vec<RoundHistory>,
    pub footer: Option<ReplayFooter>,
}

impl ReplayData {
    pub fn is_partial(&self) -> bool {
        self.footer.is_none()
    }
}

pub struct ReplayVerification {
    pub success: bool,
    pub diverged_round: Option<i32>,
    pub message: String,
    pub standings: Option<Vec<i32>>,
    pub outcome_sha256: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayHeaderLine {
    #[serde(rename = "type")]
    typ: String,
    version: i32,
    master_seed: Option<i32>,
    player_count: i32,
    game_params_json: String,
    players: Vec<ReplaySeat>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayRoundLine {
    #[serde(rename = "type")]
    typ: String,
    round: i32,
    actions: Vec<RecordedAction>,
    #[serde(default)]
    carousel_picks: Vec<(i32, crate::manager::CarouselEntry)>,
    pairings: Vec<crate::bag::MatchPairing>,
    results: Vec<CombatResult>,
    combats: Vec<crate::headless::CombatHistory>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayFooterLine {
    #[serde(rename = "type")]
    typ: String,
    winner: Option<i32>,
    standings: Vec<i32>,
    outcome_sha256: String,
}

#[derive(Serialize, Deserialize)]
struct LineProbe {
    #[serde(rename = "type")]
    typ: String,
}

pub const SUPPORTED_VERSION: i32 = 1;

pub fn compute_outcome_hash(match_: &HeadlessMatch) -> String {
    let mgr = match_.manager();
    let mgr = mgr.borrow();
    let mut sb = String::new();
    sb.push_str(&format!("seed={:?};players={}\n", mgr.master_seed, mgr.player_count()));
    for h in &match_.history {
        sb.push_str(&format!("R{}:", h.round));
        for r in &h.results {
            sb.push_str(&format!(
                "[{}v{}w{}d{}s{}{}]",
                r.player1_id,
                r.player2_id,
                r.winner,
                r.damage_to_loser,
                r.surviving_units,
                if r.is_ghost_match { "g" } else { "" }
            ));
        }
        for c in &h.combats {
            sb.push_str(&format!(
                "{{host{}w{}d{}s{}ev{}:",
                c.host_player_id,
                c.winner,
                c.damage_to_loser,
                c.surviving_units,
                c.events.len()
            ));
            for e in &c.events {
                sb.push_str(&format!(
                    "({},{},{}>{},{:?},{})",
                    e.frame,
                    e.event_type,
                    e.source_ref.as_deref().unwrap_or(""),
                    e.target_ref.as_deref().unwrap_or(""),
                    e.damage,
                    e.spell_name.as_deref().unwrap_or("")
                ));
            }
            sb.push('}');
        }
        sb.push('\n');
    }
    sb.push_str(&format!("standings={}", mgr.get_final_standings().iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")));
    for pid in mgr.all_player_ids() {
        let p = mgr.get_player(pid);
        let b = p.borrow();
        sb.push_str(&format!(";p{}:hp{},g{},l{},xp{}", pid, b.health, b.gold, b.level, b.experience));
    }
    let mut h = Sha256::new();
    h.update(sb.as_bytes());
    format!("{:x}", h.finalize())
}

pub fn write_replay(match_: &mut HeadlessMatch, path: &str) -> Result<(), String> {
    let mut lines: Vec<String> = Vec::new();
    {
        let mgr = match_.manager();
        let mgr = mgr.borrow();
        let header = ReplayHeaderLine {
            typ: "header".into(),
            version: SUPPORTED_VERSION,
            master_seed: mgr.master_seed,
            player_count: mgr.player_count() as i32,
            game_params_json: mgr.params.to_json(),
            players: match_
                .seat_specs
                .iter()
                .map(|s| ReplaySeat { player_id: s.player_id, kind: s.kind.clone(), seed: s.seed })
                .collect(),
        };
        lines.push(serde_json::to_string(&header).map_err(|e| e.to_string())?);
    }
    for h in &match_.history {
        let line = ReplayRoundLine {
            typ: "round".into(),
            round: h.round,
            actions: h.actions.clone(),
            carousel_picks: h.carousel_picks.clone(),
            pairings: h.pairings.clone(),
            results: h.results.clone(),
            combats: h.combats.clone(),
        };
        lines.push(serde_json::to_string(&line).map_err(|e| e.to_string())?);
    }
    let game_over = match_.manager().borrow().phase == crate::types::PvPGamePhase::GAME_OVER;
    if game_over {
        let mgr = match_.manager();
        let mgr = mgr.borrow();
        let footer = ReplayFooterLine {
            typ: "footer".into(),
            winner: mgr.get_winner_id(),
            standings: mgr.get_final_standings(),
            outcome_sha256: compute_outcome_hash(match_),
        };
        lines.push(serde_json::to_string(&footer).map_err(|e| e.to_string())?);
    }
    std::fs::write(path, lines.join("\n") + "\n").map_err(|e| format!("cannot write {path}: {e}"))
}

pub fn load_replay(path: &str) -> Result<ReplayData, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if all.is_empty() {
        return Err("Replay file is empty".into());
    }
    let probe: LineProbe = serde_json::from_str(all[0]).map_err(|e| format!("bad header line: {e}"))?;
    if probe.typ != "header" {
        return Err(format!("Replay: first line must be a header, got '{}'", probe.typ));
    }
    let header_line: ReplayHeaderLine =
        serde_json::from_str(all[0]).map_err(|e| format!("unreadable header: {e}"))?;
    if header_line.version != SUPPORTED_VERSION {
        return Err(format!(
            "Replay: unsupported version {} (loader supports {})",
            header_line.version, SUPPORTED_VERSION
        ));
    }
    let mut data = ReplayData {
        header: ReplayHeader {
            version: header_line.version,
            master_seed: header_line.master_seed,
            player_count: header_line.player_count,
            game_params_json: header_line.game_params_json,
            players: header_line.players,
        },
        rounds: Vec::new(),
        footer: None,
    };
    for (i, line) in all.iter().enumerate().skip(1) {
        let probe: LineProbe =
            serde_json::from_str(line).map_err(|e| format!("bad replay line {}: {e}", i + 1))?;
        match probe.typ.as_str() {
            "round" => {
                let rl: ReplayRoundLine =
                    serde_json::from_str(line).map_err(|e| format!("bad round line {}: {e}", i + 1))?;
                data.rounds.push(RoundHistory {
                    round: rl.round,
                    actions: rl.actions,
                    carousel_picks: rl.carousel_picks,
                    pairings: rl.pairings,
                    results: rl.results,
                    combats: rl.combats,
                });
            }
            "footer" => {
                let fl: ReplayFooterLine =
                    serde_json::from_str(line).map_err(|e| format!("bad footer line {}: {e}", i + 1))?;
                data.footer = Some(ReplayFooter {
                    winner: fl.winner,
                    standings: fl.standings,
                    outcome_sha256: fl.outcome_sha256,
                });
            }
            other => return Err(format!("Replay: unknown line type '{other}' at line {}", i + 1)),
        }
    }
    Ok(data)
}

fn compare_round(recorded: &RoundHistory, resolved: &RoundResolveResult) -> Option<String> {
    let got = &resolved.history;
    if recorded.pairings.len() != got.pairings.len() {
        return Some(format!(
            "pairing count recorded={} replay={}",
            recorded.pairings.len(),
            got.pairings.len()
        ));
    }
    for (i, (a, b)) in recorded.pairings.iter().zip(got.pairings.iter()).enumerate() {
        if a.player1_id != b.player1_id || a.player2_id != b.player2_id || a.is_ghost_match != b.is_ghost_match {
            return Some(format!(
                "pairing[{i}] recorded=({},{},ghost={}) replay=({},{},ghost={})",
                a.player1_id, a.player2_id, a.is_ghost_match, b.player1_id, b.player2_id, b.is_ghost_match
            ));
        }
    }
    if recorded.results.len() != got.results.len() {
        return Some(format!(
            "result count recorded={} replay={}",
            recorded.results.len(),
            got.results.len()
        ));
    }
    for (i, (a, b)) in recorded.results.iter().zip(got.results.iter()).enumerate() {
        if a.player1_id != b.player1_id
            || a.player2_id != b.player2_id
            || a.winner != b.winner
            || a.damage_to_loser != b.damage_to_loser
            || a.surviving_units != b.surviving_units
            || a.is_ghost_match != b.is_ghost_match
        {
            return Some(format!(
                "result[{i}] recorded=(p{},p{},w{},d{},s{}) replay=(p{},p{},w{},d{},s{})",
                a.player1_id, a.player2_id, a.winner, a.damage_to_loser, a.surviving_units,
                b.player1_id, b.player2_id, b.winner, b.damage_to_loser, b.surviving_units
            ));
        }
    }
    if recorded.combats.len() != got.combats.len() {
        return Some(format!(
            "combat count recorded={} replay={}",
            recorded.combats.len(),
            got.combats.len()
        ));
    }
    for (i, (a, b)) in recorded.combats.iter().zip(got.combats.iter()).enumerate() {
        if a.winner != b.winner
            || a.damage_to_loser != b.damage_to_loser
            || a.surviving_units != b.surviving_units
            || a.combat_seed != b.combat_seed
        {
            return Some(format!(
                "combat[{i}] recorded=(w{},d{},s{},seed{:?}) replay=(w{},d{},s{},seed{:?})",
                a.winner, a.damage_to_loser, a.surviving_units, a.combat_seed,
                b.winner, b.damage_to_loser, b.surviving_units, b.combat_seed
            ));
        }
        if a.events.len() != b.events.len() {
            return Some(format!(
                "combat[{i}] event count recorded={} replay={}",
                a.events.len(),
                b.events.len()
            ));
        }
        for (j, (ea, eb)) in a.events.iter().zip(b.events.iter()).enumerate() {
            if ea.frame != eb.frame
                || ea.event_type != eb.event_type
                || ea.source_ref != eb.source_ref
                || ea.target_ref != eb.target_ref
                || ea.spell_name != eb.spell_name
                || (ea.damage - eb.damage).abs() > 1e-9
            {
                return Some(format!(
                    "combat[{i}] event[{j}] recorded=(f{frame_a},{type_a},{src_a}>{tgt_a},{spell_a}) replay=(f{frame_b},{type_b},{src_b}>{tgt_b},{spell_b})",
                    frame_a = ea.frame,
                    type_a = ea.event_type,
                    src_a = ea.source_ref.as_deref().unwrap_or(""),
                    tgt_a = ea.target_ref.as_deref().unwrap_or(""),
                    spell_a = ea.spell_name.as_deref().unwrap_or(""),
                    frame_b = eb.frame,
                    type_b = eb.event_type,
                    src_b = eb.source_ref.as_deref().unwrap_or(""),
                    tgt_b = eb.target_ref.as_deref().unwrap_or(""),
                    spell_b = eb.spell_name.as_deref().unwrap_or(""),
                ));
            }
        }
    }
    None
}

pub fn create_replay_match(data: &ReplayData) -> Result<HeadlessMatch, String> {
    let gp = GameParams::load_from_json_str(&data.header.game_params_json)?;
    let seats: Vec<SeatSpec> = (1..=data.header.player_count)
        .map(|id| SeatSpec { player_id: id, kind: "External".into(), seed: None })
        .collect();
    let mut m = HeadlessMatch::new(
        data.header.player_count,
        std::rc::Rc::new(gp),
        data.header.master_seed,
        Some(seats),
        None,
    );
    m.start();
    Ok(m)
}

pub fn verify_replay(path: &str) -> ReplayVerification {
    let data = match load_replay(path) {
        Ok(d) => d,
        Err(e) => {
            return ReplayVerification {
                success: false,
                diverged_round: None,
                message: format!("load failed: {e}"),
                standings: None,
                outcome_sha256: None,
            }
        }
    };
    let mut match_ = match create_replay_match(&data) {
        Ok(m) => m,
        Err(e) => {
            return ReplayVerification {
                success: false,
                diverged_round: None,
                message: format!("load failed: {e}"),
                standings: None,
                outcome_sha256: None,
            }
        }
    };
    for recorded in &data.rounds {
        match_.set_replay_carousel_picks(recorded.carousel_picks.clone());
        if let Err(e) = match_.replay_preparation(&recorded.actions) {
            return ReplayVerification {
                success: false,
                diverged_round: Some(recorded.round),
                message: e,
                standings: None,
                outcome_sha256: None,
            };
        }
        let resolved = match match_.resolve_combat_phase() {
            Ok(r) => r,
            Err(e) => {
                return ReplayVerification {
                    success: false,
                    diverged_round: Some(recorded.round),
                    message: e,
                    standings: None,
                    outcome_sha256: None,
                }
            }
        };
        if let Some(diff) = compare_round(recorded, &resolved) {
            return ReplayVerification {
                success: false,
                diverged_round: Some(recorded.round),
                message: format!("round {} diverged: {}", recorded.round, diff),
                standings: None,
                outcome_sha256: None,
            };
        }
    }
    if let Some(footer) = &data.footer {
        if match_.manager().borrow().phase != crate::types::PvPGamePhase::GAME_OVER {
            return ReplayVerification {
                success: false,
                diverged_round: None,
                message: format!(
                    "replay ended but reconstructed match is at phase {:?} round {}",
                    match_.manager().borrow().phase,
                    match_.manager().borrow().current_round
                ),
                standings: None,
                outcome_sha256: None,
            };
        }
        let standings = match_.manager().borrow().get_final_standings();
        let hash = compute_outcome_hash(&match_);
        if standings != footer.standings {
            return ReplayVerification {
                success: false,
                diverged_round: None,
                message: format!(
                    "standings diverged: recorded=[{}] replay=[{}]",
                    footer.standings.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","),
                    standings.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")
                ),
                standings: None,
                outcome_sha256: None,
            };
        }
        if hash != footer.outcome_sha256 {
            return ReplayVerification {
                success: false,
                diverged_round: None,
                message: format!("outcome hash diverged: recorded={} replay={}", footer.outcome_sha256, hash),
                standings: None,
                outcome_sha256: None,
            };
        }
        return ReplayVerification {
            success: true,
            diverged_round: None,
            message: format!("verified {} rounds", data.rounds.len()),
            standings: Some(standings),
            outcome_sha256: Some(hash),
        };
    }
    ReplayVerification {
        success: true,
        diverged_round: None,
        message: format!("partial replay verified ({} rounds)", data.rounds.len()),
        standings: None,
        outcome_sha256: None,
    }
}

/// Frame-stepped playback for visualizers.
pub struct ReplayPlayer {
    pub data: ReplayData,
    pub match_: HeadlessMatch,
    next_round: usize,
}

impl ReplayPlayer {
    pub fn new(path: &str) -> Result<Self, String> {
        let data = load_replay(path)?;
        Self::from_data(data)
    }

    pub fn from_data(data: ReplayData) -> Result<Self, String> {
        let match_ = create_replay_match(&data)?;
        Ok(Self { data, match_, next_round: 0 })
    }

    pub fn move_to_next_combat(&mut self) -> Result<bool, String> {
        if self.next_round >= self.data.rounds.len() {
            return Ok(false);
        }
        let actions = self.data.rounds[self.next_round].actions.clone();
        self.match_.replay_preparation(&actions)?;
        self.match_.begin_combat_phase_only()?;
        Ok(true)
    }

    pub fn step_frame(&mut self) -> bool {
        self.match_.manager().borrow_mut().step_all_combats()
    }

    pub fn finish_combat(&mut self) -> Result<RoundResolveResult, String> {
        let r = self.match_.complete_combat_and_end_round()?;
        self.next_round += 1;
        Ok(r)
    }
}
