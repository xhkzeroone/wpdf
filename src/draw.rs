//! Line icons of the reader that w11ui does not have, and its icon buttons (the same sizes as
//! the other w11ui apps: 32 × 30 in the toolbar, 28 × 24 in the status bar).

use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2};
use w11ui::tokens as tk;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PIcon {
    ZoomIn,
    ZoomOut,
    /// Two arrows apart between two lines: fit the page's width.
    FitWidth,
    /// A page in four corners: the whole page.
    FitPage,
    Actual,
    Fullscreen,
    /// Corners pointing in: leave full screen.
    ExitFullscreen,
    /// Page up / down.
    ChevronUp,
    ChevronDown,
    /// A panel with three small pages: the thumbnails.
    Pages,
    /// A floppy disk.
    Save,
    /// A floppy disk with a pencil.
    SaveAs,
    /// A field with a text cursor: highlight the form fields.
    Form,
    /// The PDF document icon (start page, tabs).
    Pdf,
    /// A padlock: the document wants a password.
    Lock,
    /// A triangle with "!": the document could not be opened.
    Warning,
    /// A globe: the language.
    Globe,
    W(w11ui::icons::Icon),
}

fn at(r: Rect) -> impl Fn(f32, f32) -> Pos2 {
    move |x, y| pos2(r.min.x + x * r.width(), r.min.y + y * r.height())
}

fn stroke(r: Rect, c: Color32) -> Stroke {
    Stroke::new(tk::icon_stroke(r.width()).min(1.35), c)
}

fn ring(r: Rect, cx: f32, cy: f32, rad: f32) -> Vec<Pos2> {
    let a = at(r);
    (0..=28)
        .map(|i| {
            let t = std::f32::consts::TAU * i as f32 / 28.0;
            a(cx + rad * t.cos(), cy + rad * t.sin())
        })
        .collect()
}

fn floppy(p: &egui::Painter, r: Rect, s: Stroke, accent: Stroke) {
    let a = at(r);
    p.add(Shape::closed_line(
        vec![
            a(0.1, 0.1),
            a(0.74, 0.1),
            a(0.9, 0.26),
            a(0.9, 0.9),
            a(0.1, 0.9),
        ],
        s,
    ));
    // the label and the shutter
    p.add(Shape::line(
        vec![a(0.3, 0.1), a(0.3, 0.34), a(0.66, 0.34), a(0.66, 0.1)],
        accent,
    ));
    p.rect_stroke(
        Rect::from_min_max(a(0.28, 0.56), a(0.72, 0.9)),
        1.0,
        s,
        egui::StrokeKind::Middle,
    );
}

pub fn paint(p: &egui::Painter, r: Rect, icon: PIcon, c: Color32) {
    paint_two(p, r, icon, c, c);
}

/// `c`: the main stroke; `b`: the part painted blue in two tones.
fn paint_two(p: &egui::Painter, r: Rect, icon: PIcon, c: Color32, b: Color32) {
    let s = stroke(r, c);
    let sb = stroke(r, b);
    let a = at(r);
    match icon {
        PIcon::ZoomIn | PIcon::ZoomOut => {
            p.add(Shape::closed_line(ring(r, 0.42, 0.42, 0.32), s));
            p.line_segment([a(0.66, 0.66), a(0.94, 0.94)], Stroke::new(1.8, c));
            p.line_segment([a(0.27, 0.42), a(0.57, 0.42)], sb);
            if icon == PIcon::ZoomIn {
                p.line_segment([a(0.42, 0.27), a(0.42, 0.57)], sb);
            }
        }
        PIcon::FitWidth => {
            p.line_segment([a(0.06, 0.12), a(0.06, 0.88)], s);
            p.line_segment([a(0.94, 0.12), a(0.94, 0.88)], s);
            p.line_segment([a(0.2, 0.5), a(0.8, 0.5)], sb);
            p.add(Shape::line(
                vec![a(0.36, 0.34), a(0.2, 0.5), a(0.36, 0.66)],
                sb,
            ));
            p.add(Shape::line(
                vec![a(0.64, 0.34), a(0.8, 0.5), a(0.64, 0.66)],
                sb,
            ));
        }
        PIcon::FitPage => {
            for (x, y, dx, dy) in [
                (0.06, 0.06, 1.0, 1.0),
                (0.94, 0.06, -1.0, 1.0),
                (0.06, 0.94, 1.0, -1.0),
                (0.94, 0.94, -1.0, -1.0),
            ] {
                p.add(Shape::line(
                    vec![a(x, y + dy * 0.26), a(x, y), a(x + dx * 0.26, y)],
                    s,
                ));
            }
            p.rect_stroke(
                Rect::from_min_max(a(0.32, 0.24), a(0.68, 0.76)),
                1.5,
                sb,
                egui::StrokeKind::Middle,
            );
        }
        PIcon::Actual => {
            p.rect_stroke(
                Rect::from_min_max(a(0.02, 0.14), a(0.98, 0.86)),
                2.0,
                s,
                egui::StrokeKind::Middle,
            );
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "1:1",
                egui::FontId::proportional(r.height() * 0.5),
                b,
            );
        }
        PIcon::Fullscreen | PIcon::ExitFullscreen => {
            let out = icon == PIcon::Fullscreen;
            for (x, y, dx, dy) in [
                (0.08, 0.08, 1.0, 1.0),
                (0.92, 0.08, -1.0, 1.0),
                (0.08, 0.92, 1.0, -1.0),
                (0.92, 0.92, -1.0, -1.0),
            ] {
                let (cx, cy) = if out {
                    (x, y)
                } else {
                    (x + dx * 0.3, y + dy * 0.3)
                };
                let k = if out { 1.0 } else { -1.0 };
                p.add(Shape::line(
                    vec![
                        a(cx, cy + k * dy * 0.28),
                        a(cx, cy),
                        a(cx + k * dx * 0.28, cy),
                    ],
                    s,
                ));
            }
        }
        PIcon::ChevronUp => {
            p.add(Shape::line(
                vec![a(0.16, 0.64), a(0.5, 0.30), a(0.84, 0.64)],
                Stroke::new(1.6, c),
            ));
        }
        PIcon::ChevronDown => {
            p.add(Shape::line(
                vec![a(0.16, 0.36), a(0.5, 0.70), a(0.84, 0.36)],
                Stroke::new(1.6, c),
            ));
        }
        PIcon::Pages => {
            p.rect_stroke(
                Rect::from_min_max(a(0.04, 0.1), a(0.96, 0.9)),
                2.0,
                s,
                egui::StrokeKind::Middle,
            );
            p.line_segment([a(0.38, 0.1), a(0.38, 0.9)], s);
            for y in [0.2, 0.42, 0.64] {
                p.rect_stroke(
                    Rect::from_min_max(a(0.14, y), a(0.28, y + 0.16)),
                    1.0,
                    sb,
                    egui::StrokeKind::Middle,
                );
            }
        }
        PIcon::Save => floppy(p, r, s, sb),
        PIcon::SaveAs => {
            let small = Rect::from_min_max(a(0.0, 0.0), a(0.78, 0.78));
            floppy(p, small, s, s);
            p.add(Shape::closed_line(
                vec![
                    a(0.5, 1.0),
                    a(0.52, 0.86),
                    a(0.84, 0.54),
                    a(0.98, 0.68),
                    a(0.66, 1.0),
                ],
                sb,
            ));
        }
        PIcon::Form => {
            p.rect_stroke(
                Rect::from_min_max(a(0.04, 0.26), a(0.96, 0.74)),
                2.0,
                s,
                egui::StrokeKind::Middle,
            );
            // a text cursor (I-beam) inside the field
            p.line_segment([a(0.3, 0.36), a(0.3, 0.64)], sb);
            p.line_segment([a(0.22, 0.36), a(0.38, 0.36)], sb);
            p.line_segment([a(0.22, 0.64), a(0.38, 0.64)], sb);
            p.line_segment([a(0.5, 0.5), a(0.8, 0.5)], s);
        }
        PIcon::Pdf => {
            p.add(Shape::closed_line(
                vec![
                    a(0.18, 0.04),
                    a(0.62, 0.04),
                    a(0.84, 0.26),
                    a(0.84, 0.96),
                    a(0.18, 0.96),
                ],
                s,
            ));
            p.add(Shape::line(
                vec![a(0.62, 0.04), a(0.62, 0.26), a(0.84, 0.26)],
                s,
            ));
            p.line_segment([a(0.32, 0.56), a(0.7, 0.56)], sb);
            p.line_segment([a(0.32, 0.74), a(0.58, 0.74)], sb);
        }
        PIcon::Lock => {
            p.rect_stroke(
                Rect::from_min_max(a(0.16, 0.44), a(0.84, 0.94)),
                2.0,
                s,
                egui::StrokeKind::Middle,
            );
            let arc: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                    a(0.5 + 0.22 * t.cos(), 0.3 + 0.22 * t.sin())
                })
                .collect();
            let mut line = vec![a(0.28, 0.44)];
            line.extend(arc);
            line.push(a(0.72, 0.44));
            p.add(Shape::line(line, s));
            p.line_segment([a(0.5, 0.62), a(0.5, 0.76)], sb);
        }
        PIcon::Warning => {
            p.add(Shape::closed_line(
                vec![a(0.5, 0.06), a(0.96, 0.9), a(0.04, 0.9)],
                s,
            ));
            p.line_segment([a(0.5, 0.36), a(0.5, 0.62)], sb);
            p.circle_filled(a(0.5, 0.75), r.width() * 0.04, b);
        }
        PIcon::Globe => {
            p.add(Shape::closed_line(ring(r, 0.5, 0.5, 0.44), s));
            p.add(Shape::closed_line(
                (0..=28)
                    .map(|i| {
                        let t = std::f32::consts::TAU * i as f32 / 28.0;
                        a(0.5 + 0.18 * t.cos(), 0.5 + 0.44 * t.sin())
                    })
                    .collect(),
                sb,
            ));
            p.line_segment([a(0.06, 0.5), a(0.94, 0.5)], s);
        }
        // two tones of the w11ui icons go through `paint_color`
        PIcon::W(i) => w11ui::icons::paint(p, r, i, c),
    }
}

/// Two tones like the tool bars of Windows 11 (as `w11ui::icons::paint_color`): the main
/// stroke in `c`, one part in blue. A disabled button is painted with [`paint`].
pub fn paint_color(p: &egui::Painter, r: Rect, icon: PIcon, c: Color32, dark: bool) {
    match icon {
        PIcon::W(i) => w11ui::icons::paint_color(p, r, i, c, dark),
        _ => paint_two(p, r, icon, c, w11ui::icons::tone_blue(dark)),
    }
}

fn icon_in(ui: &Ui, rect: Rect, icon: PIcon) {
    let v = ui.visuals();
    let ir = Rect::from_center_size(rect.center(), vec2(tk::ICON_MD, tk::ICON_MD));
    if ui.is_enabled() {
        paint_color(ui.painter(), ir, icon, v.text_color(), v.dark_mode);
    } else {
        paint(ui.painter(), ir, icon, tk::colors(v).text_disabled);
    }
}

/// Icon button of the toolbar: 32 × 30, icon 16, Subtle ground, radius 6; on =
/// `subtle_selected` (grey, as every toggled button of the w11ui apps), focus ring.
pub fn button(ui: &mut Ui, icon: PIcon, tip: &str, active: bool) -> Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(tk::ICON_BUTTON_W, tk::CONTROL_H), Sense::click());
    if ui.is_rect_visible(rect) {
        if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, active) {
            ui.painter().rect_filled(rect, tk::RADIUS_MD, f);
        }
        if resp.has_focus() {
            tk::paint_focus(ui, rect, tk::RADIUS_MD);
        }
        icon_in(ui, rect, icon);
    }
    resp.on_hover_text(tip)
}

/// Icon button of the status bar (shared look of every w11ui app): 28 × 24, icon 16, radius 4.
pub fn status_button(ui: &mut Ui, icon: PIcon, tip: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, tk::CONTROL_H_COMPACT), Sense::click());
    if ui.is_rect_visible(rect) {
        if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, active) {
            ui.painter().rect_filled(rect, tk::RADIUS_SM, f);
        }
        if resp.has_focus() {
            tk::paint_focus(ui, rect, tk::RADIUS_SM);
        }
        icon_in(ui, rect, icon);
    }
    resp.on_hover_text(tip)
}

/// Text button of the toolbar (as `w11ui::icons::text_button`): icon 16 and its name, 30 high,
/// Subtle ground, radius 6.
pub fn text_button(ui: &mut Ui, icon: PIcon, text: &str) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, ui.visuals().text_color());
    let w = tk::SPACE_8 + tk::ICON_MD + tk::SPACE_8 + galley.size().x + tk::SPACE_8 + 2.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, tk::CONTROL_H), Sense::click());
    if ui.is_rect_visible(rect) {
        if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
            ui.painter().rect_filled(rect, tk::RADIUS_MD, f);
        }
        if resp.has_focus() {
            tk::paint_focus(ui, rect, tk::RADIUS_MD);
        }
        let ir = Rect::from_center_size(
            egui::pos2(rect.min.x + tk::SPACE_8 + tk::ICON_MD / 2.0, rect.center().y),
            vec2(tk::ICON_MD, tk::ICON_MD),
        );
        icon_in(ui, ir, icon);
        let col = if ui.is_enabled() { ui.visuals().text_color() } else { tk::colors(ui.visuals()).text_disabled };
        ui.painter().galley(
            egui::pos2(ir.max.x + tk::SPACE_8, rect.center().y - galley.size().y / 2.0),
            galley,
            col,
        );
    }
    resp
}

/// Between two groups of buttons: 4, a 1 × 16 line, 4.
pub fn separator(ui: &mut Ui) {
    ui.add_space(tk::SPACE_4);
    tk::vsep(ui);
    ui.add_space(tk::SPACE_4);
}

/// A menu row with one of these icons (two tones, one tone when off), as `ctxmenu::item`.
pub fn menu_row(
    ui: &mut Ui,
    icon: Option<PIcon>,
    label: &str,
    keys: &str,
    enabled: bool,
) -> Response {
    match icon {
        Some(i) => {
            let paint_fn = move |ui: &Ui, r: Rect, c: Color32| {
                if enabled {
                    paint_color(ui.painter(), r, i, c, ui.visuals().dark_mode)
                } else {
                    paint(ui.painter(), r, i, c)
                }
            };
            w11ui::ctxmenu::row(ui, Some(&paint_fn), label, keys, enabled, false, false)
        }
        None => w11ui::ctxmenu::row(ui, None, label, keys, enabled, false, false),
    }
}
