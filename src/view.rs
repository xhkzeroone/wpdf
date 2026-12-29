//! The pages of one document, one under the other, and the form fields on them.
//!
//! Pages are rendered by the document's thread at the screen's resolution, only those in view
//! (and one screen around them). Form fields are drawn over the rendered page: a tint shows
//! where they are; a text field opens an editor in place; check boxes and radio buttons toggle
//! on a click or Space; combo and list boxes open a Windows 11 menu with their items. Tab and
//! Shift+Tab go from field to field.

use std::collections::HashMap;

use egui::{
    Color32, CursorIcon, FontId, Id, Key, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2, pos2,
    vec2,
};
use w11ui::tokens as tk;

use crate::doc::{DocHandle, Field, Info, Kind, Msg, Value};

/// Around the pages and between two pages.
const PAD: f32 = tk::INSET_PANE as f32;
const GAP: f32 = tk::SPACE_12;
const MIN_SCALE: f32 = 0.1;
const MAX_SCALE: f32 = 8.0;
/// Zoom levels of Ctrl+ / Ctrl- (screen points per page point).
const STEPS: [f32; 19] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0,
    8.0,
];
/// Points scrolled by the arrow keys.
const LINE: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Zoom {
    FitWidth,
    FitPage,
    Scale(f32),
}

enum ScrollTo {
    /// The top of a page at the top of the view.
    Page(usize),
    /// A rectangle of a page (page points) into view, in the middle when it was out of it.
    Rect(usize, [f32; 4]),
    /// Keep a point of a page under the same place of the view while the zoom changes.
    Anchor { page: usize, pt: Pos2, local: Vec2 },
}

struct Tex {
    tex: TextureHandle,
    version: u64,
    scale: f32,
}

pub struct Editing {
    pub id: i32,
    pub text: String,
    original: String,
    /// The editor gets the keyboard focus on the next frame.
    start: bool,
    pub multiline: bool,
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    /// The query the hits are for.
    pub done: String,
    pub hits: Vec<(usize, [f32; 4])>,
    pub current: Option<usize>,
    version: u64,
    pub busy: bool,
}

pub struct View {
    pub info: Info,
    pub zoom: Zoom,
    /// Screen points per page point, as last laid out.
    pub scale: f32,
    pub current: usize,
    pub modified: bool,
    pub edit: Option<Editing>,
    /// Field with the keyboard focus (not a text field being edited).
    pub focus: Option<i32>,
    /// Combo or list box whose menu is open.
    popup: Option<i32>,
    /// The text editor's widget, by field: it gives the keyboard focus back once closed.
    editor_widget: Option<(i32, Id)>,
    pub search: Search,
    /// The bar that says the document is a form; closed by its ×.
    pub form_bar: bool,
    pages_tex: HashMap<usize, Tex>,
    thumbs: HashMap<usize, Tex>,
    asked: HashMap<(usize, bool), (u32, u64)>,
    versions: Vec<u64>,
    /// Index in `info.fields` of the first field of each page, and one past the last.
    page_fields: Vec<(usize, usize)>,
    scroll_to: Option<ScrollTo>,
    visible: (usize, usize),
    /// Size of the view and scroll offset of the last frame.
    viewport: Rect,
    offset: Vec2,
    /// Own id of the view: the scroll positions of two tabs are not shared.
    uid: u64,
    /// Scroll offset asked for by the keys, applied on the next frame.
    pending_offset: Option<Vec2>,
}

/// Rendered pages are asked for at scales rounded to 1/64.
fn quant(s: f32) -> u32 {
    (s * 64.0).round().max(1.0) as u32
}

impl View {
    pub fn new(info: Info) -> View {
        let n = info.pages.len();
        let form_bar = info.fields.iter().any(Field::editable);
        let mut v = View {
            info,
            // a document opens with its first page whole in the window
            zoom: Zoom::FitPage,
            scale: 1.0,
            current: 0,
            modified: false,
            edit: None,
            focus: None,
            popup: None,
            editor_widget: None,
            search: Search::default(),
            form_bar,
            pages_tex: HashMap::new(),
            thumbs: HashMap::new(),
            asked: HashMap::new(),
            versions: vec![0; n],
            page_fields: vec![],
            scroll_to: None,
            visible: (0, 0),
            viewport: Rect::NOTHING,
            offset: Vec2::ZERO,
            pending_offset: None,
            uid: {
                use std::sync::atomic::{AtomicU64, Ordering};
                static N: AtomicU64 = AtomicU64::new(1);
                N.fetch_add(1, Ordering::Relaxed)
            },
        };
        v.index_fields();
        v
    }

    pub fn pages(&self) -> usize {
        self.info.pages.len()
    }

    pub fn has_fields(&self) -> bool {
        self.info.fields.iter().any(Field::editable)
    }

    fn index_fields(&mut self) {
        let n = self.info.pages.len();
        self.page_fields = vec![(0, 0); n];
        let mut i = 0;
        for p in 0..n {
            let start = i;
            while i < self.info.fields.len() && self.info.fields[i].page == p {
                i += 1;
            }
            self.page_fields[p] = (start, i);
        }
    }

    fn field(&self, id: i32) -> Option<&Field> {
        self.info.fields.iter().find(|f| f.id == id)
    }

    fn field_mut(&mut self, id: i32) -> Option<&mut Field> {
        self.info.fields.iter_mut().find(|f| f.id == id)
    }

    // -----------------------------------------------------------------------------------------
    // Messages from the document

    /// Handles what the document sent; returns the messages that are the window's business.
    pub fn handle(&mut self, ctx: &egui::Context, msgs: Vec<Msg>) -> Vec<Msg> {
        let mut rest = vec![];
        for m in msgs {
            match m {
                Msg::Rendered {
                    page,
                    scale,
                    thumb,
                    version,
                    image,
                } => {
                    if self.versions.get(page) != Some(&version) {
                        continue;
                    }
                    let name = format!("page-{page}-{}", if thumb { "t" } else { "p" });
                    let tex = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                    let t = Tex {
                        tex,
                        version,
                        scale,
                    };
                    if thumb {
                        self.thumbs.insert(page, t);
                    } else {
                        self.pages_tex.insert(page, t);
                    }
                }
                Msg::Fields { fields, pages } => {
                    // the text being typed stays as it is
                    self.info.fields = fields;
                    self.index_fields();
                    for p in pages {
                        if let Some(v) = self.versions.get_mut(p) {
                            *v += 1;
                        }
                    }
                }
                Msg::Found { version, hits } => {
                    if version == self.search.version {
                        self.search.busy = false;
                        let cur = self.current;
                        self.search.current = (!hits.is_empty())
                            .then(|| hits.iter().position(|(p, _)| *p >= cur).unwrap_or(0));
                        self.search.hits = hits;
                        if let Some(i) = self.search.current {
                            let (p, r) = self.search.hits[i];
                            self.scroll_to = Some(ScrollTo::Rect(p, r));
                        }
                    }
                }
                other => rest.push(other),
            }
        }
        rest
    }

    // -----------------------------------------------------------------------------------------
    // Zoom and position

    /// Size of the area the pages are laid out in (the view minus the scroll bar).
    fn scale_for(&self, zoom: Zoom, view: Vec2) -> f32 {
        let max_w = self.info.pages.iter().map(|p| p[0]).fold(1.0, f32::max);
        let s = match zoom {
            Zoom::Scale(s) => s,
            Zoom::FitWidth => (view.x - 2.0 * PAD) / max_w,
            Zoom::FitPage => {
                let p = self
                    .info
                    .pages
                    .get(self.current)
                    .copied()
                    .unwrap_or([612.0, 792.0]);
                ((view.x - 2.0 * PAD) / p[0]).min((view.y - 2.0 * PAD) / p[1])
            }
        };
        s.clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Page rectangles in content coordinates (origin top left of the scrolled content) and
    /// the content's size.
    fn layout(&self, scale: f32, view_w: f32) -> (Vec<Rect>, Vec2) {
        let max_w = self.info.pages.iter().map(|p| p[0]).fold(1.0, f32::max) * scale;
        let w = (max_w + 2.0 * PAD).max(view_w);
        let mut y = PAD;
        let rects: Vec<Rect> = self
            .info
            .pages
            .iter()
            .map(|p| {
                let size = vec2(p[0] * scale, p[1] * scale);
                let r = Rect::from_min_size(pos2(((w - size.x) / 2.0).round(), y), size);
                y += size.y + GAP;
                r
            })
            .collect();
        (rects, vec2(w, y - GAP + PAD))
    }

    fn set_zoom(&mut self, z: Zoom, anchor: Option<Pos2>) {
        // the point under the anchor (pointer or the middle of the view) stays where it is
        let at = anchor.unwrap_or(self.viewport.center());
        let local = at - self.viewport.min;
        let (rects, _) = self.layout(self.scale, self.viewport.width());
        let doc = local + self.offset;
        let page = rects
            .iter()
            .position(|r| doc.y < r.max.y + GAP / 2.0)
            .unwrap_or(rects.len().saturating_sub(1));
        if let Some(r) = rects.get(page) {
            let pt = ((doc - r.min.to_vec2()) / self.scale).to_pos2();
            self.scroll_to = Some(ScrollTo::Anchor { page, pt, local });
        }
        self.zoom = z;
    }

    pub fn zoom_step(&mut self, up: bool, anchor: Option<Pos2>) {
        let s = self.scale;
        let next = if up {
            STEPS
                .iter()
                .copied()
                .find(|z| *z > s * 1.01)
                .unwrap_or(MAX_SCALE)
        } else {
            STEPS
                .iter()
                .rev()
                .copied()
                .find(|z| *z < s * 0.99)
                .unwrap_or(MIN_SCALE)
        };
        self.set_zoom(Zoom::Scale(next), anchor);
    }

    pub fn zoom_to(&mut self, z: Zoom) {
        self.set_zoom(z, None);
        if z == Zoom::FitPage {
            self.scroll_to = Some(ScrollTo::Page(self.current));
        }
    }

    pub fn go_to(&mut self, page: usize) {
        let page = page.min(self.pages().saturating_sub(1));
        self.current = page;
        self.scroll_to = Some(ScrollTo::Page(page));
    }

    // -----------------------------------------------------------------------------------------
    // Search

    pub fn find(&mut self, doc: &DocHandle) {
        let q = self.search.query.trim().to_string();
        if q.is_empty() {
            self.search = Search {
                version: self.search.version + 1,
                ..Search::default()
            };
            return;
        }
        self.search.version += 1;
        self.search.done = q.clone();
        self.search.busy = true;
        doc.find(q, self.search.version);
    }

    /// Next / previous hit; searches first when the query changed.
    pub fn find_step(&mut self, doc: &DocHandle, back: bool) {
        if self.search.done != self.search.query.trim() {
            self.find(doc);
            return;
        }
        let n = self.search.hits.len();
        if n == 0 {
            return;
        }
        let i = match self.search.current {
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None => 0,
        };
        self.search.current = Some(i);
        let (p, r) = self.search.hits[i];
        self.scroll_to = Some(ScrollTo::Rect(p, r));
    }

    // -----------------------------------------------------------------------------------------
    // Form fields

    fn commit_edit(&mut self, doc: &DocHandle) {
        let Some(e) = self.edit.take() else { return };
        if e.text != e.original {
            doc.set_text(e.id, e.text.clone());
            if let Some(f) = self.field_mut(e.id) {
                f.value = Value::Text(e.text);
            }
            self.modified = true;
        }
    }

    /// Give a field the keyboard: a text field opens its editor.
    fn focus_field(&mut self, doc: &DocHandle, id: i32) {
        self.commit_edit(doc);
        self.popup = None;
        let Some(f) = self.field(id).cloned() else {
            return;
        };
        self.scroll_to = Some(ScrollTo::Rect(f.page, f.rect));
        self.current = f.page;
        match (&f.kind, &f.value) {
            (Kind::Text { multiline, .. }, Value::Text(t)) => {
                self.focus = None;
                self.edit = Some(Editing {
                    id,
                    text: t.clone(),
                    original: t.clone(),
                    start: true,
                    multiline: *multiline,
                });
            }
            _ => self.focus = Some(id),
        }
    }

    /// Click or Space on a field that is not a text field.
    fn activate(&mut self, doc: &DocHandle, id: i32) {
        let Some(f) = self.field(id).cloned() else {
            return;
        };
        if !f.editable() {
            return;
        }
        match (&f.kind, &f.value) {
            (Kind::Check, Value::On(on)) => {
                doc.set_on(id, !on);
                if let Some(f) = self.field_mut(id) {
                    f.value = Value::On(!on);
                }
                self.modified = true;
            }
            (Kind::Radio, Value::On(false)) => {
                doc.set_on(id, true);
                // the group's other buttons turn off when the document answers
                if let Some(f) = self.field_mut(id) {
                    f.value = Value::On(true);
                }
                self.modified = true;
            }
            (Kind::Combo { .. } | Kind::List { .. }, _) => {
                self.popup = if self.popup == Some(id) {
                    None
                } else {
                    Some(id)
                };
            }
            _ => {}
        }
    }

    fn choose(&mut self, doc: &DocHandle, id: i32, item: usize, toggle: bool) {
        let Some(f) = self.field(id).cloned() else {
            return;
        };
        let Value::Choice(sel, _) = &f.value else {
            return;
        };
        let new: Vec<usize> = if toggle {
            let mut s = sel.clone();
            match s.iter().position(|i| *i == item) {
                Some(k) => {
                    s.remove(k);
                }
                None => s.push(item),
            }
            s.sort_unstable();
            s
        } else {
            vec![item]
        };
        if new == *sel {
            return;
        }
        doc.select(id, new.clone());
        if let Some(f) = self.field_mut(id) {
            f.value = Value::Choice(new, None);
        }
        self.modified = true;
    }

    /// The field after (or before) `from` that can be filled in, in reading order.
    fn next_field(&self, from: Option<i32>, back: bool) -> Option<i32> {
        let ids: Vec<i32> = self
            .info
            .fields
            .iter()
            .filter(|f| f.editable())
            .map(|f| f.id)
            .collect();
        if ids.is_empty() {
            return None;
        }
        let n = ids.len();
        let i = match from.and_then(|id| ids.iter().position(|x| *x == id)) {
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if back => n - 1,
            None => 0,
        };
        Some(ids[i])
    }

    /// Keys of the view: Tab between fields, Space / Enter on a field, Esc, and scrolling.
    /// Call before [`View::ui`], when no dialog is open.
    pub fn keys(&mut self, ctx: &egui::Context, doc: &DocHandle) {
        if let Some((fid, wid)) = self.editor_widget {
            if self.edit.as_ref().map(|e| e.id) != Some(fid) {
                ctx.memory_mut(|m| m.surrender_focus(wid));
                self.editor_widget = None;
            }
        }
        let typing = ctx.text_edit_focused();
        if typing && self.edit.is_none() {
            // another box has the keyboard (the search box, the page box)
            self.focus = None;
            self.popup = None;
            return;
        }
        let tab = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab));
        let back_tab = ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::Tab));
        if tab || back_tab {
            let from = self.edit.as_ref().map(|e| e.id).or(self.focus);
            if let Some(id) = self.next_field(from, back_tab) {
                self.focus_field(doc, id);
            }
            return;
        }
        if self.edit.is_some() {
            return;
        }
        if let Some(id) = self.focus {
            let act = ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, Key::Space)
                    || i.consume_key(egui::Modifiers::NONE, Key::Enter)
            });
            if act {
                self.activate(doc, id);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                self.focus = None;
                self.popup = None;
            }
        }
        if typing {
            return;
        }
        let h = (self.viewport.height() - LINE).max(LINE);
        let dy = ctx.input(|i| {
            let mut d = 0.0;
            if i.key_pressed(Key::ArrowDown) {
                d += LINE;
            }
            if i.key_pressed(Key::ArrowUp) {
                d -= LINE;
            }
            if i.key_pressed(Key::PageDown) || (i.key_pressed(Key::Space) && !i.modifiers.shift) {
                d += h;
            }
            if i.key_pressed(Key::PageUp) || (i.key_pressed(Key::Space) && i.modifiers.shift) {
                d -= h;
            }
            d
        });
        if dy != 0.0 {
            self.offset.y = (self.offset.y + dy).max(0.0);
            self.scroll_to = None;
            self.pending_offset = Some(self.offset);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Painting

    /// The pages. `highlight`: tint the form fields.
    pub fn ui(&mut self, ui: &mut Ui, doc: &DocHandle, highlight: bool) {
        let ctx = ui.ctx().clone();
        let view = ui.available_rect_before_wrap();
        // Ctrl + wheel or a pinch zooms around the pointer
        let pinch = ctx.input(|i| i.zoom_delta());
        if pinch != 1.0 && ui.rect_contains_pointer(view) {
            let s = (self.scale * pinch).clamp(MIN_SCALE, MAX_SCALE);
            let at = ctx.input(|i| i.pointer.hover_pos());
            self.set_zoom(Zoom::Scale(s), at);
        }
        // room for the vertical scroll bar, so fitting the width does not make a horizontal one
        let bar = ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_outer_margin;
        let scale = self.scale_for(self.zoom, vec2(view.width() - bar, view.height()));
        let old_scale = self.scale;
        self.scale = scale;
        let (rects, content) = self.layout(scale, view.width() - bar);

        let mut offset = self.pending_offset.take();
        match self.scroll_to.take() {
            Some(ScrollTo::Page(p)) => {
                if let Some(r) = rects.get(p) {
                    offset = Some(vec2(self.offset.x, r.min.y - PAD));
                }
            }
            Some(ScrollTo::Rect(p, pr)) => {
                if let Some(r) = rects.get(p) {
                    let target = Rect::from_min_max(
                        r.min + vec2(pr[0], pr[1]) * scale,
                        r.min + vec2(pr[2], pr[3]) * scale,
                    );
                    let shown = Rect::from_min_size(self.offset.to_pos2(), view.size());
                    if !shown.contains_rect(target) {
                        let c = target.center() - view.size() / 2.0;
                        offset = Some(c.to_vec2());
                    }
                }
            }
            Some(ScrollTo::Anchor { page, pt, local }) => {
                if let Some(r) = rects.get(page) {
                    let doc_pos = r.min + pt.to_vec2() * scale;
                    offset = Some(doc_pos.to_vec2() - local);
                }
            }
            None => {
                // the window got wider or narrower: keep the same spot of the document
                if (old_scale - scale).abs() > 0.0001 && self.viewport != Rect::NOTHING {
                    offset = Some(self.offset * (scale / old_scale));
                }
            }
        }

        // no fade at the edges: it would grey the paper
        ui.spacing_mut().scroll.fade.strength = 0.0;
        let mut area = egui::ScrollArea::both()
            .id_salt(("pages", self.uid))
            .auto_shrink([false, false]);
        if let Some(o) = offset {
            let max = (content - view.size()).max(Vec2::ZERO);
            area = area.scroll_offset(o.max(Vec2::ZERO).min(max));
        }
        let out = area.show_viewport(ui, |ui, vp| {
            let origin = ui.min_rect().min;
            let (bg, _) = ui.allocate_exact_size(content, Sense::click());
            let bg_resp = ui.interact(bg, ui.scope_id().with("bg"), Sense::click());
            if bg_resp.clicked() {
                self.commit_edit(doc);
                self.focus = None;
                self.popup = None;
            }
            // pages in view (and the page above and below, rendered ahead)
            let ahead = vp.expand2(vec2(0.0, vp.height()));
            let vis: Vec<usize> = (0..rects.len())
                .filter(|i| rects[*i].intersects(ahead))
                .collect();
            if let (Some(a), Some(b)) = (vis.first(), vis.last()) {
                if (*a, *b) != self.visible {
                    self.visible = (*a, *b);
                    doc.visible(*a, *b);
                    let (a, b) = (a.saturating_sub(3), b + 3);
                    self.pages_tex.retain(|p, _| *p >= a && *p <= b);
                    self.asked.retain(|(p, t), _| *t || (*p >= a && *p <= b));
                }
            }
            // the page at 40 % of the view from its top is the current one
            let probe = vp.min.y + vp.height() * 0.4;
            if let Some(p) = rects.iter().position(|r| r.max.y + GAP > probe) {
                self.current = p;
            }
            let ppp = ctx.pixels_per_point();
            for &i in &vis {
                let r = rects[i].translate(origin.to_vec2());
                self.ensure(doc, i, scale * ppp, false);
                if !rects[i].intersects(vp) {
                    continue;
                }
                self.paint_page(ui, r, i);
                self.paint_hits(ui, r, i, scale);
                self.fields_ui(ui, doc, r, i, scale, highlight);
            }
        });
        self.viewport = out.inner_rect;
        self.offset = out.state.clamped_offset();
    }

    /// Ask for page `i` at `scale` pixels per point unless it is there or on its way.
    fn ensure(&mut self, doc: &DocHandle, i: usize, scale: f32, thumb: bool) {
        let version = self.versions[i];
        let q = quant(scale);
        let have = if thumb {
            self.thumbs.get(&i)
        } else {
            self.pages_tex.get(&i)
        };
        if have.is_some_and(|t| t.version == version && quant(t.scale) == q) {
            return;
        }
        if self.asked.get(&(i, thumb)) == Some(&(q, version)) {
            return;
        }
        self.asked.insert((i, thumb), (q, version));
        doc.render(i, q as f32 / 64.0, thumb, version);
    }

    fn paint_page(&self, ui: &mut Ui, r: Rect, i: usize) {
        let p = ui.painter().clone();
        // paper: a soft shadow under it, white until the rendering comes
        let sh = tk::shadow_tooltip(ui.visuals().dark_mode);
        p.add(sh.as_shape(r, tk::RADIUS_XS));
        p.rect_filled(r, tk::RADIUS_XS, Color32::WHITE);
        match self.pages_tex.get(&i) {
            Some(t) => {
                p.image(
                    t.tex.id(),
                    r,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            None => {
                let s = Rect::from_center_size(r.center(), vec2(24.0, 24.0));
                ui.put(
                    s,
                    egui::Spinner::new()
                        .size(24.0)
                        .color(Color32::from_gray(150)),
                );
            }
        }
        p.rect_stroke(
            r,
            tk::RADIUS_XS,
            Stroke::new(1.0, Color32::from_black_alpha(40)),
            egui::StrokeKind::Outside,
        );
    }

    fn paint_hits(&self, ui: &Ui, r: Rect, i: usize, scale: f32) {
        let c = tk::colors(ui.visuals()).accent;
        for (k, (p, h)) in self.search.hits.iter().enumerate() {
            if *p != i {
                continue;
            }
            let hr = Rect::from_min_max(
                r.min + vec2(h[0], h[1]) * scale,
                r.min + vec2(h[2], h[3]) * scale,
            )
            .expand(1.0);
            if self.search.current == Some(k) {
                ui.painter()
                    .rect_filled(hr, tk::RADIUS_XS, c.gamma_multiply(0.45));
                ui.painter().rect_stroke(
                    hr,
                    tk::RADIUS_XS,
                    Stroke::new(1.5, c),
                    egui::StrokeKind::Outside,
                );
            } else {
                ui.painter()
                    .rect_filled(hr, tk::RADIUS_XS, c.gamma_multiply(0.22));
            }
        }
    }

    fn fields_ui(
        &mut self,
        ui: &mut Ui,
        doc: &DocHandle,
        r: Rect,
        page: usize,
        scale: f32,
        highlight: bool,
    ) {
        let (a, b) = self.page_fields.get(page).copied().unwrap_or((0, 0));
        let accent = tk::colors(ui.visuals()).accent;
        // fields are on paper: the light theme's look whatever the window's theme
        for k in a..b {
            let f = self.info.fields[k].clone();
            let fr = Rect::from_min_max(
                r.min + vec2(f.rect[0], f.rect[1]) * scale,
                r.min + vec2(f.rect[2], f.rect[3]) * scale,
            );
            if !ui.is_rect_visible(fr) {
                continue;
            }
            if self.edit.as_ref().is_some_and(|e| e.id == f.id) {
                self.editor_ui(ui, doc, &f, fr, scale);
                continue;
            }
            let resp = ui.interact(fr, Id::unique(("field", f.id)), Sense::click());
            let resp = match &f.tip {
                Some(t) => resp.on_hover_text(t),
                None => resp,
            };
            let p = ui.painter();
            if f.editable() {
                let fill = if resp.hovered() {
                    accent.gamma_multiply(0.24)
                } else if highlight {
                    accent.gamma_multiply(0.12)
                } else {
                    Color32::TRANSPARENT
                };
                p.rect_filled(fr, tk::RADIUS_XS, fill);
                if resp.hovered() {
                    p.rect_stroke(
                        fr,
                        tk::RADIUS_XS,
                        Stroke::new(1.0, accent),
                        egui::StrokeKind::Inside,
                    );
                }
                if self.focus == Some(f.id) {
                    // keyboard focus: the focus ring of the light theme (fields sit on white paper)
                    p.rect_stroke(
                        fr.expand(1.0),
                        tk::RADIUS_XS + 1.0,
                        Stroke::new(tk::STROKE_FOCUS, Color32::BLACK),
                        egui::StrokeKind::Outside,
                    );
                }
                if matches!(f.kind, Kind::Combo { .. }) {
                    // a chevron at the right end, as a combo box has
                    let s = (fr.height() * 0.5).clamp(6.0, 12.0);
                    let cr = Rect::from_center_size(pos2(fr.max.x - s, fr.center().y), vec2(s, s));
                    w11ui::icons::paint(
                        p,
                        cr,
                        w11ui::icons::Icon::ChevronDown,
                        Color32::from_gray(90),
                    );
                }
                resp.clone().on_hover_cursor(match f.kind {
                    Kind::Text { .. } => CursorIcon::Text,
                    _ => CursorIcon::PointingHand,
                });
                if resp.clicked() {
                    match &f.kind {
                        Kind::Text { .. } => self.focus_field(doc, f.id),
                        // a list box: the row under the pointer (Ctrl: one more, or one less);
                        // rows as poppler lays them out: 1.1 × the font size, from 1 pt down
                        Kind::List { items, multi } => {
                            self.commit_edit(doc);
                            self.focus = Some(f.id);
                            self.popup = None;
                            let fs = if f.font_size > 0.0 { f.font_size } else { 12.0 };
                            let y = resp
                                .interact_pointer_pos()
                                .map_or(0.0, |p| p.y - fr.min.y - scale);
                            let row = (y / (fs * 1.1 * scale)).floor();
                            if row >= 0.0 && (row as usize) < items.len() {
                                let ctrl = ui.input(|i| i.modifiers.command);
                                self.choose(doc, f.id, row as usize, *multi && ctrl);
                            }
                        }
                        _ => {
                            self.commit_edit(doc);
                            self.focus = Some(f.id);
                            self.activate(doc, f.id);
                        }
                    }
                }
            }
            if self.popup == Some(f.id) {
                self.choice_menu(ui, doc, &f, fr);
            }
        }
    }

    /// The text editor over a text field: white, the field's font size, the field style of
    /// w11ui (1 px accent edge, 2 px accent foot).
    fn editor_ui(&mut self, ui: &mut Ui, doc: &DocHandle, f: &Field, fr: Rect, scale: f32) {
        let Some(e) = self.edit.as_mut() else { return };
        let (multiline, password, max_len) = match f.kind {
            Kind::Text {
                multiline,
                password,
                max_len,
            } => (multiline, password, max_len),
            _ => (false, false, 0),
        };
        let accent = tk::colors(ui.visuals()).accent;
        let p = ui.painter();
        p.rect_filled(fr, tk::RADIUS_XS, Color32::WHITE);
        p.rect_stroke(
            fr,
            tk::RADIUS_XS,
            Stroke::new(1.0, accent),
            egui::StrokeKind::Inside,
        );
        // font: the field's size, or one that fits a one-line field (as viewers do for size 0)
        let pts = if f.font_size > 0.0 {
            f.font_size
        } else if multiline {
            11.0
        } else {
            ((f.rect[3] - f.rect[1]) * 0.62).clamp(6.0, 14.0)
        };
        let font = FontId::proportional((pts * scale).max(6.0));
        let id = Id::unique(("edit", f.id));
        self.editor_widget = Some((f.id, id));
        let out = ui
            .scope_builder(
                egui::UiBuilder::new().max_rect(fr.shrink2(vec2(2.0 * scale.min(2.0), 1.0))),
                |ui| {
                    let v = ui.visuals_mut();
                    v.text_cursor.stroke.color = Color32::BLACK;
                    v.selection.bg_fill = accent.gamma_multiply(0.35);
                    v.extreme_bg_color = Color32::TRANSPARENT;
                    let te = if multiline {
                        egui::TextEdit::multiline(&mut e.text)
                    } else {
                        egui::TextEdit::singleline(&mut e.text)
                    };
                    let mut te = te
                        .id(id)
                        .font(font)
                        .text_color(Color32::BLACK)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .password(password)
                        .desired_width(ui.available_width())
                        .desired_rows(1);
                    if max_len > 0 {
                        te = te.char_limit(max_len);
                    }
                    if !multiline {
                        te = te
                            .align(egui::Align2::LEFT_CENTER)
                            .min_size(ui.available_size());
                    }
                    let out = te.show(ui);
                    w11ui::textinput::field(ui, &out, &e.text);
                    out
                },
            )
            .inner;
        let foot = Rect::from_min_max(pos2(fr.min.x, fr.max.y - 2.0), fr.max);
        ui.painter().rect_filled(foot, 0.0, accent);
        if e.start {
            e.start = false;
            out.response.request_focus();
            let end = egui::text::CCursor::new(e.text.chars().count());
            let mut st = out.state.clone();
            st.cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            st.store(ui.ctx(), id);
        } else if out.response.lost_focus() {
            // Esc puts the text back; Enter, a click elsewhere or Tab keeps it
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.edit = None;
            } else {
                self.commit_edit(doc);
            }
        }
    }

    /// The items of a combo or list box under the field, as a Windows 11 menu.
    fn choice_menu(&mut self, ui: &Ui, doc: &DocHandle, f: &Field, fr: Rect) {
        let (items, multi) = match &f.kind {
            Kind::Combo { items, .. } => (items.clone(), false),
            Kind::List { items, multi } => (items.clone(), *multi),
            _ => return,
        };
        let sel = match &f.value {
            Value::Choice(s, _) => s.clone(),
            _ => vec![],
        };
        let mut picked = None;
        let area = egui::Area::new(Id::unique(("choices", f.id)))
            .order(egui::Order::Foreground)
            .fixed_pos(fr.left_bottom() + vec2(0.0, tk::SPACE_4))
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    w11ui::ctxmenu::begin(ui);
                    ui.set_min_width(fr.width().max(160.0));
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for (i, it) in items.iter().enumerate() {
                                if w11ui::ctxmenu::check(ui, sel.contains(&i), it).clicked() {
                                    picked = Some(i);
                                }
                            }
                        });
                });
            });
        if let Some(i) = picked {
            self.choose(doc, f.id, i, multi);
            if !multi {
                self.popup = None;
            }
        } else if area.response.clicked_elsewhere() {
            self.popup = None;
        }
    }

    // -----------------------------------------------------------------------------------------
    // Thumbnails

    /// The page thumbnails, in a column `w` wide; a click goes to the page.
    pub fn thumbnails_ui(&mut self, ui: &mut Ui, doc: &DocHandle) {
        let w = ui.available_width();
        let box_w = (w - 2.0 * tk::SPACE_12).max(40.0);
        let label_h = tk::TEXT_SMALL + tk::SPACE_4;
        let heights: Vec<f32> = self
            .info
            .pages
            .iter()
            .map(|p| box_w * p[1] / p[0].max(1.0) + tk::SPACE_8 * 2.0 + label_h)
            .collect();
        let total: f32 = heights.iter().sum();
        let ppp = ui.ctx().pixels_per_point();
        let mut go = None;
        let current = self.current;
        egui::ScrollArea::vertical()
            .id_salt(("thumbs", self.uid))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, vp| {
                let origin = ui.min_rect().min;
                ui.allocate_exact_size(vec2(w, total), Sense::hover());
                let mut y = 0.0;
                for (i, h) in heights.iter().enumerate() {
                    let row = Rect::from_min_size(pos2(0.0, y), vec2(w, *h));
                    y += h;
                    if !row.intersects(vp.expand(200.0)) {
                        continue;
                    }
                    let scale = box_w / self.info.pages[i][0].max(1.0);
                    self.ensure(doc, i, scale * ppp, true);
                    let row = row.translate(origin.to_vec2());
                    let resp = ui.interact(row, Id::unique(("thumb", i)), Sense::click());
                    if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
                        ui.painter()
                            .rect_filled(tk::row_fill_rect(row), tk::RADIUS_MD, f);
                    }
                    let img = Rect::from_min_size(
                        pos2(row.min.x + tk::SPACE_12, row.min.y + tk::SPACE_8),
                        vec2(box_w, h - tk::SPACE_8 * 2.0 - label_h),
                    );
                    let p = ui.painter();
                    p.rect_filled(img, tk::RADIUS_XS, Color32::WHITE);
                    if let Some(t) = self.thumbs.get(&i) {
                        p.image(
                            t.tex.id(),
                            img,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    let c = tk::colors(ui.visuals());
                    if i == current {
                        // the page in view: a 2 px accent edge
                        p.rect_stroke(
                            img.expand(1.0),
                            tk::RADIUS_XS + 1.0,
                            Stroke::new(2.0, c.accent),
                            egui::StrokeKind::Outside,
                        );
                    } else {
                        p.rect_stroke(
                            img,
                            tk::RADIUS_XS,
                            Stroke::new(1.0, c.stroke_hairline),
                            egui::StrokeKind::Outside,
                        );
                    }
                    p.text(
                        pos2(img.center().x, img.max.y + tk::SPACE_4),
                        egui::Align2::CENTER_TOP,
                        (i + 1).to_string(),
                        FontId::proportional(tk::TEXT_SMALL),
                        if i == current {
                            c.text_strong
                        } else {
                            c.text_secondary
                        },
                    );
                    if resp.clicked() {
                        go = Some(i);
                    }
                }
            });
        if let Some(i) = go {
            self.go_to(i);
        }
    }

    /// Multi-line editor open (for the input method's `multiline` hint).
    pub fn editing_multiline(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| e.multiline)
    }
}
