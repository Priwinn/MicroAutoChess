//! Shared `egui::text::LayoutJob` renderer for colored, bold-capable spell descriptions.

use std::sync::Arc;

use eframe::egui;

use crate::spells::{RichSpan, SpanKind};

/// Font family name registered for bold spans (falls back to proportional if no bold font exists).
pub const BOLD_FONT_FAMILY: &str = "bold";

/// Register the `"bold"` font family from a system font file, gracefully falling
/// back to the default proportional font if none of the candidate paths exist.
pub fn install_bold_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    ];
    let mut loaded_bold = false;
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_bold".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            let mut chain = vec!["system_bold".to_owned()];
            if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional) {
                chain.extend(prop.iter().cloned());
            }
            fonts
                .families
                .insert(egui::FontFamily::Name(BOLD_FONT_FAMILY.into()), chain);
            loaded_bold = true;
            break;
        }
    }
    if !loaded_bold {
        let fallback = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(egui::FontFamily::Name(BOLD_FONT_FAMILY.into()), fallback);
    }
    ctx.set_fonts(fonts);
}

/// Semantic RGB color for each spell description span kind.
pub fn span_color(kind: SpanKind) -> egui::Color32 {
    match kind {
        SpanKind::Plain => egui::Color32::from_rgb(230, 230, 230),
        SpanKind::Physical => egui::Color32::from_rgb(240, 100, 90),
        SpanKind::Magic => egui::Color32::from_rgb(90, 215, 240),
        SpanKind::True => egui::Color32::WHITE,
        SpanKind::Heal => egui::Color32::from_rgb(95, 225, 115),
        SpanKind::Buff => egui::Color32::from_rgb(245, 220, 90),
    }
}

/// Build an `egui::text::LayoutJob` from `RichSpan` runs.
pub fn build_layout_job(spans: &[RichSpan], font_size: f32, wrap_width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width.max(40.0);
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let family = if span.bold {
            egui::FontFamily::Name(BOLD_FONT_FAMILY.into())
        } else {
            egui::FontFamily::Proportional
        };
        let format = egui::TextFormat {
            font_id: egui::FontId::new(font_size, family),
            color: span_color(span.kind),
            ..Default::default()
        };
        job.append(&span.text, 0.0, format);
    }
    job
}

/// Render a rich spell description inline inside an `egui::Ui` panel/inspector.
pub fn render_rich_description(ui: &mut egui::Ui, spans: &[RichSpan], font_size: f32) {
    let wrap_w = ui.available_width().max(80.0);
    let job = build_layout_job(spans, font_size, wrap_w);
    ui.label(job);
}

/// Lay out a rich spell description into a measurable `Galley` for foreground tooltips.
pub fn layout_rich_galley(
    ctx: &egui::Context,
    spans: &[RichSpan],
    font_size: f32,
    wrap_width: f32,
) -> Arc<egui::Galley> {
    let job = build_layout_job(spans, font_size, wrap_width);
    ctx.fonts(|f| f.layout_job(job))
}
