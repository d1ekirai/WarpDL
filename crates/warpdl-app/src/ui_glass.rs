use eframe::egui::{
    self, pos2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Stroke, Vec2,
};
use std::collections::VecDeque;

pub const BG_BLACK: Color32 = Color32::from_rgb(8, 8, 9);
pub const WHITE: Color32 = Color32::WHITE;
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(245, 245, 247);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(166, 166, 174);
pub const TEXT_DIM: Color32 = Color32::from_rgb(114, 114, 122);

pub fn glass_sidebar() -> Color32 { Color32::from_rgba_unmultiplied(12, 12, 14, 198) }
pub fn glass_card_fill() -> Color32 { Color32::from_rgba_unmultiplied(18, 18, 21, 194) }
pub fn glass_inner() -> Color32 { Color32::from_rgba_unmultiplied(10, 10, 12, 206) }
pub fn glass_border() -> Color32 { Color32::from_rgba_unmultiplied(255, 255, 255, 20) }
pub fn glass_specular() -> Color32 { Color32::from_rgba_unmultiplied(255, 255, 255, 22) }

const APP_ICON_PNG_BYTES: &[u8] = include_bytes!("../assets/app_icon.png");
pub const APPLE_SF_FONT_BYTES: &[u8] = include_bytes!("../assets/SFProUI.ttf");

pub fn load_bg_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let w = 480usize;
    let h = 300usize;
    let mut rgba = vec![0u8; w * h * 4];
    let mut seed: u32 = 0x9E37_79B9;

    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        for x in 0..w {
            let u = x as f32 / (w - 1) as f32;

            let diag = (1.0 - (u * 0.45 + v * 0.55)).clamp(0.0, 1.0);
            let base = 6.0 + diag * diag * 38.0;
            let dx = u - 0.16;
            let dy = v - 0.12;
            let glow = (-(dx * dx + dy * dy) * 3.6).exp() * 24.0;

            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = ((seed & 0xFF) as f32 / 255.0 - 0.5) * 14.0;

            let luma = (base + glow + noise).clamp(0.0, 255.0).round() as u8;
            let idx = (y * w + x) * 4;
            rgba[idx] = luma;
            rgba[idx + 1] = luma;
            rgba[idx + 2] = luma;
            rgba[idx + 3] = 255;
        }
    }

    let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    Some(ctx.load_texture("bg_bw_grain", color_img, egui::TextureOptions::LINEAR))
}

pub fn load_icon_texture_from_data(
    ctx: &egui::Context,
    icon_data: &egui::IconData,
) -> egui::TextureHandle {
    let size = [icon_data.width as usize, icon_data.height as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, &icon_data.rgba);
    ctx.load_texture("app_icon_tex", color_img, egui::TextureOptions::LINEAR)
}

pub fn load_viewport_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG_BYTES).ok()?.to_rgba8();
    let width = img.width();
    let height = img.height();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

pub fn paint_wallpaper_backdrop(
    painter: &egui::Painter,
    rect: Rect,
    bg_tex: Option<&egui::TextureHandle>,
) {
    painter.rect_filled(rect, 0.0_f32, BG_BLACK);

    if let Some(tex) = bg_tex {
        let tex_size = tex.size_vec2();
        if tex_size.x > 0.0 && tex_size.y > 0.0 && rect.width() > 0.0 && rect.height() > 0.0 {
            let tex_aspect = tex_size.x / tex_size.y;
            let rect_aspect = rect.width() / rect.height();

            let uv = if rect_aspect > tex_aspect {
                let h_uv = tex_aspect / rect_aspect;
                let y0 = (1.0 - h_uv) * 0.5;
                Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h_uv))
            } else {
                let w_uv = rect_aspect / tex_aspect;
                let x0 = (1.0 - w_uv) * 0.5;
                Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w_uv, 1.0))
            };

            painter.image(tex.id(), rect, uv, WHITE);
        }
    }
}

pub fn glass_card<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    radius: u8,
    margin: i8,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let resp = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, glass_border()))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(margin)
        .show(ui, add_contents);

    let rect = resp.response.rect;
    let inset = radius as f32 * 0.65;
    if rect.width() > inset * 2.0 + 10.0 {
        ui.painter().line_segment(
            [
                pos2(rect.left() + inset, rect.top() + 0.5),
                pos2(rect.right() - inset, rect.top() + 0.5),
            ],
            Stroke::new(1.0_f32, glass_specular()),
        );
    }
    resp
}

pub fn sidebar_nav_item(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let width = ui.available_width();
    let height = 34.0_f32;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    let hovered = response.hovered();

    let (fill, border, text_col) = if active {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 130)),
            WHITE,
        )
    } else if hovered {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 12),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
            WHITE,
        )
    } else {
        (Color32::TRANSPARENT, Stroke::NONE, TEXT_MUTED)
    };

    let p = ui.painter();
    p.rect(rect, CornerRadius::same(8), fill, border, egui::StrokeKind::Inside);
    if active {
        let indicator = Rect::from_min_max(
            pos2(rect.left() + 4.0, rect.top() + 8.0),
            pos2(rect.left() + 6.5, rect.bottom() - 8.0),
        );
        p.rect_filled(indicator, 1.5_f32, WHITE);
    }
    p.text(
        pos2(rect.left() + 13.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        text_col,
    );

    response
}

pub fn pill_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    pill_button_with_sense(ui, label, active, egui::Sense::click())
}

pub fn drag_pill_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    pill_button_with_sense(ui, label, false, egui::Sense::drag())
        .on_hover_cursor(egui::CursorIcon::Grab)
}

fn pill_button_with_sense(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    sense: egui::Sense,
) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, WHITE);
    let size = Vec2::new(galley.size().x + 20.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = response.hovered();

    let (fill, border, fg) = if active {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 34),
            Stroke::new(1.1_f32, WHITE),
            WHITE,
        )
    } else if hovered {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 22),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 72)),
            WHITE,
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
            TEXT_MUTED,
        )
    };

    let p = ui.painter();
    p.rect(rect, CornerRadius::same(8), fill, border, egui::StrokeKind::Inside);
    p.galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );

    response
}

pub fn primary_button(ui: &mut egui::Ui, label: &str, min_width: f32) -> egui::Response {
    let font = FontId::proportional(13.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, BG_BLACK);
    let size = Vec2::new((galley.size().x + 26.0).max(min_width), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());

    let fill = if response.is_pointer_button_down_on() {
        Color32::from_rgb(196, 196, 196)
    } else if response.hovered() {
        Color32::from_rgb(230, 230, 230)
    } else {
        WHITE
    };

    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0_f32, WHITE),
        egui::StrokeKind::Inside,
    );
    p.galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        BG_BLACK,
    );
    response
}

pub fn paint_progress_bar(ui: &mut egui::Ui, frac: f32) {
    let width = ui.available_width();
    let height = 12.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    let p = ui.painter();
    let cy = rect.center().y;
    let track = Rect::from_min_max(pos2(rect.left(), cy - 2.5), pos2(rect.right(), cy + 2.5));
    p.rect_filled(track, 2.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28));

    let f = frac.clamp(0.0, 1.0);
    let fill_end = rect.left() + rect.width() * f;
    let fill_rect = Rect::from_min_max(pos2(rect.left(), cy - 2.5), pos2(fill_end, cy + 2.5));
    p.rect_filled(fill_rect, 2.5_f32, WHITE);

    if f > 0.0 && f < 1.0 {
        p.circle_filled(
            pos2(fill_end, cy),
            5.5_f32,
            Color32::from_rgba_unmultiplied(255, 255, 255, 55),
        );
        p.circle_filled(pos2(fill_end, cy), 3.5_f32, WHITE);
    }
}

pub fn paint_speed_bars(ui: &mut egui::Ui, history: &VecDeque<f64>, total_bars: usize) {
    let height = 64.0_f32;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    let p = ui.painter();

    let max_val = history.iter().copied().fold(1_000_000.0_f64, f64::max);
    let slot_w = (rect.width() / total_bars as f32).max(4.0_f32);
    let bar_w = (slot_w * 0.46_f32).clamp(2.5_f32, 6.0_f32);
    let offset = total_bars.saturating_sub(history.len());

    for i in 0..total_bars {
        let x = rect.left() + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
        let bg_bar = Rect::from_min_max(pos2(x, rect.top() + 4.0), pos2(x + bar_w, rect.bottom() - 2.0));
        p.rect_filled(
            bg_bar,
            bar_w * 0.5,
            Color32::from_rgba_unmultiplied(255, 255, 255, 16),
        );

        if i >= offset {
            let val = history[i - offset];
            let ratio = (val / max_val).clamp(0.0, 1.0) as f32;
            let bar_h = ((height - 8.0) * ratio).max(2.0);
            let active_bar = Rect::from_min_max(
                pos2(x, rect.bottom() - 2.0 - bar_h),
                pos2(x + bar_w, rect.bottom() - 2.0),
            );
            let alpha = (115.0 + 140.0 * ratio) as u8;
            p.rect_filled(
                active_bar,
                bar_w * 0.5,
                Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
            );
        }
    }
}

pub fn badge(ui: &mut egui::Ui, text: &str, inverted: bool) {
    let (bg, fg, border) = if inverted {
        (WHITE, BG_BLACK, Stroke::new(1.0_f32, WHITE))
    } else {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 20),
            WHITE,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 55)),
        )
    };
    egui::Frame::new()
        .fill(bg)
        .stroke(border)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).strong().color(fg));
        });
}
