//! Original painter-drawn glyph icons for traits and items.
//!
//! These are simple geometric shapes drawn with egui primitives — sword,
//! vest, cloak, belt, bow and rod for the six basic components (combined
//! items compose the two component glyphs side by side), and shield,
//! crossed blades, target, rune diamond, claw slashes and flame for the
//! six default traits (config-defined traits fall back to a generic rune
//! glyph and deterministic palette color). Aimed to be representative at a
//! glance in list rows; names/details stay available in hover tooltips.

use eframe::egui;

use crate::items::{basic_item_types, get_recipe, ItemType};
use crate::traits::TraitType;

const TILE_BG: egui::Color32 = egui::Color32::from_rgb(24, 24, 30);
const TILE_EDGE: egui::Color32 = egui::Color32::from_gray(140);

/// Split an item into its component glyphs: basics return `(self, None)`,
/// combined items return their recipe pair (equal for doubles).
pub fn item_components(item: ItemType) -> (ItemType, Option<ItemType>) {
    if basic_item_types().contains(&item) {
        return (item, None);
    }
    for a in basic_item_types() {
        for b in basic_item_types() {
            if get_recipe(a, b) == Some(item) {
                return (a, Some(b));
            }
        }
    }
    (item, None)
}

/// Resolve an inventory name (DTO) back to its item type. Observation
/// inventories carry item type keys (e.g. `WARRIORS_BLADE`), but display names
/// and symbols are accepted too.
pub fn item_type_for_name(name: &str, params: &crate::params::GameParams) -> Option<ItemType> {
    params
        .item_definitions
        .iter()
        .find(|(it, d)| it.as_str() == name || d.name == name || d.symbol == name)
        .map(|(it, _)| *it)
        .or_else(|| {
            crate::items::registry_definitions()
                .iter()
                .find(|(it, d)| it.as_str() == name || d.name == name || d.symbol == name)
                .map(|(it, _)| *it)
        })
}

fn shade(c: egui::Color32, f: f32) -> egui::Color32 {
    let [r, g, b, a] = c.to_array();
    egui::Color32::from_rgba_unmultiplied(
        (r as f32 * f) as u8,
        (g as f32 * f) as u8,
        (b as f32 * f) as u8,
        a,
    )
}

fn lighten(c: egui::Color32, f: f32) -> egui::Color32 {
    let [r, g, b, a] = c.to_array();
    let mix = |v: u8| (v as f32 + (255.0 - v as f32) * f) as u8;
    egui::Color32::from_rgba_unmultiplied(mix(r), mix(g), mix(b), a)
}

fn rel(rect: egui::Rect, x: f32, y: f32) -> egui::Pos2 {
    egui::pos2(rect.min.x + rect.width() * x, rect.min.y + rect.height() * y)
}

fn line(p: &egui::Painter, a: egui::Pos2, b: egui::Pos2, w: f32, c: egui::Color32) {
    p.line_segment([a, b], egui::Stroke::new(w, c));
}

fn poly(p: &egui::Painter, pts: &[egui::Pos2], fill: egui::Color32) {
    p.add(egui::Shape::convex_polygon(pts.to_vec(), fill, egui::Stroke::NONE));
}

/// Trait identity color (mirrors the UI row bars). Unknown/config-defined
/// trait keys receive a deterministic palette color derived from the key.
pub fn trait_color(t: TraitType) -> egui::Color32 {
    match t.as_str() {
        "BULWARK" => egui::Color32::from_rgb(180, 140, 60),
        "QUICKBLADE" => egui::Color32::from_rgb(200, 80, 80),
        "FARSHOT" => egui::Color32::from_rgb(100, 180, 60),
        "SPELLWEAVE" => egui::Color32::from_rgb(140, 100, 220),
        "VITALITY" => egui::Color32::from_rgb(80, 170, 80),
        "AEGIS_AURA" => egui::Color32::from_rgb(80, 160, 200),
        _ => {
            let palette = [
                egui::Color32::from_rgb(180, 120, 80),
                egui::Color32::from_rgb(190, 90, 140),
                egui::Color32::from_rgb(90, 150, 180),
                egui::Color32::from_rgb(150, 170, 70),
                egui::Color32::from_rgb(170, 110, 200),
                egui::Color32::from_rgb(200, 150, 70),
            ];
            let mut hash: u32 = 2_166_136_261;
            for b in t.as_str().bytes() {
                hash ^= b as u32;
                hash = hash.wrapping_mul(16_777_619);
            }
            palette[(hash as usize) % palette.len()]
        }
    }
}

/// Draw the trait glyph for `t` inside `rect`; dimmed when not active.
/// Built-in traits keep their dedicated glyphs; config-defined traits use a
/// generic rune-diamond glyph.
pub fn draw_trait_icon(p: &egui::Painter, rect: egui::Rect, t: TraitType, active: bool) {
    let base = trait_color(t);
    let c = if active { base } else { shade(base, 0.5) };
    let s = rect.width().min(rect.height());
    let w = (s * 0.11).max(1.5);
    match t.as_str() {
        "BULWARK" => {
            // Shield: rimmed outline, shaded inner plate, centre ridge.
            poly(
                p,
                &[
                    rel(rect, 0.22, 0.10),
                    rel(rect, 0.78, 0.10),
                    rel(rect, 0.80, 0.50),
                    rel(rect, 0.50, 0.92),
                    rel(rect, 0.20, 0.50),
                ],
                c,
            );
            poly(
                p,
                &[
                    rel(rect, 0.33, 0.24),
                    rel(rect, 0.67, 0.24),
                    rel(rect, 0.68, 0.50),
                    rel(rect, 0.50, 0.76),
                    rel(rect, 0.32, 0.50),
                ],
                shade(c, 0.55),
            );
            line(p, rel(rect, 0.5, 0.24), rel(rect, 0.5, 0.72), w * 0.8, lighten(c, 0.4));
        }
        "QUICKBLADE" => {
            // Crossed blades with guards and pommel dots.
            line(p, rel(rect, 0.16, 0.12), rel(rect, 0.70, 0.66), w * 1.3, c);
            line(p, rel(rect, 0.84, 0.12), rel(rect, 0.30, 0.66), w * 1.3, c);
            line(p, rel(rect, 0.58, 0.54), rel(rect, 0.82, 0.78), w, lighten(c, 0.35));
            line(p, rel(rect, 0.42, 0.54), rel(rect, 0.18, 0.78), w, lighten(c, 0.35));
            line(p, rel(rect, 0.70, 0.66), rel(rect, 0.78, 0.82), w * 1.4, shade(c, 0.6));
            line(p, rel(rect, 0.30, 0.66), rel(rect, 0.22, 0.82), w * 1.4, shade(c, 0.6));
            p.circle_filled(rel(rect, 0.79, 0.84), s * 0.06, c);
            p.circle_filled(rel(rect, 0.21, 0.84), s * 0.06, c);
        }
        "FARSHOT" => {
            // Target rings with an arrow through the middle.
            let ctr = rel(rect, 0.44, 0.44);
            p.circle_stroke(ctr, s * 0.34, egui::Stroke::new(w, c));
            p.circle_stroke(ctr, s * 0.20, egui::Stroke::new(w, c));
            p.circle_filled(ctr, s * 0.065, c);
            line(p, rel(rect, 0.12, 0.88), rel(rect, 0.56, 0.40), w * 1.2, shade(c, 0.65));
            poly(
                p,
                &[rel(rect, 0.62, 0.34), rel(rect, 0.48, 0.36), rel(rect, 0.54, 0.50)],
                c,
            );
            line(p, rel(rect, 0.14, 0.88), rel(rect, 0.12, 0.68), w, c);
            line(p, rel(rect, 0.14, 0.88), rel(rect, 0.34, 0.89), w, c);
        }
        "SPELLWEAVE" => {
            // Rune diamond: outer lozenge, filled inner lozenge, hub dot.
            poly(
                p,
                &[
                    rel(rect, 0.50, 0.06),
                    rel(rect, 0.88, 0.50),
                    rel(rect, 0.50, 0.94),
                    rel(rect, 0.12, 0.50),
                ],
                shade(c, 0.35),
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    rel(rect, 0.50, 0.06),
                    rel(rect, 0.88, 0.50),
                    rel(rect, 0.50, 0.94),
                    rel(rect, 0.12, 0.50),
                ],
                egui::Color32::TRANSPARENT,
                egui::Stroke::new(w * 1.2, c),
            ));
            poly(
                p,
                &[
                    rel(rect, 0.50, 0.28),
                    rel(rect, 0.70, 0.50),
                    rel(rect, 0.50, 0.72),
                    rel(rect, 0.30, 0.50),
                ],
                c,
            );
            p.circle_filled(rel(rect, 0.5, 0.5), s * 0.05, egui::Color32::from_rgb(30, 30, 35));
        }
        "VITALITY" => {
            // Three claw slashes.
            let slashes: [(f32, f32, f32); 3] =
                [(0.18, 0.14, 0.82), (0.38, 0.22, 0.86), (0.58, 0.30, 0.78)];
            for (x, y0, y1) in slashes {
                let top = rel(rect, x + 0.12, y0);
                let mid = rel(rect, x + 0.20, (y0 + y1) / 2.0);
                let bot = rel(rect, x + 0.06, y1);
                line(p, top, mid, w * 1.3, c);
                line(p, mid, bot, w * 1.3, c);
            }
        }
        "AEGIS_AURA" => {
            // Flame teardrop with a lighter inner flame.
            poly(
                p,
                &[
                    rel(rect, 0.54, 0.04),
                    rel(rect, 0.66, 0.30),
                    rel(rect, 0.82, 0.56),
                    rel(rect, 0.74, 0.82),
                    rel(rect, 0.52, 0.94),
                    rel(rect, 0.30, 0.82),
                    rel(rect, 0.22, 0.56),
                    rel(rect, 0.38, 0.30),
                ],
                c,
            );
            poly(
                p,
                &[
                    rel(rect, 0.52, 0.42),
                    rel(rect, 0.64, 0.62),
                    rel(rect, 0.60, 0.82),
                    rel(rect, 0.52, 0.88),
                    rel(rect, 0.44, 0.82),
                    rel(rect, 0.40, 0.62),
                ],
                lighten(c, 0.5),
            );
            p.circle_filled(rel(rect, 0.52, 0.74), s * 0.055, egui::Color32::WHITE);
        }
        _ => {
            // Generic config-defined trait glyph: rune diamond with center dot.
            poly(
                p,
                &[
                    rel(rect, 0.50, 0.12),
                    rel(rect, 0.82, 0.50),
                    rel(rect, 0.50, 0.88),
                    rel(rect, 0.18, 0.50),
                ],
                shade(c, 0.35),
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    rel(rect, 0.50, 0.12),
                    rel(rect, 0.82, 0.50),
                    rel(rect, 0.50, 0.88),
                    rel(rect, 0.18, 0.50),
                ],
                egui::Color32::TRANSPARENT,
                egui::Stroke::new(w, c),
            ));
            poly(
                p,
                &[
                    rel(rect, 0.50, 0.30),
                    rel(rect, 0.68, 0.50),
                    rel(rect, 0.50, 0.70),
                    rel(rect, 0.32, 0.50),
                ],
                c,
            );
        }
    }
}

fn draw_component(p: &egui::Painter, rect: egui::Rect, item: ItemType) {
    let s = rect.width().min(rect.height());
    let w = (s * 0.10).max(1.2);
    let glyph = crate::params::default_params()
        .item_definitions
        .get(&item)
        .map(|d| d.glyph.clone())
        .unwrap_or_default();
    match glyph.as_str() {
        "SWORD" => {
            let steel = egui::Color32::from_rgb(200, 210, 225);
            let gold = egui::Color32::from_rgb(216, 178, 90);
            poly(
                p,
                &[
                    rel(rect, 0.86, 0.08),
                    rel(rect, 0.40, 0.54),
                    rel(rect, 0.30, 0.64),
                    rel(rect, 0.62, 0.30),
                ],
                steel,
            );
            line(p, rel(rect, 0.82, 0.12), rel(rect, 0.36, 0.60), w * 0.5, egui::Color32::WHITE);
            line(p, rel(rect, 0.20, 0.54), rel(rect, 0.40, 0.74), w * 1.3, gold);
            line(
                p,
                rel(rect, 0.30, 0.64),
                rel(rect, 0.17, 0.79),
                w * 1.6,
                egui::Color32::from_rgb(120, 85, 50),
            );
            p.circle_filled(rel(rect, 0.14, 0.83), s * 0.09, gold);
        }
        "VEST" => {
            let body = egui::Color32::from_rgb(95, 125, 165);
            poly(
                p,
                &[
                    rel(rect, 0.28, 0.16),
                    rel(rect, 0.72, 0.16),
                    rel(rect, 0.82, 0.86),
                    rel(rect, 0.18, 0.86),
                ],
                body,
            );
            // Neck opening (tile-colored notch) over the top edge.
            poly(
                p,
                &[rel(rect, 0.40, 0.14), rel(rect, 0.60, 0.14), rel(rect, 0.50, 0.42)],
                TILE_BG,
            );
            let link = egui::Color32::from_rgb(190, 205, 225);
            for y in [0.50f32, 0.64, 0.78] {
                for x in [0.32f32, 0.50, 0.68] {
                    p.circle_stroke(rel(rect, x, y), s * 0.055, egui::Stroke::new(w * 0.8, link));
                }
            }
        }
        "CLOAK" => {
            let cape = egui::Color32::from_rgb(110, 100, 185);
            poly(
                p,
                &[
                    rel(rect, 0.50, 0.08),
                    rel(rect, 0.76, 0.34),
                    rel(rect, 0.88, 0.88),
                    rel(rect, 0.12, 0.88),
                    rel(rect, 0.24, 0.34),
                ],
                cape,
            );
            p.circle_filled(rel(rect, 0.5, 0.34), s * 0.13, TILE_BG);
            let gold = egui::Color32::from_rgb(216, 178, 90);
            line(p, rel(rect, 0.50, 0.50), rel(rect, 0.36, 0.42), w * 0.7, gold);
            line(p, rel(rect, 0.50, 0.50), rel(rect, 0.64, 0.42), w * 0.7, gold);
            p.circle_filled(rel(rect, 0.5, 0.51), s * 0.07, gold);
            line(
                p,
                rel(rect, 0.20, 0.80),
                rel(rect, 0.80, 0.80),
                w * 0.8,
                lighten(cape, 0.35),
            );
        }
        "BELT" => {
            let band = egui::Rect::from_min_max(rel(rect, 0.06, 0.34), rel(rect, 0.94, 0.66));
            p.rect_filled(band, 3.0, egui::Color32::from_rgb(145, 100, 55));
            let gold = egui::Color32::from_rgb(216, 178, 90);
            let buckle = egui::Rect::from_min_max(rel(rect, 0.36, 0.30), rel(rect, 0.62, 0.70));
            p.rect(
                buckle,
                2.0,
                egui::Color32::TRANSPARENT,
                egui::Stroke::new(w * 1.2, gold),
                egui::StrokeKind::Middle,
            );
            line(p, rel(rect, 0.49, 0.36), rel(rect, 0.49, 0.64), w * 0.9, gold);
            for x in [0.70f32, 0.80, 0.89] {
                p.circle_filled(rel(rect, x, 0.5), s * 0.035, egui::Color32::from_rgb(40, 26, 14));
            }
            line(
                p,
                rel(rect, 0.10, 0.40),
                rel(rect, 0.90, 0.40),
                w * 0.5,
                egui::Color32::from_rgb(190, 150, 100),
            );
        }
        "BOW" => {
            let wood = egui::Color32::from_rgb(175, 125, 75);
            // Bow limb: quadratic curve bowing left between the tips.
            let tip_a = rel(rect, 0.40, 0.06);
            let tip_b = rel(rect, 0.40, 0.94);
            let ctrl = rel(rect, 0.10, 0.50);
            let mut prev = tip_a;
            for i in 1..=10 {
                let t = i as f32 / 10.0;
                let x = (1.0 - t) * (1.0 - t) * tip_a.x + 2.0 * (1.0 - t) * t * ctrl.x + t * t * tip_b.x;
                let y = (1.0 - t) * (1.0 - t) * tip_a.y + 2.0 * (1.0 - t) * t * ctrl.y + t * t * tip_b.y;
                let pt = egui::pos2(x, y);
                line(p, prev, pt, w * 1.2, wood);
                prev = pt;
            }
            line(p, tip_a, tip_b, w * 0.6, egui::Color32::from_rgb(215, 215, 220));
            let gold = egui::Color32::from_rgb(216, 178, 90);
            p.circle_filled(tip_a, s * 0.05, gold);
            p.circle_filled(tip_b, s * 0.05, gold);
            // Arrow across the middle.
            let mid = rel(rect, 0.40, 0.50);
            let tail = rel(rect, 0.44, 0.50);
            line(
                p,
                tail,
                rel(rect, 0.82, 0.50),
                w,
                egui::Color32::from_rgb(120, 85, 50),
            );
            poly(
                p,
                &[
                    rel(rect, 0.90, 0.50),
                    rel(rect, 0.74, 0.40),
                    rel(rect, 0.74, 0.60),
                ],
                egui::Color32::from_rgb(200, 210, 225),
            );
            line(p, mid, rel(rect, 0.30, 0.38), w * 0.8, egui::Color32::from_rgb(220, 180, 120));
            line(p, mid, rel(rect, 0.30, 0.62), w * 0.8, egui::Color32::from_rgb(220, 180, 120));
        }
        "ROD" => {
            line(
                p,
                rel(rect, 0.18, 0.88),
                rel(rect, 0.60, 0.40),
                w * 1.8,
                egui::Color32::from_rgb(95, 70, 140),
            );
            let orb = rel(rect, 0.68, 0.30);
            p.circle_filled(orb, s * 0.19, egui::Color32::from_rgb(175, 125, 255));
            p.circle_stroke(
                orb,
                s * 0.19,
                egui::Stroke::new(w * 0.7, egui::Color32::from_rgb(210, 190, 255)),
            );
            p.circle_filled(
                rel(rect, 0.62, 0.23),
                s * 0.06,
                egui::Color32::from_white_alpha(190),
            );
            p.circle_filled(
                rel(rect, 0.15, 0.90),
                s * 0.07,
                egui::Color32::from_rgb(216, 178, 90),
            );
            for (x, y) in [(0.88f32, 0.14f32), (0.50, 0.10), (0.86, 0.46)] {
                p.circle_filled(rel(rect, x, y), s * 0.035, egui::Color32::from_rgb(216, 178, 90));
            }
        }
        "GLOVES" => {
            // Pair of fists with wrist cuffs.
            let leather = egui::Color32::from_rgb(176, 96, 64);
            let cuff = egui::Color32::from_rgb(120, 85, 50);
            for cx in [0.32f32, 0.68] {
                let cuff_rect = egui::Rect::from_min_max(
                    rel(rect, cx - 0.14, 0.60),
                    rel(rect, cx + 0.14, 0.84),
                );
                p.rect_filled(cuff_rect, 2.0, cuff);
                p.circle_filled(rel(rect, cx, 0.42), s * 0.16, leather);
                p.circle_filled(rel(rect, cx + if cx < 0.5 { 0.15 } else { -0.15 }, 0.50), s * 0.07, leather);
            }
        }
        "TEAR" => {
            // Mana droplet with a highlight.
            let drop = egui::Color32::from_rgb(90, 180, 230);
            poly(
                p,
                &[
                    rel(rect, 0.50, 0.08),
                    rel(rect, 0.72, 0.42),
                    rel(rect, 0.78, 0.68),
                    rel(rect, 0.62, 0.88),
                    rel(rect, 0.38, 0.88),
                    rel(rect, 0.22, 0.68),
                    rel(rect, 0.28, 0.42),
                ],
                drop,
            );
            p.circle_filled(
                rel(rect, 0.40, 0.58),
                s * 0.08,
                egui::Color32::from_white_alpha(190),
            );
            p.circle_filled(rel(rect, 0.55, 0.72), s * 0.05, lighten(drop, 0.45));
        }
        _ => {}
    }
}

/// Draw an item icon tile in `rect`: a dark rounded tile holding the
/// component glyph, or two glyphs side by side (with a divider) for
/// combined items.
pub fn draw_item_icon(p: &egui::Painter, rect: egui::Rect, item: ItemType) {
    p.rect_filled(rect, 4.0, TILE_BG);
    p.rect(
        rect,
        4.0,
        egui::Color32::TRANSPARENT,
        egui::Stroke::new(1.0f32, TILE_EDGE),
        egui::StrokeKind::Middle,
    );
    let inset = 2.0f32;
    let inner = rect.shrink(inset);
    match item_components(item) {
        (a, None) => draw_component(p, inner, a),
        (a, Some(b)) => {
            let mid_x = (inner.min.x + inner.max.x) / 2.0;
            let left = egui::Rect::from_min_max(inner.min, egui::pos2(mid_x, inner.max.y));
            let right = egui::Rect::from_min_max(egui::pos2(mid_x, inner.min.y), inner.max);
            line(
                p,
                egui::pos2(mid_x, inner.min.y + inner.height() * 0.15),
                egui::pos2(mid_x, inner.max.y - inner.height() * 0.15),
                1.0,
                egui::Color32::from_gray(110),
            );
            draw_component(p, left, a);
            draw_component(p, right, b);
        }
    }
}

#[cfg(test)]
mod tests;
