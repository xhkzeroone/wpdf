//! The live tile on the dock's Start screen (`w11ui::tile`, rules:
//! `w11ui/docs/design/6-tiles.md`): the first page of the documents read lately (up to three),
//! each a peek frame: the page, then the name, where the reader stopped (when the last window
//! remembered it) and the number of pages. The dock gets small PNGs of the first page
//! (`~/.cache/wpdf/tile/`), not the PDFs. Written when a document opens, when a window closes,
//! and by `wpdf --tile`, which the dock runs every hour (`X-W11-Tile`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use w11ui::tile::{Frame, Template, Tile};

pub const DESKTOP_ID: &str = "wpdf";
/// Documents in the tile.
const DOCS: usize = 3;
/// Longest side of a page picture: a large tile is 216 px, twice that on a HiDPI screen.
const SIDE: f64 = 440.0;

fn dir() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| w11ui::xdg::home_dir().join(".cache"));
    cache.join(crate::APP_ID).join("tile")
}

/// The picture's name changes with the document (path, time, size): the dock's texture cache,
/// keyed by the file's path, never shows an old page.
fn picture_name(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let mut h = DefaultHasher::new();
    p.hash(&mut h);
    m.modified().ok()?.hash(&mut h);
    m.len().hash(&mut h);
    Some(format!("{:016x}.png", h.finish()))
}

/// Number of pages, and the first page drawn on white into `dst` (PNG) if it is not there.
fn first_page(src: &Path, dst: &Path) -> Option<usize> {
    let data = std::fs::read(src).ok()?;
    // a document with a password gives no picture (and is skipped)
    let doc = poppler::Document::from_bytes(&glib::Bytes::from_owned(data), None).ok()?;
    let n = doc.n_pages().max(0) as usize;
    if dst.is_file() {
        return Some(n);
    }
    let page = doc.page(0)?;
    let (pw, ph) = page.size();
    let scale = SIDE / pw.max(ph).max(1.0);
    let (w, h) = ((pw * scale).round().max(1.0) as i32, (ph * scale).round().max(1.0) as i32);
    let surf = cairo::ImageSurface::create(cairo::Format::Rgb24, w, h).ok()?;
    {
        let cr = cairo::Context::new(&surf).ok()?;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().ok()?;
        cr.scale(scale, scale);
        page.render(&cr);
    }
    surf.flush();
    let tmp = dst.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp).ok()?;
    surf.write_to_png(&mut f).ok()?;
    drop(f);
    std::fs::rename(&tmp, dst).ok()?;
    Some(n)
}

/// Writes the tile (or clears it when no document was read yet).
pub fn publish() {
    let recent = crate::settings::Settings::load().recent;
    // where the reader stopped: the window closed last remembers its tabs
    let session = crate::settings::Session::load();
    let dir = dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut frames = vec![];
    let mut keep = vec![];
    for p in recent.iter().filter(|p| p.is_file()) {
        if frames.len() == DOCS {
            break;
        }
        let Some(name) = picture_name(p) else { continue };
        let pic = dir.join(&name);
        let Some(pages) = first_page(p, &pic) else { continue };
        keep.push(name);
        let title = p
            .file_stem()
            .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
        let mut lines = vec![];
        match session.tabs.iter().find(|t| &t.path == p) {
            Some(t) if pages > 1 => lines.push(tr!("tile.at_page", page = t.page + 1, n = pages)),
            _ if pages == 1 => lines.push(tr!("tile.page_one")),
            _ => lines.push(tr!("tile.pages", n = pages)),
        }
        if let Some(folder) = p.parent().and_then(|d| d.file_name()) {
            lines.push(folder.to_string_lossy().into_owned());
        }
        frames.push(Frame {
            template: Template::Peek,
            title,
            lines,
            image: Some(pic),
            ..Default::default()
        });
    }
    // pictures no frame uses any more
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if !keep.contains(&e.file_name().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let r = if frames.is_empty() {
        w11ui::tile::clear(DESKTOP_ID)
    } else {
        let tile = Tile {
            frames,
            // a picture may have been removed by a cache cleaner: the icon after two days
            expires: Some(w11ui::tile::now() + 2 * 86400),
            ..Default::default()
        };
        w11ui::tile::publish(DESKTOP_ID, &tile)
    };
    if let Err(e) = r {
        eprintln!("wpdf: tile: {e}");
    }
}

static BUSY: AtomicBool = AtomicBool::new(false);

/// [`publish`] on a worker thread (a document was opened); at most one at a time.
pub fn publish_soon() {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        publish();
        BUSY.store(false, Ordering::Release);
    });
}

/// `wpdf --tile`: write the tile, exit.
pub fn run() -> i32 {
    let s = crate::settings::Settings::load();
    crate::settings::init_language(&s);
    publish();
    0
}
