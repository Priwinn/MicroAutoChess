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
use microautochess::pve_game::{display_name_for, spell_power_bonus, unit_detail_for, Selection};
use microautochess::traits::{self, TraitSummary};
use microautochess::types::{CombatAction, PvPGamePhase, Team, UnitType};
use microautochess::{BoardRef, PlayerRef, Pos, UnitRef};

mod sandbox;

use sandbox::{SandboxOutput, SandboxState, SandboxViewCtx};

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

/// In-flight drag of an inventory item toward a unit (drop = equip).
struct ItemDrag {
    index: usize,
    current: egui::Pos2,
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
    microautochess::icons::trait_color(t)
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

/// Size (px) of the item icons drawn under a unit circle.
fn item_icon_size(cell_radius: f32) -> f32 {
    (cell_radius * 0.42).clamp(12.0, 22.0)
}

/// Screen rects of the item icons under a unit at `center` (count items).
fn unit_item_icon_rects(center: egui::Pos2, cell_radius: f32, count: usize) -> Vec<egui::Rect> {
    if count == 0 {
        return Vec::new();
    }
    let s = item_icon_size(cell_radius);
    let gap = 2.0f32;
    let r = cell_radius * 0.45;
    let total_w = count as f32 * s + (count - 1) as f32 * gap;
    let start_x = center.x - total_w / 2.0 + s / 2.0;
    let y = center.y + r + 2.0 + s / 2.0;
    (0..count)
        .map(|i| {
            egui::Rect::from_center_size(
                egui::pos2(start_x + i as f32 * (s + gap), y),
                egui::vec2(s, s),
            )
        })
        .collect()
}

fn equipped_item_types(unit: &UnitRef) -> Vec<microautochess::items::ItemType> {
    unit.borrow()
        .equipped_items
        .iter()
        .map(|i| i.borrow().item_type)
        .collect()
}

/// If `pointer` is over one of `unit`'s displayed item icons, return that
/// item type. Center is located by searching the layout (board, then
/// bottom bench, then enemy bench) for the unit.
fn unit_item_hover(
    layout: &Layout,
    u: &UnitRef,
    displayed_board: &BoardRef,
    viewer_team: Team,
    bottom_bench_player: &Option<PlayerRef>,
    enemy_bench_player: &Option<PlayerRef>,
    show_bottom_bench: bool,
    pointer: egui::Pos2,
) -> Option<microautochess::items::ItemType> {
    let items = equipped_item_types(u);
    if items.is_empty() {
        return None;
    }
    let center = layout
        .centers
        .iter()
        .find(|(cell, _, _)| {
            displayed_board
                .borrow()
                .cell_unit(*cell)
                .map(|found| Rc::ptr_eq(&found, u))
                .unwrap_or(false)
        })
        .map(|(_, c, _)| *c)
        .or_else(|| {
            if show_bottom_bench {
                layout.bench_rects.iter().find_map(|(idx, rect)| {
                    let found = bottom_bench_player
                        .as_ref()
                        .and_then(|pl| bench_unit_of(pl, *idx))
                        .or_else(|| board_bench_unit(displayed_board, viewer_team, *idx));
                    if found.map(|f| Rc::ptr_eq(&f, u)).unwrap_or(false) {
                        Some(rect.center())
                    } else {
                        None
                    }
                })
            } else {
                None
            }
        })
        .or_else(|| {
            layout.enemy_bench_rects.iter().find_map(|(idx, rect)| {
                let found = enemy_bench_player
                    .as_ref()
                    .and_then(|pl| bench_unit_of(pl, *idx));
                if found.map(|f| Rc::ptr_eq(&f, u)).unwrap_or(false) {
                    Some(rect.center())
                } else {
                    None
                }
            })
        })?;
    unit_item_icon_rects(center, layout.cell_radius, items.len())
        .iter()
        .zip(items.iter())
        .find(|(rect, _)| rect.contains(pointer))
        .map(|(_, it)| *it)
}

fn unit_symbol_font_size(r: f32, sym: &str) -> f32 {
    let scale = match sym.chars().count() {
        0 | 1 => 1.15,
        2 => 1.05,
        3 => 0.78,
        _ => 0.62,
    };
    (r * scale).max(8.0)
}

fn carousel_symbol_font_size(sym: &str) -> f32 {
    match sym.chars().count() {
        0..=2 => 26.0,
        3 => 21.0,
        _ => 17.0,
    }
}

fn draw_unit_circle(painter: &egui::Painter, center: egui::Pos2, cell_radius: f32, unit: &UnitRef, viewer: Team) {
    let r = cell_radius * 0.45;
    let (team, level, sym, items) = {
        let b = unit.borrow();
        (
            b.team,
            b.level,
            b.symbol().to_string(),
            b.equipped_items.iter().map(|i| i.borrow().item_type).collect::<Vec<_>>(),
        )
    };
    painter.circle_filled(center, r, team_color(team, viewer));
    let border_t = (cell_radius * 0.08).max(2.0);
    painter.circle_stroke(center, r, egui::Stroke::new(border_t, level_border_color(level)));
    let font_size = unit_symbol_font_size(r, &sym);
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        sym,
        egui::FontId::proportional(font_size),
        egui::Color32::WHITE,
    );
    // Item icons below the circle (hoverable — see unit_item_hover).
    for (rect, it) in unit_item_icon_rects(center, cell_radius, items.len()).iter().zip(items.iter()) {
        microautochess::icons::draw_item_icon(painter, *rect, *it);
    }
    draw_item_stack_badge(painter, center, cell_radius, unit);
}

/// Largest active item stack count on a unit (e.g. Bulwark Valor /
/// Deepterror Fang / Furybrand); None when no item has stacked.
fn item_stack_count(unit: &UnitRef) -> Option<i32> {
    let b = unit.borrow();
    let max = b
        .active_status_effects
        .iter()
        .filter(|e| {
            e.has_tag(microautochess::types::StatusTag::Item) && !e.is_expired()
        })
        .map(|e| e.stack_count)
        .max()
        .unwrap_or(0);
    if max > 1 {
        Some(max)
    } else {
        None
    }
}

/// Stack count badge at the bottom-right corner of the unit circle.
fn draw_item_stack_badge(
    painter: &egui::Painter,
    center: egui::Pos2,
    cell_radius: f32,
    unit: &UnitRef,
) {
    let Some(n) = item_stack_count(unit) else { return };
    let r = cell_radius * 0.45;
    let pos = center + egui::vec2(r * 0.74, r * 0.74);
    let br = (cell_radius * 0.22).max(7.0);
    painter.circle_filled(pos, br, egui::Color32::from_rgb(20, 22, 28));
    painter.circle_stroke(
        pos,
        br,
        egui::Stroke::new(1.5f32, egui::Color32::from_rgb(255, 215, 0)),
    );
    painter.text(
        pos,
        egui::Align2::CENTER_CENTER,
        n.to_string(),
        egui::FontId::proportional((br * 1.05).max(9.0)),
        egui::Color32::from_rgb(255, 235, 160),
    );
}

fn draw_unit_bars(painter: &egui::Painter, center: egui::Pos2, cell_radius: f32, unit: &UnitRef) {
    let b = unit.borrow();
    // Bars shift down below the item icons when the unit holds items.
    let y_off = if b.equipped_items.is_empty() {
        0.0
    } else {
        item_icon_size(cell_radius) + 4.0
    };
    let frac = (b.current_health / b.get_max_health()).clamp(0.0f64, 1.0) as f32;
    let bar_w = cell_radius * 1.2;
    let bar = egui::Rect::from_center_size(
        center + egui::vec2(0.0, cell_radius * 0.58 + y_off),
        egui::vec2(bar_w, 4.0),
    );
    painter.rect_filled(bar, 1.0, egui::Color32::from_gray(60));
    let mut filled = bar;
    filled.max.x = bar.min.x + bar_w * frac;
    painter.rect_filled(filled, 1.0, egui::Color32::GREEN);
    let mana_frac = (b.current_mana / b.base_stats.max_mana.max(1.0)).clamp(0.0f64, 1.0) as f32;
    let mbar = egui::Rect::from_center_size(
        center + egui::vec2(0.0, cell_radius * 0.74 + y_off),
        egui::vec2(bar_w, 3.0),
    );
    painter.rect_filled(mbar, 1.0, egui::Color32::from_gray(60));
    let mut mfilled = mbar;
    mfilled.max.x = mbar.min.x + bar_w * mana_frac;
    painter.rect_filled(mfilled, 1.0, egui::Color32::from_rgb(80, 140, 255));
}

/// Immediate custom tooltip box at the pointer (flipped at screen edges),
/// like the trait tooltip — egui's native hover text is delayed and easy
/// to miss.
fn draw_pointer_tooltip(ctx: &egui::Context, id: &str, lines: Vec<(String, egui::Color32)>) {
    let Some(mouse) = ctx.input(|i| i.pointer.interact_pos()) else { return };
    let font = egui::FontId::proportional(12.0);
    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new(id.to_string()),
    ));
    let pad = 8.0f32;
    let line_h = 16.0f32;
    let max_w = lines
        .iter()
        .map(|(t, _)| fg.layout_no_wrap(t.clone(), font.clone(), egui::Color32::WHITE).size().x)
        .fold(0.0f32, f32::max);
    let box_w = max_w + pad * 2.0;
    let box_h = pad * 2.0 + lines.len() as f32 * line_h;
    let screen = ctx.input(|i| i.screen_rect);
    let mut bx = mouse.x + 12.0;
    if bx + box_w > screen.max.x - 4.0 {
        bx = mouse.x - box_w - 12.0;
    }
    let mut by = mouse.y + 12.0;
    if by + box_h > screen.max.y - 4.0 {
        by = mouse.y - box_h - 12.0;
    }
    let brect = egui::Rect::from_min_size(egui::pos2(bx, by), egui::vec2(box_w, box_h));
    fg.rect_filled(brect, 6.0, egui::Color32::from_rgba_unmultiplied(30, 30, 30, 220));
    fg.rect(
        brect,
        6.0,
        egui::Color32::TRANSPARENT,
        egui::Stroke::new(1.0f32, egui::Color32::from_gray(120)),
        egui::StrokeKind::Middle,
    );
    for (i, (t, c)) in lines.iter().enumerate() {
        fg.text(
            egui::pos2(bx + pad, by + pad + i as f32 * line_h + line_h / 2.0),
            egui::Align2::LEFT_CENTER,
            t,
            font.clone(),
            *c,
        );
    }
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
        // Header + separator mirrors the Items column beside it, so the
        // first rows of both columns start at the same vertical position.
        ui.label(egui::RichText::new(title).strong());
        ui.separator();
        if summaries.is_empty() {
            ui.label(egui::RichText::new("No traits").color(egui::Color32::from_gray(130)));
            return;
        }
    }
    for s in summaries {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::hover());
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
        // Trait glyph replaces the name text; the name lives in the hover
        // tooltip below.
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + bar_w + 24.0, rect.center().y),
            egui::vec2(40.0, 40.0),
        );
        microautochess::icons::draw_trait_icon(&painter, icon_rect, s.trait_type, s.is_active);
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
        // C# BuildTraitTooltip: immediate custom box at the pointer (title in
        // trait color, active breakpoints green, inactive gray), flipped at
        // screen edges — instead of egui's delayed plain hover text.
        if response.hovered() {
            let ctx = ui.ctx();
            if let Some(mouse) = ctx.input(|i| i.pointer.interact_pos()) {
                let mut lines: Vec<(String, egui::Color32)> =
                    vec![(format!("{} ({})", s.name, s.current_count), trait_color(s.trait_type))];
                for (line, req) in traits::trait_tooltip_lines(s, Some(params)).iter().zip(s.breakpoints.iter()) {
                    let col = if s.current_count >= *req {
                        egui::Color32::from_rgb(200, 255, 200)
                    } else {
                        egui::Color32::from_rgb(160, 160, 170)
                    };
                    lines.push((line.clone(), col));
                }
                let font = egui::FontId::proportional(12.0);
                let fg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("pvp_trait_tip"),
                ));
                let pad = 8.0f32;
                let line_h = 16.0f32;
                let max_w = lines
                    .iter()
                    .map(|(t, _)| fg.layout_no_wrap(t.clone(), font.clone(), egui::Color32::WHITE).size().x)
                    .fold(0.0f32, f32::max);
                let box_w = max_w + pad * 2.0;
                let box_h = pad * 2.0 + lines.len() as f32 * line_h;
                let screen = ctx.input(|i| i.screen_rect);
                let mut bx = mouse.x + 12.0;
                if bx + box_w > screen.max.x - 4.0 {
                    bx = mouse.x - box_w - 12.0;
                }
                let mut by = mouse.y + 12.0;
                if by + box_h > screen.max.y - 4.0 {
                    by = mouse.y - box_h - 12.0;
                }
                let brect = egui::Rect::from_min_size(egui::pos2(bx, by), egui::vec2(box_w, box_h));
                fg.rect_filled(brect, 6.0, egui::Color32::from_rgba_unmultiplied(30, 30, 30, 220));
                fg.rect(
                    brect,
                    6.0,
                    egui::Color32::TRANSPARENT,
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(120)),
                    egui::StrokeKind::Middle,
                );
                for (i, (t, c)) in lines.iter().enumerate() {
                    fg.text(
                        egui::pos2(bx + pad, by + pad + i as f32 * line_h + line_h / 2.0),
                        egui::Align2::LEFT_CENTER,
                        t,
                        font.clone(),
                        *c,
                    );
                }
            }
        }
        ui.add_space(2.0);
    }
}

fn hex_raw(pos: Pos) -> (f64, f64) {
    let (x, y) = pos;
    let q = x - (y - (y & 1)) / 2;
    let r = y;
    (3f64.sqrt() * (q as f64 + r as f64 / 2.0), 1.5 * r as f64)
}

#[derive(Clone)]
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
    setup_roster: String,
    setup_seed: i32,
    setup_enforce_unlocks: bool,
    sandbox: SandboxState,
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
    item_drag: Option<ItemDrag>,
    prev_layout: Option<Layout>,
    pinned: Option<UnitRef>,
    swallow_release: bool,
    cell_radius: f32,
    /// Screen x of the board centre from last frame's central layout, used
    /// to align the shop button row under the board (C# centers it there).
    board_center_x: f32,
    drag: Option<DragState>,
    shop_rect: Option<egui::Rect>,
    meter_tab: usize,
    floaters: Vec<Floater>,
    aoe_fx: Vec<AoEFx>,
    consumed: HashMap<i32, usize>,
    /// Per-host animation clock for finished engines: (engine frame at
    /// finish, local frame offset) so in-flight actions play out gracefully
    /// instead of freezing/flickering on the static engine frame.
    anim_clocks: HashMap<i32, (i32, f64)>,
    carousel_bot_timer: f64,
    last_dt: f64,
    floater_rng: u64,
    last_message: String,
}

/// Range of unconsumed combat-log events. `used` may exceed `len` (view-switch
/// sentinel `usize::MAX`, or a stale marker from a previous combat whose log
/// was longer); clamping yields an empty range instead of a slice panic.
/// Fixed height of the bottom shop row (shop stack/buttons when shown,
/// invisible placeholder otherwise) so switching views never resizes the board.
const SHOP_ROW_HEIGHT: f32 = 112.0;

/// Seconds between bot carousel picks, so claims reveal one at a time.
const CAROUSEL_BOT_PICK_DELAY: f64 = 0.7;

/// True while planned renderable actions (move/attack/spell) are still
/// in flight at animation frame `frame`.
fn pending_renderable_anims(engine: &CombatEngine, frame: f64) -> bool {
    engine.action_queue.iter().any(|a| {
        (a.resolution_frame as f64) > frame
            && matches!(a.action_type, CombatAction::MOVE | CombatAction::ATTACK | CombatAction::CAST_SPELL)
    })
}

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

/// Persistent round readout for the bottom bar: round number, auto-battler stage,
/// and round type (PvE tier name or PvP).
fn round_label(params: &GameParams, round: i32) -> String {
    let stage = params.stage_for_round(round);
    if params.is_pve_round(round) {
        let tier = &params.pve_rounds[params.pve_tier_for_round(round)];
        format!("Round {round} · Stage {stage} · PvE — {}", tier.name)
    } else if params.is_carousel_round(round) {
        format!("Round {round} · Stage {stage} · Carousel")
    } else {
        format!("Round {round} · Stage {stage} · PvP")
    }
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

fn parse_unit_type(s: &str, params: &GameParams) -> Option<UnitType> {
    let ut = UnitType::new(s);
    params.units.contains_key(&ut).then_some(ut)
}

fn trait_display_name(t: microautochess::traits::TraitType, params: &GameParams) -> String {
    params
        .trait_definitions
        .get(&t)
        .map(|d| d.name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| t.as_str())
        .to_string()
}

/// Concise ASCII unlock status badge for unlockable units (`Some(("[LOCKED]", true))` or
/// `Some(("[UNLOCKED]", false))`), returning `None` for non-unlockable units.
fn unit_lock_badge(
    params: &GameParams,
    ut: UnitType,
    unlocked: &std::collections::BTreeSet<UnitType>,
) -> Option<(&'static str, bool)> {
    if params.units.get(&ut).map(|e| e.unlockable).unwrap_or(false) {
        if unlocked.contains(&ut) {
            Some(("[UNLOCKED]", false))
        } else {
            Some(("[LOCKED]", true))
        }
    } else {
        None
    }
}

/// C# spawn-button label: display name, `{cost}g`, then one line per trait.
#[cfg(test)]
fn shop_slot_label(slot: &microautochess::dto::ShopSlotSnapshot, params: &GameParams) -> String {
    shop_slot_label_with_unlocks(slot, params, None)
}

fn shop_slot_label_with_unlocks(
    slot: &microautochess::dto::ShopSlotSnapshot,
    params: &GameParams,
    unlocked: Option<&std::collections::BTreeSet<UnitType>>,
) -> String {
    if slot.is_empty {
        return "—".to_string();
    }
    if let Some(it) = slot.item_type.as_deref() {
        let name = slot.item_name.as_deref().unwrap_or(it);
        return format!("{name}\n{}g\n[Item]", slot.cost);
    }
    let raw = slot.unit_type.as_deref().unwrap_or("?");
    let (name, traits, lock_suffix) = match parse_unit_type(raw, params) {
        Some(ut) => {
            let suffix = unlocked
                .and_then(|u| unit_lock_badge(params, ut, u))
                .and_then(|(_, locked)| if locked { Some(" [L]") } else { None })
                .unwrap_or("");
            (
                display_name_for(ut, params).to_string(),
                microautochess::unit::Unit::get_traits(ut, Some(params)),
                suffix,
            )
        }
        None => (raw.to_string(), Vec::new(), ""),
    };
    let mut label = format!("{name}{lock_suffix}\n{}g", slot.cost);
    for t in traits {
        label.push('\n');
        label.push_str(&trait_display_name(t, params));
    }
    label
}

impl PvPUi {
    #[cfg(test)]
    fn new() -> Self {
        Self::new_with_sandbox(false)
    }

    fn new_with_sandbox(sandbox_enabled: bool) -> Self {
        let default_roster = if sandbox_enabled
            && GameParams::available_rosters().contains(&"19_2")
        {
            "19_2".to_string()
        } else {
            "default".to_string()
        };
        Self {
            screen: Screen::Setup,
            setup_count: 4,
            setup_kinds: vec![
                SeatKindSel::Human,
                SeatKindSel::TwoTrick,
                SeatKindSel::TwoTrick,
                SeatKindSel::TwoTrick,
            ],
            setup_roster: default_roster,
            setup_seed: 123,
            setup_enforce_unlocks: false,
            sandbox: SandboxState::new(sandbox_enabled),
            match_: None,
            human_seats: Vec::new(),
            active_seat: 1,
            view_seat: 1,
            view_host: 0,
            paused: true,
            fps: GameParams::default().engine_fps,
            accum: 0.0,
            selected: None,
            item_drag: None,
            prev_layout: None,
            pinned: None,
            swallow_release: false,
            cell_radius: 36.0,
            board_center_x: 0.0,
            drag: None,
            shop_rect: None,
            meter_tab: 0,
            floaters: Vec::new(),
            aoe_fx: Vec::new(),
            consumed: HashMap::new(),
            anim_clocks: HashMap::new(),
            carousel_bot_timer: 0.0,
            last_dt: 0.0,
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
        let seed = self.setup_seed;
        let mut rng = microautochess::rng::DeterministicRandom::new(seed);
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
        let mut gp = GameParams::with_roster_overlay(&self.setup_roster)
            .unwrap_or_else(|_| GameParams::default());
        gp.enforce_unit_unlocks = self.setup_enforce_unlocks;
        let mut m = HeadlessMatch::new(
            count,
            Rc::new(gp),
            Some(seed),
            Some(specs),
            None,
        );
        m.start();
        self.fps = m.manager().borrow().params.engine_fps;
        self.active_seat = humans.first().copied().unwrap_or(1);
        self.view_seat = self.active_seat;
        self.human_seats = humans;
        self.match_ = Some(m);
        self.screen = Screen::Game;
        self.selected = None;
        self.item_drag = None;
        self.pinned = None;
        self.drag = None;
        self.floaters.clear();
        self.aoe_fx.clear();
        self.consumed.clear();
        self.anim_clocks.clear();
        self.paused = true;
        self.accum = 0.0;
        self.sandbox.clear_snapshot();
        self.last_message = "Round 1 — preparation.".into();
    }

    fn edit_any_seat_active(&self) -> bool {
        self.sandbox.enabled
            && self.sandbox.edit_any_seat
            && self.phase() == PvPGamePhase::PREPARATION
    }

    fn control_seat(&self) -> i32 {
        if self.edit_any_seat_active() {
            self.view_seat
        } else {
            self.active_seat
        }
    }

    fn control_team(&self) -> Team {
        self.manager()
            .borrow()
            .get_player(self.control_seat())
            .borrow()
            .team
    }

    fn manager(&self) -> Rc<RefCell<microautochess::manager::PvPGameManager>> {
        self.match_.as_ref().expect("in game").manager()
    }

    fn phase(&self) -> PvPGamePhase {
        self.manager().borrow().phase
    }

    fn submit_dto(&mut self, dto: PlayerActionDto) {
        let seat = dto.player_id;
        let Some(m) = self.match_.as_mut() else { return };
        let mut ext: HashMap<i32, Option<PlayerActionDto>> = HashMap::new();
        ext.insert(seat, Some(dto));
        let r = m.prep_tick(Some(&ext));
        match r.results.get(&seat).and_then(|x| x.as_ref()) {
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
            Some(Selection::Bench(i)) => Some([-(self.control_team() as i32), i]),
            Some(Selection::Board(p)) => Some([p.0, p.1]),
            None => None,
        }
    }

    fn bench_pos_for(&self, idx: i32) -> [i32; 2] {
        [-(self.control_team() as i32), idx]
    }

    /// Resolve an inventory-item drop at screen position `drop_pos` using
    /// last frame's layout: equips onto a bench/board unit of the control seat.
    fn resolve_item_drop(&mut self, index: usize, drop_pos: egui::Pos2) {
        let Some(layout) = self.prev_layout.clone() else { return };
        let cseat = self.control_seat();
        let cteam = self.control_team();
        let dto = if let Some(bidx) = bench_at(&layout, drop_pos) {
            let has = {
                let mgr_rc = self.manager();
                let mgr = mgr_rc.borrow();
                mgr.get_player(cseat).borrow().bench.get(&bidx).cloned().flatten().is_some()
            };
            if has {
                let bp = self.bench_pos_for(bidx);
                Some(PlayerActionDto::equip(cseat, index as i32, (bp[0], bp[1])))
            } else {
                None
            }
        } else if let Some(cell) = cell_at(&layout, drop_pos) {
            let own = {
                let mgr_rc = self.manager();
                let mgr = mgr_rc.borrow();
                mgr.get_board(cseat).borrow().cell_unit(cell).map(|u| u.borrow().team == cteam).unwrap_or(false)
            };
            if own {
                Some(PlayerActionDto::equip(cseat, index as i32, cell))
            } else {
                None
            }
        } else {
            None
        };
        match dto {
            Some(d) => {
                self.submit_dto(d);
            }
            None => {
                self.last_message = "Drop an item onto one of your units to equip it.".into();
            }
        }
    }

    fn click_board_ui(&mut self, cell: Pos) {
        if self.phase() != PvPGamePhase::PREPARATION {
            return;
        }
        let cseat = self.control_seat();
        let cteam = self.control_team();
        if self.selected.is_some() {
            let Some(from) = self.selection_pos() else { return };
            let dto = PlayerActionDto::move_unit(cseat, (from[0], from[1]), cell);
            self.selected = None;
            self.submit_dto(dto);
            return;
        }
        let own = self
            .manager()
            .borrow()
            .get_board(cseat)
            .borrow()
            .cell_unit(cell)
            .map(|u| u.borrow().team == cteam)
            .unwrap_or(false);
        self.selected = if own { Some(Selection::Board(cell)) } else { None };
    }

    fn click_bench_ui(&mut self, idx: i32) {
        if self.phase() != PvPGamePhase::PREPARATION {
            return;
        }
        let cseat = self.control_seat();
        let cteam = self.control_team();
        if let Some(Selection::Board(_)) = self.selected {
            let from = self.selection_pos().unwrap();
            let dto = PlayerActionDto::move_unit(cseat, (from[0], from[1]), (-(cteam as i32), idx));
            self.selected = None;
            self.submit_dto(dto);
            return;
        }
        let has_unit = self
            .manager()
            .borrow().get_player(cseat)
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
                let is_carousel = {
                    let mgr_rc = m.manager();
                    let v = mgr_rc.borrow().phase == PvPGamePhase::CAROUSEL;
                    v
                };
                self.paused = false;
                self.accum = 0.0;
                self.selected = None;
                self.consumed.clear();
                self.anim_clocks.clear();
                if is_carousel {
                    self.carousel_bot_timer = 0.0;
                    self.last_message = "Carousel draft started.".into();
                } else {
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
                    self.last_message = "Combat started!".into();
                }
            }
            Err(e) => self.last_message = e,
        }
    }

    /// Advance the carousel draft one timed step: bot seats pick one entry
    /// per `CAROUSEL_BOT_PICK_DELAY` seconds (so picks are visible as they
    /// happen); stops while a human seat is to pick; finishes the round
    /// when the draft is complete.
    fn carousel_tick(&mut self, dt: f64) {
        if self.phase() != PvPGamePhase::CAROUSEL {
            return;
        }
        let (entries, order, next, _picks) = {
            let mgr_rc = self.manager();
            let snap = mgr_rc.borrow().carousel_snapshot();
            snap
        };
        if next >= order.len() {
            self.manager().borrow_mut().finish_carousel_round();
            self.view_seat = self.active_seat;
            self.pinned = None;
            self.carousel_bot_timer = 0.0;
            let r = self.manager().borrow().current_round;
            self.last_message = format!("Carousel done — Round {r} preparation.");
            return;
        }
        let picker = order[next];
        if self.human_seats.contains(&picker) {
            self.view_seat = picker;
            return;
        }
        // Finite timer: bot already claimed this slot — wait for slot expiry
        // (engine tick in update advances the turn).
        let picked = {
            let mgr_rc = self.manager();
            let v = mgr_rc.borrow().carousel_picked_this_turn();
            v
        };
        if picked {
            return;
        }
        self.carousel_bot_timer += dt;
        if self.carousel_bot_timer >= CAROUSEL_BOT_PICK_DELAY {
            self.carousel_bot_timer = 0.0;
            let idx = microautochess::manager::best_carousel_entry(&entries);
            let result = self.manager().borrow_mut().claim_carousel_entry(picker, idx);
            match result {
                Ok(msg) => self.last_message = msg,
                Err(e) => self.last_message = e,
            }
        }
    }

    /// Human carousel click: claim `entry_index` for the current picker seat,
    /// then advance bots to the next human picker (or finish the round).
    fn claim_carousel_ui(&mut self, entry_index: usize) {
        let picker = {
            let mgr_rc = self.manager();
            let p = mgr_rc.borrow().carousel_picker();
            p
        };
        let Some(picker) = picker else { return };
        // Bind result first: the borrow_mut temporary must drop before
        // advancing the draft (which borrows the manager again).
        let result = self.manager().borrow_mut().claim_carousel_entry(picker, entry_index);
        match result {
            Ok(msg) => {
                self.last_message = msg;
                self.carousel_bot_timer = 0.0;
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
                            // Return to your own board for the planning phase:
                            // spectating does not persist across combat end
                            // (otherwise your units/bench stay hidden behind
                            // the spectated player's board). Saturate the
                            // spectated host's clock so its finishing anims
                            // don't replay on the home board.
                            // Only cut the finishing anims when coming back
                            // from spectating someone else's fight; for your
                            // own fight let them drain on the home board.
                            let was_spectating = self.view_seat != self.active_seat;
                            self.view_seat = self.active_seat;
                            if was_spectating {
                                let mgr_rc = self.manager();
                                let mgr = mgr_rc.borrow();
                                if let Some(engine) = mgr.get_combat_engine(self.view_host) {
                                    let f = engine.frame_number;
                                    self.anim_clocks.insert(self.view_host, (f, f64::INFINITY));
                                }
                            }
                            self.pinned = None;
                        }
                        Err(e) => self.last_message = e,
                    }
                }
                break;
            }
        }
    }

    /// Animation frame for `host`'s engine: live interpolation while running;
    /// once the engine is over, a local clock keeps advancing so in-flight
    /// actions play out instead of freezing/flickering on the static frame.
    fn anim_frame_for(&mut self, host: i32, engine: &CombatEngine) -> f64 {
        let entry = self.anim_clocks.entry(host).or_insert((engine.frame_number, 0.0));
        if entry.0 != engine.frame_number {
            *entry = (engine.frame_number, 0.0);
        }
        if engine.is_over() {
            entry.1 += self.last_dt * self.fps;
            engine.frame_number as f64 + entry.1
        } else {
            engine.frame_number as f64 + self.accum.fract()
        }
    }

    /// True while the viewed combat has finished but planned animations are
    /// still playing out on the local clock.
    fn finishing_pending(&self) -> bool {
        let mgr_rc = self.manager();
        let mgr = mgr_rc.borrow();
        let Some(engine) = mgr.get_combat_engine(self.view_host) else { return false };
        if !engine.is_over() {
            return false;
        }
        let frame = match self.anim_clocks.get(&self.view_host) {
            Some((f, o)) if *f == engine.frame_number => engine.frame_number as f64 + o,
            _ => engine.frame_number as f64,
        };
        pending_renderable_anims(engine, frame)
    }

    fn collect_animations(
        &self,
        layout: &Layout,
        engine: &CombatEngine,
        frame: f64,
    ) -> (
        HashMap<usize, (UnitRef, egui::Pos2)>,
        Vec<(egui::Pos2, egui::Pos2, f64, Team)>,
        Vec<(egui::Pos2, egui::Pos2, f64, [u8; 3])>,
    ) {
        let mut moves: HashMap<usize, (UnitRef, egui::Pos2)> = HashMap::new();
        let mut attacks: Vec<(egui::Pos2, egui::Pos2, f64, Team)> = Vec::new();
        let mut spells: Vec<(egui::Pos2, egui::Pos2, f64, [u8; 3])> = Vec::new();
        let center_of = |pos: Pos| {
            layout
                .centers
                .iter()
                .find(|(p, _, _)| *p == pos)
                .map(|(_, c, _)| *c)
        };
        for a in &engine.action_queue {
            if (a.resolution_frame as f64) <= frame {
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
                    if let Some(sp) = &a.spell {
                        let (projectile, color) = {
                            let b = sp.borrow();
                            (b.definition.visual.projectile, b.definition.visual.color)
                        };
                        if projectile {
                            if let Some(s) = a.start_position {
                                let tp = a
                                    .target
                                    .as_ref()
                                    .and_then(|tg| tg.borrow().position)
                                    .or(a.target_position);
                                if let (Some(sc), Some(tp)) = (center_of(s), tp) {
                                    if let Some(ec) = center_of(tp) {
                                        spells.push((sc, ec, t, color));
                                    }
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
            let params = mgr.params.clone();
            let log = engine.combat_log.borrow();
            let used = self.consumed.entry(host).or_insert_with(|| log.len());
            let mut out = Vec::new();
            let mut aoe_out: Vec<(Pos, f32, f64, (u8, u8, u8))> = Vec::new();
            for ev in &log[pending_range(*used, log.len())] {
                if ev.event_type == microautochess::types::CombatEventType::SPELL_EXECUTED {
                    let src_pos = ev.source.as_ref().and_then(|s| s.borrow().position);
                    let tgt_pos = ev.target.as_ref().and_then(|t| t.borrow().position);
                    let spec: Option<(Pos, f32, f64, (u8, u8, u8))> = ev
                        .spell_name
                        .as_deref()
                        .and_then(|name| params.spell_params.get(name))
                        .and_then(|def| {
                            let v = &def.visual;
                            if !v.show_burst {
                                return None;
                            }
                            let anchor = match v.burst_anchor {
                                microautochess::params::SpellVisualAnchor::TARGET => tgt_pos.or(ev.position),
                                microautochess::params::SpellVisualAnchor::SOURCE => src_pos,
                            };
                            anchor.map(|c| {
                                (
                                    c,
                                    v.burst_radius as f32,
                                    v.burst_alpha,
                                    (v.color[0], v.color[1], v.color[2]),
                                )
                            })
                        });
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

        let cseat = self.control_seat();
        let cteam = self.control_team();
        if pressed {
            if let Some(p) = pos {
                let mut started: Option<DragState> = None;
                if let Some(idx) = bench_at(layout, p) {
                    if let Some(u) = self
                        .manager()
                        .borrow().get_player(cseat)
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
                        .map(|u| u.borrow().team == cteam)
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
                            let dto = PlayerActionDto::sell(cseat, (from[0], from[1]));
                            self.selected = None;
                            self.submit_dto(dto);
                        }
                    } else if let Some(idx) = bench_at(layout, drop_pt) {
                        if self.selected.is_some() {
                            let from = self.selection_pos().unwrap();
                            let dto = PlayerActionDto::move_unit(
                                cseat,
                                (from[0], from[1]),
                                (-(cteam as i32), idx),
                            );
                            self.selected = None;
                            self.submit_dto(dto);
                        }
                    } else if let Some(cell) = cell_at(layout, drop_pt) {
                        if self.selected.is_some() {
                            let from = self.selection_pos().unwrap();
                            let dto = PlayerActionDto::move_unit(cseat, (from[0], from[1]), cell);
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
        self.last_dt = dt as f64;
        for f in &mut self.floaters {
            f.age += dt as f64;
        }
        self.floaters.retain(|f| f.age < f.duration);
        for f in &mut self.aoe_fx {
            f.age += dt as f64;
        }
        self.aoe_fx.retain(|f| f.age < f.duration);

        // Pin-clear consumption (C#): left click while pinned closes + consumes,
        // unless clicking inside the floating Sandbox Dev Panel.
        let (left_pressed_now, secondary_now) = ctx.input(|i| {
            (i.pointer.primary_pressed(), i.pointer.secondary_pressed())
        });
        let pointer_in_sandbox = self.sandbox.contains_pointer(ctx);
        let locked_this_frame = self.pinned.is_some();
        if locked_this_frame && left_pressed_now && !secondary_now && !pointer_in_sandbox {
            self.pinned = None;
            self.swallow_release = true;
        }

        if self.screen == Screen::Game
            && self.sandbox.enabled
            && ctx.input(|i| i.key_pressed(egui::Key::F1))
        {
            self.sandbox.open = !self.sandbox.open;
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
        // Combat finished: let in-flight planned animations play out on the
        // local clock first; only clear transient effects once drained.
        if self.phase() != PvPGamePhase::COMBAT {
            if self.finishing_pending() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            } else {
                self.floaters.clear();
                self.aoe_fx.clear();
                // Saturate (don't remove) the clock: removing it would let
                // the next prep render recreate offset 0 and replay the
                // finishing animations in a loop. Cleared on next combat.
                if let Some(entry) = self.anim_clocks.get_mut(&self.view_host) {
                    entry.1 = f64::INFINITY;
                }
            }
        }
        if self.phase() == PvPGamePhase::CAROUSEL {
            {
                let mgr_rc = self.manager();
                mgr_rc.borrow_mut().tick_carousel(dt as f64);
            }
            self.carousel_tick(dt as f64);
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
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
                ui.horizontal(|ui| {
                    ui.label("Roster:");
                    let rosters = GameParams::available_rosters();
                    if ui.button(&self.setup_roster).clicked() {
                        let idx = rosters.iter().position(|r| *r == self.setup_roster).unwrap_or(0);
                        self.setup_roster = rosters[(idx + 1) % rosters.len()].to_string();
                    }
                });
                ui.add_space(6.0);
                for i in 0..self.setup_kinds.len() {
                    let kind = self.setup_kinds[i];
                    ui.horizontal(|ui| {
                        ui.label(format!("Player {}:", i + 1));
                        if ui.button(kind.label()).clicked() {
                            self.setup_kinds[i] = kind.cycle();
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Seed:");
                    ui.add(egui::DragValue::new(&mut self.setup_seed).range(0..=i32::MAX));
                    if ui.small_button("Random").clicked() {
                        let nanos = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.subsec_nanos() as i32)
                            .unwrap_or(42);
                        self.setup_seed = nanos.abs();
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.setup_enforce_unlocks, "Enforce Unit Unlocks");
                    if ui.checkbox(&mut self.sandbox.enabled, "Sandbox Mode (F1)").changed() {
                        self.sandbox.open = self.sandbox.enabled;
                    }
                });
                ui.add_space(12.0);
                let has_human = self.setup_kinds.contains(&SeatKindSel::Human);
                if !has_human {
                    ui.label(egui::RichText::new("At least one seat must be Human.").color(egui::Color32::RED));
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(has_human, egui::Button::new("▶ Start Game")).clicked() {
                        self.start_game();
                    }
                    if ui.button("Quick Sandbox (2P)").clicked() {
                        self.setup_count = 2;
                        self.setup_kinds = vec![SeatKindSel::Human, SeatKindSel::Human];
                        self.sandbox.enabled = true;
                        self.sandbox.open = true;
                        if GameParams::available_rosters().contains(&"19_2") {
                            self.setup_roster = "19_2".to_string();
                        }
                        self.start_game();
                    }
                });
            });
        });
    }

    fn render_game(&mut self, ctx: &egui::Context, locked_this_frame: bool) {
        let phase = self.phase();
        let edit_any = self.edit_any_seat_active();
        let control_seat = if edit_any { self.view_seat } else { self.active_seat };
        let active_alive = self.manager().borrow().is_player_alive(control_seat);
        let displayed_seat = if phase == PvPGamePhase::COMBAT { self.view_host } else { self.view_seat };
        let active_team_v = self.manager().borrow().get_player(control_seat).borrow().team;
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
        } else if displayed_seat == control_seat {
            active_team_v
        } else {
            self.manager().borrow().get_player(displayed_seat).borrow().team.opposite()
        };
        let mirror = viewer_team == Team::TEAM_1;
        let controlling = phase == PvPGamePhase::PREPARATION && displayed_seat == control_seat;
        let is_carousel_now = {
            let mgr_rc = self.manager();
            let mgr = mgr_rc.borrow();
            mgr.params.is_carousel_round(mgr.current_round)
        };
        let displayed_board: BoardRef = self.manager().borrow().get_board(displayed_seat);
        let board_size = displayed_board.borrow().size;
        let bench_size = displayed_board.borrow().bench_size;
        let obs = self.manager().borrow().get_observation_for_player(control_seat);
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
            let p = mgr_rc.borrow().get_player(control_seat);
            Some(p)
        };

        // No top bar: C# draws no heading/round/phase strip. Seat
        // selection lives in the right-side player list (below), combat
        // start/pause and speed controls at its bottom, shop at bottom.

        if controlling {
            if let Some(choice) = obs.pending_choices.first() {
                egui::Window::new(&choice.title)
                    .id(egui::Id::new("armory_choice_modal"))
                    .anchor(egui::Align2::CENTER_TOP, [0.0, 24.0])
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (ci, opt) in choice.options.iter().enumerate() {
                                let btn = egui::Button::new(format!("{}\n{}", opt.label, opt.description))
                                    .min_size(egui::vec2(140.0, 52.0));
                                if ui.add(btn).clicked() {
                                    self.submit_dto(PlayerActionDto::pick_choice(control_seat, ci));
                                }
                            }
                        });
                    });
            }
        }

        egui::TopBottomPanel::bottom("shop_bar")
            .exact_height(160.0)
            .resizable(false)
            .show(ctx, |ui| {
            self.shop_rect = Some(ui.available_rect_before_wrap());
            // Fixed-height shop row: when the shop itself is hidden
            // (spectating/combat) this invisible area keeps the bottom panel
            // height — and therefore the board size — identical across views.
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), SHOP_ROW_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                // Persistent round readout (round/stage/type) in every view.
                {
                    let mgr_rc = self.manager();
                    let mgr = mgr_rc.borrow();
                    let label = round_label(&mgr.params, mgr.current_round);
                    let is_pve = mgr.params.is_pve_round(mgr.current_round);
                    let color = if is_pve {
                        egui::Color32::from_rgb(140, 230, 160)
                    } else {
                        egui::Color32::from_rgb(180, 220, 255)
                    };
                    ui.label(egui::RichText::new(label).strong().color(color));
                }
                ui.add_space(10.0);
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
                            self.submit_dto(PlayerActionDto::buy_experience(control_seat));
                        }
                        if ui
                            .add_enabled(
                                !locked_this_frame && obs.gold >= params.reroll_cost,
                                egui::Button::new(format!("Reroll ({}g)", params.reroll_cost))
                                    .min_size(egui::vec2(stack_w, 28.0)),
                            )
                            .clicked()
                        {
                            self.submit_dto(PlayerActionDto::reroll(control_seat));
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
                    // Align the shop buttons centred on the board (C# centers
                    // the spawn row on the board grid; stack sits left of it).
                    let desired_left = self.board_center_x - total_w / 2.0;
                    let cur_x = ui.cursor().min.x;
                    if desired_left > cur_x {
                        ui.add_space(desired_left - cur_x);
                    }
                    let bench_count = obs.bench.iter().filter(|b| b.is_some()).count();
                    let unlocked_for_shop = {
                        let mgr_rc = self.manager();
                        let mgr = mgr_rc.borrow();
                        mgr.try_get_player(control_seat)
                            .map(|p| p.borrow().unlocked_units.clone())
                    };
                    for slot in &obs.shop {
                        // Bench full: still enabled when clicking buys enough
                        // copies to complete a star-up (auto-buys all needed).
                        let starup_ok = bench_count >= bench_size as usize
                            && slot.unit_type.as_deref().map(|sname| {
                                let owned_l1 = obs.bench.iter().flatten().filter(|u| u.unit_type == sname && u.level == 1).count() as i32
                                    + obs.board_units.iter().filter(|u| u.unit_type == sname && u.level == 1).count() as i32;
                                let shop_copies = obs.shop.iter().filter(|s| s.unit_type.as_deref() == Some(sname)).count() as i32;
                                microautochess::manager::starup_buy_count(&params, owned_l1, shop_copies)
                                    .map(|need| obs.gold >= slot.cost * need)
                                    .unwrap_or(false)
                            }).unwrap_or(false);
                        let enabled = !locked_this_frame
                            && !slot.is_empty
                            && obs.gold >= slot.cost
                            && (slot.item_type.is_some() || bench_count < bench_size as usize || starup_ok);
                        let label = shop_slot_label_with_unlocks(slot, &params, unlocked_for_shop.as_ref());
                        if ui
                            .add_enabled(enabled, egui::Button::new(label).min_size(btn_size))
                            .clicked()
                        {
                            self.submit_dto(PlayerActionDto::buy(control_seat, slot.index));
                        }
                    }
                    // Lock/Sell are Rust extras (C# PvP has no buttons for them;
                    // selling there is drag-to-shop only) kept beside the shop.
                    if controlling && obs.mixer_budget > 0 {
                        let used: i32 = obs.mixer_allocation.iter().sum();
                        let rem = obs.mixer_budget - used;
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.small(format!("Mixer ({rem} left)"));
                            let labels = ["AD", "SP", "AS", "DR"];
                            ui.horizontal(|ui| {
                                for ch in 0..4 {
                                    let val = obs.mixer_allocation[ch];
                                    if ui.add_enabled(val > 0, egui::Button::new("-").small()).clicked() {
                                        let mut next = obs.mixer_allocation;
                                        next[ch] -= 1;
                                        self.submit_dto(PlayerActionDto::set_mixer(control_seat, next));
                                    }
                                    ui.small(format!("{}:{}", labels[ch], val));
                                    if ui.add_enabled(rem > 0, egui::Button::new("+").small()).clicked() {
                                        let mut next = obs.mixer_allocation;
                                        next[ch] += 1;
                                        self.submit_dto(PlayerActionDto::set_mixer(control_seat, next));
                                    }
                                }
                            });
                        });
                    }
                    if ui
                        .add_enabled(
                            !locked_this_frame,
                            egui::Button::new(if obs.shop_locked { "Unlock Shop" } else { "Lock Shop" }),
                        )
                        .clicked()
                    {
                        self.submit_dto(PlayerActionDto::lock_shop(control_seat));
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some() && !locked_this_frame,
                            egui::Button::new("Sell"),
                        )
                        .clicked()
                    {
                        if let Some(from) = self.selection_pos() {
                            let dto = PlayerActionDto::sell(control_seat, (from[0], from[1]));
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
                } else if phase == PvPGamePhase::CAROUSEL {
                    ui.label("Carousel in progress…");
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
            .exact_width(185.0)
            .resizable(false)
            .show(ctx, |ui| {
                if self.sandbox.enabled {
                    let lbl = if self.sandbox.open {
                        "Hide Dev Panel (F1)"
                    } else {
                        "Dev Panel (F1)"
                    };
                    if ui
                        .add(
                            egui::Button::new(lbl)
                                .min_size(egui::vec2(ui.available_width(), 24.0))
                                .fill(egui::Color32::from_rgb(55, 85, 65)),
                        )
                        .clicked()
                    {
                        self.sandbox.open = !self.sandbox.open;
                    }
                    ui.add_space(4.0);
                }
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
                        let start_label = if is_carousel_now { "Start Carousel" } else { "Start" };
                        if ui
                            .add_enabled(
                                active_alive && !locked_this_frame,
                                egui::Button::new(start_label)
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

        // Optional left-docked Sandbox Dev Panel (added before `CentralPanel`).
        if self.sandbox.enabled && self.sandbox.open && self.sandbox.docked {
            let selected_unit = self.build_sandbox_selected_unit();
            let mgr_rc = self.manager();
            let base_fps = mgr_rc.borrow().params.engine_fps;
            let freeze_bots = self.match_.as_ref().map(|m| m.freeze_bots).unwrap_or(false);
            let combat_host = (phase == PvPGamePhase::COMBAT).then_some(self.view_host);
            let vctx = SandboxViewCtx {
                mgr_rc: &mgr_rc,
                view_seat: self.view_seat,
                combat_host,
                selected_unit,
                paused: self.paused,
                current_fps: self.fps,
                base_fps,
                freeze_bots,
            };
            let out = self.sandbox.show_docked(ctx, &vctx);
            if self.apply_sandbox_output(out, phase, &mgr_rc) {
                return;
            }
        }

        // Left column: Items (left) and Traits (right) both visible at all
        // times. Item rows are draggable onto units to equip (no click-to-equip).
        // Traits: displayed seat in prep, TEAM_1 snapshot in combat.
        egui::SidePanel::left("traits").exact_width(235.0).resizable(false).show(ctx, |ui| {
            let params = self.manager().borrow().params.clone();
            // No header text: icon columns only, each its own vertical
            // sub-panel (Items fixed narrow, Traits flexible) so rows
            // stack vertically in both.
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(56.0, ui.available_height()),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                    if obs.item_inventory.is_empty() {
                        ui.label(egui::RichText::new("No items").color(egui::Color32::from_gray(130)));
                    }
                    for (i, name) in obs.item_inventory.iter().enumerate() {
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::drag());
                        let painter = ui.painter();
                        let bg = if resp.hovered() {
                            egui::Color32::from_rgb(45, 50, 60)
                        } else {
                            egui::Color32::from_rgb(35, 35, 40)
                        };
                        painter.rect_filled(rect, 4.0, bg);
                        painter.rect_filled(
                            egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 3.0, rect.max.y)),
                            2.0,
                            egui::Color32::from_rgb(255, 215, 0),
                        );
                        // Item glyph replaces the name text; the name and
                        // stats live in the immediate hover tooltip drawn
                        // after the drag handlers below.
                        let hover_tip: Vec<(String, egui::Color32)>;
                        if let Some(it) = microautochess::icons::item_type_for_name(name, &params) {
                            let tile = egui::Rect::from_center_size(
                                rect.center(),
                                egui::vec2(40.0, 40.0),
                            );
                            microautochess::icons::draw_item_icon(&painter, tile, it);
                            let def = microautochess::items::Item::new(it).get_definition(Some(&params));
                            let mut lines = vec![(def.name.clone(), egui::Color32::from_rgb(255, 215, 0))];
                            if !def.description.is_empty() {
                                lines.push((def.description.clone(), egui::Color32::from_rgb(220, 220, 220)));
                            }
                            for l in microautochess::items::describe_special_effects(&def) {
                                lines.push((l, egui::Color32::from_rgb(170, 200, 230)));
                            }
                            hover_tip = lines;
                        } else {
                            hover_tip = vec![(name.clone(), egui::Color32::from_rgb(255, 215, 0))];
                            painter.text(
                                egui::pos2(rect.min.x + 7.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                name.clone(),
                                egui::FontId::proportional(13.0),
                                egui::Color32::from_gray(170),
                            );
                        }
                        if controlling && !locked_this_frame && resp.drag_started() {
                            if let Some(pt) = resp.interact_pointer_pos() {
                                self.item_drag = Some(ItemDrag { index: i, current: pt });
                            }
                        }
                        if resp.dragged() {
                            if let Some(d) = &mut self.item_drag {
                                if d.index == i {
                                    if let Some(pt) = resp.interact_pointer_pos() {
                                        d.current = pt;
                                    }
                                }
                            }
                        }
                        if resp.drag_stopped() {
                            if self.item_drag.as_ref().map(|d| d.index == i).unwrap_or(false) {
                                let d = self.item_drag.take().unwrap();
                                self.resolve_item_drop(d.index, d.current);
                            }
                        }
                        if resp.hovered() && !resp.dragged() {
                            draw_pointer_tooltip(ui.ctx(), "pvp_item_inv_tip", hover_tip);
                        }
                        ui.add_space(2.0);
                    }
                    });
                ui.separator();
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.available_height()),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                    if phase == PvPGamePhase::COMBAT {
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
            });
        });

        // Right inspector: pinned detail or damage meters.
        egui::SidePanel::right("inspector")
            .exact_width(300.0)
            .resizable(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(unit) = self.pinned.clone() {
                        let (params, unlocked_set) = {
                            let mgr_rc = self.manager();
                            let mgr = mgr_rc.borrow();
                            let u_set = mgr
                                .try_get_player(self.view_seat)
                                .map(|p| p.borrow().unlocked_units.clone())
                                .unwrap_or_default();
                            (mgr.params.clone(), u_set)
                        };
                        let d = unit_detail_for(&params, &unit);
                        ui.horizontal(|ui| {
                            ui.heading(display_name_for(d.unit_type, &params));
                            ui.label(format!("Lv{} {:?}", d.level, d.rarity));
                            if let Some((badge, locked)) = unit_lock_badge(&params, d.unit_type, &unlocked_set) {
                                let col = if locked {
                                    egui::Color32::from_rgb(240, 170, 80)
                                } else {
                                    egui::Color32::from_rgb(130, 210, 140)
                                };
                                ui.label(egui::RichText::new(badge).small().color(col));
                            }
                        });
                        if !d.trait_names.is_empty() {
                            // Trait glyphs replace the name list; hover a
                            // glyph for its name.
                            ui.horizontal(|ui| {
                                for (t, n) in microautochess::unit::Unit::get_traits(d.unit_type, Some(&params))
                                    .into_iter()
                                    .zip(d.trait_names.iter())
                                {
                                    let (irec, iresp) = ui.allocate_exact_size(
                                        egui::vec2(20.0, 20.0),
                                        egui::Sense::hover(),
                                    );
                                    microautochess::icons::draw_trait_icon(
                                        ui.painter(),
                                        irec,
                                        t,
                                        true,
                                    );
                                    iresp.on_hover_text(n.clone());
                                }
                            });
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
                            ui.label(format!("AD: {}", d.attack_damage as i32));
                            ui.label(format!("SP: {}", spell_power_bonus(d.spell_power)));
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
                        microautochess::rich_text::render_rich_description(ui, &d.spell_rich_description, 12.0);
                        if !d.items.is_empty() {
                            ui.add_space(4.0);
                            // Only the item icons (bigger, hoverable) — no
                            // description rows.
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for it in &d.items {
                                    let (irec, iresp) = ui.allocate_exact_size(
                                        egui::vec2(44.0, 44.0),
                                        egui::Sense::hover(),
                                    );
                                    microautochess::icons::draw_item_icon(
                                        ui.painter(),
                                        irec,
                                        it.item_type,
                                    );
                                    if iresp.hovered() {
                                        let def = microautochess::items::Item::new(it.item_type)
                                            .get_definition(Some(&params));
                                        let mut lines = vec![(
                                            it.name.clone(),
                                            egui::Color32::from_rgb(255, 215, 0),
                                        )];
                                        if !it.description.is_empty() {
                                            lines.push((
                                                it.description.clone(),
                                                egui::Color32::from_rgb(220, 220, 220),
                                            ));
                                        }
                                        for l in microautochess::items::describe_special_effects(&def) {
                                            lines.push((l, egui::Color32::from_rgb(170, 200, 230)));
                                        }
                                        draw_pointer_tooltip(ui.ctx(), "pvp_pinned_item_tip", lines);
                                    }
                                }
                            });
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
            self.prev_layout = Some(layout.clone());
            {
                let min_cx = layout.centers.iter().map(|c| c.1.x).fold(f32::INFINITY, f32::min);
                let max_cx = layout.centers.iter().map(|c| c.1.x).fold(f32::NEG_INFINITY, f32::max);
                self.board_center_x = (min_cx + max_cx) / 2.0;
            }
            if !self.sandbox.contains_pointer(ctx) {
                self.handle_pointer(&layout, ctx, &displayed_board, viewer_team, &enemy_bench_player, &bottom_bench_player, show_bottom_bench, controlling);
            }
            if phase == PvPGamePhase::COMBAT {
                self.consume_events(&layout, self.view_host);
            }

            let painter = ui.painter();
            // Live animations in combat; after the viewed engine is over,
            // keep collecting on the local finishing clock until in-flight
            // actions resolve (graceful finish, no frozen/flickering shots).
            let (anim_moves, attack_anims, spell_projectiles) = {
                let mgr_rc = self.manager();
                let mgr = mgr_rc.borrow();
                match mgr.get_combat_engine(self.view_host) {
                    Some(engine) if phase == PvPGamePhase::COMBAT || engine.is_over() => {
                        let frame = self.anim_frame_for(self.view_host, engine);
                        self.collect_animations(&layout, engine, frame)
                    }
                    _ => (HashMap::new(), Vec::new(), Vec::new()),
                }
            };
            let drag_zone: HashSet<Pos> = if self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                displayed_board.borrow().get_initial_positions(self.control_team()).into_iter().collect()
            } else {
                Default::default()
            };

            // Overflow units (carousel claims past the level cap) highlight
            // their cells red until space is made in prep.
            let overflow_highlight: HashSet<Pos> = if phase == PvPGamePhase::PREPARATION {
                let b = displayed_board.borrow();
                let mut s = HashSet::new();
                for p in b.players.values() {
                    let pb = p.borrow();
                    let cnt = pb.used_board_slots();
                    if cnt > pb.effective_max_units_on_board() {
                        for (pos, u) in pb.units_on_board.iter().filter_map(|(pos, u)| u.as_ref().map(|u| (pos, u))) {
                            if u.borrow().overflow_pending {
                                s.insert(*pos);
                            }
                        }
                    }
                }
                s
            } else {
                HashSet::new()
            };
            // Pass 1: all board cells.
            for (pos, center, radius) in &layout.centers {
                // No planned-destination highlight: cells stay uniform while
                // units move (C# never lights planned cells either), except
                // overflow units whose cells stay red until space is made.
                let is_overflow = overflow_highlight.contains(pos);
                let fill = if is_overflow {
                    egui::Color32::from_rgb(110, 35, 35)
                } else {
                    egui::Color32::from_rgb(38, 40, 48)
                };
                let pts: Vec<egui::Pos2> = (0..6)
                    .map(|i| {
                        let ang = (60.0 * i as f32 - 30.0).to_radians();
                        *center + egui::vec2(ang.cos(), ang.sin()) * (*radius * 0.92)
                    })
                    .collect();
                let selected = matches!(self.selected, Some(Selection::Board(p)) if p == *pos);
                let stroke = if selected {
                    egui::Stroke::new(3.0f32, egui::Color32::YELLOW)
                } else if is_overflow {
                    egui::Stroke::new(2.0f32, egui::Color32::from_rgb(220, 60, 60))
                } else {
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(90))
                };
                painter.add(egui::Shape::convex_polygon(pts.clone(), fill, stroke));
                if obs.hex_overlays.iter().any(|h| h.position == [pos.0, pos.1]) {
                    painter.add(egui::Shape::convex_polygon(
                        pts.clone(),
                        egui::Color32::from_rgba_unmultiplied(255, 215, 80, 75),
                        egui::Stroke::new(2.5f32, egui::Color32::from_rgb(255, 220, 90)),
                    ));
                }
                if drag_zone.contains(pos) {
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                        egui::Stroke::NONE,
                    ));
                }
            }
            // Pass 2: units (with their hoverable item icons) on top of all
            // board cells, so icons are never covered by neighbouring cells.
            for (pos, center, radius) in &layout.centers {
                let board = displayed_board.borrow();
                let unit = board.cell_unit(*pos);
                drop(board);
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
            // PvE prep preview: show the monster formation before battle, at
            // the exact positions combat setup will use.
            if phase == PvPGamePhase::PREPARATION {
                let (formation, params_rc, monster_team) = {
                    let mgr_rc = self.manager();
                    let mgr = mgr_rc.borrow();
                    let pteam = mgr.get_player(displayed_seat).borrow().team;
                    let formation = microautochess::manager::pve_monster_formation(
                        &mgr.params,
                        &displayed_board.borrow(),
                        pteam,
                        mgr.current_round,
                    );
                    (formation, mgr.params.clone(), pteam.opposite())
                };
                for (ut, lvl, pos) in formation {
                    if let Some((_, center, radius)) = layout.centers.iter().find(|(p, _, _)| *p == pos) {
                        let rarity = params_rc.units.get(&ut).and_then(|u| u.rarity).unwrap_or(microautochess::types::UnitRarity::COMMON);
                        let u = microautochess::unit::Unit::new(ut, rarity, monster_team, params_rc.clone());
                        u.borrow_mut().level = lvl;
                        draw_unit_circle(&painter, *center, *radius, &u, viewer_team);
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
            for (from, to, t, color) in &spell_projectiles {
                let cur = from.lerp(*to, *t as f32);
                let (r, g, b) = (color[0], color[1], color[2]);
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
            // Carousel draft overlay: entries row over the dimmed board;
            // the current human picker clicks an entry to claim it.
            if phase == PvPGamePhase::CAROUSEL {
                let (entries, order, next, picks, params_rc, turn_left) = {
                    let mgr_rc = self.manager();
                    let mgr = mgr_rc.borrow();
                    let (e, o, n, pk) = mgr.carousel_snapshot();
                    let (elapsed, dur) = mgr.carousel_turn_progress();
                    let left = if dur > 0.0 { (dur - elapsed).ceil() as i32 } else { -1 };
                    (e, o, n, pk, mgr.params.clone(), left)
                };
                let picker = order.get(next).copied();
                painter.rect_filled(avail, 8.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 165));
                let title = match picker {
                    Some(p) if self.human_seats.contains(&p) && turn_left >= 0 => {
                        format!("Carousel — Player {p} to pick (click a champion, {turn_left}s)")
                    }
                    Some(p) if self.human_seats.contains(&p) => format!("Carousel — Player {p} to pick (click a champion)"),
                    Some(p) => format!("Carousel — Player {p} picking…"),
                    None => "Carousel".to_string(),
                };
                painter.text(
                    avail.center() + egui::vec2(0.0, -110.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    egui::FontId::proportional(20.0),
                    egui::Color32::GOLD,
                );
                let ew = 118.0f32;
                let eh = 104.0f32;
                let gap = 12.0f32;
                let total_w = ew * entries.len() as f32 + gap * (entries.len().saturating_sub(1) as f32);
                let start_x = avail.center().x - total_w / 2.0;
                let ey = avail.center().y - eh / 2.0;
                let mut rects: Vec<egui::Rect> = Vec::new();
                for (i, e) in entries.iter().enumerate() {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(start_x + i as f32 * (ew + gap), ey),
                        egui::vec2(ew, eh),
                    );
                    rects.push(rect);
                    painter.rect_filled(rect, 8.0, egui::Color32::from_rgb(35, 38, 48));
                    painter.rect(
                        rect,
                        8.0,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::new(1.5f32, egui::Color32::from_gray(120)),
                        egui::StrokeKind::Middle,
                    );
                    let c = rect.center();
                    let sym = params_rc.unit_symbol(&e.unit_type);
                    painter.text(
                        c + egui::vec2(0.0, -28.0),
                        egui::Align2::CENTER_CENTER,
                        sym,
                        egui::FontId::proportional(carousel_symbol_font_size(sym)),
                        egui::Color32::WHITE,
                    );
                    painter.text(
                        c + egui::vec2(0.0, -2.0),
                        egui::Align2::CENTER_CENTER,
                        params_rc.unit_name(&e.unit_type),
                        egui::FontId::proportional(13.0),
                        egui::Color32::from_rgb(230, 230, 230),
                    );
                    painter.text(
                        c + egui::vec2(0.0, 16.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{}g", e.cost()),
                        egui::FontId::proportional(12.0),
                        egui::Color32::GOLD,
                    );
                    if let Some(it) = e.item {
                        // Item glyph in place of the item name text.
                        let tile = egui::Rect::from_center_size(
                            c + egui::vec2(0.0, 34.0),
                            egui::vec2(28.0, 28.0),
                        );
                        microautochess::icons::draw_item_icon(&painter, tile, it);
                    }
                }
                // Hovering a carousel card shows its held item's details.
                if let Some(ptr) = ctx.input(|i| i.pointer.interact_pos()) {
                    if let Some((rect, e)) = rects.iter().zip(entries.iter()).find(|(r, _)| r.contains(ptr)) {
                        let _ = rect;
                        if let Some(it) = e.item {
                            let def = microautochess::items::Item::new(it).get_definition(None);
                            let mut lines = vec![(def.name.clone(), egui::Color32::from_rgb(255, 215, 0))];
                            if !def.description.is_empty() {
                                lines.push((def.description.clone(), egui::Color32::from_rgb(220, 220, 220)));
                            }
                            for l in microautochess::items::describe_special_effects(&def) {
                                lines.push((l, egui::Color32::from_rgb(170, 200, 230)));
                            }
                            draw_pointer_tooltip(ctx, "pvp_carousel_item_tip", lines);
                        }
                    }
                }
                // Pick history: what each player has taken so far, in order.
                for (i, (pid, e)) in picks.iter().enumerate() {
                    let line = format!("P{pid} → {}", params_rc.unit_name(&e.unit_type));
                    let y = eh / 2.0 + 26.0 + i as f32 * 17.0;
                    let font = egui::FontId::proportional(13.0);
                    let col = egui::Color32::from_rgb(210, 210, 225);
                    let w = painter.layout_no_wrap(line.clone(), font.clone(), col).size().x;
                    let left_x = avail.center().x - w / 2.0;
                    painter.text(
                        egui::pos2(left_x, avail.center().y + y),
                        egui::Align2::LEFT_CENTER,
                        line,
                        font,
                        col,
                    );
                    // Item glyph after the text (replaces the item name).
                    if let Some(it) = e.item {
                        let tile = egui::Rect::from_center_size(
                            egui::pos2(left_x + w + 12.0, avail.center().y + y),
                            egui::vec2(16.0, 16.0),
                        );
                        microautochess::icons::draw_item_icon(&painter, tile, it);
                    }
                }
                if picker.map(|p| self.human_seats.contains(&p)).unwrap_or(false) {
                    if let Some(ptr) = ctx.input(|i| {
                        if i.pointer.primary_released() {
                            i.pointer.interact_pos()
                        } else {
                            None
                        }
                    }) {
                        if let Some(idx) = rects.iter().position(|r| r.contains(ptr)) {
                            self.claim_carousel_ui(idx);
                        }
                    }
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
                        // Hovering an item icon under the unit shows that
                        // item instead of the condensed unit tooltip.
                        let item_hover = unit_item_hover(
                            &layout,
                            &u,
                            &displayed_board,
                            viewer_team,
                            &bottom_bench_player,
                            &enemy_bench_player,
                            show_bottom_bench,
                            pointer,
                        );
                        if let Some(it) = item_hover {
                            let def = microautochess::items::Item::new(it).get_definition(Some(&*params));
                            let mut lines = vec![(def.name.clone(), egui::Color32::from_rgb(255, 215, 0))];
                            if !def.description.is_empty() {
                                lines.push((def.description.clone(), egui::Color32::from_rgb(220, 220, 220)));
                            }
                            for l in microautochess::items::describe_special_effects(&def) {
                                lines.push((l, egui::Color32::from_rgb(170, 200, 230)));
                            }
                            draw_pointer_tooltip(ctx, "pvp_unit_item_tip", lines);
                        } else {
                        let d = unit_detail_for(&params, &u);
                        let unlocked_set = {
                            let mgr_rc = self.manager();
                            let mgr = mgr_rc.borrow();
                            mgr.try_get_player(self.view_seat)
                                .map(|p| p.borrow().unlocked_units.clone())
                                .unwrap_or_default()
                        };
                        let title = match unit_lock_badge(&params, d.unit_type, &unlocked_set) {
                            Some((badge, _)) => format!("{} {badge}", display_name_for(d.unit_type, &params)),
                            None => display_name_for(d.unit_type, &params).to_string(),
                        };
                        let mut lines: Vec<String> = vec![title];
                        if !d.trait_names.is_empty() {
                            lines.push(d.trait_names.join(", "));
                        }
                        lines.push(format!(
                            "HP: {}/{}  Mana: {}/{}",
                            d.current_health as i32, d.max_health as i32, d.current_mana as i32, d.max_mana as i32
                        ));
                        lines.push(format!(
                            "AD {}  AS {:.2}  SP {}  RNG {}",
                            d.attack_damage as i32, d.attack_speed, spell_power_bonus(d.spell_power), d.range_base as i32
                        ));
                        lines.push(format!(
                            "DEF {}  RES {}  CR {:.0}%  CD {:.1}x",
                            d.defense as i32, d.resistance as i32, d.crit_rate * 100.0, d.crit_dmg
                        ));
                        lines.push(d.spell_name.clone());
                        let screen = ctx.input(|i| i.screen_rect);
                        let box_w = 320.0f32;
                        let line_h = 15.0f32;
                        let spell_galley = microautochess::rich_text::layout_rich_galley(
                            ctx,
                            &d.spell_rich_description,
                            12.0,
                            box_w - 16.0,
                        );
                        let box_h = lines.len() as f32 * line_h + spell_galley.size().y + 20.0;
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
                        fg.galley(
                            egui::pos2(bx + 8.0, by + 10.0 + lines.len() as f32 * line_h),
                            spell_galley,
                            egui::Color32::WHITE,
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
            // Item drag ghost + drop-target highlight (foreground layer).
            // Only cells/slots occupied by your own units highlight.
            if let Some(d) = &self.item_drag {
                let fg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("pvp_item_drag"),
                ));
                let own_cell = cell_at(&layout, d.current).filter(|cell| {
                    displayed_board
                        .borrow()
                        .cell_unit(*cell)
                        .map(|u| u.borrow().team == self.control_team())
                        .unwrap_or(false)
                });
                if let Some(cell) = own_cell {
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
                if let Some((_, rect)) = layout.bench_rects.iter().find(|(idx, r)| {
                    r.contains(d.current)
                        && bottom_bench_player.as_ref().map(|pl| bench_unit_of(pl, *idx).is_some()).unwrap_or(false)
                }) {
                    fg.rect(
                        *rect,
                        6.0,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::new(3.0f32, egui::Color32::YELLOW),
                        egui::StrokeKind::Middle,
                    );
                }
                if let Some(name) = obs.item_inventory.get(d.index) {
                    let chip = egui::Rect::from_center_size(d.current, egui::vec2(36.0, 36.0));
                    fg.rect_filled(chip, 6.0, egui::Color32::from_rgba_unmultiplied(30, 30, 30, 235));
                    fg.rect(
                        chip,
                        6.0,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::new(1.5f32, egui::Color32::from_rgb(255, 215, 0)),
                        egui::StrokeKind::Middle,
                    );
                    // Dragged item glyph in place of its name.
                    let drag_params = self.manager().borrow().params.clone();
                    match microautochess::icons::item_type_for_name(name, &drag_params) {
                        Some(it) => {
                            let tile = egui::Rect::from_center_size(d.current, egui::vec2(28.0, 28.0));
                            microautochess::icons::draw_item_icon(&fg, tile, it);
                        }
                        None => {
                            fg.text(
                                d.current,
                                egui::Align2::CENTER_CENTER,
                                name.clone(),
                                egui::FontId::proportional(13.0),
                                egui::Color32::from_rgb(255, 230, 150),
                            );
                        }
                    }
                }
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

        // Floating Sandbox Dev Panel (rendered last so it sits above the board).
        if !self.sandbox.enabled || !self.sandbox.open {
            self.sandbox.clear_window_rect();
        } else if !self.sandbox.docked {
            let selected_unit = self.build_sandbox_selected_unit();
            let mgr_rc = self.manager();
            let base_fps = mgr_rc.borrow().params.engine_fps;
            let freeze_bots = self.match_.as_ref().map(|m| m.freeze_bots).unwrap_or(false);
            let combat_host = (phase == PvPGamePhase::COMBAT).then_some(self.view_host);
            let vctx = SandboxViewCtx {
                mgr_rc: &mgr_rc,
                view_seat: self.view_seat,
                combat_host,
                selected_unit,
                paused: self.paused,
                current_fps: self.fps,
                base_fps,
                freeze_bots,
            };
            let out = self.sandbox.show_floating(ctx, &vctx);
            self.apply_sandbox_output(out, phase, &mgr_rc);
        }
    }

    fn build_sandbox_selected_unit(&self) -> Option<(i32, UnitRef, String)> {
        let phase = self.phase();
        let mgr_rc = self.manager();
        let mgr = mgr_rc.borrow();
        if phase == PvPGamePhase::COMBAT {
            let u = self.pinned.clone()?;
            let pos = u.borrow().position;
            let slot = match pos {
                Some((x, y)) => format!("Hex ({x}, {y})"),
                None => "Off-board".to_string(),
            };
            return Some((self.view_host, u, slot));
        }
        if let Some(sel) = self.selected {
            let owner = self.control_seat();
            let b = mgr.get_board(owner);
            let p = mgr.get_player(owner);
            let (u, slot) = match sel {
                Selection::Board(pos) => (b.borrow().cell_unit(pos)?, format!("Hex ({}, {})", pos.0, pos.1)),
                Selection::Bench(idx) => (p.borrow().bench.get(&idx).cloned().flatten()?, format!("Bench {idx}")),
            };
            return Some((owner, u, slot));
        }
        let u = self.pinned.clone()?;
        let owner = self.view_seat;
        let slot = match u.borrow().position {
            Some((x, y)) => format!("Hex ({x}, {y})"),
            None => "Bench".to_string(),
        };
        Some((owner, u, slot))
    }

    fn complete_round_after_combat(&mut self) {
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
                    let was_spectating = self.view_seat != self.active_seat;
                    self.view_seat = self.active_seat;
                    if was_spectating {
                        let mgr_rc = self.manager();
                        let mgr = mgr_rc.borrow();
                        if let Some(engine) = mgr.get_combat_engine(self.view_host) {
                            let f = engine.frame_number;
                            self.anim_clocks.insert(self.view_host, (f, f64::INFINITY));
                        }
                    }
                    self.pinned = None;
                }
                Err(e) => self.last_message = e,
            }
        }
    }

    fn apply_sandbox_output(
        &mut self,
        out: SandboxOutput,
        phase: PvPGamePhase,
        mgr_rc: &Rc<RefCell<microautochess::manager::PvPGameManager>>,
    ) -> bool {
        if let Some(msg) = out.status {
            self.last_message = msg;
        }
        if out.clear_selection {
            self.selected = None;
            self.pinned = None;
            self.drag = None;
        }
        if let Some(freeze) = out.set_freeze_bots {
            if let Some(m) = self.match_.as_mut() {
                m.freeze_bots = freeze;
            }
        }
        if let Some(mult) = out.set_speed_mult {
            let base = mgr_rc.borrow().params.engine_fps.max(1.0);
            self.fps = (base * mult).clamp(1.0, 160.0);
            self.last_message = format!("Speed set to {mult}× ({:.2} FPS)", self.fps);
        }
        if out.step_frames > 0 && self.phase() == PvPGamePhase::COMBAT {
            self.paused = true;
            self.accum = 0.0;
            let mut ongoing = true;
            for _ in 0..out.step_frames {
                ongoing = mgr_rc.borrow_mut().step_all_combats();
                if !ongoing {
                    break;
                }
            }
            if !ongoing {
                self.complete_round_after_combat();
            } else {
                self.last_message = format!("Stepped {} frame(s).", out.step_frames);
            }
        }
        if out.instant_resolve && self.phase() == PvPGamePhase::COMBAT {
            mgr_rc.borrow_mut().run_all_combats();
            self.complete_round_after_combat();
        }
        if out.abort_combat {
            if mgr_rc.borrow_mut().dev_abort_combat() {
                self.paused = true;
                self.accum = 0.0;
                self.selected = None;
                self.pinned = None;
                self.drag = None;
                self.consumed.clear();
                self.anim_clocks.clear();
                self.floaters.clear();
                self.aoe_fx.clear();
                self.view_seat = self.active_seat;
                self.last_message = "Aborted combat — returned to PREPARATION.".into();
            }
        }
        if out.start_combat && self.phase() == PvPGamePhase::PREPARATION {
            self.start_combat_now();
        }
        if out.save_snapshot {
            let cur_phase = mgr_rc.borrow().phase;
            if matches!(cur_phase, PvPGamePhase::PREPARATION | PvPGamePhase::GAME_OVER) {
                let snap = mgr_rc.borrow().fork();
                let r = snap.current_round;
                self.sandbox.store_snapshot(snap);
                self.last_message = format!("Saved snapshot (Round {r}).");
            }
        }
        if out.load_snapshot {
            if let Some(snap) = self.sandbox.clone_snapshot() {
                let r = snap.current_round;
                if let Some(m) = self.match_.as_mut() {
                    m.replace_manager(snap);
                }
                self.paused = true;
                self.accum = 0.0;
                self.selected = None;
                self.pinned = None;
                self.drag = None;
                self.item_drag = None;
                self.consumed.clear();
                self.anim_clocks.clear();
                self.floaters.clear();
                self.aoe_fx.clear();
                self.view_seat = self.active_seat;
                self.last_message = format!("Loaded snapshot (Round {r}).");
            }
        }
        if out.restart_match {
            self.start_game();
            return true;
        }
        if out.back_to_setup {
            self.match_ = None;
            self.sandbox.clear_snapshot();
            self.sandbox.clear_window_rect();
            self.selected = None;
            self.pinned = None;
            self.drag = None;
            self.item_drag = None;
            self.screen = Screen::Setup;
            return true;
        }
        if let Some(seat) = out.scout_seat {
            if phase == PvPGamePhase::PREPARATION {
                self.view_seat = seat;
                if self.human_seats.contains(&seat) {
                    self.active_seat = seat;
                }
                self.selected = None;
                self.drag = None;
                self.pinned = None;
            } else if phase == PvPGamePhase::COMBAT {
                let host = mgr_rc
                    .borrow()
                    .current_pairings()
                    .iter()
                    .find(|p| p.player1_id == seat || (!p.is_ghost_match && p.player2_id == seat))
                    .map(|p| p.player1_id);
                if let Some(h) = host {
                    self.view_host = h;
                    self.view_seat = seat;
                    self.consumed.insert(h, usize::MAX);
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests;

fn main() -> eframe::Result {
    let sandbox_enabled = std::env::args().any(|a| a == "--sandbox");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1600.0, 920.0])
            .with_min_inner_size([1000.0, 640.0]),
        ..Default::default()
    };
    let title = if sandbox_enabled {
        "MicroAutoChess — PvP Sandbox (Rust)"
    } else {
        "MicroAutoChess — PvP (Rust)"
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            microautochess::rich_text::install_bold_font(&cc.egui_ctx);
            Ok(Box::new(PvPUi::new_with_sandbox(sandbox_enabled)))
        }),
    )
}
