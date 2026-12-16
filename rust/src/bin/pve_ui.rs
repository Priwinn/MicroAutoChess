//! Playable PvE UI (egui) on top of the Rust engine.
//! Build/run: cargo run --bin microautochess-pve-ui
//!
//! Flow mirrors the C# Avalonia PvE app: spend budget on spawn buttons,
//! click bench/board units to place them in your half, Start Combat, then
//! pause/speed controls while the fight plays. Win to advance levels;
//! clear the last level for the victory screen.

use eframe::egui;
use microautochess::pve_game::{spell_power_bonus_percent, PvEGame, PvEPhase, Selection};
use microautochess::types::Team;
use microautochess::Pos;

struct UiApp {
    game: PvEGame,
    /// Cell radius (px) from the previous frame's board layout; sizes the
    /// shop buttons like the C# visualizer (2.5R × 2.0R per spawn button).
    cell_radius: f32,
    /// Local animation clock for the finished engine: (engine frame at
    /// finish, local offset) so in-flight actions play out gracefully.
    anim_clock: Option<(i32, f64)>,
    last_dt: f64,
    /// Screen x of the board centre from last frame's layout, used to align
    /// the shop row under the board (C# centers the spawn row there).
    board_center_x: f32,
    drag: Option<DragState>,
    /// Screen rect of the bottom shop panel from the previous frame
    /// (drag-to-sell drop zone, like the C# shop area).
    shop_rect: Option<egui::Rect>,
    /// Right-click pinned unit tooltip (C# PinnedTooltipUnit).
    pinned: Option<microautochess::UnitRef>,
    /// Set when a left press was consumed to clear the pin; the matching
    /// release must not route a click (C# consumes the whole click).
    swallow_release: bool,
    /// Damage meter tab: 0 Done, 1 Taken, 2 Mitigated (C# ActiveMeterTab).
    meter_tab: usize,
    floaters: Vec<Floater>,
    aoe_fx: Vec<AoEFx>,
    consumed_log: usize,
    floater_rng: u64,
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

struct DragState {
    origin: egui::Pos2,
    current: egui::Pos2,
    active: bool,
    unit: microautochess::UnitRef,
}

/// Trait list with breakpoint pips (C# DrawTraitPanel): colour bar, name,
/// count, right-aligned breakpoint pips; hover shows the C# trait tooltip text.
fn draw_trait_section(
    ui: &mut egui::Ui,
    title: &str,
    summaries: &[microautochess::traits::TraitSummary],
    params: &microautochess::params::GameParams,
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
        // Trait glyph replaces the name text; the name lives in the hover
        // tooltip below.
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + bar_w + 12.0, rect.center().y),
            egui::vec2(20.0, 20.0),
        );
        microautochess::icons::draw_trait_icon(&painter, icon_rect, s.trait_type, s.is_active);
        // Breakpoint pips, right-to-left (C# DrawTraitPanel).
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
                for (line, req) in microautochess::traits::trait_tooltip_lines(s, Some(params)).iter().zip(s.breakpoints.iter()) {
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
                    egui::Id::new("pve_trait_tip"),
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

struct Layout {
    centers: Vec<(Pos, egui::Pos2, f32)>, // pos, center, radius px
    bench_rects: Vec<(i32, egui::Rect)>,
    enemy_bench_rects: Vec<(i32, egui::Rect)>,
    cell_radius: f32,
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

fn compute_layout(avail: egui::Rect, board_size: Pos, bench_size: i32) -> Layout {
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
    let _max_y = raw.iter().map(|c| c.2).fold(f64::NEG_INFINITY, f64::max);
    // Fit the whole C# layout (enemy bench above board, board, player bench
    // below) into the panel. Raw coordinates are the C# CoordToPixel values
    // at CellRadius=1; bench centres follow GetBenchCellCenter relative to
    // row 0: enemy bench 2R above row 0, player bench 0.5R + 1.5R*H below
    // row 0, columns 1.5R apart starting at the board's left origin.
    let half_bench: f64 = 1.0 / std::f64::consts::SQRT_2;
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
    let centers: Vec<(Pos, egui::Pos2, f32)> = raw
        .iter()
        .map(|(pos, px, py)| (*pos, egui::pos2(sx(*px), sy(*py)), scale))
        .collect();

    let bench_half = scale / std::f32::consts::SQRT_2;
    let bench_size_px = egui::vec2(bench_half * 2.0, bench_half * 2.0);
    let mut bench_rects = Vec::new();
    let mut enemy_bench_rects = Vec::new();
    for i in 0..bench_size {
        let bx = sx(min_x + i as f64 * 1.5);
        let player_rect = egui::Rect::from_center_size(egui::pos2(bx, sy(bench_cy_raw)), bench_size_px);
        bench_rects.push((i, player_rect));
        let enemy_rect = egui::Rect::from_center_size(egui::pos2(bx, sy(min_y - 2.0)), bench_size_px);
        enemy_bench_rects.push((i, enemy_rect));
    }
    Layout { centers, bench_rects, enemy_bench_rects, cell_radius: scale }
}

/// Point-in-convex-hexagon test (vertices at 60°i − 30°, like the drawn
/// cells). Nearest-center alone misclassifies clicks near horizontal cell
/// boundaries (e.g. the enemy/player midline), so containment wins first.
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
        // C# HitTestBoardCell uses full circumradius polygons (they tile).
        if point_in_hex(pt, *center, *radius) {
            return Some(*pos);
        }
    }
    // Fallback for clicks in the small gaps between drawn hexagons:
    // nearest center within one radius.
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

impl UiApp {
    fn route_click(&mut self, layout: &Layout, pt: egui::Pos2) {
        if let Some(idx) = bench_at(layout, pt) {
            self.game.click_bench(idx);
            return;
        }
        if let Some(pos) = cell_at(layout, pt) {
            self.game.click_board_cell(pos);
        }
    }

    fn handle_pointer(&mut self, layout: &Layout, ctx: &egui::Context) {
        let (pressed, down, released, pos, secondary_pressed) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
                i.pointer.secondary_pressed(),
            )
        });

        // Right-click: pin the tooltip for the unit under the pointer
        // (C# TryPinTooltip — bench first, then board, any team).
        if secondary_pressed {
            if let Some(p) = pos {
                if let Some(idx) = bench_at(layout, p) {
                    if let Some(u) = self.game.player.borrow().bench.get(&idx).cloned().flatten() {
                        self.pinned = Some(u);
                    }
                } else if let Some(cell) = cell_at(layout, p) {
                    if let Some(u) = self.game.board.borrow().cell_unit(cell) {
                        self.pinned = Some(u);
                    }
                }
            }
            return;
        }

        if pressed {
            if let Some(p) = pos {
                if self.game.phase == PvEPhase::Preparation {
                    // Begin a potential drag on an own unit (bench or board).
                    let mut started: Option<DragState> = None;
                    if let Some(idx) = bench_at(layout, p) {
                        if let Some(u) = self.game.player.borrow().bench.get(&idx).cloned().flatten() {
                            self.game.selected = Some(Selection::Bench(idx));
                            started = Some(DragState {
                                origin: p,
                                current: p,
                                active: false,
                                unit: u,
                            });
                        }
                    } else if let Some(cell) = cell_at(layout, p) {
                        let own = self
                            .game
                            .board
                            .borrow()
                            .cell_unit(cell)
                            .map(|u| u.borrow().team == Team::TEAM_2)
                            .unwrap_or(false);
                        if own {
                            if let Some(u) = self.game.board.borrow().cell_unit(cell) {
                                self.game.selected = Some(Selection::Board(cell));
                                started = Some(DragState {
                                    origin: p,
                                    current: p,
                                    active: false,
                                    unit: u,
                                });
                            }
                        }
                    }
                    self.drag = started;
                }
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
                // This press already consumed the click to clear the pin.
                self.swallow_release = false;
                self.drag = None;
                return;
            }
            if let Some(d) = self.drag.take() {
                if d.active {
                    // Drop resolution: shop (sell) → bench → board cell.
                    let drop_pt = pos.unwrap_or(d.current);
                    if self.shop_rect.map(|r| r.contains(drop_pt)).unwrap_or(false) {
                        self.game.sell_selected();
                    } else if let Some(idx) = bench_at(layout, drop_pt) {
                        self.game.move_selected_to_bench(idx);
                    } else if let Some(cell) = cell_at(layout, drop_pt) {
                        self.game.move_selected_to_board(cell);
                    }
                    // Dropped nowhere: keep the selection (acts like a click-select).
                } else {
                    self.route_click(layout, d.origin);
                }
            } else if let Some(p) = pos {
                // Press was not on a draggable own unit: plain click routing.
                self.route_click(layout, p);
            }
        }
    }
}

/// C# DrawUnitWithLevelBorder: circle radius 0.45 * CellRadius, border color by level.
fn level_border_color(level: i32) -> egui::Color32 {
    match level {
        1 => egui::Color32::from_rgb(205, 127, 50),
        2 => egui::Color32::from_rgb(192, 192, 192),
        3 => egui::Color32::from_rgb(212, 175, 55),
        _ => egui::Color32::from_rgb(170, 220, 255),
    }
}

fn team_color(team: Team) -> egui::Color32 {
    // C# TeamColors: viewer (TEAM_2 in PvE) blue, opponent red.
    if team == Team::TEAM_1 {
        egui::Color32::from_rgb(220, 100, 100)
    } else {
        egui::Color32::from_rgb(60, 140, 220)
    }
}

/// Immediate custom tooltip box at the pointer (flipped at screen edges).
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

fn equipped_item_types(unit: &microautochess::UnitRef) -> Vec<microautochess::items::ItemType> {
    unit.borrow()
        .equipped_items
        .iter()
        .map(|i| i.borrow().item_type)
        .collect()
}

/// If `pointer` is over one of `unit`'s displayed item icons, return that
/// item type. Center is located by searching the layout (board, bench,
/// enemy bench) for the unit.
fn unit_item_hover(
    layout: &Layout,
    u: &microautochess::UnitRef,
    board: &microautochess::BoardRef,
    player: &microautochess::PlayerRef,
    enemy: &microautochess::PlayerRef,
    pointer: egui::Pos2,
) -> Option<microautochess::items::ItemType> {
    let items = equipped_item_types(u);
    if items.is_empty() {
        return None;
    }
    let same = |a: &microautochess::UnitRef| std::rc::Rc::ptr_eq(a, u);
    let center = layout
        .centers
        .iter()
        .find(|(cell, _, _)| board.borrow().cell_unit(*cell).map(|f| same(&f)).unwrap_or(false))
        .map(|(_, c, _)| *c)
        .or_else(|| {
            layout.bench_rects.iter().find_map(|(idx, rect)| {
                let found = player.borrow().bench.get(idx).cloned().flatten();
                if found.map(|f| same(&f)).unwrap_or(false) {
                    Some(rect.center())
                } else {
                    None
                }
            })
        })
        .or_else(|| {
            layout.enemy_bench_rects.iter().find_map(|(idx, rect)| {
                let found = enemy.borrow().bench.get(idx).cloned().flatten();
                if found.map(|f| same(&f)).unwrap_or(false) {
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

fn draw_unit_circle(painter: &egui::Painter, center: egui::Pos2, cell_radius: f32, unit: &microautochess::UnitRef) {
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
    painter.circle_filled(center, r, team_color(team));
    let border_t = (cell_radius * 0.08).max(2.0);
    painter.circle_stroke(center, r, egui::Stroke::new(border_t, level_border_color(level)));
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        sym,
        egui::FontId::proportional((r * 1.1).max(9.0)),
        egui::Color32::WHITE,
    );
    // Item icons below the circle (hoverable — see unit_item_hover).
    for (rect, it) in unit_item_icon_rects(center, cell_radius, items.len()).iter().zip(items.iter()) {
        microautochess::icons::draw_item_icon(painter, *rect, *it);
    }
    draw_item_stack_badge(painter, center, cell_radius, unit);
}

/// Largest active item stack count on a unit; None when no item has stacked.
fn item_stack_count(unit: &microautochess::UnitRef) -> Option<i32> {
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
    unit: &microautochess::UnitRef,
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

fn draw_unit_bars(
    painter: &egui::Painter,
    center: egui::Pos2,
    cell_radius: f32,
    unit: &microautochess::UnitRef,
) {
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

/// True while planned renderable actions are still in flight at `frame`.
fn pending_renderable_anims(engine: &microautochess::combat::CombatEngine, frame: f64) -> bool {
    use microautochess::types::CombatAction;
    engine.action_queue.iter().any(|a| {
        (a.resolution_frame as f64) > frame
            && matches!(a.action_type, CombatAction::MOVE | CombatAction::ATTACK | CombatAction::CAST_SPELL)
    })
}

impl UiApp {
    fn floater_rand(&mut self) -> f64 {
        self.floater_rng = self.floater_rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((self.floater_rng >> 11) as f64) / ((1u64 << 53) as f64)
    }

    /// Spawn floating damage numbers from new combat events (C# HandleDamageEvent).
    fn consume_combat_events(&mut self, layout: &Layout) {
        // Snapshot spawn data first: the engine log borrow must be released
        // before mutating self (floaters/rng).
        let pending: (Vec<(Pos, String, (u8, u8, u8), bool)>, Vec<(Pos, f32, f64, (u8, u8, u8))>) = {
            let Some(engine) = &self.game.engine else {
                self.consumed_log = 0;
                return;
            };
            let params = self.game.params().clone();
            let log = engine.combat_log.borrow();
            if log.len() < self.consumed_log {
                self.consumed_log = 0;
            }
            let mut out = Vec::new();
            let mut aoe_out: Vec<(Pos, f32, f64, (u8, u8, u8))> = Vec::new();
            for ev in &log[self.consumed_log..] {
                // AoE rings on spell resolution (configured per spell visual).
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
            self.consumed_log = log.len();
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

    /// Collect per-frame animations from the engine's planned-action queue
    /// (C# CollectAnimationsFromEngine): moving units (interpolated), basic
    /// attacks (tip travelling attacker→target), spell projectiles
    /// (configured per spell `visual.projectile`, like C# ProjectileRenderCallback).
    /// Animation frame: live interpolation while running; once the engine
    /// is over, a local clock keeps advancing so in-flight actions play out
    /// instead of freezing/flickering on the static engine frame.
    fn anim_frame_for(&mut self, engine_frame: i32, is_over: bool) -> f64 {
        let entry = self.anim_clock.get_or_insert((engine_frame, 0.0));
        if entry.0 != engine_frame {
            *entry = (engine_frame, 0.0);
        }
        if is_over {
            entry.1 += self.last_dt * self.game.fps;
            engine_frame as f64 + entry.1
        } else {
            engine_frame as f64 + self.game.sim_progress()
        }
    }

    fn finishing_pending(&self) -> bool {
        let Some(engine) = &self.game.engine else { return false };
        if !engine.is_over() {
            return false;
        }
        let frame = match &self.anim_clock {
            Some((f, o)) if *f == engine.frame_number => engine.frame_number as f64 + o,
            _ => engine.frame_number as f64,
        };
        pending_renderable_anims(engine, frame)
    }

    fn collect_animations(
        &self,
        layout: &Layout,
        frame: f64,
    ) -> (
        std::collections::HashMap<usize, (microautochess::UnitRef, egui::Pos2)>,
        Vec<(egui::Pos2, egui::Pos2, f64, Team)>,
        Vec<(egui::Pos2, egui::Pos2, f64, [u8; 3])>,
    ) {
        use microautochess::types::CombatAction;
        let mut moves = std::collections::HashMap::new();
        let mut attacks: Vec<(egui::Pos2, egui::Pos2, f64, Team)> = Vec::new();
        let mut spells: Vec<(egui::Pos2, egui::Pos2, f64, [u8; 3])> = Vec::new();
        let Some(engine) = &self.game.engine else {
            return (moves, attacks, spells);
        };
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
                                std::rc::Rc::as_ptr(&a.unit) as usize,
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

    /// Right-panel damage charts (C# DrawDamageCharts): Done/Taken/Mitigated
    /// tabs, per-team columns, stacked physical/magical/true segments.
    fn draw_damage_meters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (i, label) in ["Done", "Taken", "Mitigated"].iter().enumerate() {
                if ui.selectable_label(self.meter_tab == i, *label).clicked() {
                    self.meter_tab = i;
                }
            }
        });
        let stats = self.game.current_damage_stats();
        let data = stats.for_tab(self.meter_tab);
        if data.is_empty() {
            ui.label(egui::RichText::new("No data").color(egui::Color32::from_gray(160)));
            return;
        }
        let phys_col = egui::Color32::from_rgb(220, 80, 80);
        let mag_col = egui::Color32::from_rgb(80, 140, 220);
        let true_col = egui::Color32::from_rgb(220, 220, 220);
        for (team, title) in [(Team::TEAM_1, "Team 1"), (Team::TEAM_2, "Team 2")] {
            ui.label(egui::RichText::new(title).color(team_color(team)).strong());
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
            let max_total = entries
                .iter()
                .map(|e| e.1 + e.2 + e.3)
                .fold(1.0f64, f64::max);
            for (sym, p, m, t) in entries {
                let total = p + m + t;
                ui.horizontal(|ui| {
                    ui.label(sym);
                    let bar_w = (ui.available_width() - 44.0).max(10.0);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(bar_w, 14.0), egui::Sense::hover());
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
    }
}

impl eframe::App for UiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.predicted_dt);
        self.last_dt = dt as f64;
        self.game.update(dt as f64);
        for f in &mut self.floaters {
            f.age += dt as f64;
        }
        self.floaters.retain(|f| f.age < f.duration);
        for f in &mut self.aoe_fx {
            f.age += dt as f64;
        }
        self.aoe_fx.retain(|f| f.age < f.duration);
        // Combat finished (possibly inside game.update this frame): let
        // in-flight planned animations play out on the local clock first;
        // only clear transient effects once drained.
        if self.game.phase != PvEPhase::Combat {
            if self.finishing_pending() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            } else {
                self.floaters.clear();
                self.aoe_fx.clear();
                // Saturate (don't reset to None): recreating the clock next
                // render would replay the finishing animations in a loop
                // (visible on the GameWon path where the engine stays over).
                if let Some(entry) = &mut self.anim_clock {
                    entry.1 = f64::INFINITY;
                }
            }
        }
        // C#: left-click while a tooltip is pinned closes it and consumes
        // the click (action buttons stay locked for that click).
        let (left_pressed_now, secondary_now) = ctx.input(|i| {
            (i.pointer.primary_pressed(), i.pointer.secondary_pressed())
        });
        let locked_this_frame = self.pinned.is_some();
        if locked_this_frame && left_pressed_now && !secondary_now {
            self.pinned = None;
            self.swallow_release = true;
        }
        if self.game.phase == PvEPhase::Combat && !self.game.paused {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        let board_size = self.game.board.borrow().size;
        let bench_size = self.game.board.borrow().bench_size;

        // No top bar: the C# PvE window is a bare canvas too. Budget/
        // level texts live in the bottom shop stack and Start/Pause +
        // speed controls at the bottom-right, as in C#.

        egui::TopBottomPanel::bottom("shop_bar")
            .exact_height(160.0)
            .resizable(false)
            .show(ctx, |ui| {
            self.shop_rect = Some(ui.available_rect_before_wrap());
            ui.horizontal(|ui| {
                // C# DrawShopPanel texts left of the spawn row: Gold (here the
                // PvE budget) above, Lv/level text below.
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Gold: {}", self.game.manager.player_budget))
                            .color(egui::Color32::from_rgb(255, 215, 0))
                            .size(15.0),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "Level {}/{}",
                            self.game.manager.current_round() + 1,
                            self.game.manager.num_rounds()
                        ))
                        .color(egui::Color32::from_rgb(180, 220, 255))
                        .size(13.0),
                    );
                });
                if self.game.phase == PvEPhase::Preparation {
                    // C# spawn buttons are CellRadius*2.5 wide × CellRadius*2.0
                    // high (GetSpawnButtonRect) with name/cost/trait lines.
                    let btn_size = egui::vec2(self.cell_radius * 2.5, self.cell_radius * 2.0);
                    // Align the shop group centred on the board (C# centres
                    // the spawn row on the board area).
                    let spacing = ui.spacing().item_spacing.x;
                    let spawn_types = self.game.spawn_types();
                    let spawn_count = spawn_types.len().max(1) as f32;
                    let total_w = btn_size.x * spawn_count
                        + spacing * spawn_count
                        + btn_size.x * 0.7;
                    let desired_left = self.board_center_x - total_w / 2.0;
                    let cur_x = ui.cursor().min.x;
                    if desired_left > cur_x {
                        ui.add_space(desired_left - cur_x);
                    }
                    for ut in spawn_types {
                        let cost = self.game.spawn_cost(ut);
                        let enabled = self.game.can_buy(ut);
                        let traits: Vec<String> = microautochess::unit::Unit::get_traits(
                            ut,
                            Some(self.game.params()),
                        )
                        .iter()
                        .map(|t| {
                            self.game
                                .params()
                                .trait_definitions
                                .get(t)
                                .map(|d| d.name.clone())
                                .unwrap_or_else(|| format!("{t:?}"))
                        })
                        .collect();
                        let label = format!(
                            "{}\n{}g\n{}",
                            self.game.params().unit_name(&ut),
                            cost,
                            traits.join("\n")
                        );
                        if ui
                            .add_enabled(enabled && !locked_this_frame, egui::Button::new(label).min_size(btn_size))
                            .clicked()
                        {
                            self.game.buy(ut);
                        }
                    }
                    let has_selection = self.game.selected.is_some();
                    if ui
                        .add_enabled(
                            has_selection && !locked_this_frame,
                            egui::Button::new("Sell selected").min_size(egui::vec2(btn_size.x * 0.7, btn_size.y)),
                        )
                        .clicked()
                    {
                        self.game.sell_selected();
                    }
                } else {
                    ui.label(match self.game.phase {
                        PvEPhase::Combat => "Combat in progress…",
                        PvEPhase::GameWon => "Victory!",
                        _ => "",
                    });
                }
                // C# bottom-right controls: Engine FPS text, X2/X0.5 speed
                // buttons, and the Start/Pause button (Start begins combat
                // from preparation and resumes when paused).
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fps_raw = format!("{:.2}", self.game.fps);
                    let fps_text = fps_raw.trim_end_matches('0').trim_end_matches('.');
                    ui.label(
                        egui::RichText::new(format!("Engine FPS: {fps_text}"))
                            .color(egui::Color32::from_rgb(240, 240, 160)),
                    );
                    match self.game.phase {
                        PvEPhase::Preparation => {
                            if ui
                                .add_enabled(!locked_this_frame, egui::Button::new("Start"))
                                .clicked()
                            {
                                self.game.start_combat();
                            }
                        }
                        PvEPhase::Combat => {
                            if ui
                                .add_enabled(
                                    !locked_this_frame,
                                    egui::Button::new(if self.game.paused { "Start" } else { "Pause" }),
                                )
                                .clicked()
                            {
                                self.game.toggle_pause();
                            }
                        }
                        PvEPhase::GameWon => {
                            if ui
                                .add_enabled(!locked_this_frame, egui::Button::new("Play Again"))
                                .clicked()
                            {
                                self.pinned = None;
                                self.game.restart();
                            }
                        }
                    }
                    if ui.add_enabled(!locked_this_frame, egui::Button::new("X0.5 SPEED")).clicked() {
                        self.game.speed_down();
                    }
                    if ui.add_enabled(!locked_this_frame, egui::Button::new("X2 SPEED")).clicked() {
                        self.game.speed_up();
                    }
                });
            });
            ui.label(self.game.last_message.clone());
        });

        // Left trait panel (C# DrawTraitPanel position): enemy snapshot
        // during combat, your traits during preparation.
        egui::SidePanel::left("traits")
            .exact_width(165.0)
            .resizable(false)
            .show(ctx, |ui| {
                let params = self.game.params().clone();
                if self.game.phase == PvEPhase::Combat {
                    let s = self.game.enemy_traits();
                    draw_trait_section(ui, "", &s, &params);
                } else {
                    let s = self.game.player_traits();
                    draw_trait_section(ui, "", &s, &params);
                }
            });

        // Right inspector panel: pinned unit detail (replaces the damage
        // meters while pinned, like C# DrawPinnedTooltipInPanel) or meters.
        egui::SidePanel::right("inspector")
            .exact_width(300.0)
            .resizable(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(unit) = self.pinned.clone() {
                        let d = self.game.unit_detail(&unit);
                        ui.horizontal(|ui| {
                            ui.heading(self.game.params().unit_name(&d.unit_type).to_string());
                            ui.label(format!("Lv{} {:?}", d.level, d.rarity));
                        });
                        if !d.trait_names.is_empty() {
                            // Trait glyphs replace the name list; hover a
                            // glyph for its name.
                            ui.horizontal(|ui| {
                                for (t, n) in microautochess::unit::Unit::get_traits(d.unit_type, Some(self.game.params()))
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
                        egui::Grid::new("unit_stats").num_columns(4).show(ui, |ui| {
                            ui.label(format!("ATK: {}", d.attack as i32));
                            ui.label(format!("SP: {}", spell_power_bonus_percent(d.spell_power)));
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
                                            .get_definition(Some(&self.game.params()));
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
                                        draw_pointer_tooltip(ui.ctx(), "pve_pinned_item_tip", lines);
                                    }
                                }
                            });
                        }
                        ui.add_space(6.0);
                        if ui.button("Close (or left-click board)").clicked() {
                            self.pinned = None;
                        }
                    } else {
                        self.draw_damage_meters(ui);
                    }
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let avail = ui.available_rect_before_wrap();
            let layout = compute_layout(avail, board_size, bench_size);
            self.cell_radius = layout.cell_radius;
            {
                let min_cx = layout.centers.iter().map(|c| c.1.x).fold(f32::INFINITY, f32::min);
                let max_cx = layout.centers.iter().map(|c| c.1.x).fold(f32::NEG_INFINITY, f32::max);
                self.board_center_x = (min_cx + max_cx) / 2.0;
            }
            self.handle_pointer(&layout, ctx);
            self.consume_combat_events(&layout);

            let painter = ui.painter();
            // Planned-action animations for this frame (C# CollectAnimationsFromEngine),
            // kept playing on the local clock after the engine finishes until drained.
            let (anim_moves, attack_anims, spell_projectiles) = {
                let engine_state = self.game.engine.as_ref().map(|e| (e.frame_number, e.is_over()));
                match engine_state {
                    Some((ef, over)) if self.game.phase == PvEPhase::Combat || over => {
                        let frame = self.anim_frame_for(ef, over);
                        self.collect_animations(&layout, frame)
                    }
                    _ => Default::default(),
                }
            };
            // While dragging, tint the player's initial zone (C#
            // HighlightPlayerInitialZone) so valid drops are visible.
            let drag_zone: std::collections::HashSet<Pos> =
                if self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                    self.game.board.borrow().get_initial_positions(Team::TEAM_2).into_iter().collect()
                } else {
                    Default::default()
                };
            // Pass 1: all board cells.
            for (pos, center, radius) in &layout.centers {
                // No planned-destination highlight: cells stay uniform while
                // units move (C# never lights planned cells either). The unit
                // itself is drawn as a circle in the cell centre (below).
                let fill = egui::Color32::from_rgb(38, 40, 48);
                // Hexagon points.
                let pts: Vec<egui::Pos2> = (0..6)
                    .map(|i| {
                        let ang = (60.0 * i as f32 - 30.0).to_radians();
                        *center + egui::vec2(ang.cos(), ang.sin()) * (*radius * 0.92)
                    })
                    .collect();
                let selected = matches!(self.game.selected, Some(Selection::Board(p)) if p == *pos);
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
            }
            // Pass 2: units (with their hoverable item icons) on top of all
            // board cells, so icons are never covered by neighbouring cells.
            for (pos, center, radius) in &layout.centers {
                let board = self.game.board.borrow();
                let unit = board.cell_unit(*pos);
                drop(board);
                if let Some(u) = &unit {
                    let is_moving = anim_moves.contains_key(&(std::rc::Rc::as_ptr(u) as usize));
                    if !is_moving {
                        draw_unit_circle(&painter, *center, *radius, u);
                        if self.game.phase == PvEPhase::Combat {
                            draw_unit_bars(&painter, *center, *radius, u);
                        }
                    }
                }
            }
            // Moving units at interpolated positions (C# movingMap).
            for (_, (u, interp)) in &anim_moves {
                draw_unit_circle(&painter, *interp, layout.cell_radius, u);
                if self.game.phase == PvEPhase::Combat {
                    draw_unit_bars(&painter, *interp, layout.cell_radius, u);
                }
            }
            // Basic-attack travelling tips (C# DrawAttackAndProjectiles).
            for (from, cur, t, team) in &attack_anims {
                let width = (layout.cell_radius * 0.12 * (1.0 - *t as f32) + 1.0).max(1.0);
                painter.line_segment([*from, *cur], egui::Stroke::new(width, team_color(*team)));
                painter.circle_filled(
                    *cur,
                    (layout.cell_radius * 0.08).max(2.0),
                    egui::Color32::WHITE,
                );
            }
            // Spell projectiles with glow (colors configured per spell visual).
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
            // AoE rings expanding from spell resolutions (C# DrawAoEAnimations).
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
            // Enemy bench row (read-only, top).
            for (idx, rect) in &layout.enemy_bench_rects {
                let unit = self.game.enemy.borrow().bench.get(idx).cloned().flatten();
                painter.rect_filled(*rect, 6.0, egui::Color32::from_rgb(30, 32, 38));
                painter.rect(
                    *rect,
                    6.0,
                    egui::Color32::TRANSPARENT,
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(90)),
                    egui::StrokeKind::Middle,
                );
                if let Some(u) = &unit {
                    draw_unit_circle(&painter, rect.center(), layout.cell_radius, u);
                }
            }
            // Bench slots.
            for (idx, rect) in &layout.bench_rects {
                let unit = self.game.player.borrow().bench.get(idx).cloned().flatten();
                let selected = matches!(self.game.selected, Some(Selection::Bench(i)) if i == *idx);
                let fill = egui::Color32::from_rgb(30, 32, 38);
                let stroke = if selected {
                    egui::Stroke::new(3.0f32, egui::Color32::YELLOW)
                } else {
                    egui::Stroke::new(1.0f32, egui::Color32::from_gray(90))
                };
                painter.rect_filled(*rect, 6.0, fill);
                painter.rect(*rect, 6.0, egui::Color32::TRANSPARENT, stroke, egui::StrokeKind::Middle);
                if let Some(u) = &unit {
                    draw_unit_circle(&painter, rect.center(), self.cell_radius, u);
                }
            }
            // Floating damage/heal numbers (C# DrawFloatingTexts).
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
            // Hover tooltip (C# DrawHoverTooltip): condensed unit info at
            // the pointer when not dragging and nothing is pinned.
            if self.pinned.is_none() && !self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                    let hover_unit = if let Some(idx) = bench_at(&layout, pointer) {
                        self.game.player.borrow().bench.get(&idx).cloned().flatten()
                    } else if let Some(idx) = layout
                        .enemy_bench_rects
                        .iter()
                        .find(|(_, r)| r.contains(pointer))
                        .map(|(i, _)| *i)
                    {
                        self.game.enemy.borrow().bench.get(&idx).cloned().flatten()
                    } else if let Some(cell) = cell_at(&layout, pointer) {
                        self.game.board.borrow().cell_unit(cell)
                    } else {
                        None
                    };
                    if let Some(u) = hover_unit {
                        // Hovering an item icon under the unit shows that
                        // item instead of the condensed unit tooltip.
                        let item_hover = unit_item_hover(
                            &layout,
                            &u,
                            &self.game.board,
                            &self.game.player,
                            &self.game.enemy,
                            pointer,
                        );
                        if let Some(it) = item_hover {
                            let params = u.borrow().params.clone();
                            let def = microautochess::items::Item::new(it).get_definition(Some(&*params));
                            let mut lines = vec![(def.name.clone(), egui::Color32::from_rgb(255, 215, 0))];
                            if !def.description.is_empty() {
                                lines.push((def.description.clone(), egui::Color32::from_rgb(220, 220, 220)));
                            }
                            for l in microautochess::items::describe_special_effects(&def) {
                                lines.push((l, egui::Color32::from_rgb(170, 200, 230)));
                            }
                            draw_pointer_tooltip(ctx, "pve_unit_item_tip", lines);
                        } else {
                        let d = self.game.unit_detail(&u);
                        let mut lines: Vec<String> = vec![self.game.params().unit_name(&d.unit_type).to_string()];
                        if !d.trait_names.is_empty() {
                            lines.push(d.trait_names.join(", "));
                        }
                        lines.push(format!(
                            "HP: {}/{}  Mana: {}/{}",
                            d.current_health as i32, d.max_health as i32, d.current_mana as i32, d.max_mana as i32
                        ));
                        lines.push(format!(
                            "ATK {}  AS {:.2}  SP {}  RNG {}",
                            d.attack as i32, d.attack_speed, spell_power_bonus_percent(d.spell_power), d.range_base as i32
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
                            egui::Id::new("hover_tip"),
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
                            } else if i == 1 && !d.trait_names.is_empty() {
                                (egui::Color32::from_rgb(180, 200, 220), 11.0)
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
            }
            // Drag ghost + hover highlight (foreground layer: visible even
            // when the pointer is over the bottom shop panel).
            if self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                let d = self.drag.as_ref().unwrap();
                let fg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("drag_ghost"),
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
                // Same renderer as static units (fill, level border, symbol,
                // item dots) so the ghost matches the resting appearance.
                draw_unit_circle(&fg, d.current, self.cell_radius, &d.unit);
            }
            if self.game.phase == PvEPhase::GameWon {
                painter.rect_filled(avail, 8.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 160));
                painter.text(
                    avail.center(),
                    egui::Align2::CENTER_CENTER,
                    "VICTORY!\nAll levels cleared",
                    egui::FontId::proportional(42.0),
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
    fn pve_units_return_after_lost_combat() {
        // Regression: after a lost combat, player units were re-placed at
        // combat-end positions colliding with the freshly placed enemy
        // formation and silently lost. They must return to prep placements.
        let mut game = PvEGame::new();
        // Mixed types so star-up merging doesn't confound the restore check.
        for (ut, pos) in [
            (microautochess::types::UnitType::new("WARRIOR"), (1, 4)),
            (microautochess::types::UnitType::new("ARCHER"), (3, 5)),
            (microautochess::types::UnitType::new("TANK"), (5, 4)),
        ] {
            let u = microautochess::unit::Unit::new(
                ut,
                microautochess::types::UnitRarity::COMMON,
                Team::TEAM_2,
                game.params().clone(),
            );
            u.borrow_mut().position = Some(pos);
            game.player.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
            game.board.borrow_mut().place_board_unit(&u, pos);
        }
        game.start_combat();
        let mut iters = 0;
        while game.phase == PvEPhase::Combat && iters < 10000 {
            game.update(0.1);
            iters += 1;
        }
        assert_eq!(game.phase, PvEPhase::Preparation, "lost level 1 retries in prep: {}", game.last_message);
        let (roster_n, bench_n, board_team2) = {
            let pb = game.player.borrow();
            let board_team2 = game.board.borrow().get_units_by_team(Team::TEAM_2).len();
            (pb.units_on_board.values().flatten().count(), pb.bench.values().filter(|u| u.is_some()).count(), board_team2)
        };
        assert_eq!(roster_n + bench_n, 3, "all 3 player units must survive the round transition");
        assert_eq!(board_team2, 3, "all 3 player units must be back on the board in prep");
    }

    #[test]
    fn layout_centers_spread_across_board_area() {
        let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
        let layout = compute_layout(avail, (7, 8), 9);
        assert_eq!(layout.centers.len(), 56);
        // Every center is distinct (regression: centers used to be computed
        // without the scale factor and all stacked within ~15px).
        let mut pts: Vec<(i32, i32)> = layout
            .centers
            .iter()
            .map(|(_, c, _)| (c.x as i32, c.y as i32))
            .collect();
        pts.sort();
        pts.dedup();
        assert_eq!(pts.len(), 56, "cell centers must be distinct");
        let min_x = layout.centers.iter().map(|c| c.1.x).fold(f32::INFINITY, f32::min);
        let max_x = layout.centers.iter().map(|c| c.1.x).fold(f32::NEG_INFINITY, f32::max);
        let min_y = layout.centers.iter().map(|c| c.1.y).fold(f32::INFINITY, f32::min);
        let max_y = layout.centers.iter().map(|c| c.1.y).fold(f32::NEG_INFINITY, f32::max);
        assert!(max_x - min_x > 400.0, "board width spread too small: {}", max_x - min_x);
        assert!(max_y - min_y > 250.0, "board height spread too small: {}", max_y - min_y);
        assert!(layout.cell_radius > 20.0);
        // Bench slots match C# GetBenchCellCenter/GetBenchCellCorners:
        // columns spaced 1.5R from the board left origin, square side
        // 2*(R/sqrt(2)) ≈ 1.414R, centre 0.5R + 1.5R*Height below row 0.
        assert_eq!(layout.bench_rects.len(), 9);
        let c00 = layout.centers.iter().find(|(p, _, _)| *p == (0, 0)).unwrap().1;
        for (i, (_, rect)) in layout.bench_rects.iter().enumerate() {
            assert!((rect.width() - layout.cell_radius * std::f32::consts::SQRT_2).abs() < 0.01);
            assert!((rect.center().x - (c00.x + i as f32 * 1.5 * layout.cell_radius)).abs() < 0.01);
            assert!((rect.center().y - (c00.y + layout.cell_radius * (0.5 + 1.5 * 8.0))).abs() < 0.01);
            assert!(rect.max.y <= avail.max.y + 1.0);
        }
        // Enemy bench (top, read-only): same columns, centre 2R above row 0.
        assert_eq!(layout.enemy_bench_rects.len(), 9);
        for (i, (_, rect)) in layout.enemy_bench_rects.iter().enumerate() {
            assert!((rect.center().x - (c00.x + i as f32 * 1.5 * layout.cell_radius)).abs() < 0.01);
            assert!((rect.center().y - (c00.y - layout.cell_radius * 2.0)).abs() < 0.01);
            assert!(rect.min.y >= avail.min.y - 0.01);
        }
    }

    #[test]
    fn cell_at_respects_hex_boundaries_at_midline() {
        let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
        let layout = compute_layout(avail, (7, 8), 9);
        let center_of = |pos: Pos| {
            layout
                .centers
                .iter()
                .find(|(p, _, _)| *p == pos)
                .map(|(_, c, _)| *c)
                .unwrap()
        };
        // Exact centers resolve to their own cells on both sides of the
        // enemy/player midline (rows 3 | 4).
        assert_eq!(cell_at(&layout, center_of((3, 3))), Some((3, 3)));
        assert_eq!(cell_at(&layout, center_of((3, 4))), Some((3, 4)));
        // Along the center line to the neighbouring row, the shared hexagon
        // edge is crossed at 50%: 40% toward (3,3) is still inside (3,4)'s
        // hexagon (own half), 60% is inside (3,3)'s (enemy half).
        let c34 = center_of((3, 4));
        let c33 = center_of((3, 3));
        let probe_own = c34 + (c33 - c34) * 0.40;
        assert_eq!(cell_at(&layout, probe_own), Some((3, 4)), "own-half boundary point misclassified");
        let probe_enemy = c34 + (c33 - c34) * 0.60;
        assert_eq!(cell_at(&layout, probe_enemy), Some((3, 3)), "enemy-half boundary point misclassified");
        // Bench slots resolve as bench, not board cells.
        let bench_center = layout.bench_rects[0].1.center();
        assert_eq!(bench_at(&layout, bench_center), Some(0));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 820.0])
            .with_min_inner_size([640.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MicroAutoChess — PvE (Rust)",
        options,
        Box::new(|_cc| {
            Ok(Box::new(UiApp {
                game: PvEGame::new(),
                cell_radius: 36.0,
                anim_clock: None,
                last_dt: 0.0,
                board_center_x: 0.0,
                drag: None,
                shop_rect: None,
                pinned: None,
                swallow_release: false,
                meter_tab: 0,
                floaters: Vec::new(),
                aoe_fx: Vec::new(),
                consumed_log: 0,
                floater_rng: 0x9E3779B97F4A7C15,
            }))
        }),
    )
}
