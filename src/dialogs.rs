//! Open and Save as through `w11ui::filechooser`: the desktop's own dialog over
//! xdg-desktop-portal (any desktop), or w11ui's dialog inside the app when there is no portal.

use std::path::{Path, PathBuf};

use w11ui::filechooser::{self, FileChooser, Outcome, WindowRef};
use w11ui::filedialog::Filter;

pub struct Pending {
    inner: filechooser::Pending,
}

impl Pending {
    /// Call every frame. `Some(paths)` when the dialog closed (empty = cancelled).
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Vec<PathBuf>> {
        Some(match self.inner.poll(ctx)? {
            Outcome::Accepted(s) => s.paths,
            Outcome::Cancelled => vec![],
        })
    }
}

fn filters() -> Vec<Filter> {
    vec![
        Filter::globs(tr!("dlg.filter_pdf"), &["*.pdf", "*.PDF"]),
        Filter::globs(tr!("dlg.filter_all"), &["*"]),
    ]
}

/// `window`: the app's window, so the dialog opens as its child.
pub fn open(ctx: &egui::Context, start: &Path, window: Option<WindowRef>) -> Pending {
    let fc = FileChooser::open()
        .title(tr!("act.open").trim_end_matches('…'))
        .multiple(true)
        .directory(start)
        .filters(filters())
        .remember(crate::APP_ID);
    Pending {
        inner: fc.spawn(ctx, window),
    }
}

/// Save as: starts with the document's own name in its folder.
pub fn save_as(ctx: &egui::Context, current: &Path, window: Option<WindowRef>) -> Pending {
    let fc = FileChooser::save()
        .title(tr!("act.save_as").trim_end_matches('…'))
        .path(current)
        .filters(filters())
        .remember(crate::APP_ID);
    Pending {
        inner: fc.spawn(ctx, window),
    }
}
