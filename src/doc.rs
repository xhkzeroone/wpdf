//! A PDF document on a thread of its own (poppler objects stay on the thread that made them).
//!
//! The window talks to it through [`DocHandle`]: it asks for pages rendered at a scale, changes
//! form fields, searches and saves; the answers come back as [`Msg`]. Field values changed by
//! the window come back too (a radio button turns the others of its group off), with the pages
//! whose look changed, so the window renders them again.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::ColorImage;
use poppler::{FormButtonType, FormChoiceType, FormFieldType, FormTextType};

/// Longest side of a rendered page, in pixels (GPU textures are often limited to 8192).
pub const MAX_SIDE: f32 = 8192.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text {
        multiline: bool,
        password: bool,
        max_len: usize,
    },
    Check,
    Radio,
    Combo {
        items: Vec<String>,
        editable: bool,
    },
    List {
        items: Vec<String>,
        multi: bool,
    },
    /// Push buttons and signatures: shown, not filled in.
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    On(bool),
    /// Selected items, and the text of an editable combo box.
    Choice(Vec<usize>, Option<String>),
    None,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// poppler's id of the widget (a radio group has one per button).
    pub id: i32,
    pub page: usize,
    /// In page points, origin top left: x0, y0, x1, y1.
    pub rect: [f32; 4],
    pub kind: Kind,
    pub value: Value,
    pub read_only: bool,
    /// The field's description (`/TU`), shown as a tooltip.
    pub tip: Option<String>,
    /// Font size of the field in points; 0 = fit the field.
    pub font_size: f32,
}

impl Field {
    /// Can the user change it?
    pub fn editable(&self) -> bool {
        !self.read_only && self.kind != Kind::Other
    }
}

#[derive(Clone, Debug)]
pub struct Info {
    /// Page sizes in points (with the page's own rotation).
    pub pages: Vec<[f32; 2]>,
    pub title: Option<String>,
    pub fields: Vec<Field>,
}

pub enum OpenError {
    NeedPassword,
    BadPassword,
    Other(String),
}

pub enum Msg {
    Opened(Result<Info, OpenError>),
    Rendered {
        page: usize,
        scale: f32,
        thumb: bool,
        version: u64,
        image: ColorImage,
    },
    /// All the fields after a change; `pages`: pages to render again.
    Fields {
        fields: Vec<Field>,
        pages: Vec<usize>,
    },
    Found {
        version: u64,
        hits: Vec<(usize, [f32; 4])>,
    },
    Saved {
        path: PathBuf,
        result: Result<(), String>,
    },
}

enum Cmd {
    Render {
        page: usize,
        scale: f32,
        thumb: bool,
        version: u64,
    },
    /// Drop queued renders of the main view outside these pages.
    Visible(usize, usize),
    SetText(i32, String),
    SetOn(i32, bool),
    Select(i32, Vec<usize>),
    Find(String, u64),
    Save(PathBuf),
}

pub struct DocHandle {
    tx: Sender<Cmd>,
    rx: Receiver<Msg>,
}

impl DocHandle {
    /// Open `path` on a new thread; the first message is [`Msg::Opened`].
    pub fn open(ctx: &egui::Context, path: &Path, password: Option<String>) -> DocHandle {
        let (tx, crx) = channel();
        let (mtx, rx) = channel();
        let ctx = ctx.clone();
        let path = path.to_path_buf();
        std::thread::Builder::new()
            .name("wpdf-doc".into())
            .spawn(move || worker(path, password, crx, mtx, ctx))
            .expect("thread");
        DocHandle { tx, rx }
    }

    pub fn poll(&self) -> Vec<Msg> {
        self.rx.try_iter().collect()
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn render(&self, page: usize, scale: f32, thumb: bool, version: u64) {
        self.send(Cmd::Render {
            page,
            scale,
            thumb,
            version,
        });
    }
    pub fn visible(&self, first: usize, last: usize) {
        self.send(Cmd::Visible(first, last));
    }
    pub fn set_text(&self, id: i32, text: String) {
        self.send(Cmd::SetText(id, text));
    }
    pub fn set_on(&self, id: i32, on: bool) {
        self.send(Cmd::SetOn(id, on));
    }
    pub fn select(&self, id: i32, items: Vec<usize>) {
        self.send(Cmd::Select(id, items));
    }
    pub fn find(&self, query: String, version: u64) {
        self.send(Cmd::Find(query, version));
    }
    pub fn save(&self, path: PathBuf) {
        self.send(Cmd::Save(path));
    }
}

fn open_doc(path: &Path, password: Option<&str>) -> Result<poppler::Document, OpenError> {
    let data = std::fs::read(path).map_err(|e| OpenError::Other(e.to_string()))?;
    // from bytes, not from the file: saving over the file is then safe
    poppler::Document::from_bytes(&glib::Bytes::from_owned(data), password).map_err(|e| {
        if e.matches(poppler::Error::Encrypted) {
            if password.is_some() {
                OpenError::BadPassword
            } else {
                OpenError::NeedPassword
            }
        } else {
            OpenError::Other(e.message().to_string())
        }
    })
}

fn read_fields(doc: &poppler::Document, sizes: &[[f32; 2]]) -> Vec<Field> {
    let mut out = vec![];
    for (i, size) in sizes.iter().enumerate() {
        let Some(page) = doc.page(i as i32) else {
            continue;
        };
        let mut on_page = vec![];
        for m in page.form_field_mapping() {
            // the safe binding has no accessors for the mapping's members
            let raw: *const poppler::ffi::PopplerFormFieldMapping =
                glib::translate::ToGlibPtr::to_glib_none(&m).0;
            let (a, f) = unsafe { ((*raw).area, (*raw).field) };
            if f.is_null() {
                continue;
            }
            let field: poppler::FormField = unsafe { glib::translate::from_glib_none(f) };
            let h = size[1];
            // poppler gives PDF coordinates: origin bottom left
            let rect = [
                a.x1.min(a.x2) as f32,
                h - a.y1.max(a.y2) as f32,
                a.x1.max(a.x2) as f32,
                h - a.y1.min(a.y2) as f32,
            ];
            let items = |f: &poppler::FormField| -> Vec<String> {
                (0..f.choice_get_n_items())
                    .map(|k| {
                        f.choice_get_item(k)
                            .map(|s| s.to_string())
                            .unwrap_or_default()
                    })
                    .collect()
            };
            let selected = |f: &poppler::FormField| -> Vec<usize> {
                (0..f.choice_get_n_items())
                    .filter(|k| f.choice_is_item_selected(*k))
                    .map(|k| k as usize)
                    .collect()
            };
            let (kind, value) = match field.field_type() {
                FormFieldType::Text => (
                    Kind::Text {
                        multiline: field.text_get_text_type() == FormTextType::Multiline,
                        password: field.text_is_password(),
                        max_len: field.text_get_max_len().max(0) as usize,
                    },
                    Value::Text(
                        field
                            .text_get_text()
                            .map(|s| s.to_string())
                            .unwrap_or_default(),
                    ),
                ),
                FormFieldType::Button => match field.button_get_button_type() {
                    FormButtonType::Check => (Kind::Check, Value::On(field.button_get_state())),
                    FormButtonType::Radio => (Kind::Radio, Value::On(field.button_get_state())),
                    _ => (Kind::Other, Value::None),
                },
                FormFieldType::Choice => {
                    let text = field
                        .choice_is_editable()
                        .then(|| field.choice_get_text().map(|s| s.to_string()))
                        .flatten();
                    let v = Value::Choice(selected(&field), text);
                    if field.choice_get_choice_type() == FormChoiceType::Combo {
                        (
                            Kind::Combo {
                                items: items(&field),
                                editable: field.choice_is_editable(),
                            },
                            v,
                        )
                    } else {
                        (
                            Kind::List {
                                items: items(&field),
                                multi: field.choice_can_select_multiple(),
                            },
                            v,
                        )
                    }
                }
                _ => (Kind::Other, Value::None),
            };
            on_page.push(Field {
                id: field.id(),
                page: i,
                rect,
                kind,
                value,
                read_only: field.is_read_only(),
                tip: field
                    .alternate_ui_name()
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty()),
                font_size: field.font_size() as f32,
            });
        }
        // reading order: top to bottom, then left to right (poppler lists them backwards)
        on_page.sort_by(|a, b| {
            (a.rect[1], a.rect[0])
                .partial_cmp(&(b.rect[1], b.rect[0]))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out.extend(on_page);
    }
    out
}

/// Render a page on white at `scale` pixels per point.
fn render(page: &poppler::Page, size: [f32; 2], scale: f32) -> Option<ColorImage> {
    let scale = scale.min(MAX_SIDE / size[0].max(size[1]).max(1.0));
    let w = (size[0] * scale).round().max(1.0) as i32;
    let h = (size[1] * scale).round().max(1.0) as i32;
    let mut surf = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = cairo::Context::new(&surf).ok()?;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().ok()?;
        cr.scale(w as f64 / size[0] as f64, h as f64 / size[1] as f64);
        page.render(&cr);
    }
    surf.flush();
    let stride = surf.stride() as usize;
    let data = surf.data().ok()?;
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for row in data.chunks(stride).take(h as usize) {
        // cairo ARGB32 = BGRA in memory on little endian, premultiplied (opaque here)
        for px in row[..w as usize * 4].chunks_exact(4) {
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    Some(ColorImage::from_rgba_premultiplied(
        [w as usize, h as usize],
        &rgba,
    ))
}

fn worker(
    path: PathBuf,
    password: Option<String>,
    rx: Receiver<Cmd>,
    tx: Sender<Msg>,
    ctx: egui::Context,
) {
    let send = |m: Msg| {
        let _ = tx.send(m);
        ctx.request_repaint();
    };
    let doc = match open_doc(&path, password.as_deref()) {
        Ok(d) => d,
        Err(e) => {
            send(Msg::Opened(Err(e)));
            return;
        }
    };
    let sizes: Vec<[f32; 2]> = (0..doc.n_pages())
        .map(|i| {
            doc.page(i)
                .map(|p| {
                    let (w, h) = p.size();
                    [w as f32, h as f32]
                })
                .unwrap_or([612.0, 792.0])
        })
        .collect();
    let mut fields = read_fields(&doc, &sizes);
    send(Msg::Opened(Ok(Info {
        pages: sizes.clone(),
        title: doc
            .title()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty()),
        fields: fields.clone(),
    })));

    let mut queue: VecDeque<Cmd> = VecDeque::new();
    loop {
        if queue.is_empty() {
            match rx.recv() {
                Ok(c) => queue.push_back(c),
                Err(_) => return, // the tab is closed
            }
        }
        for c in rx.try_iter() {
            match &c {
                // the newest request for a page replaces an older one still waiting
                Cmd::Render { page, thumb, .. } => queue.retain(|q| {
                    !matches!(q, Cmd::Render { page: p, thumb: t, .. } if p == page && t == thumb)
                }),
                Cmd::Visible(a, b) => queue.retain(|q| {
                    !matches!(q, Cmd::Render { page, thumb: false, .. } if page < a || page > b)
                }),
                _ => {}
            }
            if !matches!(c, Cmd::Visible(..)) {
                queue.push_back(c);
            }
        }
        // changes first, then the main view, then thumbnails
        let next = queue
            .iter()
            .position(|c| !matches!(c, Cmd::Render { .. }))
            .or_else(|| {
                queue
                    .iter()
                    .position(|c| matches!(c, Cmd::Render { thumb: false, .. }))
            })
            .unwrap_or(0);
        let Some(cmd) = queue.remove(next) else {
            continue;
        };
        let changed = |doc: &poppler::Document, fields: &mut Vec<Field>, id: i32| {
            let new = read_fields(doc, &sizes);
            let mut pages: Vec<usize> = new
                .iter()
                .zip(fields.iter())
                .filter(|(a, b)| a.value != b.value || a.id == id)
                .map(|(a, _)| a.page)
                .collect();
            pages.sort_unstable();
            pages.dedup();
            *fields = new;
            send(Msg::Fields {
                fields: fields.clone(),
                pages,
            });
        };
        match cmd {
            Cmd::Render {
                page,
                scale,
                thumb,
                version,
            } => {
                let (Some(p), Some(size)) = (doc.page(page as i32), sizes.get(page)) else {
                    continue;
                };
                if let Some(image) = render(&p, *size, scale) {
                    send(Msg::Rendered {
                        page,
                        scale,
                        thumb,
                        version,
                        image,
                    });
                }
            }
            Cmd::Visible(..) => {}
            Cmd::SetText(id, text) => {
                if let Some(f) = doc.form_field(id) {
                    f.text_set_text(&text);
                    changed(&doc, &mut fields, id);
                }
            }
            Cmd::SetOn(id, on) => {
                if let Some(f) = doc.form_field(id) {
                    f.button_set_state(on);
                    changed(&doc, &mut fields, id);
                }
            }
            Cmd::Select(id, items) => {
                if let Some(f) = doc.form_field(id) {
                    f.choice_unselect_all();
                    for i in items {
                        f.choice_select_item(i as i32);
                    }
                    changed(&doc, &mut fields, id);
                }
            }
            Cmd::Find(query, version) => {
                let mut hits = vec![];
                if !query.trim().is_empty() {
                    for (i, size) in sizes.iter().enumerate() {
                        let Some(p) = doc.page(i as i32) else {
                            continue;
                        };
                        let mut on_page: Vec<[f32; 4]> = p
                            .find_text_with_options(&query, poppler::FindFlags::DEFAULT)
                            .iter()
                            .map(|r| {
                                let h = size[1];
                                [
                                    r.x1().min(r.x2()) as f32,
                                    h - r.y1().max(r.y2()) as f32,
                                    r.x1().max(r.x2()) as f32,
                                    h - r.y1().min(r.y2()) as f32,
                                ]
                            })
                            .collect();
                        on_page.sort_by(|a, b| {
                            (a[1], a[0])
                                .partial_cmp(&(b[1], b[0]))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        });
                        hits.extend(on_page.into_iter().map(|r| (i, r)));
                    }
                }
                send(Msg::Found { version, hits });
            }
            Cmd::Save(dest) => {
                send(Msg::Saved {
                    result: save(&doc, &dest),
                    path: dest,
                });
            }
        }
    }
}

/// Write the document (with the filled-in fields) to `dest` through a file next to it, so a
/// failure never leaves half a file; keeps the permissions of a file it replaces.
fn save(doc: &poppler::Document, dest: &Path) -> Result<(), String> {
    let name = dest
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let tmp = dest.with_file_name(format!(".{name}.wpdf-tmp"));
    let uri = glib::filename_to_uri(&tmp, None).map_err(|e| e.to_string())?;
    let r = doc
        .save(&uri)
        .map_err(|e| e.message().to_string())
        .and_then(|_| {
            if let Ok(m) = std::fs::metadata(dest) {
                let _ = std::fs::set_permissions(&tmp, m.permissions());
            }
            std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
        });
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wpdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("form.pdf");
        let ok = std::process::Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tools/make-form-pdf.py"
            ))
            .arg(&p)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        p
    }

    fn wait(h: &DocHandle, mut f: impl FnMut(Msg) -> bool) {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(10) {
            if let Ok(m) = h.rx.recv_timeout(std::time::Duration::from_millis(50)) {
                if f(m) {
                    return;
                }
            }
        }
        panic!("no answer");
    }

    #[test]
    fn fields_fill_save_and_reopen() {
        let p = fixture();
        let ctx = egui::Context::default();
        let h = DocHandle::open(&ctx, &p, None);
        let mut info = None;
        wait(&h, |m| match m {
            Msg::Opened(Ok(i)) => {
                info = Some(i);
                true
            }
            Msg::Opened(Err(_)) => panic!("open"),
            _ => false,
        });
        let info = info.unwrap();
        assert_eq!(info.pages.len(), 2);
        let by =
            |kind: fn(&Kind) -> bool| info.fields.iter().find(|f| kind(&f.kind)).unwrap().clone();
        let name = info.fields[0].clone();
        assert!(matches!(
            name.kind,
            Kind::Text {
                multiline: false,
                ..
            }
        ));
        // origin top left: "Full name" is near the top of an A4 page
        assert!(
            name.rect[1] > 120.0 && name.rect[1] < 160.0,
            "{:?}",
            name.rect
        );
        let ro = info.fields.iter().find(|f| f.read_only).unwrap();
        assert_eq!(ro.value, Value::Text("WP-2026-0042".into()));
        let radios: Vec<Field> = info
            .fields
            .iter()
            .filter(|f| f.kind == Kind::Radio)
            .cloned()
            .collect();
        assert_eq!(radios.len(), 2);
        let combo = by(|k| matches!(k, Kind::Combo { .. }));
        assert_eq!(combo.value, Value::Choice(vec![0], None));

        h.set_text(name.id, "Nguyễn Văn A".into());
        h.set_on(radios[0].id, true);
        h.set_on(radios[1].id, true);
        h.select(combo.id, vec![2]);
        let mut last = vec![];
        let mut n = 0;
        wait(&h, |m| {
            if let Msg::Fields { fields, pages } = m {
                assert!(pages.contains(&0));
                last = fields;
                n += 1;
            }
            n == 4
        });
        let get = |id: i32| last.iter().find(|f| f.id == id).unwrap().value.clone();
        assert_eq!(get(name.id), Value::Text("Nguyễn Văn A".into()));
        // the second radio button turned the first one off
        assert_eq!(get(radios[0].id), Value::On(false));
        assert_eq!(get(radios[1].id), Value::On(true));

        h.render(0, 0.5, false, 7);
        wait(&h, |m| match m {
            Msg::Rendered {
                page: 0,
                version: 7,
                image,
                ..
            } => {
                assert_eq!(image.resolution(), [298, 421]);
                true
            }
            _ => false,
        });
        h.find("signature".into(), 1);
        wait(&h, |m| match m {
            Msg::Found { version: 1, hits } => {
                assert!(hits.iter().any(|(p, _)| *p == 1));
                true
            }
            _ => false,
        });
        let out = p.with_file_name("out.pdf");
        h.save(out.clone());
        wait(&h, |m| match m {
            Msg::Saved { result, .. } => {
                result.unwrap();
                true
            }
            _ => false,
        });
        let h2 = DocHandle::open(&ctx, &out, None);
        wait(&h2, |m| match m {
            Msg::Opened(Ok(i)) => {
                let f = i.fields.iter().find(|f| f.id == name.id).unwrap();
                assert_eq!(f.value, Value::Text("Nguyễn Văn A".into()));
                true
            }
            _ => false,
        });
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
