//! Playable PvP UI (egui) on top of the Rust engine.
//! Build/run: cargo run --bin microautochess-pvp-ui
//!
//! Single-window hotseat equivalent of the C# PvP app (which opens one
//! window per human player): configure seats (Human / Random / Focused /
//! OneTrick / TwoTrick AI), take prep turns per human seat (shop/bench/
//! board like the PvE UI, driven through HeadlessMatch prep ticks with bot
//! seats ticking along), then watch combats pairing-by-pairing with the
//! same planned-action animations as the PvE UI. C# defaults mirrored:
//! 4 players (1 Human + 3 TwoTrick AI), master seed 123.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use eframe::egui;
use microautochess::combat::CombatEngine;
use microautochess::dto::PlayerActionDto;
use microautochess::headless::{HeadlessMatch, SeatSpec};
use microautochess::params::GameParams;
use microautochess::pve_game::{display_name_for, unit_detail_for, Selection};
use microautochess::traits::{self, TraitSummary};
use microautochess::types::{CombatAction, PvPGamePhase, Team, UnitType};
use microautochess::{BoardRef, PlayerRef, Pos, UnitRef};

#[derive(Clone, Copy, Debug, PartialEq)]
enum SeatKindSel {
    Human,
    Random,
    Focused,
    OneTrick,
    TwoTrick,
}

impl SeatKindSel {
    fn label(self) -> &'static str {
        match self {
            SeatKindSel::Human => "Human",
            SeatKindSel::Random => "Random AI",
            SeatKindSel::Focused => "Focused AI",
            SeatKindSel::OneTrick => "OneTrick AI",
            SeatKindSel::TwoTrick => "TwoTrick AI",
        }
    }
    fn spec_kind(self) -> &'static str {
        match self {
            SeatKindSel::Human => "External",
            SeatKindSel::Random => "Random",
            SeatKindSel::Focused => "Focused",
            SeatKindSel::OneTrick => "OneTrick",
            SeatKindSel::TwoTrick => "TwoTrick",
        }
    }
    fn cycle(self) -> SeatKindSel {
        match self {
            SeatKindSel::Human => SeatKindSel::Random,
            SeatKindSel::Random => SeatKindSel::Focused,
            SeatKindSel::Focused => SeatKindSel::OneTrick,
            SeatKindSel::OneTrick => SeatKindSel::TwoTrick,
            SeatKindSel::TwoTrick => SeatKindSel::Human,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Setup,
    Game,
}

struct DragState {
    origin: egui::Pos2,
    current: egui::Pos2,
    active: bool,
    unit: UnitRef,
}

struct Floater {
    text: String,
    pos: egui::Pos2,
    vel: egui::Vec2,
    age: f64,
    duration: f64,
    rgb: (u8, u8, u8),
    crit: bool,
}

struct AoEFx {
    center: egui::Pos2,
    radius_hex: f32,
    age: f64,
    duration: f64,
    rgb: (u8, u8, u8),
}

/// Viewer-relative team color (C# `ViewerTeam` setter): the viewing
/// player's units are always blue, the opponent's always red, regardless
/// of TEAM_1/TEAM_2 numbering.
fn team_color(team: Team, viewer: Team) -> egui::Color32 {
    if team == viewer {
        egui::Color32::from_rgb(60, 140, 220)
    } else {
        egui::Color32::from_rgb(220, 100, 100)
    }
}

fn trait_color(t: microautochess::traits::TraitType) -> egui::Color32 {
    use microautochess::traits::TraitType::*;
    match t {
        Bulwark => egui::Color32::from_rgb(180, 140, 60),
        Quickblade => egui::Color32::from_rgb(200, 80, 80),
        Farshot => egui::Color32::from_rgb(100, 180, 60),
        Spellweave => egui::Color32::from_rgb(140, 100, 220),
        Vitality => egui::Color32::from_rgb(80, 170, 80),
        Aegis Aura => egui::Color32::from_rgb(80, 160, 200),
    }
}

fn dimmed(c: egui::Color32) -> egui::Color32 {
    let [r, g, b, _] = c.to_array();
    egui::Color32::from_rgb(r / 2, g / 2, b / 2)
}

fn level_border_color(level: i32) -> egui::Color32 {
    match level {
        1 => egui::Color32::from_rgb(205, 127, 50),
        2 => egui::Color32::from_rgb(192, 192, 192),
        3 => egui::Color32::from_rgb(212, 175, 55),
        _ => egui::Color32::from_rgb(170, 220, 255),
    }
}

fn draw_unit_circle(painter: &egui::Painter, center: egui::Pos2, cell_radius: f32, unit: &UnitRef, viewer: Team) {
    let r = cell_radius * 0.45;
    let (team, level, ut, item_count) = {
        let b = unit.borrow();
        (b.team, b.level, b.unit_type, b.equipped_items.len())
    };
    painter.circle_filled(center, r, team_color(team, viewer));
    let border_t = (cell_radius * 0.08).max(2.0);
    painter.circle_stroke(center, r, egui::Stroke::new(border_t, level_border_color(level)));
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        microautochess::unit::Unit::get_symbol(ut).to_string(),
        egui::FontId::proportional((r * 1.1).max(9.0)),
        egui::Color32::WHITE,
    );
    if item_count > 0 {
        let dot_r = (cell_radius * 0.08).max(2.0);
        let spacing = dot_r * 3.0;
        let total_w = item_count as f32 * spacing - spacing;
        let start_x = center.x - total_w / 2.0;
        let dot_y = center.y + r + dot_r + 2.0;
        for i in 0..item_count {
            painter.circle_filled(
                egui::pos2(start_x + i as f32 * spacing, dot_y),
                dot_r,
                egui::Color32::from_rgb(255, 215, 0),
            );
        }
    }
}

fn draw_unit_bars(painter: &egui::Painter, center: egui::Pos2, cell_radius: f32, unit: &UnitRef) {
    let b = unit.borrow();
    let frac = (b.current_health / b.get_max_health()).clamp(0.0f64, 1.0) as f32;
    let bar_w = cell_radius * 1.2;
    let bar = egui::Rect::from_center_size(
        center + egui::vec2(0.0, cell_radius * 0.58),
        egui::vec2(bar_w, 4.0),
    );
    painter.rect_filled(bar, 1.0, egui::Color32::from_gray(60));
    let mut filled = bar;
    filled.max.x = bar.min.x + bar_w * frac;
    painter.rect_filled(filled, 1.0, egui::Color32::GREEN);
    let mana_frac = (b.current_mana / b.base_stats.max_mana.max(1.0)).clamp(0.0f64, 1.0) as f32;
    let mbar = egui::Rect::from_center_size(
        center + egui::vec2(0.0, cell_radius * 0.74),
        egui::vec2(bar_w, 3.0),
    );
    painter.rect_filled(mbar, 1.0, egui::Color32::from_gray(60));
    let mut mfilled = mbar;
    mfilled.max.x = mbar.min.x + bar_w * mana_frac;
    painter.rect_filled(mfilled, 1.0, egui::Color32::from_rgb(80, 140, 255));
}

fn draw_trait_section(
    ui: &mut egui::Ui,
    title: &str,
    summaries: &[TraitSummary],
    params: &GameParams,
) {
    // Empty title = C# DrawTraitPanel style: no heading, nothing when empty.
    if title.is_empty() {
        if summaries.is_empty() {
            return;
        }
    } else {
        ui.label(egui::RichText::new(title).strong());
        if summaries.is_empty() {
            ui.label(egui::RichText::new("No traits").color(egui::Color32::from_gray(130)));
            return;
        }
    }
    for s in summaries {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::hover());
        let painter = ui.painter();
        let bg = if s.is_active {
            egui::Color32::from_rgb(45, 50, 60)
        } else {
            egui::Color32::from_rgb(35, 35, 40)
        };
        painter.rect_filled(rect, 4.0, bg);
        let tc = trait_color(s.trait_type);
        let bar_col = if s.is_active { tc } else { dimmed(tc) };
        let bar_w = (rect.width() * 0.03).max(3.0);
        painter.rect_filled(
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + bar_w, rect.max.y)),
            4.0,
            bar_col,
        );
        let name_color = if s.is_active {
            egui::Color32::from_rgb(240, 240, 240)
        } else {
            egui::Color32::from_gray(140)
        };
        painter.text(
            egui::pos2(rect.min.x + bar_w + 4.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &s.name,
            egui::FontId::proportional(13.0),
            name_color,
        );
        let pip_size = 11.0f32;
        let pip_gap = 3.0f32;
        let mut pip_right = rect.max.x - 4.0;
        for bp in s.breakpoints.iter().rev() {
            pip_right -= pip_size;
            let prect = egui::Rect::from_center_size(
                egui::pos2(pip_right + pip_size / 2.0, rect.center().y),
                egui::vec2(pip_size, pip_size),
            );
            let reached = s.current_count >= *bp;
            painter.rect_filled(
                prect,
                2.0,
                if reached { bar_col } else { egui::Color32::from_rgb(60, 60, 70) },
            );
            painter.text(
                prect.center(),
                egui::Align2::CENTER_CENTER,
                bp.to_string(),
                egui::FontId::proportional(8.0),
                if reached { egui::Color32::WHITE } else { egui::Color32::from_gray(110) },
            );
            pip_right -= pip_gap;
        }
        let count_color = if s.is_active { bar_col } else { egui::Color32::from_gray(120) };
        painter.text(
            egui::pos2(pip_right - 4.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            s.current_count.to_string(),
            egui::FontId::proportional(13.0),
            count_color,
        );
        let mut tooltip = format!("{} ({})", s.name, s.current_count);
        for line in traits::trait_tooltip_lines(s, Some(params)) {
            tooltip.push('\n');
            tooltip.push_str(&line);
        }
        response.on_hover_text(tooltip);
        ui.add_space(2.0);
    }
}

fn hex_raw(pos: Pos) -> (f64, f64) {
    let (x, y) = pos;
    let q = x - (y - (y & 1)) / 2;
    let r = y;
    (3f64.sqrt() * (q as f64 + r as f64 / 2.0), 1.5 * r as f64)
}

struct Layout {
    centers: Vec<(Pos, egui::Pos2, f32)>,
    bench_rects: Vec<(i32, egui::Rect)>,
    enemy_bench_rects: Vec<(i32, egui::Rect)>,
    cell_radius: f32,
}

/// Reverse bench-slot columns in place (C# displayCol reversal for TEAM_1
/// viewers): slot i is shown at the position of slot n-1-i.
fn reverse_bench_columns(rects: &mut [(i32, egui::Rect)]) {
    if rects.is_empty() {
        return;
    }
    let min_bx = rects.iter().map(|(_, r)| r.center().x).fold(f32::INFINITY, f32::min);
    let max_bx = rects.iter().map(|(_, r)| r.center().x).fold(f32::NEG_INFINITY, f32::max);
    let sum_bx = min_bx + max_bx;
    for (_, rect) in rects.iter_mut() {
        let center = rect.center();
        let mc = egui::pos2(sum_bx - center.x, center.y);
        *rect = egui::Rect::from_center_size(mc, rect.size());
    }
}

fn compute_layout(avail: egui::Rect, board_size: Pos, bench_size: i32, mirror: bool) -> Layout {
    let (w, h) = board_size;
    let mut raw: Vec<(Pos, f64, f64)> = Vec::new();
    for x in 0..w {
        for y in 0..h {
            let (px, py) = hex_raw((x, y));
            raw.push(((x, y), px, py));
        }
    }
    let min_x = raw.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
    let max_x = raw.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);
    let min_y = raw.iter().map(|c| c.2).fold(f64::INFINITY, f64::min);
    let half_bench: f64 = 1.0 / std::f64::consts::SQRT_2;
    // Both bench cell rows are always reserved/rendered (opponent centre 2R
    // above row 0, viewer centre 0.5R+1.5R*H below it) so the board size is
    // stable across views; units are drawn only where they belong (see
    // show_enemy_bench/show_bottom_bench at the call site).
    let raw_top = min_y - 2.0 - half_bench;
    let bench_cy_raw = min_y + 0.5 + 1.5 * h as f64;
    let raw_bottom = bench_cy_raw + half_bench;
    let span_w = ((max_x - min_x) + 2.0) as f32;
    let span_h = (raw_bottom - raw_top) as f32;
    let pad = 12.0;
    let avail_w = (avail.width() - pad * 2.0).max(10.0);
    let avail_h = (avail.height() - pad * 2.0).max(10.0);
    let scale = (avail_w / span_w).min(avail_h / span_h);
    let ox = avail.min.x + pad + ((avail_w - span_w * scale) / 2.0);
    let oy = avail.min.y + pad + ((avail_h - span_h * scale) / 2.0);
    let sx = |px: f64| ox + (((px - (min_x - 1.0))) as f32) * scale;
    let sy = |py: f64| oy + (((py - raw_top)) as f32) * scale;

    let mut centers: Vec<(Pos, egui::Pos2, f32)> = raw
        .iter()
        .map(|(pos, px, py)| (*pos, egui::pos2(sx(*px), sy(*py)), scale))
        .collect();
    let bench_half = scale / std::f32::consts::SQRT_2;
    let bench_size_px = egui::vec2(bench_half * 2.0, bench_half * 2.0);
    let mut bench_rects: Vec<(i32, egui::Rect)> = (0..bench_size)
        .map(|i| {
            let center = egui::pos2(sx(min_x + i as f64 * 1.5), sy(bench_cy_raw));
            (i, egui::Rect::from_center_size(center, bench_size_px))
        })
        .collect();
    let mut enemy_bench_rects: Vec<(i32, egui::Rect)> = (0..bench_size)
        .map(|i| {
            let center = egui::pos2(sx(min_x + i as f64 * 1.5), sy(min_y - 2.0));
            (i, egui::Rect::from_center_size(center, bench_size_px))
        })
        .collect();

    if mirror {
        // C# CellPixel mirror for TEAM_1 viewers: reflect both axes about
        // the board pixel extents so the viewer's units sit at the bottom.
        let min_cx = centers.iter().map(|c| c.1.x).fold(f32::INFINITY, f32::min);
        let max_cx = centers.iter().map(|c| c.1.x).fold(f32::NEG_INFINITY, f32::max);
        let min_cy = centers.iter().map(|c| c.1.y).fold(f32::INFINITY, f32::min);
        let max_cy = centers.iter().map(|c| c.1.y).fold(f32::NEG_INFINITY, f32::max);
        let sum_x = min_cx + max_cx;
        let sum_y = min_cy + max_cy;
        for (_, c, _) in centers.iter_mut() {
            *c = egui::pos2(sum_x - c.x, sum_y - c.y);
        }
        // Both benches keep their screen rows (viewer bottom, opponent top —
        // C# GetBenchCellCenter swaps top/bottom when mirrored so the viewer
        // bench is always bottom); only their columns reverse. Reflecting the
        // benches through the board centre put the viewer bench on top.
        reverse_bench_columns(&mut bench_rects);
        reverse_bench_columns(&mut enemy_bench_rects);
    }
    Layout { centers, bench_rects, enemy_bench_rects, cell_radius: scale }
}

fn point_in_hex(pt: egui::Pos2, center: egui::Pos2, radius: f32) -> bool {
    let pts: Vec<egui::Pos2> = (0..6)
        .map(|i| {
            let ang = (60.0 * i as f32 - 30.0).to_radians();
            center + egui::vec2(ang.cos(), ang.sin()) * radius
        })
        .collect();
    let mut sign = 0i32;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let cross = (b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x);
        let s = if cross > 0.0 { 1 } else if cross < 0.0 { -1 } else { continue };
        if sign == 0 {
            sign = s;
        } else if sign != s {
            return false;
        }
    }
    true
}

fn cell_at(layout: &Layout, pt: egui::Pos2) -> Option<Pos> {
    for (pos, center, radius) in &layout.centers {
        if point_in_hex(pt, *center, *radius) {
            return Some(*pos);
        }
    }
    let mut best: Option<(Pos, f32)> = None;
    for (pos, center, radius) in &layout.centers {
        let d = pt.distance(*center);
        if d <= *radius * 0.95 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((*pos, d));
        }
    }
    best.map(|(pos, _)| pos)
}

fn bench_at(layout: &Layout, pt: egui::Pos2) -> Option<i32> {
    layout
        .bench_rects
        .iter()
        .find(|(_, rect)| rect.contains(pt))
        .map(|(idx, _)| *idx)
}

fn enemy_bench_at(layout: &Layout, pt: egui::Pos2) -> Option<i32> {
    layout
        .enemy_bench_rects
        .iter()
        .find(|(_, rect)| rect.contains(pt))
        .map(|(idx, _)| *idx)
}

/// Bench unit lookup on the displayed board for a team (viewer bench in
/// `displayed_board.players[viewer]`, opponent bench in the opposite entry).
/// In preparation the opponent entry is the manager's empty placeholder; in
/// combat both entries are the combat clones whose benches were copied over.
fn board_bench_unit(board: &BoardRef, team: Team, idx: i32) -> Option<UnitRef> {
    let player = board.borrow().players.get(&team).cloned()?;
    bench_unit_of(&player, idx)
}

fn bench_unit_of(player: &PlayerRef, idx: i32) -> Option<UnitRef> {
    let unit = {
        let b = player.borrow();
        b.bench.get(&idx).cloned().flatten()
    };
    unit
}

struct PvPUi {
    screen: Screen,
    setup_count: i32,
    setup_kinds: Vec<SeatKindSel>,
    match_: Option<HeadlessMatch>,
    human_seats: Vec<i32>,
    active_seat: i32,
    /// Seat whose board/bench/traits are shown in preparation. Equals
    /// `active_seat` while controlling that human; may point at any other
    /// seat (human or AI) for read-only inspection.
    view_seat: i32,
    view_host: i32,
    paused: bool,
    fps: f64,
    accum: f64,
    selected: Option<Selection>,
    selected_item: Option<usize>,
    items_open: bool,
    pinned: Option<UnitRef>,
    swallow_release: bool,
    cell_radius: f32,
    drag: Option<DragState>,
    shop_rect: Option<egui::Rect>,
    meter_tab: usize,
    floaters: Vec<Floater>,
    aoe_fx: Vec<AoEFx>,
    consumed: HashMap<i32, usize>,
    floater_rng: u64,
    last_message: String,
}

/// Range of unconsumed combat-log events. `used` may exceed `len` (view-switch
/// sentinel `usize::MAX`, or a stale marker from a previous combat whose log
/// was longer); clamping yields an empty range instead of a slice panic.
/// Fixed height of the bottom shop row (shop stack/buttons when shown,
/// invisible placeholder otherwise) so switching views never resizes the board.
const SHOP_ROW_HEIGHT: f32 = 112.0;

fn pending_range(used: usize, len: usize) -> std::ops::Range<usize> {
    used.min(len)..len
}

/// The viewed (spectated) seat while watching a combat: the spectated seat
/// when it fights in the viewed pairing, otherwise the pairing host. Whether
/// they render bottom/blue (own fight) or top/red (spectating someone else)
/// is decided by `combat_perspective_team`.
fn perspective_seat(view_seat: i32, view_host: i32, pairings: &[(i32, i32)]) -> i32 {
    match pairings.iter().find(|(h, _)| *h == view_host) {
        Some((h, o)) if *h == view_seat || *o == view_seat => view_seat,
        _ => view_host,
    }
}

/// Viewer argument that forces opponent-bench units red: bench units may
/// share the viewed player's prep team numbering (same-parity pairings in
/// prep), so relative-to-viewer coloring alone would paint them blue.
fn enemy_bench_viewer(unit_team: Team) -> Team {
    unit_team.opposite()
}

/// Combat-board team of a fighter: the host keeps its prep team numbering,
/// the opponent is remapped to the other combat team (setup_combat_for_pairing).
fn combat_team_of(viewed: i32, host: i32, host_prep_team: Team) -> Team {
    if viewed == host {
        host_prep_team
    } else {
        host_prep_team.opposite()
    }
}

/// Perspective team while watching combat. Own fight (viewed == controlled
/// human): the human's side, bottom/blue. Spectating someone else: the
/// viewed player is the opponent — red on top — so the perspective is their
/// combat opponent's side (blue at the bottom, mirrored as needed).
fn combat_perspective_team(viewed_is_active: bool, viewed_combat_team: Team, active_team: Team) -> Team {
    if viewed_is_active {
        active_team
    } else {
        viewed_combat_team.opposite()
    }
}

/// One row of the right-side player list (C# PlayerListEntry): health,
/// level, alive flag, and combat outcome (1 win, 0/-1 loss-or-draw in Rust
/// encoding; None while ongoing/not in combat).
#[derive(Clone, Debug)]
struct PlayerRow {
    id: i32,
    health: i32,
    max_health: i32,
    level: i32,
    alive: bool,
    outcome: Option<i32>,
    any_outcome: bool,
}

/// C# BuildPlayerList ordering: health descending, then player ID ascending.
fn sort_player_rows(rows: &mut [PlayerRow]) {
    rows.sort_by(|a, b| b.health.cmp(&a.health).then_with(|| a.id.cmp(&b.id)));
}

fn parse_unit_type(s: &str) -> Option<UnitType> {
    Some(match s {
        "WARRIOR" => UnitType::WARRIOR,
        "ARCHER" => UnitType::ARCHER,
        "MAGE" => UnitType::MAGE,
        "TANK" => UnitType::TANK,
        "ASSASSIN" => UnitType::ASSASSIN,
        "LIGHTNING_MAGE" => UnitType::LIGHTNING_MAGE,
        "ICE_TANK" => UnitType::ICE_TANK,
        "EARTH_TANK" => UnitType::EARTH_TANK,
        "FOREST_ARCHER" => UnitType::FOREST_ARCHER,
        "NONE" => UnitType::NONE,
        _ => return None,
    })
}

fn trait_display_name(t: microautochess::traits::TraitType) -> &'static str {
    use microautochess::traits::TraitType::*;
    match t {
        Bulwark => "Bulwark",
        Quickblade => "Quickblade",
        Farshot => "Farshot",
        Spellweave => "Spellweave",
        Vitality => "Vitality",
        Aegis Aura => "Aegis Aura",
    }
}

/// C# spawn-button label: display name, `{cost}g`, then one line per trait.
fn shop_slot_label(slot: &microautochess::dto::ShopSlotSnapshot, params: &GameParams) -> String {
    if slot.is_empty {
        return "—".to_string();
    }
    let raw = slot.unit_type.as_deref().unwrap_or("?");
    let (name, traits) = match parse_unit_type(raw) {
        Some(ut) => (
            display_name_for(ut).to_string(),
            microautochess::unit::Unit::get_traits(ut, Some(params)),
        ),
        None => (raw.to_string(), Vec::new()),
    };
    let mut label = format!("{name}\n{}g", slot.cost);
    for t in traits {
        label.push('\n');
        label.push_str(trait_display_name(t));
    }
    label
}

impl PvPUi {
    fn new() -> Self {
        Self {
            screen: Screen::Setup,
            setup_count: 4,
            setup_kinds: vec![
                SeatKindSel::Human,
                SeatKindSel::TwoTrick,
                SeatKindSel::TwoTrick,
                SeatKindSel::TwoTrick,
            ],
            match_: None,
            human_seats: Vec::new(),
            active_seat: 1,
            view_seat: 1,
            view_host: 0,
            paused: true,
            fps: 10.0,
            accum: 0.0,
            selected: None,
            selected_item: None,
            items_open: false,
            pinned: None,
            swallow_release: false,
            cell_radius: 36.0,
            drag: None,
            shop_rect: None,
            meter_tab: 0,
            floaters: Vec::new(),
            aoe_fx: Vec::new(),
            consumed: HashMap::new(),
            floater_rng: 0x9E3779B97F4A7C15,
            last_message: String::new(),
        }
    }

    fn floater_rand(&mut self) -> f64 {
        self.floater_rng = self.floater_rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((self.floater_rng >> 11) as f64) / ((1u64 << 53) as f64)
    }

    fn sync_setup_kinds(&mut self) {
        while (self.setup_kinds.len() as i32) < self.setup_count {
            self.setup_kinds.push(SeatKindSel::TwoTrick);
        }
        self.setup_kinds.truncate(self.setup_count.max(0) as usize);
    }

    fn start_game(&mut self) {
        let count = self.setup_count.max(2);
        let mut rng = microautochess::rng::DeterministicRandom::new(123);
        let mut specs: Vec<SeatSpec> = Vec::new();
        let mut humans: Vec<i32> = Vec::new();
        for pid in 1..=count {
            let kind = self.setup_kinds.get((pid - 1) as usize).copied().unwrap_or(SeatKindSel::TwoTrick);
            if kind == SeatKindSel::Human {
                humans.push(pid);
                specs.push(SeatSpec { player_id: pid, kind: "External".into(), seed: None });
            } else {
                specs.push(SeatSpec {
                    player_id: pid,
                    kind: kind.spec_kind().to_string(),
                    seed: Some(rng.next_seed()),
                });
            }
        }
        let mut m = HeadlessMatch::new(
            count,
            Rc::new(GameParams::default()),
            Some(123),
            Some(specs),
            None,
        );
        m.start();
        self.active_seat = humans.first().copied().unwrap_or(1);
        self.view_seat = self.active_seat;
        self.human_seats = humans;
        self.match_ = Some(m);
        self.screen = Screen::Game;
        self.selected = None;
        self.selected_item = None;
        self.items_open = false;
        self.pinned = None;
        self.drag = None;
        self.floaters.clear();
        self.aoe_fx.clear();
        self.consumed.clear();
        self.paused = true;
        self.accum = 0.0;
        self.last_message = "Round 1 — preparation.".into();
    }

    fn manager(&self) -> Rc<RefCell<microautochess::manager::PvPGameManager>> {
        self.match_.as_ref().expect("in game").manager()
    }

    fn phase(&self) -> PvPGamePhase {
        self.manager().borrow().phase
    }

    fn active_team(&self) -> Team {
        self.manager().borrow().get_player(self.active_seat).borrow().team
    }

    fn submit_dto(&mut self, dto: PlayerActionDto) {
        let Some(m) = self.match_.as_mut() else { return };
        let mut ext: HashMap<i32, Option<PlayerActionDto>> = HashMap::new();
        ext.insert(self.active_seat, Some(dto));
        let r = m.prep_tick(Some(&ext));
        match r.results.get(&self.active_seat).and_then(|x| x.as_ref()) {
            Some(res) => {
                self.last_message = if res.success {
                    res.message.clone()
                } else {
                    format!("Failed: {}", res.message)
                };
            }
            None => self.last_message = "Action was not processed.".into(),
        }
    }

    fn selection_pos(&self) -> Option<[i32; 2]> {
        match self.selected {
            Some(Selection::Bench(i)) => Some([-(self.active_team() as i32), i]),
            Some(Selection::Board(p)) => Some([p.0, p.1]),
            None => None,
        }
    }

    fn bench_pos_for(&self, idx: i32) -> [i32; 2] {
        [-(self.active_team() as i32), idx]
    }

    fn click_board_ui(&mut self, cell: Pos) {
        if self.phase() != PvPGamePhase::PREPARATION {
            return;
        }
        // Equip selected inventory item onto own unit at this cell.
        if self.selected_item.is_some() {
            let own = self
                .manager()
                .borrow()
                .get_board(self.active_seat)
                .borrow()
                .cell_unit(cell)
                .map(|u| u.borrow().team == self.active_team())
                .unwrap_or(false);
            if own {
                let dto = PlayerActionDto::equip(self.active_seat, self.selected_item.unwrap() as i32, cell);
                self.selected_item = None;
                self.submit_dto(dto);
                return;
            }
            self.selected_item = None;
            return;
        }
        if self.selected.is_some() {
            let Some(from) = self.selection_pos() else { return };
            let dto = PlayerActionDto::move_unit(self.active_seat, (from[0], from[1]), cell);
            self.selected = None;
            self.submit_dto(dto);
            return;
        }
        let own = self
            .manager()
            .borrow()
            .get_board(self.active_seat)
            .borrow()
            .cell_unit(cell)
            .map(|u| u.borrow().team == self.active_team())
            .unwrap_or(false);
        self.selected = if own { Some(Selection::Board(cell)) } else { None };
    }

    fn click_bench_ui(&mut self, idx: i32) {
        if self.phase() != PvPGamePhase::PREPARATION {
            return;
        }
        if self.selected_item.is_some() {
            let has_unit = self
                .manager()
                .borrow().get_player(self.active_seat)
                .borrow()
                .bench
                .get(&idx)
                .cloned()
                .flatten()
                .is_some();
            if has_unit {
                let dto = PlayerActionDto::equip(self.active_seat, self.selected_item.unwrap() as i32, (self.bench_pos_for(idx)[0], idx));
                self.selected_item = None;
                self.submit_dto(dto);
                return;
            }
            self.selected_item = None;
            return;
        }
        if let Some(Selection::Board(_)) = self.selected {
            let from = self.selection_pos().unwrap();
            let dto = PlayerActionDto::move_unit(self.active_seat, (from[0], from[1]), (-(self.active_team() as i32), idx));
            self.selected = None;
            self.submit_dto(dto);
            return;
        }
        let has_unit = self
            .manager()
            .borrow().get_player(self.active_seat)
            .borrow()
            .bench
            .get(&idx)
            .cloned()
            .flatten()
            .is_some();
        self.selected = if has_unit {
            if self.selected == Some(Selection::Bench(idx)) {
                None
            } else {
                Some(Selection::Bench(idx))
            }
        } else {
            None
        };
    }

    fn start_combat_now(&mut self) {
        let Some(m) = self.match_.as_mut() else { return };
        if let Err(e) = m.run_preparation_to_end(None, 10000) {
            self.last_message = e;
            return;
        }
        match m.begin_combat_phase_only() {
            Ok(()) => {
                // Stay on the player being watched (view_seat in prep):
                // open their combat, falling back to the controlled seat's
                // combat, then the first pairing.
                let mgr_rc = m.manager();
                let mgr = mgr_rc.borrow();
                let watched_host = mgr.get_combat_host_for_player(self.view_seat);
                if watched_host.is_none() && mgr.get_combat_host_for_player(self.active_seat).is_some() {
                    // Watched seat has no fight: spectate the controlled seat
                    // instead so perspective follows the viewed combat.
                    self.view_seat = self.active_seat;
                }
                self.view_host = watched_host
                    .or_else(|| mgr.get_combat_host_for_player(self.active_seat))
                    .or_else(|| mgr.current_pairings().first().map(|p| p.player1_id))
                    .unwrap_or(self.active_seat);
                self.paused = false;
                self.accum = 0.0;
                self.selected = None;
                self.selected_item = None;
                self.consumed.clear();
                self.last_message = "Combat started!".into();
            }
            Err(e) => self.last_message = e,
        }
    }

    fn combat_step(&mut self, dt: f64) {
        if self.phase() != PvPGamePhase::COMBAT || self.paused {
            return;
        }
        self.accum += dt * self.fps;
        while self.accum >= 1.0 {
            self.accum -= 1.0;
            let ongoing = self.manager().borrow_mut().step_all_combats();
            if !ongoing {
                if let Some(m) = self.match_.as_mut() {
                    match m.complete_combat_and_end_round() {
                        Ok(res) => {
                            self.last_message = format!("Round {} finished.", res.round);
                            if self.manager().borrow().phase == PvPGamePhase::PREPARATION
                                && !self.manager().borrow().is_player_alive(self.active_seat)
                            {
                                if let Some(next) = self
                                    .human_seats
                                    .iter()
                                    .copied()
                                    .find(|s| self.manager().borrow().is_player_alive(*s))
                                {
                                    if self.view_seat == self.active_seat {
                                        self.view_seat = next;
                                    }
                                    self.active_seat = next;
                                }
                            }
                        }
                        Err(e) => self.last_message = e,
                    }
                }
                break;
            }
        }
    }

    fn collect_animations(
        &self,
        layout: &Layout,
        engine: &CombatEngine,
        progress: f64,
    ) -> (
        HashMap<usize, (UnitRef, egui::Pos2)>,
        Vec<(egui::Pos2, egui::Pos2, f64, Team)>,
        Vec<(egui::Pos2, egui::Pos2, f64, String)>,
    ) {
        let mut moves: HashMap<usize, (UnitRef, egui::Pos2)> = HashMap::new();
        let mut attacks: Vec<(egui::Pos2, egui::Pos2, f64, Team)> = Vec::new();
        let mut spells: Vec<(egui::Pos2, egui::Pos2, f64, String)> = Vec::new();
        let frame = engine.frame_number as f64 + progress;
        let center_of = |pos: Pos| {
            layout
                .centers
                .iter()
                .find(|(p, _, _)| *p == pos)
                .map(|(_, c, _)| *c)
        };
        for a in &engine.action_queue {
            if a.resolution_frame <= engine.frame_number {
                continue;
            }
            let denom = (a.resolution_frame - a.planned_frame).max(1) as f64;
            let t = ((frame - a.planned_frame as f64) / denom).clamp(0.0, 1.0);
            match a.action_type {
                CombatAction::MOVE => {
                    if let (Some(s), Some(e)) = (a.start_position, a.target_position) {
                        if let (Some(sc), Some(ec)) = (center_of(s), center_of(e)) {
                            moves.insert(
                                Rc::as_ptr(&a.unit) as usize,
                                (a.unit.clone(), sc.lerp(ec, t as f32)),
                            );
                        }
                    }
                }
                CombatAction::ATTACK => {
                    if let Some(s) = a.start_position {
                        if let Some(tp) = a.target.as_ref().and_then(|tg| tg.borrow().position) {
                            if let (Some(sc), Some(ec)) = (center_of(s), center_of(tp)) {
                                attacks.push((sc, sc.lerp(ec, t as f32), t, a.unit.borrow().team));
                            }
                        }
                    }
                }
                CombatAction::CAST_SPELL => {
                    let name = a.spell.as_ref().map(|sp| sp.borrow().name.clone()).unwrap_or_default();
                    if name == "single_target_magic_damage_splash" || name == "chain_magic_damage" {
                        if let Some(s) = a.start_position {
                            let tp = a
                                .target
                                .as_ref()
                                .and_then(|tg| tg.borrow().position)
                                .or(a.target_position);
                            if let (Some(sc), Some(tp)) = (center_of(s), tp) {
                                if let Some(ec) = center_of(tp) {
                                    spells.push((sc, ec, t, name));
                                }
                            }
                        }
                    }
                }
                CombatAction::WAIT => {}
            }
        }
        (moves, attacks, spells)
    }

    fn consume_events(&mut self, layout: &Layout, host: i32) {
        // pending_range clamps `used` to the current log length: switching
        // combat views sets the marker past the end to skip the backlog, and
        // a fresh combat's log may be shorter than a stale marker.
        // Snapshot first (release engine borrow before mutating self).
        let pending: (Vec<(Pos, String, (u8, u8, u8), bool)>, Vec<(Pos, f32, f64, (u8, u8, u8))>) = {
            let mgr = self.manager();
            let mgr = mgr.borrow();
            let Some(engine) = mgr.get_combat_engine(host) else { return };
            let log = engine.combat_log.borrow();
            let used = self.consumed.entry(host).or_insert_with(|| log.len());
            let mut out = Vec::new();
            let mut aoe_out: Vec<(Pos, f32, f64, (u8, u8, u8))> = Vec::new();
            for ev in &log[pending_range(*used, log.len())] {
                if ev.event_type == microautochess::types::CombatEventType::SPELL_EXECUTED {
                    let src_pos = ev.source.as_ref().and_then(|s| s.borrow().position);
                    let tgt_pos = ev.target.as_ref().and_then(|t| t.borrow().position);
                    let spec: Option<(Pos, f32, f64, (u8, u8, u8))> = match ev.spell_name.as_deref() {
                        Some("single_target_magic_damage_splash") => tgt_pos.or(ev.position).map(|c| (c, 1.0, 0.6, (200, 40, 40))),
                        Some("aoe_magic_damage_stun") => src_pos.map(|c| (c, 1.0, 0.5, (255, 220, 50))),
                        Some("adjacent_physical_damage") => src_pos.map(|c| (c, 1.0, 0.45, (255, 200, 80))),
                        Some("self_shield") => src_pos.map(|c| (c, 0.5, 0.5, (80, 180, 255))),
                        _ => None,
                    };
                    if let Some(s) = spec {
                        aoe_out.push(s);
                    }
                }
                let is_dmg = ev.event_type == microautochess::types::CombatEventType::DAMAGE_DEALT
                    || ev.event_type == microautochess::types::CombatEventType::HEALING_DONE;
                if !is_dmg || ev.damage <= 0.0 {
                    continue;
                }
                let cell = ev
                    .position
                    .or_else(|| ev.target.as_ref().and_then(|t| t.borrow().position));
                if let Some(cell) = cell {
                    let rgb = if ev.event_type == microautochess::types::CombatEventType::HEALING_DONE {
                        (50, 200, 100)
                    } else if ev.is_dot {
                        (120, 200, 50)
                    } else {
                        (255, 140, 0)
                    };
                    out.push((
                        cell,
                        format!("{}{}", ev.damage as i32, if ev.crit_bool { "*" } else { "" }),
                        rgb,
                        ev.crit_bool,
                    ));
                }
            }
            *used = log.len();
            (out, aoe_out)
        };
        let (pending, pending_aoe) = pending;
        for (cell, radius_hex, duration, rgb) in pending_aoe {
            if let Some((_, center, _)) = layout.centers.iter().find(|(p, _, _)| *p == cell) {
                self.aoe_fx.push(AoEFx {
                    center: *center,
                    radius_hex,
                    age: 0.0,
                    duration,
                    rgb,
                });
            }
        }
        for (cell, text, rgb, crit) in pending {
            if let Some((_, center, radius)) = layout.centers.iter().find(|(p, _, _)| *p == cell) {
                let mut offset = (self.floater_rand() * 2.0 - 1.0) * (std::f64::consts::PI / 3.0);
                if offset.abs() < std::f64::consts::PI / 8.0 {
                    offset = if offset >= 0.0 { std::f64::consts::PI / 8.0 } else { -std::f64::consts::PI / 8.0 };
                }
                let theta = -std::f64::consts::PI / 2.0 + offset;
                let speed = (*radius as f64) * (1.2 + self.floater_rand() * 0.4);
                self.floaters.push(Floater {
                    text,
                    pos: *center + egui::vec2(0.0, -radius * 0.8),
                    vel: egui::vec2((theta.cos() * speed) as f32, (theta.sin() * speed) as f32),
                    age: 0.0,
                    duration: 0.5,
                    rgb,
                    crit,
                });
            }
        }
    }
}

fn draw_damage_meters(ui: &mut egui::Ui, stats: &microautochess::pve_game::DamageStats, tab: &mut usize, viewer: Team) {
    ui.horizontal(|ui| {
        for (i, label) in ["Done", "Taken", "Mitigated"].iter().enumerate() {
            if ui.selectable_label(*tab == i, *label).clicked() {
                *tab = i;
            }
        }
    });
    let data = stats.for_tab(*tab);
    if data.is_empty() {
        ui.label(egui::RichText::new("No data").color(egui::Color32::from_gray(160)));
        return;
    }
    let phys_col = egui::Color32::from_rgb(220, 80, 80);
    let mag_col = egui::Color32::from_rgb(80, 140, 220);
    let true_col = egui::Color32::from_rgb(220, 220, 220);
    // C# DrawDamageCharts: TEAM_1 and TEAM_2 as side-by-side columns.
    ui.columns(2, |cols| {
    for (idx, (team, title)) in [(Team::TEAM_1, "Team 1"), (Team::TEAM_2, "Team 2")].iter().enumerate() {
        let ui = &mut cols[idx];
        let team = *team;
        let title = *title;
        ui.label(egui::RichText::new(title).color(team_color(team, viewer)).strong());
        let mut entries: Vec<(String, f64, f64, f64)> = data
            .iter()
            .filter_map(|(id, b)| {
                stats
                    .info
                    .get(id)
                    .filter(|(_, t)| *t == team)
                    .map(|(sym, _)| (sym.clone(), b.physical, b.magical, b.true_dmg))
            })
            .collect();
        entries.sort_by(|a, b| {
            (b.1 + b.2 + b.3)
                .partial_cmp(&(a.1 + a.2 + a.3))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        entries.truncate(8);
        if entries.is_empty() {
            ui.label(egui::RichText::new("No data").color(egui::Color32::from_gray(160)));
            continue;
        }
        let max_total = entries.iter().map(|e| e.1 + e.2 + e.3).fold(1.0f64, f64::max);
        for (sym, p, m, t) in entries {
            let total = p + m + t;
            ui.horizontal(|ui| {
                ui.label(sym);
                let bar_w = (ui.available_width() - 44.0).max(10.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, 14.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(rect, 2.0, egui::Color32::from_rgb(30, 30, 30));
                if total > 0.0 {
                    let fill_w = rect.width() * (total / max_total) as f32;
                    let pw = fill_w * (p / total) as f32;
                    let mw = fill_w * (m / total) as f32;
                    let tw = fill_w - pw - mw;
                    let mut x = rect.min.x;
                    if pw > 0.0 {
                        painter.rect_filled(
                            egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(pw, rect.height())),
                            2.0,
                            phys_col,
                        );
                        x += pw;
                    }
                    if mw > 0.0 {
                        painter.rect_filled(
                            egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(mw, rect.height())),
                            2.0,
                            mag_col,
                        );
                        x += mw;
                    }
                    if tw > 0.0 {
                        painter.rect_filled(
                            egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(tw, rect.height())),
                            2.0,
                            true_col,
                        );
                    }
                }
                ui.label(format!("{}", total as i32));
            });
        }
        ui.add_space(6.0);
    }
    });
    // Legend (C# panel bottom): Physical / Magical / True swatches.
    ui.horizontal(|ui| {
        for (label, color) in [("Physical", phys_col), ("Magical", mag_col), ("True", true_col)] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 10.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, color);
            ui.label(label);
            ui.add_space(4.0);
        }
    });
}

impl PvPUi {
    fn handle_pointer(&mut self, layout: &Layout, ctx: &egui::Context, displayed_board: &BoardRef, viewer_team: Team, enemy_bench: &Option<PlayerRef>, bottom_bench: &Option<PlayerRef>, show_bottom_bench: bool, controlling: bool) {
        let (pressed, down, released, pos, secondary_pressed) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
                i.pointer.secondary_pressed(),
            )
        });

        if secondary_pressed {
            if let Some(p) = pos {
                // Bench cells always render; units (and thus pinning) only
                // where show_bottom_bench / an enemy bench source exists.
                let mut found = None;
                if show_bottom_bench {
                    if let Some(idx) = bench_at(layout, p) {
                        found = bottom_bench
                            .as_ref()
                            .and_then(|pl| bench_unit_of(pl, idx))
                            .or_else(|| board_bench_unit(displayed_board, viewer_team, idx));
                    }
                }
                if found.is_none() {
                    if let Some(idx) = enemy_bench_at(layout, p) {
                        found = enemy_bench.as_ref().and_then(|pl| bench_unit_of(pl, idx));
                    }
                }
                if found.is_none() {
                    if let Some(cell) = cell_at(layout, p) {
                        found = displayed_board.borrow().cell_unit(cell);
                    }
                }
                if let Some(u) = found {
                    self.pinned = Some(u);
                }
            }
            return;
        }

        // Right-click inspection above works for any displayed seat; editing
        // (select/drag/place/equip) only while viewing the active seat.
        if self.phase() != PvPGamePhase::PREPARATION || !controlling {
            return;
        }

        if pressed {
            if let Some(p) = pos {
                let mut started: Option<DragState> = None;
                if let Some(idx) = bench_at(layout, p) {
                    if let Some(u) = self
                        .manager()
                        .borrow().get_player(self.active_seat)
                        .borrow()
                        .bench
                        .get(&idx)
                        .cloned()
                        .flatten()
                    {
                        self.selected = Some(Selection::Bench(idx));
                        started = Some(DragState { origin: p, current: p, active: false, unit: u });
                    }
                } else if let Some(cell) = cell_at(layout, p) {
                    let own = displayed_board
                        .borrow()
                        .cell_unit(cell)
                        .map(|u| u.borrow().team == self.active_team())
                        .unwrap_or(false);
                    if own {
                        if let Some(u) = displayed_board.borrow().cell_unit(cell) {
                            self.selected = Some(Selection::Board(cell));
                            started = Some(DragState { origin: p, current: p, active: false, unit: u });
                        }
                    }
                }
                self.drag = started;
            }
        }

        if down {
            if let (Some(d), Some(p)) = (&mut self.drag, pos) {
                d.current = p;
                if p.distance(d.origin) > 6.0 {
                    d.active = true;
                }
            }
        }

        if released {
            if self.swallow_release {
                self.swallow_release = false;
                self.drag = None;
                return;
            }
            if let Some(d) = self.drag.take() {
                if d.active {
                    let drop_pt = pos.unwrap_or(d.current);
                    if self.shop_rect.map(|r| r.contains(drop_pt)).unwrap_or(false) {
                        if let Some(from) = self.selection_pos() {
                            let dto = PlayerActionDto::sell(self.active_seat, (from[0], from[1]));
                            self.selected = None;
                            self.submit_dto(dto);
                        }
                    } else if let Some(idx) = bench_at(layout, drop_pt) {
                        if self.selected.is_some() {
                            let from = self.selection_pos().unwrap();
                            let dto = PlayerActionDto::move_unit(
                                self.active_seat,
                                (from[0], from[1]),
                                (-(self.active_team() as i32), idx),
                            );
                            self.selected = None;
                            self.submit_dto(dto);
                        }
                    } else if let Some(cell) = cell_at(layout, drop_pt) {
                        if self.selected.is_some() {
                            let from = self.selection_pos().unwrap();
                            let dto = PlayerActionDto::move_unit(self.active_seat, (from[0], from[1]), cell);
                            self.selected = None;
                            self.submit_dto(dto);
                        }
                    }
                } else {
                    self.route_click(layout, d.origin);
                }
            } else if let Some(p) = pos {
                self.route_click(layout, p);
            }
        }
    }

    fn route_click(&mut self, layout: &Layout, pt: egui::Pos2) {
        if let Some(idx) = bench_at(layout, pt) {
            self.click_bench_ui(idx);
            return;
        }
        if let Some(pos) = cell_at(layout, pt) {
            self.click_board_ui(pos);
        }
    }
}

impl eframe::App for PvPUi {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.predicted_dt);
        for f in &mut self.floaters {
            f.age += dt as f64;
        }
        self.floaters.retain(|f| f.age < f.duration);
        for f in &mut self.aoe_fx {
            f.age += dt as f64;
        }
        self.aoe_fx.retain(|f| f.age < f.duration);

        // Pin-clear consumption (C#): left click while pinned closes + consumes.
        let (left_pressed_now, secondary_now) = ctx.input(|i| {
            (i.pointer.primary_pressed(), i.pointer.secondary_pressed())
        });
        let locked_this_frame = self.pinned.is_some();
        if locked_this_frame && left_pressed_now && !secondary_now {
            self.pinned = None;
            self.swallow_release = true;
        }

        if self.screen == Screen::Setup {
            self.render_setup(ctx);
            return;
        }

        // No alive humans: auto-run rounds in the background of prep phase.
        if self.phase() == PvPGamePhase::PREPARATION
            && self.human_seats.iter().all(|s| !self.manager().borrow().is_player_alive(*s))
        {
            if let Some(m) = self.match_.as_mut() {
                let _ = m.run_round();
            }
        }
        self.combat_step(dt as f64);
        if self.phase() == PvPGamePhase::COMBAT && !self.paused {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        self.render_game(ctx, locked_this_frame);
    }
}

impl PvPUi {
    fn render_setup(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.heading("MicroAutoChess — PvP (local hotseat)");
                ui.label("Configure seats, then start. Humans take prep turns in this one window; AI seats auto-play.");
                ui.label("Defaults mirror the C# app: 4 players (1 Human + 3 TwoTrick AI), seed 123.");
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.label("Players:");
                    if ui.button("−").clicked() && self.setup_count > 2 {
                        self.setup_count -= 1;
                        self.sync_setup_kinds();
                    }
                    ui.label(self.setup_count.to_string());
                    if ui.button("+").clicked() && self.setup_count < 8 {
                        self.setup_count += 1;
                        self.sync_setup_kinds();
                    }
                });
                ui.add_space(8.0);
                for i in 0..self.setup_kinds.len() {
                    let kind = self.setup_kinds[i];
                    ui.horizontal(|ui| {
                        ui.label(format!("Player {}:", i + 1));
                        if ui.button(kind.label()).clicked() {
                            self.setup_kinds[i] = kind.cycle();
                        }
                    });
                }
                ui.add_space(12.0);
                let has_human = self.setup_kinds.contains(&SeatKindSel::Human);
                if !has_human {
                    ui.label(egui::RichText::new("At least one seat must be Human.").color(egui::Color32::RED));
                }
                if ui.add_enabled(has_human, egui::Button::new("▶ Start Game")).clicked() {
                    self.start_game();
                }
            });
        });
    }

    fn render_game(&mut self, ctx: &egui::Context, locked_this_frame: bool) {
        let phase = self.phase();
        let active_alive = self.manager().borrow().is_player_alive(self.active_seat);
        let displayed_seat = if phase == PvPGamePhase::COMBAT { self.view_host } else { self.view_seat };
        let active_team_v = self.active_team();
        // Perspective (mirror + blue/red):
        // - Prep controlling (home board): your side, bottom/blue.
        // - Prep spectating a non-human viewed player: you stay at the
        //   bottom/blue, the viewed player is the opponent — red on top
        //   (perspective = opposite of the viewed player's team).
        // - Combat own fight: your side, bottom/blue. Combat spectating
        //   someone else: viewed player red on top, opponent blue below.
        let mut combat_viewed_seat = self.view_host;
        let mut active_in_viewed_pairing = false;
        let viewer_team = if phase == PvPGamePhase::COMBAT {
            let mgr_rc = self.manager();
            let mgr = mgr_rc.borrow();
            let pairings: Vec<(i32, i32)> = mgr
                .current_pairings()
                .iter()
                .map(|p| (p.player1_id, p.player2_id))
                .collect();
            let viewed = perspective_seat(self.view_seat, self.view_host, &pairings);
            combat_viewed_seat = viewed;
            active_in_viewed_pairing = pairings
                .iter()
                .find(|(h, _)| *h == self.view_host)
                .map(|(h, o)| *h == self.active_seat || *o == self.active_seat)
                .unwrap_or(false);
            let host_prep_team = mgr.get_player(self.view_host).borrow().team;
            let viewed_combat_team = combat_team_of(viewed, self.view_host, host_prep_team);
            combat_perspective_team(viewed == self.active_seat, viewed_combat_team, active_team_v)
        } else if displayed_seat == self.active_seat {
            active_team_v
        } else {
            self.manager().borrow().get_player(displayed_seat).borrow().team.opposite()
        };
        let mirror = viewer_team == Team::TEAM_1;
        let controlling = phase == PvPGamePhase::PREPARATION && displayed_seat == self.active_seat;
        let displayed_board: BoardRef = self.manager().borrow().get_board(displayed_seat);
        let board_size = displayed_board.borrow().size;
        let bench_size = displayed_board.borrow().bench_size;
        let obs = self.manager().borrow().get_observation_for_player(self.active_seat);
        // Player-list rows (C# BuildPlayerList): every player, health-sorted.
        let player_rows: Vec<PlayerRow> = {
            let mgr_rc = self.manager();
            let mgr = mgr_rc.borrow();
            let max_health = mgr.params.initial_player_health;
            let in_combat = phase == PvPGamePhase::COMBAT;
            let any_outcome = in_combat
                && mgr.all_player_ids().iter().any(|id| mgr.get_combat_outcome_for_player(*id).is_some());
            let mut rows: Vec<PlayerRow> = mgr
                .all_player_ids()
                .iter()
                .map(|id| {
                    let p = mgr.get_player(*id);
                    let b = p.borrow();
                    PlayerRow {
                        id: *id,
                        health: b.health,
                        max_health,
                        level: b.level,
                        alive: mgr.is_player_alive(*id),
                        outcome: if in_combat { mgr.get_combat_outcome_for_player(*id) } else { None },
                        any_outcome,
                    }
                })
                .collect();
            sort_player_rows(&mut rows);
            rows
        };

        // Opponent bench is visible only while spectating: inspecting another
        // player in prep, or watching any combat. On your own prep (home)
        // board it is hidden entirely.
        let show_enemy_bench = phase == PvPGamePhase::COMBAT
            || (phase == PvPGamePhase::PREPARATION && !controlling);
        // My bench (bottom row) shows only on my home prep board, or in a
        // combat I am fighting in ("on their board"); while spectating other
        // players' prep boards or combats it is hidden.
        let show_bottom_bench = if phase == PvPGamePhase::COMBAT {
            active_in_viewed_pairing
        } else {
            controlling
        };
        // Top-bench source (the spectated opponent): in combat the viewed
        // fighter's combat-board entry (perspective is their opponent, so
        // opposite-of-perspective is the viewed clone); in prep the viewed
        // player themselves (their board's opponent entry is an empty dummy).
        let enemy_bench_player: Option<PlayerRef> = if !show_enemy_bench {
            None
        } else if phase == PvPGamePhase::COMBAT {
            displayed_board.borrow().players.get(&viewer_team.opposite()).cloned()
        } else {
            let mgr_rc = self.manager();
            let p = mgr_rc.borrow().get_player(displayed_seat);
            Some(p)
        };
        // Bottom-bench source (your side): combat clone entry for the
        // perspective team; in prep the controlled human's bench. The row
        // itself is only drawn when show_bottom_bench (home board, or a
        // combat you are in) — while spectating others it stays hidden.
        let bottom_bench_player: Option<PlayerRef> = if phase == PvPGamePhase::COMBAT {
            displayed_board.borrow().players.get(&viewer_team).cloned()
        } else {
            let mgr_rc = self.manager();
            let p = mgr_rc.borrow().get_player(self.active_seat);
            Some(p)
        };

        // No top bar: C# draws no heading/round/phase strip. Seat
        // selection lives in the right-side player list (below), combat
        // start/pause and speed controls at its bottom, shop at bottom.

        egui::TopBottomPanel::bottom("shop_bar").show(ctx, |ui| {
            self.shop_rect = Some(ui.available_rect_before_wrap());
            // Fixed-height shop row: when the shop itself is hidden
            // (spectating/combat) this invisible area keeps the bottom panel
            // height — and therefore the board size — identical across views.
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), SHOP_ROW_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                if phase == PvPGamePhase::PREPARATION && active_alive && controlling {
                    let params = self.manager().borrow().params.clone();
                    let btn_size = egui::vec2(self.cell_radius * 2.5, self.cell_radius * 2.0);
                    let spacing = ui.spacing().item_spacing.x;
                    let total_w = btn_size.x * obs.shop.len() as f32 + spacing * obs.shop.len() as f32;
                    // C# DrawShopPanel stack immediately left of the spawn row:
                    // Gold text above, Buy XP, Reroll, Lv/XP text below.
                    let stack_w = 124.0;
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Gold: {}", obs.gold))
                                .color(egui::Color32::from_rgb(255, 215, 0))
                                .size(15.0),
                        );
                        if ui
                            .add_enabled(
                                !locked_this_frame && obs.gold >= params.buy_xp_cost && obs.xp_to_next_level > 0,
                                egui::Button::new(format!("Buy XP ({}g)", params.buy_xp_cost))
                                    .min_size(egui::vec2(stack_w, 28.0)),
                            )
                            .clicked()
                        {
                            self.submit_dto(PlayerActionDto::buy_experience(self.active_seat));
                        }
                        if ui
                            .add_enabled(
                                !locked_this_frame && obs.gold >= params.reroll_cost,
                                egui::Button::new(format!("Reroll ({}g)", params.reroll_cost))
                                    .min_size(egui::vec2(stack_w, 28.0)),
                            )
                            .clicked()
                        {
                            self.submit_dto(PlayerActionDto::reroll(self.active_seat));
                        }
                        let lv_text = if obs.xp_to_next_level > 0 {
                            format!("Lv {} ({}/{} XP)", obs.level, obs.experience, obs.xp_to_next_level)
                        } else {
                            format!("Lv {} (MAX)", obs.level)
                        };
                        ui.label(
                            egui::RichText::new(lv_text)
                                .color(egui::Color32::from_rgb(180, 220, 255))
                                .size(13.0),
                        );
                    });
                    // Centre the shop group in the remaining bottom-bar width.
                    let avail_w = ui.available_width();
                    let group_w = total_w + 170.0;
                    if avail_w > group_w {
                        ui.add_space((avail_w - group_w) / 2.0);
                    }
                    let bench_count = obs.bench.iter().filter(|b| b.is_some()).count();
                    for slot in &obs.shop {
                        let enabled = !locked_this_frame
                            && !slot.is_empty
                            && obs.gold >= slot.cost
                            && bench_count < bench_size as usize;
                        let label = shop_slot_label(slot, &params);
                        if ui
                            .add_enabled(enabled, egui::Button::new(label).min_size(btn_size))
                            .clicked()
                        {
                            self.submit_dto(PlayerActionDto::buy(self.active_seat, slot.index));
                        }
                    }
                    // Lock/Sell are Rust extras (C# PvP has no buttons for them;
                    // selling there is drag-to-shop only) kept beside the shop.
                    if ui
                        .add_enabled(
                            !locked_this_frame,
                            egui::Button::new(if obs.shop_locked { "Unlock Shop" } else { "Lock Shop" }),
                        )
                        .clicked()
                    {
                        self.submit_dto(PlayerActionDto::lock_shop(self.active_seat));
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some() && !locked_this_frame,
                            egui::Button::new("Sell"),
                        )
                        .clicked()
                    {
                        if let Some(from) = self.selection_pos() {
                            let dto = PlayerActionDto::sell(self.active_seat, (from[0], from[1]));
                            self.selected = None;
                            self.submit_dto(dto);
                        }
                    }
                    // Item inventory lives in the left panel (C# Items tab).
                } else if phase == PvPGamePhase::PREPARATION && !controlling {
                    ui.label(format!(
                        "Viewing Player {} — read-only. Hover a unit for stats, right-click to pin details. Click your entry in the player list on the right to control again.",
                        displayed_seat
                    ));
                } else if phase == PvPGamePhase::COMBAT {
                    ui.label("Combat in progress…");
                }
                // Speed/Start/Pause controls are at the bottom of the
                // right-side player list, as in C# (bottom-right column).
            });
            ui.label(self.last_message.clone());
        });

        // Right-side player list (C# DrawPlayerListPanel on the far right
        // edge), created BEFORE the inspector panel so it is the outermost
        // right column; the damage/pinned panel sits immediately left of it.
        // Clicking a row takes control (human, prep) or inspects that
        // player's board/combat (C# player-list hit-testing).
        egui::SidePanel::right("players")
            .default_width(185.0)
            .width_range(150.0..=300.0)
            .resizable(true)
            .show(ctx, |ui| {
                let inspected_id = if phase == PvPGamePhase::COMBAT {
                    Some(combat_viewed_seat)
                } else if self.view_seat != self.active_seat {
                    Some(self.view_seat)
                } else {
                    None
                };
                for row in &player_rows {
                    let is_me = row.id == self.active_seat;
                    let is_inspected = inspected_id == Some(row.id);
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::click());
                    let painter = ui.painter();
                    let mut bg = if is_inspected {
                        egui::Color32::from_rgb(70, 100, 140)
                    } else if is_me {
                        egui::Color32::from_rgb(50, 70, 90)
                    } else if resp.hovered() {
                        egui::Color32::from_rgb(55, 55, 65)
                    } else {
                        egui::Color32::from_rgb(40, 40, 50)
                    };
                    if !row.alive {
                        bg = dimmed(bg);
                    }
                    painter.rect_filled(rect, 6.0, bg);
                    let border_col = if is_me {
                        egui::Color32::from_rgb(100, 180, 255)
                    } else if is_inspected {
                        egui::Color32::from_rgb(200, 200, 100)
                    } else {
                        egui::Color32::from_rgb(80, 80, 80)
                    };
                    let border_w = if is_me || is_inspected { 2.0f32 } else { 1.0f32 };
                    painter.rect(
                        rect,
                        6.0,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::new(border_w, border_col),
                        egui::StrokeKind::Middle,
                    );
                    // Icon: circle with player number (blue = controlled seat).
                    let icon_r = ((rect.height() - 8.0) / 2.0).max(8.0);
                    let icon_c = egui::pos2(rect.min.x + 6.0 + icon_r, rect.center().y);
                    let icon_col = if !row.alive {
                        egui::Color32::from_rgb(100, 50, 50)
                    } else if is_me {
                        egui::Color32::from_rgb(100, 180, 255)
                    } else {
                        egui::Color32::from_rgb(180, 180, 180)
                    };
                    painter.circle_filled(icon_c, icon_r, icon_col);
                    painter.text(
                        icon_c,
                        egui::Align2::CENTER_CENTER,
                        row.id.to_string(),
                        egui::FontId::proportional((icon_r * 1.1).max(10.0)),
                        egui::Color32::from_rgb(30, 30, 30),
                    );
                    // Combat badge at the icon's bottom-right (V / X / ..).
                    if row.outcome.is_some() || (row.alive && row.any_outcome) {
                        let badge_r = (icon_r * 0.45).max(5.0);
                        let badge_c = icon_c + egui::vec2(icon_r * 0.6, icon_r * 0.6);
                        let (badge_col, badge_txt, txt_col) = match row.outcome {
                            Some(1) => (egui::Color32::from_rgb(40, 160, 40), "V", egui::Color32::WHITE),
                            Some(_) => (egui::Color32::from_rgb(180, 50, 50), "X", egui::Color32::WHITE),
                            None => (
                                egui::Color32::from_rgb(100, 100, 110),
                                "..",
                                egui::Color32::from_rgb(220, 220, 220),
                            ),
                        };
                        painter.circle_filled(badge_c, badge_r, badge_col);
                        painter.text(
                            badge_c,
                            egui::Align2::CENTER_CENTER,
                            badge_txt,
                            egui::FontId::proportional((badge_r * 1.4).max(8.0)),
                            txt_col,
                        );
                    }
                    // Health bar + "Health/MaxHealth", Lv below (C# metrics).
                    let bar_left = icon_c.x + icon_r + 6.0;
                    let bar_right = rect.max.x - 6.0;
                    let bar_w = (bar_right - bar_left).max(1.0);
                    let bar_h = (rect.height() * 0.28).max(8.0);
                    let bar_y = rect.center().y - bar_h / 2.0 - 2.0;
                    let frac = if row.max_health > 0 {
                        (row.health as f32 / row.max_health as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let bar_rect = egui::Rect::from_min_max(
                        egui::pos2(bar_left, bar_y),
                        egui::pos2(bar_right, bar_y + bar_h),
                    );
                    painter.rect_filled(bar_rect, 3.0, egui::Color32::from_rgb(30, 30, 30));
                    let hp_col = if !row.alive {
                        egui::Color32::from_rgb(100, 40, 40)
                    } else if frac > 0.5 {
                        egui::Color32::from_rgb(60, 180, 60)
                    } else if frac > 0.25 {
                        egui::Color32::from_rgb(220, 180, 40)
                    } else {
                        egui::Color32::from_rgb(200, 50, 50)
                    };
                    if frac > 0.0 {
                        let fill_rect = egui::Rect::from_min_max(
                            bar_rect.min,
                            egui::pos2(bar_left + bar_w * frac, bar_rect.max.y),
                        );
                        painter.rect_filled(fill_rect, 3.0, hp_col);
                    }
                    painter.text(
                        bar_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{}/{}", row.health, row.max_health),
                        egui::FontId::proportional((bar_h * 0.9).max(9.0)),
                        egui::Color32::WHITE,
                    );
                    painter.text(
                        egui::pos2(bar_left + bar_w / 2.0, bar_y + bar_h + 7.0),
                        egui::Align2::CENTER_CENTER,
                        format!("Lv {}", row.level),
                        egui::FontId::proportional(11.0),
                        if row.alive {
                            egui::Color32::from_rgb(180, 200, 220)
                        } else {
                            egui::Color32::from_gray(120)
                        },
                    );
                    if !row.alive {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "ELIMINATED",
                            egui::FontId::proportional(12.0),
                            egui::Color32::from_rgb(200, 80, 80),
                        );
                    }
                    let is_human = self.human_seats.contains(&row.id);
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!(
                        "Player {} ({}) — HP {}/{} · Lv {}{}",
                        row.id,
                        if is_human { "Human" } else { "AI" },
                        row.health,
                        row.max_health,
                        row.level,
                        if phase == PvPGamePhase::COMBAT {
                            " — click to view this player's combat"
                        } else if is_me {
                            " — you control this player"
                        } else if is_human {
                            " — click to take control"
                        } else {
                            " — click to inspect (read-only)"
                        }
                    ));
                    if resp.clicked() && !locked_this_frame {
                        match phase {
                            PvPGamePhase::COMBAT => {
                                let host = self.manager().borrow().get_combat_host_for_player(row.id);
                                if let Some(host) = host {
                                    let opp = self
                                        .manager()
                                        .borrow()
                                        .current_pairings()
                                        .iter()
                                        .find(|p| p.player1_id == host)
                                        .map(|p| p.player2_id);
                                    self.view_host = host;
                                    // Spectate the clicked player: perspective
                                    // (mirror/colors) follows them.
                                    self.view_seat = row.id;
                                    self.consumed.insert(host, usize::MAX);
                                    self.pinned = None;
                                    self.selected = None;
                                    self.selected_item = None;
                                    self.drag = None;
                                    self.last_message = match opp {
                                        Some(o) => format!("Viewing combat: Player {host} vs Player {o}."),
                                        None => format!("Viewing Player {host}'s combat."),
                                    };
                                }
                            }
                            PvPGamePhase::PREPARATION => {
                                self.view_seat = row.id;
                                if is_human {
                                    self.active_seat = row.id;
                                }
                                self.selected = None;
                                self.selected_item = None;
                                self.drag = None;
                                self.pinned = None;
                                self.last_message = if row.id == self.active_seat {
                                    format!("Controlling Player {}.", row.id)
                                } else {
                                    format!("Viewing Player {} — read-only inspection.", row.id)
                                };
                            }
                            _ => {}
                        }
                    }
                    ui.add_space(4.0);
                }
                // Bottom of the far-right column (C#): Engine FPS text, X2 /
                // X0.5 speed buttons, then the Start/Pause button. bottom_up
                // adds first-at-bottom, so add Pause/Start first.
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    let pw = ui.available_width();
                    let btn_h = 30.0;
                    if phase == PvPGamePhase::PREPARATION {
                        if ui
                            .add_enabled(
                                active_alive && !locked_this_frame,
                                egui::Button::new("Start")
                                    .min_size(egui::vec2(pw, btn_h))
                                    .fill(egui::Color32::from_rgb(70, 70, 70)),
                            )
                            .clicked()
                        {
                            self.start_combat_now();
                        }
                    } else if phase == PvPGamePhase::COMBAT {
                        let (label, fill) = if self.paused {
                            ("Start", egui::Color32::from_rgb(70, 70, 70))
                        } else {
                            ("Pause", egui::Color32::from_rgb(40, 120, 40))
                        };
                        if ui
                            .add_enabled(
                                !locked_this_frame,
                                egui::Button::new(label).min_size(egui::vec2(pw, btn_h)).fill(fill),
                            )
                            .clicked()
                        {
                            self.paused = !self.paused;
                        }
                    } else {
                        ui.add_enabled(false, egui::Button::new("Start").min_size(egui::vec2(pw, btn_h)));
                    }
                    if ui
                        .add_enabled(
                            !locked_this_frame,
                            egui::Button::new("X0.5 SPEED")
                                .min_size(egui::vec2(pw, btn_h))
                                .fill(egui::Color32::from_rgb(70, 70, 100)),
                        )
                        .clicked()
                    {
                        self.fps = (self.fps / 2.0).max(1.0);
                    }
                    if ui
                        .add_enabled(
                            !locked_this_frame,
                            egui::Button::new("X2 SPEED")
                                .min_size(egui::vec2(pw, btn_h))
                                .fill(egui::Color32::from_rgb(70, 70, 100)),
                        )
                        .clicked()
                    {
                        self.fps = (self.fps * 2.0).min(80.0);
                    }
                    let fps_raw = format!("{:.2}", self.fps);
                    let fps_text = fps_raw.trim_end_matches('0').trim_end_matches('.');
                    ui.label(
                        egui::RichText::new(format!("Engine FPS: {fps_text}"))
                            .color(egui::Color32::from_rgb(240, 240, 160)),
                    );
                });
            });

        // Left column (C#): Items tab at the top; while open it replaces the
        // trait panel below it. Traits: displayed seat in prep, TEAM_1
        // snapshot in combat — untitled rows, as in C#.
        egui::SidePanel::left("traits").default_width(165.0).resizable(true).show(ctx, |ui| {
            let params = self.manager().borrow().params.clone();
            let items_label = format!(
                "{} Items ({})",
                if self.items_open { "▼" } else { "▶" },
                obs.item_inventory.len()
            );
            if ui.button(items_label).clicked() && !locked_this_frame {
                self.items_open = !self.items_open;
            }
            ui.add_space(2.0);
            if self.items_open {
                if obs.item_inventory.is_empty() {
                    ui.label(egui::RichText::new("No items").color(egui::Color32::from_gray(130)));
                }
                for (i, name) in obs.item_inventory.iter().enumerate() {
                    if ui
                        .selectable_label(self.selected_item == Some(i), name.clone())
                        .clicked()
                        && !locked_this_frame
                    {
                        self.selected_item = if self.selected_item == Some(i) { None } else { Some(i) };
                    }
                }
            } else if phase == PvPGamePhase::COMBAT {
                let summaries = self
                    .manager()
                    .borrow()
                    .get_combat_engine(self.view_host)
                    .and_then(|e| e.trait_snapshots.get(&Team::TEAM_1).cloned())
                    .unwrap_or_else(|| {
                        let units = displayed_board.borrow().get_units_by_team(Team::TEAM_1);
                        traits::get_trait_summary(&units, Some(&params))
                    });
                draw_trait_section(ui, "", &summaries, &params);
            } else {
                let units: Vec<UnitRef> = self
                    .manager()
                    .borrow().get_player(displayed_seat)
                    .borrow()
                    .units_on_board
                    .values()
                    .flatten()
                    .cloned()
                    .collect();
                let summaries = traits::get_trait_summary(&units, Some(&params));
                draw_trait_section(ui, "", &summaries, &params);
            }
        });

        // Right inspector: pinned detail or damage meters.
        egui::SidePanel::right("inspector")
            .default_width(300.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(unit) = self.pinned.clone() {
                        let params = self.manager().borrow().params.clone();
                        let d = unit_detail_for(&params, &unit);
                        ui.horizontal(|ui| {
                            ui.heading(display_name_for(d.unit_type));
                            ui.label(format!("Lv{} {:?}", d.level, d.rarity));
                        });
                        if !d.trait_names.is_empty() {
                            ui.label(
                                egui::RichText::new(d.trait_names.join(", "))
                                    .color(egui::Color32::from_rgb(180, 200, 220)),
                            );
                        }
                        ui.add_space(4.0);
                        let hp_ref = d.max_health.max(d.current_health + d.shield_total).max(1.0);
                        let hp_frac = (d.current_health / hp_ref).clamp(0.0, 1.0) as f32;
                        ui.add(
                            egui::ProgressBar::new(hp_frac)
                                .text(format!("HP: {}/{}", d.current_health as i32, d.max_health as i32))
                                .fill(egui::Color32::from_rgb(50, 200, 100)),
                        );
                        if d.shield_total > 0.0 {
                            let sh_frac = (d.shield_total / hp_ref).clamp(0.0, 1.0) as f32;
                            ui.add(
                                egui::ProgressBar::new(sh_frac)
                                    .text(format!("Shield: +{:.0}", d.shield_total))
                                    .fill(egui::Color32::from_rgb(220, 220, 255)),
                            );
                        }
                        let mana_frac = if d.max_mana > 0.0 {
                            (d.current_mana / d.max_mana).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(mana_frac)
                                .text(format!("Mana: {}/{}", d.current_mana as i32, d.max_mana as i32))
                                .fill(egui::Color32::from_rgb(80, 140, 220)),
                        );
                        ui.add_space(4.0);
                        egui::Grid::new("pvp_unit_stats").num_columns(4).show(ui, |ui| {
                            ui.label(format!("ATK: {}", d.attack as i32));
                            ui.label(format!("SP: {}", d.spell_power_base as i32));
                            ui.label(format!("DEF: {}", d.defense as i32));
                            ui.label(format!("CR: {:.0}%", d.crit_rate * 100.0));
                            ui.end_row();
                            ui.label(format!("AS: {:.2}", d.attack_speed));
                            ui.label(format!("RNG: {}", d.range_base as i32));
                            ui.label(format!("RES: {}", d.resistance as i32));
                            ui.label(format!("CD: {:.1}x", d.crit_dmg));
                            ui.end_row();
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(&d.spell_name).color(egui::Color32::from_rgb(200, 200, 255)),
                        );
                        ui.label(&d.spell_description);
                        if !d.items.is_empty() {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("Items:").color(egui::Color32::from_rgb(255, 215, 0)));
                            for it in &d.items {
                                ui.label(format!("  [{}] {} — {}", it.symbol, it.name, it.description));
                            }
                        }
                        ui.add_space(6.0);
                        if ui.button("Close (or left-click board)").clicked() {
                            self.pinned = None;
                        }
                    } else {
                        let stats = self
                            .manager()
                            .borrow()
                            .get_combat_engine(self.view_host)
                            .map(|e| microautochess::pve_game::DamageStats::from_events(&e.combat_log.borrow()))
                            .unwrap_or_default();
                        draw_damage_meters(ui, &stats, &mut self.meter_tab, viewer_team);
                    }
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let avail = ui.available_rect_before_wrap();
            let layout = compute_layout(avail, board_size, bench_size, mirror);
            self.cell_radius = layout.cell_radius;
            self.handle_pointer(&layout, ctx, &displayed_board, viewer_team, &enemy_bench_player, &bottom_bench_player, show_bottom_bench, controlling);
            if phase == PvPGamePhase::COMBAT {
                self.consume_events(&layout, self.view_host);
            }

            let painter = ui.painter();
            let (anim_moves, attack_anims, spell_projectiles) = if phase == PvPGamePhase::COMBAT {
                match self.manager().borrow().get_combat_engine(self.view_host) {
                    Some(engine) => {
                        let progress = self.accum.fract();
                        self.collect_animations(&layout, engine, progress)
                    }
                    None => (HashMap::new(), Vec::new(), Vec::new()),
                }
            } else {
                (HashMap::new(), Vec::new(), Vec::new())
            };
            let drag_zone: HashSet<Pos> = if self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                displayed_board.borrow().get_initial_positions(self.active_team()).into_iter().collect()
            } else {
                Default::default()
            };

            for (pos, center, radius) in &layout.centers {
                let board = displayed_board.borrow();
                let unit = board.cell_unit(*pos);
                drop(board);
                // No planned-destination highlight: cells stay uniform while
                // units move (C# never lights planned cells either).
                let fill = egui::Color32::from_rgb(38, 40, 48);
                let pts: Vec<egui::Pos2> = (0..6)
                    .map(|i| {
                        let ang = (60.0 * i as f32 - 30.0).to_radians();
                        *center + egui::vec2(ang.cos(), ang.sin()) * (*radius * 0.92)
                    })
                    .collect();
                let selected = matches!(self.selected, Some(Selection::Board(p)) if p == *pos);
                let stroke = if selected {
                    egui::Stroke::new(3.0f32, egui::Color32::YELLOW)
                } else {
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(90))
                };
                painter.add(egui::Shape::convex_polygon(pts.clone(), fill, stroke));
                if drag_zone.contains(pos) {
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                        egui::Stroke::NONE,
                    ));
                }
                if let Some(u) = &unit {
                    let is_moving = anim_moves.contains_key(&(Rc::as_ptr(u) as usize));
                    if !is_moving {
                        draw_unit_circle(&painter, *center, *radius, u, viewer_team);
                        if phase == PvPGamePhase::COMBAT {
                            draw_unit_bars(&painter, *center, *radius, u);
                        }
                    }
                }
            }
            for (_, (u, interp)) in &anim_moves {
                draw_unit_circle(&painter, *interp, layout.cell_radius, u, viewer_team);
                if phase == PvPGamePhase::COMBAT {
                    draw_unit_bars(&painter, *interp, layout.cell_radius, u);
                }
            }
            for (from, cur, t, team) in &attack_anims {
                let width = (layout.cell_radius * 0.12 * (1.0 - *t as f32) + 1.0).max(1.0);
                painter.line_segment([*from, *cur], egui::Stroke::new(width, team_color(*team, viewer_team)));
                painter.circle_filled(
                    *cur,
                    (layout.cell_radius * 0.08).max(2.0),
                    egui::Color32::WHITE,
                );
            }
            for (from, to, t, spell_name) in &spell_projectiles {
                let cur = from.lerp(*to, *t as f32);
                let (r, g, b) = if spell_name == "single_target_magic_damage_splash" {
                    (200, 40, 40)
                } else {
                    (100, 180, 255)
                };
                let proj_r = (layout.cell_radius * 0.18).max(6.0);
                let glow_a = ((180.0 * (1.0 - *t)) as i32).max(40) as u8;
                painter.circle_filled(
                    cur,
                    proj_r * 2.0,
                    egui::Color32::from_rgba_unmultiplied(r, g, b, glow_a),
                );
                painter.circle_filled(cur, proj_r, egui::Color32::from_rgb(r, g, b));
                painter.circle_filled(cur, (proj_r / 3.0).max(1.0), egui::Color32::WHITE);
            }
            for fx in &self.aoe_fx {
                let frac = (fx.age / fx.duration).clamp(0.0, 1.0) as f32;
                let r = layout.cell_radius * fx.radius_hex * (0.4 + 0.8 * frac);
                let a = ((1.0 - frac) * 220.0) as u8;
                painter.circle_stroke(
                    fx.center,
                    r,
                    egui::Stroke::new(
                        3.0f32,
                        egui::Color32::from_rgba_unmultiplied(fx.rgb.0, fx.rgb.1, fx.rgb.2, a),
                    ),
                );
            }
            // Bench rows (C# DrawBenchCells): opponent bench on top, viewer
            // bench at the bottom. Viewer bench reads from the displayed
            // board's entry; opponent bench from enemy_bench_player (combat
            // clone entry in combat, preview opponent in prep).
            for (idx, rect) in &layout.enemy_bench_rects {
                let unit = enemy_bench_player.as_ref().and_then(|pl| bench_unit_of(pl, *idx));
                painter.rect_filled(*rect, 6.0, egui::Color32::from_rgb(30, 32, 38));
                painter.rect(
                    *rect,
                    6.0,
                    egui::Color32::TRANSPARENT,
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(90)),
                    egui::StrokeKind::Middle,
                );
                if let Some(u) = &unit {
                    // Opponent bench units are always red (top side), even
                    // when preview pairings share the viewed player's team
                    // numbering in prep.
                    let uteam = u.borrow().team;
                    draw_unit_circle(&painter, rect.center(), layout.cell_radius, u, enemy_bench_viewer(uteam));
                }
            }
            // Viewer bench row (interactive only in prep for the active seat).
            // In prep spectating this is the controlled human's bench (blue
            // via active team); in combat the perspective side's clone bench.
            let bottom_viewer = if phase == PvPGamePhase::COMBAT { viewer_team } else { active_team_v };
            for (idx, rect) in &layout.bench_rects {
                // Cells always render; units only when this bench is shown
                // (home board, or a combat we are fighting in).
                let unit = if show_bottom_bench {
                    bottom_bench_player
                        .as_ref()
                        .and_then(|pl| bench_unit_of(pl, *idx))
                        .or_else(|| board_bench_unit(&displayed_board, viewer_team, *idx))
                } else {
                    None
                };
                let selected = matches!(self.selected, Some(Selection::Bench(i)) if i == *idx);
                let fill = egui::Color32::from_rgb(30, 32, 38);
                let stroke = if selected {
                    egui::Stroke::new(3.0f32, egui::Color32::YELLOW)
                } else {
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(90))
                };
                painter.rect_filled(*rect, 6.0, fill);
                painter.rect(*rect, 6.0, egui::Color32::TRANSPARENT, stroke, egui::StrokeKind::Middle);
                if let Some(u) = &unit {
                    draw_unit_circle(&painter, rect.center(), layout.cell_radius, u, bottom_viewer);
                }
            }
            // Floating damage/heal numbers.
            for f in &self.floaters {
                let frac = (1.0 - f.age / f.duration).clamp(0.0, 1.0) as f32;
                let alpha = (255.0 * frac) as u8;
                let p = f.pos + f.vel * (f.age as f32);
                let size = if f.crit {
                    self.cell_radius * 0.75
                } else {
                    self.cell_radius * 0.6
                };
                painter.text(
                    p,
                    egui::Align2::CENTER_CENTER,
                    &f.text,
                    egui::FontId::proportional(size.max(11.0)),
                    egui::Color32::from_rgba_unmultiplied(f.rgb.0, f.rgb.1, f.rgb.2, alpha),
                );
            }
            // Hover tooltip (condensed detail at pointer).
            if self.pinned.is_none() && !self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                    let mut hover_unit = None;
                    if show_bottom_bench {
                        if let Some(idx) = bench_at(&layout, pointer) {
                            hover_unit = bottom_bench_player
                                .as_ref()
                                .and_then(|pl| bench_unit_of(pl, idx))
                                .or_else(|| board_bench_unit(&displayed_board, viewer_team, idx));
                        }
                    }
                    if hover_unit.is_none() {
                        if let Some(idx) = enemy_bench_at(&layout, pointer) {
                            hover_unit = enemy_bench_player.as_ref().and_then(|pl| bench_unit_of(pl, idx));
                        }
                    }
                    if hover_unit.is_none() {
                        if let Some(cell) = cell_at(&layout, pointer) {
                            hover_unit = displayed_board.borrow().cell_unit(cell);
                        }
                    }
                    if let Some(u) = hover_unit {
                        let params = self.manager().borrow().params.clone();
                        let d = unit_detail_for(&params, &u);
                        let mut lines: Vec<String> = vec![display_name_for(d.unit_type).to_string()];
                        if !d.trait_names.is_empty() {
                            lines.push(d.trait_names.join(", "));
                        }
                        lines.push(format!(
                            "HP: {}/{}  Mana: {}/{}",
                            d.current_health as i32, d.max_health as i32, d.current_mana as i32, d.max_mana as i32
                        ));
                        lines.push(format!(
                            "ATK {}  AS {:.2}  SP {}  RNG {}",
                            d.attack as i32, d.attack_speed, d.spell_power_base as i32, d.range_base as i32
                        ));
                        lines.push(format!(
                            "DEF {}  RES {}  CR {:.0}%  CD {:.1}x",
                            d.defense as i32, d.resistance as i32, d.crit_rate * 100.0, d.crit_dmg
                        ));
                        lines.push(d.spell_name.clone());
                        let mut cur = String::new();
                        for w in d.spell_description.split(' ') {
                            if cur.len() + w.len() + 1 > 44 && !cur.is_empty() {
                                lines.push(cur);
                                cur = w.to_string();
                            } else {
                                if !cur.is_empty() {
                                    cur.push(' ');
                                }
                                cur.push_str(w);
                            }
                        }
                        if !cur.is_empty() {
                            lines.push(cur);
                        }
                        let screen = ctx.input(|i| i.screen_rect);
                        let box_w = 290.0f32;
                        let line_h = 15.0f32;
                        let box_h = lines.len() as f32 * line_h + 16.0;
                        let bx = (pointer.x + 16.0).min(screen.max.x - box_w - 4.0).max(screen.min.x + 4.0);
                        let by = (pointer.y + 16.0).min(screen.max.y - box_h - 4.0).max(screen.min.y + 4.0);
                        let fg = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::new("pvp_hover_tip"),
                        ));
                        let brect = egui::Rect::from_min_size(egui::pos2(bx, by), egui::vec2(box_w, box_h));
                        fg.rect_filled(brect, 6.0, egui::Color32::from_rgba_unmultiplied(30, 30, 30, 235));
                        fg.rect(
                            brect,
                            6.0,
                            egui::Color32::TRANSPARENT,
                            egui::Stroke::new(1.0f32, egui::Color32::from_gray(120)),
                            egui::StrokeKind::Middle,
                        );
                        for (i, line) in lines.iter().enumerate() {
                            let (color, size) = if i == 0 {
                                (egui::Color32::from_rgb(250, 250, 210), 14.0)
                            } else {
                                (egui::Color32::from_rgb(230, 230, 230), 12.0)
                            };
                            fg.text(
                                egui::pos2(bx + 8.0, by + 8.0 + i as f32 * line_h + line_h / 2.0),
                                egui::Align2::LEFT_CENTER,
                                line,
                                egui::FontId::proportional(size),
                                color,
                            );
                        }
                    }
                }
            }
            // Drag ghost + hover highlight.
            if self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                let d = self.drag.as_ref().unwrap();
                let fg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("pvp_drag_ghost"),
                ));
                if let Some(cell) = cell_at(&layout, d.current) {
                    if let Some((_, center, radius)) = layout.centers.iter().find(|(p, _, _)| *p == cell) {
                        let pts: Vec<egui::Pos2> = (0..6)
                            .map(|i| {
                                let ang = (60.0 * i as f32 - 30.0).to_radians();
                                *center + egui::vec2(ang.cos(), ang.sin()) * (*radius * 0.92)
                            })
                            .collect();
                        fg.add(egui::Shape::convex_polygon(
                            pts,
                            egui::Color32::TRANSPARENT,
                            egui::Stroke::new(3.0f32, egui::Color32::YELLOW),
                        ));
                    }
                }
                if let Some((_, rect)) = layout.bench_rects.iter().find(|(_, r)| r.contains(d.current)) {
                    fg.rect(
                        *rect,
                        6.0,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::new(3.0f32, egui::Color32::YELLOW),
                        egui::StrokeKind::Middle,
                    );
                }
                // Same renderer as static units: team fill, level border,
                // symbol, and item dots all match the resting appearance.
                draw_unit_circle(&fg, d.current, self.cell_radius, &d.unit, viewer_team);
            }
            if phase == PvPGamePhase::GAME_OVER {
                let standings = self.manager().borrow().get_final_standings();
                let winner = self.manager().borrow().get_winner_id();
                painter.rect_filled(avail, 8.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 170));
                let mut text = String::from("GAME OVER\n");
                if let Some(w) = winner {
                    text.push_str(&format!("Winner: Player {w}\n"));
                }
                for (i, pid) in standings.iter().enumerate() {
                    text.push_str(&format!("{}. Player {}\n", i + 1, pid));
                }
                painter.text(
                    avail.center() + egui::vec2(0.0, -40.0),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(22.0),
                    egui::Color32::GOLD,
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_stays_below_board_when_mirrored() {
        let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
        for mirror in [false, true] {
            let layout = compute_layout(avail, (7, 8), 9, mirror);
            let max_cy = layout.centers.iter().map(|c| c.1.y).fold(f32::NEG_INFINITY, f32::max);
            let min_cy = layout.centers.iter().map(|c| c.1.y).fold(f32::INFINITY, f32::min);
            // Opponent bench row above the board (C# draws both benches).
            assert_eq!(layout.enemy_bench_rects.len(), 9);
            for (_, rect) in &layout.enemy_bench_rects {
                assert!(rect.max.y < min_cy, "mirror={mirror} enemy bench must be above every board cell");
                assert!(rect.min.y >= avail.min.y - 0.01, "mirror={mirror} enemy bench above panel");
            }
            if mirror {
                assert!(layout.enemy_bench_rects[0].1.center().x > layout.enemy_bench_rects[8].1.center().x);
                assert_eq!(enemy_bench_at(&layout, layout.enemy_bench_rects[0].1.center()), Some(0));
            }
            assert_eq!(layout.bench_rects.len(), 9);
            for (i, (_, rect)) in layout.bench_rects.iter().enumerate() {
                assert!(
                    rect.min.y > max_cy,
                    "mirror={mirror} bench slot {i} must be below every board cell (top {} <= board bottom {max_cy})",
                    rect.min.y
                );
                assert!(rect.max.y <= avail.max.y + 1.0, "mirror={mirror} bench slot {i} overflows panel");
                assert!(rect.min.y >= avail.min.y - 0.01, "mirror={mirror} bench slot {i} above panel");
            }
            if mirror {
                // Columns reverse (C# displayCol), Y unchanged vs unmirrored.
                let plain = compute_layout(avail, (7, 8), 9, false);
                assert!(layout.bench_rects[0].1.center().x > layout.bench_rects[8].1.center().x);
                assert!((layout.bench_rects[0].1.center().y - plain.bench_rects[0].1.center().y).abs() < 0.01);
                assert!((layout.bench_rects[0].1.center().x - plain.bench_rects[8].1.center().x).abs() < 0.01);
                // Hit-testing still resolves the displayed rect to its logical slot.
                assert_eq!(bench_at(&layout, layout.bench_rects[0].1.center()), Some(0));
                assert_eq!(bench_at(&layout, layout.bench_rects[8].1.center()), Some(8));
            } else {
                assert!(layout.bench_rects[0].1.center().x < layout.bench_rects[8].1.center().x);
            }
        }
    }

    #[test]
    fn start_game_views_first_human_seat() {
        let mut ui = PvPUi::new();
        ui.start_game();
        assert_eq!(ui.active_seat, 1);
        assert_eq!(ui.view_seat, ui.active_seat);
        assert!(ui.human_seats.contains(&ui.view_seat));
    }

    #[test]
    fn start_combat_views_watched_players_combat() {
        let mut ui = PvPUi::new();
        ui.start_game();
        // Inspect P3, then press Start: combat must open on P3's fight,
        // not jump to the first pairing.
        ui.view_seat = 3;
        ui.start_combat_now();
        assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
        let expected = ui
            .manager()
            .borrow()
            .get_combat_host_for_player(3)
            .expect("P3 must be in a pairing");
        assert_eq!(ui.view_host, expected);
    }

    fn finish_round(ui: &mut PvPUi) {
        let mut guard = 0;
        while ui.manager().borrow_mut().step_all_combats() {
            guard += 1;
            assert!(guard < 100000, "combat never finished");
        }
        if let Some(m) = ui.match_.as_mut() {
            m.complete_combat_and_end_round().expect("round completes");
        }
    }

    fn force_bench_units(mgr: &Rc<RefCell<microautochess::manager::PvPGameManager>>, pid: i32, count: i32) {
        let p = mgr.borrow().get_player(pid);
        let team = p.borrow().team;
        let params = mgr.borrow().params.clone();
        for idx in 0..count {
            let u = microautochess::unit::Unit::new(
                UnitType::WARRIOR,
                microautochess::types::UnitRarity::COMMON,
                team,
                params.clone(),
            );
            u.borrow_mut().position = Some((-(team as i32), idx));
            p.borrow_mut().bench.insert(idx, Some(u));
        }
    }

    #[test]
    fn combat_benches_carry_both_teams_units() {
        let mut ui = PvPUi::new();
        ui.start_game();
        // Give P1 and its preview opponent bench units before combat setup.
        let preview = ui.manager().borrow().preview_pairings();
        let opp = preview
            .iter()
            .find(|p| p.player1_id == 1 || p.player2_id == 1)
            .map(|p| if p.player1_id == 1 { p.player2_id } else { p.player1_id })
            .expect("P1 has a preview opponent");
        // Force benches after prep-to-end (bots would place them otherwise),
        // then begin combat directly so setup clones them.
        let mut m = ui.match_.take().expect("match started");
        m.run_preparation_to_end(None, 10000).unwrap();
        let mgr = m.manager();
        force_bench_units(&mgr, 1, 2);
        force_bench_units(&mgr, opp, 2);
        m.begin_combat_phase_only().unwrap();
        ui.match_ = Some(m);
        assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
        let host = ui.manager().borrow().get_combat_host_for_player(1).expect("P1 in a pairing");
        let board = ui.manager().borrow().get_board(host);
        for team in [Team::TEAM_1, Team::TEAM_2] {
            let n = (0..9).filter(|i| board_bench_unit(&board, team, *i).is_some()).count();
            assert!(n >= 2, "combat board bench for {team:?} must carry both teams' benched units, got {n}");
        }
    }

    #[test]
    fn preview_pairings_match_actual_combat_pairings() {
        let mut ui = PvPUi::new();
        ui.start_game();
        let key = |ps: &[microautochess::bag::MatchPairing]| -> Vec<(i32, i32, bool)> {
            ps.iter().map(|p| (p.player1_id, p.player2_id, p.is_ghost_match)).collect()
        };
        let preview = key(&ui.manager().borrow().preview_pairings());
        assert!(!preview.is_empty());
        // Previewing again must not advance matchmaker state.
        assert_eq!(preview, key(&ui.manager().borrow().preview_pairings()));
        ui.start_combat_now();
        assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
        assert_eq!(preview, key(ui.manager().borrow().current_pairings()));
    }

    #[test]
    fn idle_human_loses_health_on_combat_losses() {
        let mut ui = PvPUi::new();
        ui.start_game();
        // P1 (human) never buys/places: empty board loses every round and
        // must take damage each time (regression: "human not losing health").
        let mut prev = ui.manager().borrow().get_player(1).borrow().health;
        for _round in 0..3 {
            ui.start_combat_now();
            assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
            finish_round(&mut ui);
            let hp = ui.manager().borrow().get_player(1).borrow().health;
            assert!(hp < prev, "P1 health must drop after losing an empty-board combat: {prev} -> {hp}");
            prev = hp;
        }
    }

    #[test]
    fn pending_range_clamps_stale_markers() {
        // Regression: switching combat views set usize::MAX/2 and the next
        // consume_events sliced log[MAX/2..] -> panic on a 62-event log.
        assert_eq!(pending_range(usize::MAX / 2, 62), 62..62);
        assert_eq!(pending_range(usize::MAX, 62), 62..62);
        assert_eq!(pending_range(999, 62), 62..62);
        assert_eq!(pending_range(10, 62), 10..62);
        assert_eq!(pending_range(62, 62), 62..62);
        assert_eq!(pending_range(0, 0), 0..0);
    }

    #[test]
    fn bench_cell_rows_always_rendered() {
        // Both bench cell rows are always reserved/rendered so the board
        // size is stable across views; units are gated at draw time.
        let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
        for mirror in [false, true] {
            let layout = compute_layout(avail, (7, 8), 9, mirror);
            assert_eq!(layout.bench_rects.len(), 9, "mirror={mirror}: bottom bench cells");
            assert_eq!(layout.enemy_bench_rects.len(), 9, "mirror={mirror}: top bench cells");
        }
    }

    #[test]
    fn player_rows_sort_by_health_desc_then_id() {
        let row = |id, health| PlayerRow {
            id,
            health,
            max_health: 100,
            level: 1,
            alive: health > 0,
            outcome: None,
            any_outcome: false,
        };
        let mut rows = vec![row(3, 50), row(1, 80), row(2, 80), row(4, 0)];
        sort_player_rows(&mut rows);
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn shop_label_shows_display_name_cost_and_traits() {
        let params = GameParams::default();
        let slot = microautochess::dto::ShopSlotSnapshot {
            index: 0,
            is_empty: false,
            unit_type: Some("WARRIOR".to_string()),
            level: 1,
            rarity: None,
            cost: 3,
        };
        assert_eq!(shop_slot_label(&slot, &params), "Warrior\n3g\nBulwark\nQuickblade");
        let empty = microautochess::dto::ShopSlotSnapshot {
            index: 0,
            is_empty: true,
            unit_type: None,
            level: 0,
            rarity: None,
            cost: 0,
        };
        assert_eq!(shop_slot_label(&empty, &params), "—");
    }

    #[test]
    fn perspective_follows_spectated_seat_in_pairing() {
        let pairings = [(1, 2), (3, 4)];
        // Spectating the non-host fighter: perspective is theirs (bottom/blue,
        // opponent top/red after mirroring for their team).
        assert_eq!(perspective_seat(4, 3, &pairings), 4);
        assert_eq!(perspective_seat(2, 1, &pairings), 2);
        assert_eq!(perspective_seat(3, 3, &pairings), 3);
        // Spectated seat not in the viewed pairing: fall back to host.
        assert_eq!(perspective_seat(2, 3, &pairings), 3);
        assert_eq!(perspective_seat(9, 3, &pairings), 3);
        assert_eq!(perspective_seat(4, 0, &pairings), 0);
    }

    #[test]
    fn spectating_puts_viewed_player_red_on_top() {
        // Combat team of the opponent fighter (host keeps prep numbering).
        assert_eq!(combat_team_of(1, 1, Team::TEAM_1), Team::TEAM_1);
        assert_eq!(combat_team_of(3, 1, Team::TEAM_1), Team::TEAM_2);
        assert_eq!(combat_team_of(2, 2, Team::TEAM_2), Team::TEAM_2);
        assert_eq!(combat_team_of(1, 2, Team::TEAM_2), Team::TEAM_1);
        // Spectating someone else: perspective is their opponent's side, so
        // the viewed fighter's combat team colors red and (perspective ==
        // TEAM_1 mirroring) lands on top for a TEAM_2 viewed fighter.
        for (viewed_ct, active) in [(Team::TEAM_1, Team::TEAM_2), (Team::TEAM_2, Team::TEAM_1)] {
            let persp = combat_perspective_team(false, viewed_ct, active);
            assert_eq!(team_color(viewed_ct, persp), egui::Color32::from_rgb(220, 100, 100));
            assert_eq!(team_color(viewed_ct.opposite(), persp), egui::Color32::from_rgb(60, 140, 220));
        }
        // Own fight: perspective is the controlled human (blue, bottom).
        assert_eq!(
            combat_perspective_team(true, Team::TEAM_1, Team::TEAM_1),
            Team::TEAM_1
        );
        // Prep spectating mirrors by viewed_team.opposite(): viewed TEAM_2
        // lands on top (perspective TEAM_1 mirrors), viewed units red.
        for viewed in [Team::TEAM_1, Team::TEAM_2] {
            let persp = viewed.opposite();
            assert_eq!(team_color(viewed, persp), egui::Color32::from_rgb(220, 100, 100));
            assert_eq!(persp == Team::TEAM_1, viewed == Team::TEAM_2);
        }
    }

    #[test]
    fn enemy_bench_units_are_always_red() {
        let red = egui::Color32::from_rgb(220, 100, 100);
        for team in [Team::TEAM_1, Team::TEAM_2] {
            assert_eq!(team_color(team, enemy_bench_viewer(team)), red);
        }
    }

    #[test]
    fn team_color_is_viewer_relative() {
        let blue = egui::Color32::from_rgb(60, 140, 220);
        let red = egui::Color32::from_rgb(220, 100, 100);
        // Player 1 (TEAM_1) viewing: own units blue even though TEAM_1.
        assert_eq!(team_color(Team::TEAM_1, Team::TEAM_1), blue);
        assert_eq!(team_color(Team::TEAM_2, Team::TEAM_1), red);
        // Player 2 (TEAM_2) viewing: own units still blue.
        assert_eq!(team_color(Team::TEAM_2, Team::TEAM_2), blue);
        assert_eq!(team_color(Team::TEAM_1, Team::TEAM_2), red);
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1420.0, 880.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MicroAutoChess — PvP (Rust)",
        options,
        Box::new(|_cc| Ok(Box::new(PvPUi::new()))),
    )
}
