//! The window: a tab per document in the title bar, the pages, the thumbnails, the bars.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use egui::{
    Align, Color32, Id, Key, KeyboardShortcut, Modifiers, Rect, RichText, Sense, Ui, pos2, vec2,
};
use w11ui::dnd::{Dnd, DndEvent};
use w11ui::icons::{FileKind, Icon};
use w11ui::instance::Instance;
use w11ui::tabdrag::{Outcome, TabDrag};
use w11ui::tabs::{TabEvent, TabIcon};
use w11ui::textinput::{self, TextInput};
use w11ui::tokens as tk;
use w11ui::{GlobalMenu, ctxmenu};

use crate::dialogs;
use crate::doc::{DocHandle, Msg, OpenError};
use crate::draw::{self, PIcon};
use crate::menu::{self, Action, Entry, MenuState};
use crate::settings::Settings;
use crate::view::{View, Zoom};

const TAB_MIME: &str = "application/x-wpdf-tab";
const THUMBS_W: f32 = 180.0;

fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    format!(
        "{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

enum State {
    Start,
    Loading,
    /// `bad`: the last password was wrong.
    NeedPassword {
        bad: bool,
        text: String,
    },
    Failed(String),
    Ready(Box<View>),
}

struct Tab {
    id: String,
    /// `None`: the start page.
    path: Option<PathBuf>,
    state: State,
    doc: Option<DocHandle>,
    password: Option<String>,
    /// Modified time of the file as opened or last saved (reloaded when it changes).
    mtime: Option<SystemTime>,
    /// Saving: what to do when it is done.
    saving: Option<AfterSave>,
    /// Page and zoom to show once the document is open (a restored session, a reload).
    restore: Option<(usize, Zoom)>,
    /// The page thumbnails on the left, for this tab only.
    thumbnails: bool,
    /// Form fields drawn with a tint, for this tab only.
    highlight: bool,
    /// The Find flyout is open in this tab (it stays open while other tabs are shown).
    search_open: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum AfterSave {
    Nothing,
    CloseTab,
    /// One of the documents saved before the window closes.
    CloseWindow,
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Tab {
    /// A new tab starts with the panels as they were last set (in any tab).
    fn start() -> Tab {
        let s = crate::settings::Settings::load();
        Tab {
            id: new_id(),
            path: None,
            state: State::Start,
            doc: None,
            password: None,
            mtime: None,
            saving: None,
            restore: None,
            thumbnails: s.thumbnails,
            highlight: s.highlight_fields,
            search_open: false,
        }
    }

    fn with(ctx: &egui::Context, p: PathBuf) -> Tab {
        let mut t = Tab::start();
        t.load(ctx, p, None);
        t
    }

    fn load(&mut self, ctx: &egui::Context, p: PathBuf, password: Option<String>) {
        self.doc = Some(DocHandle::open(ctx, &p, password.clone()));
        self.mtime = mtime(&p);
        self.path = Some(p);
        self.password = password;
        self.state = State::Loading;
    }

    fn title(&self) -> String {
        match &self.path {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            None => tr!("tab.start"),
        }
    }

    fn view(&self) -> Option<&View> {
        match &self.state {
            State::Ready(v) => Some(v),
            _ => None,
        }
    }

    fn view_mut(&mut self) -> Option<&mut View> {
        match &mut self.state {
            State::Ready(v) => Some(v),
            _ => None,
        }
    }

    fn modified(&self) -> bool {
        self.view().is_some_and(|v| v.modified)
    }
}

/// "Save the changes?" before a tab or the window closes.
enum Confirm {
    Tab(String),
    Window,
}

pub struct App {
    settings: Settings,
    tabs: Vec<Tab>,
    active: usize,
    instance: Option<Instance>,
    menu: Option<GlobalMenu<Action>>,
    dnd: Option<Dnd>,
    ti: Option<TextInput>,
    tabdrag: TabDrag,
    first_frame: bool,
    pending: Vec<Action>,
    /// Open dialog, or Save as for a tab (its id).
    file_dlg: Option<(dialogs::Pending, Option<String>)>,
    window: Option<w11ui::filechooser::WindowRef>,
    error: Option<String>,
    about: bool,
    shortcuts: bool,
    confirm: Option<Confirm>,
    /// The window may close now (asked and answered, or nothing to save).
    may_close: bool,
    toast: Option<(String, Instant)>,
    last_title: String,
    fullscreen: bool,
    view_rect: Rect,
    focus_search: bool,
    /// The search button: the flyout opens under it.
    search_anchor: Rect,
    /// Text of the page box of the status bar while it is being typed in.
    page_box: Option<String>,
    focus_page_box: bool,
    last_check: Instant,
    /// Last pointer movement (the button that leaves full screen hides when it rests).
    pointer_moved: Instant,
}

fn spawn_self(args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe()?;
    std::process::Command::new(exe)
        .args(args)
        .process_group(0)
        .spawn()
        .map(|_| ())
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `/home/me/x/y.pdf` -> `~/x/y.pdf`.
fn tilde(p: &Path) -> String {
    let h = home();
    match p.strip_prefix(&h) {
        Ok(r) if h != Path::new("/") => format!("~/{}", r.display()),
        _ => p.display().to_string(),
    }
}

fn is_pdf(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        || std::fs::File::open(p)
            .and_then(|mut f| {
                use std::io::Read;
                let mut b = [0u8; 5];
                f.read_exact(&mut b).map(|_| b)
            })
            .is_ok_and(|b| &b == b"%PDF-")
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        files: Vec<PathBuf>,
        session: Option<crate::settings::Session>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        w11ui::style::install(ctx, &w11ui::style::Options::default());
        // Ctrl+= / Ctrl+- / Ctrl+0 zoom the pages, not the whole window
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let menu = GlobalMenu::start(ctx)
            .map_err(|e| eprintln!("DBusMenu: {e}"))
            .ok();
        let instance = Instance::listen(crate::APP_ID, ctx)
            .map_err(|e| eprintln!("instance: {e}"))
            .ok();
        let mut app = App {
            settings,
            tabs: vec![Tab::start()],
            active: 0,
            instance,
            menu,
            dnd: None,
            ti: None,
            tabdrag: TabDrag::new(TAB_MIME),
            first_frame: true,
            pending: vec![],
            file_dlg: None,
            window: None,
            error: None,
            about: false,
            shortcuts: false,
            confirm: None,
            may_close: false,
            toast: None,
            last_title: String::new(),
            fullscreen: false,
            view_rect: Rect::NOTHING,
            focus_search: false,
            search_anchor: Rect::NOTHING,
            page_box: None,
            focus_page_box: false,
            last_check: Instant::now(),
            pointer_moved: Instant::now(),
        };
        for f in files {
            app.open_path(ctx, &f);
        }
        if let Some(s) = session {
            let tabs: Vec<Tab> = s
                .tabs
                .into_iter()
                .filter(|t| t.path.is_file())
                .map(|t| {
                    let mut tab = Tab::with(ctx, t.path);
                    tab.restore = Some((t.page, t.zoom));
                    tab
                })
                .collect();
            if !tabs.is_empty() {
                app.active = s.active.min(tabs.len() - 1);
                app.tabs = tabs;
            }
        }
        app
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn view_mut(&mut self) -> Option<&mut View> {
        self.tabs[self.active].view_mut()
    }

    fn activate(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.page_box = None;
        }
    }

    /// Open a document in a tab of its own (or go to its tab when it is open already).
    fn open_path(&mut self, ctx: &egui::Context, path: &Path) {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !path.is_file() {
            self.error = Some(tr!("err.not_found", path = tilde(&path)));
            return;
        }
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.path.as_ref() == Some(&path))
        {
            self.activate(i);
            return;
        }
        let tab = Tab::with(ctx, path);
        // the start page gives its place to the document
        if matches!(self.tab().state, State::Start) {
            self.tabs[self.active] = tab;
        } else {
            self.tabs.insert(self.active + 1, tab);
            self.activate(self.active + 1);
        }
    }

    fn close_tab(&mut self, ctx: &egui::Context, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            // last tab: the window goes, like the other apps
            self.may_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.tabs.push(Tab::start());
            self.active = 0;
            return;
        }
        let a = if self.active > i || self.active >= self.tabs.len() {
            self.active.saturating_sub(1)
        } else {
            self.active
        };
        self.activate(a.min(self.tabs.len() - 1));
    }

    /// Close a tab, asking first when its document has changes.
    fn ask_close_tab(&mut self, ctx: &egui::Context, i: usize) {
        if self.tabs.get(i).is_some_and(Tab::modified) {
            self.activate(i);
            self.confirm = Some(Confirm::Tab(self.tabs[i].id.clone()));
        } else {
            self.close_tab(ctx, i);
        }
    }

    fn save(&mut self, i: usize, to: Option<PathBuf>, after: AfterSave) {
        let Some(t) = self.tabs.get_mut(i) else {
            return;
        };
        let (Some(doc), Some(path)) = (&t.doc, &t.path) else {
            return;
        };
        if t.view().is_none() || t.saving.is_some() {
            return;
        }
        doc.save(to.unwrap_or_else(|| path.clone()));
        t.saving = Some(after);
    }

    fn save_as_dialog(&mut self, ctx: &egui::Context) {
        if self.file_dlg.is_some() || self.tab().view().is_none() {
            return;
        }
        let Some(p) = self.tab().path.clone() else {
            return;
        };
        let id = self.tab().id.clone();
        self.file_dlg = Some((dialogs::save_as(ctx, &p, self.window), Some(id)));
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if self.file_dlg.is_some() {
            return;
        }
        let start = self
            .tab()
            .path
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| {
                self.settings
                    .recent
                    .first()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
            })
            .unwrap_or_else(|| {
                let d = home().join("Documents");
                if d.is_dir() { d } else { home() }
            });
        self.file_dlg = Some((dialogs::open(ctx, &start, self.window), None));
    }

    fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let Some((p, _)) = &mut self.file_dlg else {
            return;
        };
        let Some(paths) = p.poll(ctx) else { return };
        let (_, save_tab) = self.file_dlg.take().unwrap();
        match save_tab {
            Some(id) => {
                if let (Some(i), Some(to)) = (
                    self.tabs.iter().position(|t| t.id == id),
                    paths.into_iter().next(),
                ) {
                    let to = if to.extension().is_none() {
                        to.with_extension("pdf")
                    } else {
                        to
                    };
                    self.save(i, Some(to), AfterSave::Nothing);
                }
            }
            None => {
                for f in paths {
                    self.open_path(ctx, &f);
                }
            }
        }
    }

    /// Messages of every tab's document (saving goes on in the tabs behind too).
    fn poll_docs(&mut self, ctx: &egui::Context) {
        let mut close = vec![];
        let mut recent = vec![];
        for t in &mut self.tabs {
            let Some(doc) = &t.doc else { continue };
            let msgs = doc.poll();
            if msgs.is_empty() {
                continue;
            }
            let msgs = match &mut t.state {
                State::Ready(v) => v.handle(ctx, msgs),
                _ => msgs,
            };
            for m in msgs {
                match m {
                    Msg::Opened(Ok(info)) => {
                        let mut v = View::new(info);
                        if let Some((page, zoom)) = t.restore.take() {
                            v.zoom = zoom;
                            v.go_to(page);
                        }
                        t.state = State::Ready(Box::new(v));
                        if let Some(p) = &t.path {
                            recent.push(p.clone());
                        }
                    }
                    Msg::Opened(Err(OpenError::NeedPassword)) => {
                        t.state = State::NeedPassword {
                            bad: false,
                            text: String::new(),
                        }
                    }
                    Msg::Opened(Err(OpenError::BadPassword)) => {
                        t.state = State::NeedPassword {
                            bad: true,
                            text: String::new(),
                        }
                    }
                    Msg::Opened(Err(OpenError::Other(e))) => t.state = State::Failed(e),
                    Msg::Saved { path, result } => {
                        let after = t.saving.take().unwrap_or(AfterSave::Nothing);
                        match result {
                            Ok(()) => {
                                t.mtime = mtime(&path);
                                if t.path.as_ref() != Some(&path) {
                                    recent.push(path.clone());
                                    t.path = Some(path);
                                }
                                if let Some(v) = t.view_mut() {
                                    v.modified = false;
                                }
                                self.toast = Some((tr!("status.saved"), Instant::now()));
                                if after != AfterSave::Nothing {
                                    close.push((t.id.clone(), after));
                                }
                            }
                            Err(e) => {
                                self.error = Some(tr!("err.save", path = tilde(&path), err = e));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for p in recent {
            self.settings.add_recent(&p);
        }
        for (id, after) in close {
            match after {
                AfterSave::CloseTab => {
                    if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                        self.close_tab(ctx, i);
                    }
                }
                AfterSave::CloseWindow => {
                    if !self.tabs.iter().any(|t| t.modified() || t.saving.is_some()) {
                        self.may_close = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                AfterSave::Nothing => {}
            }
        }
    }

    /// Documents changed on disk by another program: opened again, unless they have changes.
    fn check_files(&mut self, ctx: &egui::Context) {
        if self.last_check.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_check = Instant::now();
        for t in &mut self.tabs {
            if t.saving.is_some() || t.modified() || !matches!(t.state, State::Ready(_)) {
                continue;
            }
            let Some(p) = t.path.clone() else { continue };
            let m = mtime(&p);
            if m.is_some() && m != t.mtime {
                let pw = t.password.clone();
                // the same place in the new version
                let place = t.view().map(|v| (v.current, v.zoom));
                t.load(ctx, p, pw);
                t.restore = place;
            }
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let mut paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        let events = match &mut self.dnd {
            Some(d) => {
                self.tabdrag.accept(ctx, d);
                d.poll()
            }
            None => vec![],
        };
        for ev in events {
            match self.tabdrag.event(ctx, ev) {
                Ok(Some(o)) => self.tab_outcome(ctx, o),
                Ok(None) => {}
                Err(DndEvent::Drop { paths: p, .. }) => paths.extend(p),
                Err(_) => {}
            }
        }
        let tabs = &self.tabs;
        let out = self.tabdrag.tick(ctx, self.dnd.as_mut(), |id| {
            let t = tabs.iter().find(|t| t.id == id)?;
            Some(
                t.path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        });
        if let Some(o) = out {
            self.tab_outcome(ctx, o);
        }
        let mut opened = false;
        for p in paths {
            if p.is_file() && is_pdf(&p) {
                self.open_path(ctx, &p);
                opened = true;
            }
        }
        if opened {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// What to do after a step of dragging a tab (see `w11ui::tabdrag`).
    fn tab_outcome(&mut self, ctx: &egui::Context, o: Outcome) {
        let find = |tabs: &[Tab], id: &str| tabs.iter().position(|t| t.id == id);
        match o {
            Outcome::Received { at, payload } => {
                let at = at.min(self.tabs.len());
                if payload.is_empty() {
                    self.tabs.insert(at, Tab::start());
                    self.activate(at);
                } else {
                    let p = PathBuf::from(payload);
                    if !p.is_file() {
                        return;
                    }
                    if self.tabs.len() == 1 && matches!(self.tabs[0].state, State::Start) {
                        self.tabs.clear();
                    }
                    let at = at.min(self.tabs.len());
                    self.tabs.insert(at, Tab::with(ctx, p));
                    self.activate(at);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Outcome::Reorder { id, to } => {
                if let Some(from) = find(&self.tabs, &id) {
                    let to = w11ui::tabdrag::reorder_target(from, to, self.tabs.len());
                    let t = self.tabs.remove(from);
                    self.tabs.insert(to, t);
                    self.activate(to);
                }
            }
            Outcome::Gone { id } => {
                if let Some(i) = find(&self.tabs, &id) {
                    self.close_tab(ctx, i);
                }
            }
            Outcome::Detach { id, .. } => {
                if let Some(i) = find(&self.tabs, &id) {
                    self.tear_off(ctx, i);
                }
            }
        }
    }

    /// Tab dragged out to nowhere: a new window of its own.
    fn tear_off(&mut self, ctx: &egui::Context, i: usize) {
        if i >= self.tabs.len() || self.tabs.len() < 2 {
            return;
        }
        let r = match &self.tabs[i].path {
            Some(p) => spawn_self(&[crate::NEW_WINDOW_ARG.as_ref(), p.as_os_str()]),
            None => spawn_self(&[crate::NEW_WINDOW_ARG.as_ref()]),
        };
        match r {
            Ok(()) => self.close_tab(ctx, i),
            Err(e) => eprintln!("tear off: {e}"),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Actions

    fn menu_state(&self) -> MenuState {
        let v = self.tab().view();
        MenuState {
            has_doc: v.is_some(),
            modified: v.is_some_and(|v| v.modified),
            has_fields: v.is_some_and(View::has_fields),
            thumbnails: self.tab().thumbnails,
            highlight: self.tab().highlight,
            fullscreen: self.fullscreen,
            lang: w11ui::i18n::current(),
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use Action::*;
        let c = Modifiers::COMMAND;
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let n = Modifiers::NONE;
        let s = Modifiers::SHIFT;
        // the more specific ones first: Ctrl+S would also match Ctrl+Shift+S
        let mut list: Vec<(Modifiers, Key, Action)> = vec![
            (cs, Key::N, NewWindow),
            (cs, Key::S, SaveAs),
            (cs, Key::W, CloseWindow),
            (cs, Key::C, CopyPath),
            (cs, Key::Tab, PrevTab),
            (c, Key::O, Open),
            (c, Key::S, Save),
            (c, Key::W, CloseTab),
            (c, Key::F, Find),
            (c, Key::G, GoToPage),
            (c, Key::Plus, ZoomIn),
            (c, Key::Equals, ZoomIn),
            (c, Key::Minus, ZoomOut),
            (c, Key::Num0, FitPage),
            (c, Key::Num1, Actual),
            (c, Key::Num2, FitWidth),
            (c, Key::Tab, NextTab),
            (c, Key::PageDown, NextTab),
            (c, Key::PageUp, PrevTab),
            (c, Key::Home, FirstPage),
            (c, Key::End, LastPage),
            (s, Key::F3, FindPrev),
            (n, Key::F3, FindNext),
            (n, Key::F4, ToggleThumbnails),
            (n, Key::F11, Fullscreen),
        ];
        // keys that a text box needs for itself
        if !ctx.text_edit_focused() {
            list.extend([
                (n, Key::ArrowLeft, PrevPage),
                (n, Key::ArrowRight, NextPage),
                (n, Key::Home, FirstPage),
                (n, Key::End, LastPage),
            ]);
        }
        let mut out = vec![];
        ctx.input_mut(|i| {
            for (m, k, a) in &list {
                if i.consume_shortcut(&KeyboardShortcut::new(*m, *k)) {
                    out.push(*a);
                }
            }
        });
        if self.fullscreen
            && !ctx.text_edit_focused()
            && ctx.input_mut(|i| i.consume_key(n, Key::Escape))
        {
            self.set_fullscreen(ctx, false);
        }
        self.pending.extend(out);
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    fn run(&mut self, ctx: &egui::Context, a: Action) {
        use Action::*;
        let n_pages = self.tab().view().map(View::pages).unwrap_or(0);
        match a {
            Open => self.open_dialog(ctx),
            NewWindow => {
                if let Err(e) = spawn_self(&[crate::NEW_WINDOW_ARG.as_ref()]) {
                    self.error = Some(e.to_string());
                }
            }
            Save => {
                if self.tab().modified() {
                    self.save(self.active, None, AfterSave::Nothing);
                }
            }
            SaveAs => self.save_as_dialog(ctx),
            OpenFolder => {
                if let Some(p) = &self.tab().path {
                    w11ui::xdg::show_in_folder(p);
                }
            }
            CopyPath => {
                if let Some(p) = &self.tab().path {
                    ctx.copy_text(p.display().to_string());
                    self.toast = Some((tr!("status.path_copied"), Instant::now()));
                }
            }
            CloseTab => self.ask_close_tab(ctx, self.active),
            CloseWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Find => self.focus_search = true,
            FindNext | FindPrev => {
                let t = &mut self.tabs[self.active];
                if let (Some(doc), State::Ready(v)) = (&t.doc, &mut t.state) {
                    if v.search.query.trim().is_empty() {
                        self.focus_search = true;
                    } else {
                        v.find_step(doc, a == FindPrev);
                    }
                }
            }
            ZoomIn | ZoomOut => {
                if let Some(v) = self.view_mut() {
                    v.zoom_step(a == ZoomIn, None);
                }
            }
            FitWidth | FitPage | Actual => {
                let z = match a {
                    FitWidth => Zoom::FitWidth,
                    FitPage => Zoom::FitPage,
                    _ => Zoom::Scale(1.0),
                };
                if let Some(v) = self.view_mut() {
                    v.zoom_to(z);
                }
            }
            // this tab only; the choice is kept for the tabs opened next
            ToggleThumbnails => {
                let t = &mut self.tabs[self.active];
                t.thumbnails = !t.thumbnails;
                let on = t.thumbnails;
                self.settings.update(|s| s.thumbnails = on);
            }
            ToggleHighlight => {
                let t = &mut self.tabs[self.active];
                t.highlight = !t.highlight;
                let on = t.highlight;
                self.settings.update(|s| s.highlight_fields = on);
            }
            Fullscreen => {
                let on = !self.fullscreen;
                self.set_fullscreen(ctx, on);
            }
            PrevPage | NextPage | FirstPage | LastPage => {
                if let Some(v) = self.view_mut() {
                    let p = match a {
                        PrevPage => v.current.saturating_sub(1),
                        NextPage => v.current + 1,
                        FirstPage => 0,
                        _ => n_pages.saturating_sub(1),
                    };
                    v.go_to(p);
                }
            }
            GoToPage => self.focus_page_box = true,
            NextTab | PrevTab => {
                let n = self.tabs.len();
                let i = if a == NextTab {
                    (self.active + 1) % n
                } else {
                    (self.active + n - 1) % n
                };
                self.activate(i);
            }
            SetLanguage(i) => {
                if let Some((code, _)) = w11ui::i18n::LANGUAGES.get(i) {
                    let code = code.to_string();
                    w11ui::i18n::set(&code);
                    self.settings.update(|s| s.language = code);
                }
            }
            Shortcuts => self.shortcuts = true,
            About => self.about = true,
        }
    }

    /// The window is asked to close: first the documents with changes.
    fn on_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if !self.may_close {
            let busy = self.tabs.iter().any(|t| t.saving.is_some());
            if self.tabs.iter().any(Tab::modified) || busy {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if !busy {
                    self.confirm = Some(Confirm::Window);
                }
                return;
            }
        }
        self.save_session();
    }

    /// The window closes: its documents, the page and zoom of each, for the next `wpdf`.
    fn save_session(&self) {
        let mut s = crate::settings::Session::default();
        for (i, t) in self.tabs.iter().enumerate() {
            let Some(path) = &t.path else { continue };
            // a document still opening keeps the place it was to open at
            let (page, zoom) = match (t.view(), t.restore) {
                (Some(v), _) => (v.current, v.zoom),
                (None, Some(r)) => r,
                (None, None) => (0, Zoom::FitPage),
            };
            if i == self.active {
                s.active = s.tabs.len();
            }
            s.tabs.push(crate::settings::SessionTab { path: path.clone(), page, zoom });
        }
        s.save();
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(d) = &mut self.dnd {
            d.fix_input(raw);
        }
        if let Some(t) = &mut self.ti {
            t.inject(raw);
        }
        #[cfg(debug_assertions)]
        crate::script::feed(_ctx, raw);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            match Dnd::new(frame, &ctx) {
                Ok(d) => self.dnd = Some(d),
                Err(e) => eprintln!("{e}"),
            }
            match TextInput::new(frame, &ctx) {
                Ok(t) => self.ti = Some(t),
                Err(e) => eprintln!("{e} (using winit's input method support)"),
            }
        }
        if let Some(m) = &mut self.menu {
            m.attach(frame);
            self.pending.extend(m.poll());
        }
        w11ui::sysconf::poll(&ctx);

        // documents from a later `wpdf FILE…`
        let mut raise = false;
        if let Some(inst) = &mut self.instance {
            inst.set_focused(ctx.input(|i| i.focused));
            let asked: Vec<String> = inst.poll().into_iter().flatten().collect();
            raise = !asked.is_empty();
            for a in asked {
                self.open_path(&ctx, Path::new(&a));
            }
        }
        if raise {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen) {
            if fs != self.fullscreen && ctx.cumulative_frame_nr() > 2 {
                self.fullscreen = fs;
            }
        }
        self.on_close_request(&ctx);

        let modal = self.error.is_some() || self.about || self.shortcuts || self.confirm.is_some();
        if !modal {
            self.shortcuts(&ctx);
            let t = &mut self.tabs[self.active];
            if let (Some(doc), State::Ready(v)) = (&t.doc, &mut t.state) {
                v.keys(&ctx, doc);
            }
        }
        self.handle_drops(&ctx);
        self.window = w11ui::filechooser::WindowRef::from_frame(frame);
        self.poll_file_dialog(&ctx);
        self.poll_docs(&ctx);
        for a in std::mem::take(&mut self.pending) {
            self.run(&ctx, a);
        }
        self.active = self.active.min(self.tabs.len() - 1);
        self.check_files(&ctx);
        ctx.request_repaint_after(Duration::from_millis(1000));

        let mut out: Vec<Action> = vec![];
        let menus = menu::build(&self.menu_state());
        let ready = self.tab().view().is_some();
        if !self.fullscreen {
            self.title_bar(ui);
            self.tool_bar(ui, &menus, &mut out);
            if ready {
                self.status_bar(ui, &mut out);
                if self.tab().thumbnails {
                    self.thumbnails(ui);
                }
            }
        }
        let bg = if ui.visuals().dark_mode {
            Color32::from_gray(28)
        } else {
            Color32::from_gray(238)
        };
        let r = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(if ready { bg } else { ui.visuals().panel_fill }))
            .show(ui, |ui| self.content(ui, &mut out));
        self.view_rect = r.response.rect;
        self.exit_fullscreen_button(ui, &mut out);
        self.search_flyout(&ctx);
        self.toast_ui(&ctx);
        self.dialogs(&ctx);
        self.pending.extend(out);

        // built again: this frame may have changed the tab (a click on the tab bar)
        if self.menu.is_some() {
            let menus = menu::build(&self.menu_state());
            if let Some(m) = &mut self.menu {
                m.set(menu::global(&menus));
            }
        }
        if !self.fullscreen {
            w11ui::chrome::window_frame(ui);
        }
        let title = tr!("app.title", name = self.tab().title());
        let title = if self.tab().modified() {
            format!("*{title}")
        } else {
            title
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        let multiline = self.tab().view().is_some_and(View::editing_multiline);
        if let Some(t) = &mut self.ti {
            t.update(&ctx, textinput::take_field(&ctx), multiline);
        }
        if !self.pending.is_empty() {
            ctx.request_repaint();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Bars

impl App {
    fn title_bar(&mut self, ui: &mut Ui) {
        let titles: Vec<(String, Option<String>, bool, bool)> = self
            .tabs
            .iter()
            .map(|t| {
                // the tooltip: the document's own title over its path
                let title = t.view().and_then(|v| v.info.title.clone());
                let tip = t.path.as_ref().map(|p| match &title {
                    Some(n) => format!("{n}\n{}", tilde(p)),
                    None => tilde(p),
                });
                (t.title(), tip, t.path.is_some(), t.modified())
            })
            .collect();
        let strip = w11ui::chrome::title_bar(ui, "titlebar", |ui| {
            let tabs: Vec<w11ui::tabs::Tab<'_>> = titles
                .iter()
                .map(|(t, tip, doc, modified)| w11ui::tabs::Tab {
                    title: t,
                    tooltip: tip.as_deref(),
                    icon: if *doc {
                        TabIcon::File(FileKind::Pdf, "pdf".into())
                    } else {
                        TabIcon::Line(Icon::Documents, None)
                    },
                    modified: *modified,
                })
                .collect();
            w11ui::tabs::tab_strip_ex(ui, &tabs, self.active, 80.0, self.tabdrag.drop_x())
        });
        let ctx = ui.ctx().clone();
        self.tabdrag.after_strip(&ctx, &strip, self.dnd.is_some());
        for ev in strip.events {
            match ev {
                TabEvent::Select(i) => {
                    if i != self.active {
                        self.activate(i);
                    }
                }
                TabEvent::Close(i) => self.ask_close_tab(&ctx, i),
                TabEvent::New => {
                    self.tabs.push(Tab::start());
                    self.activate(self.tabs.len() - 1);
                }
                TabEvent::Move(from, to) => {
                    if from < self.tabs.len() && to < self.tabs.len() {
                        let t = self.tabs.remove(from);
                        self.tabs.insert(to, t);
                        self.active = to;
                    }
                }
                TabEvent::DragOut(i) => {
                    // changes not saved would not travel with the file: such a tab stays
                    let t = self.tabs.get(i);
                    if let Some(id) = t.filter(|t| !t.modified()).map(|t| t.id.clone()) {
                        if let Some(o) = self.tabdrag.begin(&ctx, self.dnd.as_ref(), id) {
                            self.tab_outcome(&ctx, o);
                        }
                    }
                }
            }
        }
    }

    /// Menu bar (unless Plasma's Global Menu shows it); on the right the search box and the
    /// document's commands.
    fn tool_bar(&mut self, ui: &mut Ui, menus: &[(String, Vec<Entry>)], out: &mut Vec<Action>) {
        let global = self.menu.as_ref().is_some_and(|m| m.is_shown());
        let st = self.menu_state();
        if self.focus_search {
            self.tabs[self.active].search_open = true;
        }
        let search_open = &mut self.tabs[self.active].search_open;
        let focus_next = &mut self.focus_search;
        let anchor = &mut self.search_anchor;
        // Toolbar: 36 high, 12 at both ends (no sidebar); the commands on the right are laid
        // out first, the menu bar gets what is left
        egui::Panel::top("toolbar")
            .exact_size(tk::TOOLBAR_H)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(tk::margin_bar_single()),
            )
            .show_separator_line(true)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = tk::SPACE_2;
                        let b = |ui: &mut Ui, i: PIcon, tip: String, keys: &str, on: bool| {
                            let tip = if keys.is_empty() {
                                tip
                            } else {
                                format!("{tip} ({keys})")
                            };
                            draw::button(ui, i, &tip, on).clicked()
                        };
                        // right to left: the thumbnails in the corner, Find, then the document's
                        // own commands
                        ui.add_enabled_ui(st.has_doc, |ui| {
                            if b(
                                ui,
                                PIcon::Pages,
                                tr!("act.thumbnails"),
                                "F4",
                                st.thumbnails && st.has_doc,
                            ) {
                                out.push(Action::ToggleThumbnails);
                            }
                            // Find opens its flyout under the button
                            let tip = format!("{} (Ctrl+F)", tr!("act.find"));
                            let r = draw::button(ui, PIcon::W(Icon::Search), &tip, *search_open && st.has_doc);
                            *anchor = r.rect;
                            if r.clicked() {
                                *search_open = !*search_open;
                                *focus_next = *search_open;
                            }
                            if st.has_fields {
                                draw::separator(ui);
                                if b(ui, PIcon::Form, tr!("act.highlight"), "", st.highlight) {
                                    out.push(Action::ToggleHighlight);
                                }
                            }
                            // Save, with its name: for a form (or a document with changes); it
                            // writes the filled-in fields into the file. Save as is in the menu.
                            if st.has_fields || st.modified {
                                draw::separator(ui);
                                ui.add_enabled_ui(st.modified, |ui| {
                                    let tip = format!("{} (Ctrl+S)", tr!("act.save_tip"));
                                    if draw::text_button(ui, PIcon::Save, &tr!("act.save"))
                                        .on_hover_text(tip)
                                        .on_disabled_hover_text(tr!("act.save_nothing"))
                                        .clicked()
                                    {
                                        out.push(Action::Save);
                                    }
                                });
                            }
                        });
                        if !global {
                            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                                // the menus keep the usual 8 between them, not the buttons' 2
                                ui.spacing_mut().item_spacing.x = tk::SPACE_8;
                                egui::MenuBar::new().ui(ui, |ui| {
                                    for (label, entries) in menus {
                                        ui.menu_button(label.replace('_', ""), |ui| {
                                            ctxmenu::begin(ui);
                                            entries_ui(ui, entries, out);
                                        });
                                    }
                                });
                            });
                        }
                    });
                });
            });
    }

    /// Bottom bar: the page box, the search result, the zoom.
    fn status_bar(&mut self, ui: &mut Ui, out: &mut Vec<Action>) {
        let focus_box = std::mem::take(&mut self.focus_page_box);
        let page_box = &mut self.page_box;
        let Some(v) = self.tabs[self.active].view_mut() else {
            return;
        };
        let n = v.pages();
        w11ui::chrome::status_bar(ui, "status", |ui| {
            let c = tk::colors(ui.visuals());
            // "Page [ 3 ] of 12": typing a number and Enter goes there
            ui.label(tr!("status.page"));
            let mut text = page_box
                .clone()
                .unwrap_or_else(|| (v.current + 1).to_string());
            let id = Id::unique("page_box");
            let o = egui::TextEdit::singleline(&mut text)
                .id(id)
                .desired_width(36.0)
                .align(egui::Align2::CENTER_CENTER)
                .min_size(vec2(36.0, tk::CONTROL_H_COMPACT))
                .margin(egui::Margin::symmetric(4, 0))
                .show(ui);
            textinput::field(ui, &o, &text);
            if focus_box {
                o.response.request_focus();
                let mut st = o.state.clone();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(text.chars().count()),
                )));
                st.store(ui.ctx(), id);
            }
            if o.response.has_focus() {
                *page_box = Some(text.clone());
            } else if o.response.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Ok(p) = text.trim().parse::<usize>() {
                        v.go_to(p.clamp(1, n) - 1);
                    }
                }
                *page_box = None;
            }
            ui.label(RichText::new(tr!("status.of", n = n)).color(c.text_secondary));
            let s = &v.search;
            if s.busy || !s.done.is_empty() {
                tk::vsep(ui);
                let t = if s.busy {
                    tr!("status.searching")
                } else if s.hits.is_empty() {
                    tr!("status.no_match")
                } else {
                    tr!(
                        "status.match",
                        i = s.current.map_or(0, |i| i + 1),
                        n = s.hits.len()
                    )
                };
                ui.label(RichText::new(t).color(c.text_secondary));
            }
            if v.has_fields() {
                tk::vsep(ui);
                let t = if v.modified {
                    tr!("status.form_modified")
                } else {
                    tr!("status.form")
                };
                ui.label(RichText::new(t).color(c.text_secondary));
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = tk::SPACE_2;
                let b = |ui: &mut Ui, i: PIcon, tip: String, keys: &str, on: bool| {
                    draw::status_button(ui, i, &format!("{tip} ({keys})"), on).clicked()
                };
                if b(ui, PIcon::Fullscreen, tr!("act.fullscreen"), "F11", false) {
                    out.push(Action::Fullscreen);
                }
                draw::separator(ui);
                if b(
                    ui,
                    PIcon::FitPage,
                    tr!("act.fit_page"),
                    "Ctrl+0",
                    v.zoom == Zoom::FitPage,
                ) {
                    out.push(Action::FitPage);
                }
                if b(
                    ui,
                    PIcon::FitWidth,
                    tr!("act.fit_width"),
                    "Ctrl+2",
                    v.zoom == Zoom::FitWidth,
                ) {
                    out.push(Action::FitWidth);
                }
                draw::separator(ui);
                if b(ui, PIcon::ZoomIn, tr!("act.zoom_in"), "Ctrl++", false) {
                    out.push(Action::ZoomIn);
                }
                // the zoom, as wide as its widest text so the buttons do not move
                let (r, resp) =
                    ui.allocate_exact_size(vec2(44.0, tk::CONTROL_H_COMPACT), Sense::click());
                if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
                    ui.painter().rect_filled(r, tk::RADIUS_SM, f);
                }
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{:.0}%", v.scale * 100.0),
                    egui::FontId::proportional(tk::TEXT_BODY),
                    ui.visuals().text_color(),
                );
                if resp
                    .on_hover_text(format!("{} (Ctrl+1)", tr!("act.actual")))
                    .clicked()
                {
                    out.push(Action::Actual);
                }
                if b(ui, PIcon::ZoomOut, tr!("act.zoom_out"), "Ctrl+-", false) {
                    out.push(Action::ZoomOut);
                }
            });
        });
    }

    fn thumbnails(&mut self, ui: &mut Ui) {
        let t = &mut self.tabs[self.active];
        let (Some(doc), State::Ready(v)) = (&t.doc, &mut t.state) else {
            return;
        };
        egui::Panel::left("thumbs")
            .resizable(true)
            .default_size(THUMBS_W)
            .size_range(120.0..=320.0)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(0, tk::INSET_SIDEBAR)),
            )
            .show(ui, |ui| v.thumbnails_ui(ui, doc));
    }

    // -----------------------------------------------------------------------------------------
    // Content

    fn content(&mut self, ui: &mut Ui, out: &mut Vec<Action>) {
        let highlight = self.tab().highlight;
        let fullscreen = self.fullscreen;
        let a = self.active;
        let ctx = ui.ctx().clone();
        let t = &mut self.tabs[a];
        let mut retry: Option<Option<String>> = None;
        match &mut t.state {
            State::Start => {
                let recent = self.settings.recent.clone();
                if let Some(p) = start_page(ui, &recent, out) {
                    self.open_path(&ctx, &p);
                }
            }
            State::Loading => {
                ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(32.0)));
            }
            State::Failed(e) => {
                let e = e.clone();
                let r = message_page(
                    ui,
                    PIcon::Warning,
                    true,
                    &tr!("err.open_title"),
                    Some(&e),
                    Some(tr!("act.retry")),
                );
                if r {
                    retry = Some(t.password.clone());
                }
            }
            State::NeedPassword { bad, text } => {
                if let Some(pw) = password_page(ui, *bad, text) {
                    retry = Some(Some(pw));
                }
            }
            State::Ready(v) => {
                let Some(doc) = &t.doc else { return };
                // full screen is for reading: no bar over the pages
                if v.form_bar && v.has_fields() && !fullscreen {
                    form_bar(ui, v, highlight, out);
                }
                v.ui(ui, doc, highlight);
            }
        }
        if let Some(pw) = retry {
            let t = &mut self.tabs[a];
            if let Some(p) = t.path.clone() {
                t.load(&ctx, p, pw);
            }
        }
    }

    /// Full screen: a button to leave it, in the top right corner while the pointer moves
    /// (as the Photos app).
    fn exit_fullscreen_button(&mut self, ui: &mut Ui, out: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
            self.pointer_moved = Instant::now();
        }
        if !self.fullscreen {
            return;
        }
        let resting = self.pointer_moved.elapsed() > Duration::from_secs(2);
        let rect = self.view_rect;
        let r = Rect::from_min_size(pos2(rect.max.x - 52.0, rect.min.y + tk::SPACE_12), vec2(40.0, 36.0));
        let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p));
        if resting && !over {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(2100));
        egui::Area::new(Id::unique("exit_fullscreen"))
            .order(egui::Order::Foreground)
            .fixed_pos(r.min)
            .show(&ctx, |ui| {
                ui.painter().rect_filled(r, tk::RADIUS_MD, Color32::from_black_alpha(150));
                ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    let tip = format!("{} (F11, Esc)", tr!("act.exit_fullscreen"));
                    if draw::button(ui, PIcon::ExitFullscreen, &tip, false).clicked() {
                        out.push(Action::Fullscreen);
                    }
                });
            });
    }

    /// Find: a flyout under the search button with the search box, the count, previous / next
    /// and close. Each tab keeps its own: it stays open, with its text, while other tabs are
    /// shown. Esc, the × or the search button close it (and clear the highlights); a click on
    /// the page does not, so the results can be looked at.
    fn search_flyout(&mut self, ctx: &egui::Context) {
        if !self.tabs[self.active].search_open {
            return;
        }
        let focus = std::mem::take(&mut self.focus_search);
        let anchor = self.search_anchor;
        let t = &mut self.tabs[self.active];
        let (Some(doc), State::Ready(v)) = (&t.doc, &mut t.state) else {
            t.search_open = false;
            return;
        };
        // Esc closes it wherever the keyboard is (the box handles its own Esc)
        let mut close = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        egui::Area::new(Id::unique("search_flyout"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(pos2(anchor.max.x, anchor.max.y + tk::SPACE_4))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::same(tk::INSET_FLYOUT))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = tk::SPACE_4;
                            close |= search_box(ui, v, doc, focus);
                            let s = &v.search;
                            let count = if s.busy {
                                "…".to_string()
                            } else if s.done.is_empty() {
                                String::new()
                            } else {
                                format!("{}/{}", s.current.map_or(0, |i| i + 1), s.hits.len())
                            };
                            let c = tk::colors(ui.visuals());
                            let (r, _) = ui.allocate_exact_size(vec2(44.0, tk::CONTROL_H), Sense::hover());
                            ui.painter().text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                count,
                                egui::FontId::proportional(tk::TEXT_SMALL),
                                c.text_secondary,
                            );
                            ui.spacing_mut().item_spacing.x = tk::SPACE_2;
                            let tip = format!("{} (Shift+Enter, Shift+F3)", tr!("act.find_prev"));
                            if draw::status_button(ui, PIcon::ChevronUp, &tip, false).clicked() {
                                v.find_step(doc, true);
                            }
                            let tip = format!("{} (Enter, F3)", tr!("act.find_next"));
                            if draw::status_button(ui, PIcon::ChevronDown, &tip, false).clicked() {
                                v.find_step(doc, false);
                            }
                            let tip = format!("{} (Esc)", tr!("dlg.close"));
                            if draw::status_button(ui, PIcon::W(Icon::Close), &tip, false).clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            v.search.query.clear();
            v.find(doc);
            t.search_open = false;
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((text, at)) = &self.toast else {
            return;
        };
        if at.elapsed() > Duration::from_millis(2500) {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        let r = self.view_rect;
        egui::Area::new(Id::unique("toast"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(r.center().x, r.max.y - tk::SPACE_24))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::symmetric(tk::INSET_PANE, tk::SPACE_8 as i8))
                    .show(ui, |ui| {
                        ui.label(text.as_str());
                    });
            });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.about {
            let open = w11ui::chrome::dialog_window(
                ctx,
                "about",
                &tr!("about.title"),
                [420.0, 300.0],
                |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(tk::SPACE_8);
                        ui.add(
                            egui::Image::new(egui::include_image!("../assets/wpdf.svg"))
                                .fit_to_exact_size(vec2(72.0, 72.0)),
                        );
                        ui.add_space(tk::SPACE_8);
                        ui.label(RichText::new(tr!("app.name")).size(tk::TEXT_TITLE).strong());
                        ui.label(tr!("about.version", v = env!("CARGO_PKG_VERSION")));
                        ui.add_space(tk::SPACE_8);
                        ui.label(tr!("about.desc"));
                        ui.add_space(tk::SPACE_8);
                        ui.hyperlink_to("github.com/xhkzeroone/wpdf", env!("CARGO_PKG_REPOSITORY"));
                        ui.add_space(tk::SPACE_4);
                        ui.label(
                            RichText::new(tr!("about.license"))
                                .size(tk::TEXT_SMALL)
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                },
            );
            if !open {
                self.about = false;
            }
        }
        if self.shortcuts {
            let open = w11ui::chrome::dialog_window(
                ctx,
                "shortcuts",
                &tr!("act.shortcuts"),
                [460.0, 440.0],
                |ui| {
                    let rows: [(&str, String); 12] = [
                        ("Ctrl+O", tr!("act.open")),
                        ("Ctrl+S", tr!("act.save")),
                        ("Ctrl+F, F3", tr!("act.find")),
                        ("Tab, Shift+Tab", tr!("keys.fields")),
                        ("Space, Enter", tr!("keys.toggle")),
                        ("Esc", tr!("keys.cancel")),
                        ("← →, Page Up/Down", tr!("keys.pages")),
                        ("Ctrl+G", tr!("act.go_to_page")),
                        ("Ctrl+ +/−, Ctrl+wheel", tr!("keys.zoom")),
                        ("Ctrl+0 / 1 / 2", tr!("keys.fit")),
                        ("F4", tr!("act.thumbnails")),
                        ("F11", tr!("act.fullscreen")),
                    ];
                    egui::Grid::new("keys")
                        .num_columns(2)
                        .spacing([tk::SPACE_24, tk::SPACE_8])
                        .show(ui, |ui| {
                            for (k, d) in rows {
                                ui.label(RichText::new(k).strong());
                                ui.label(d);
                                ui.end_row();
                            }
                        });
                },
            );
            if !open {
                self.shortcuts = false;
            }
        }
        if let Some(e) = self.error.clone() {
            let mut ok = false;
            let open = w11ui::chrome::dialog_window(
                ctx,
                "error",
                &tr!("app.name"),
                [440.0, 160.0],
                |ui| {
                    w11ui::chrome::dialog_body(
                        ui,
                        |ui| {
                            ui.add(egui::Label::new(&e).wrap());
                        },
                        |ui| {
                            if ui
                                .add(w11ui::button::accent(tr!("dlg.ok")).dialog())
                                .clicked()
                                || ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                ok = true;
                            }
                        },
                    );
                },
            );
            if ok || !open {
                self.error = None;
            }
        }
        self.confirm_dialog(ctx);
    }

    /// "Save the changes?": Save (accent), Don't save, Cancel.
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let (tab_id, text) = match c {
            Confirm::Tab(id) => {
                let name = self
                    .tabs
                    .iter()
                    .find(|t| &t.id == id)
                    .map(Tab::title)
                    .unwrap_or_default();
                (Some(id.clone()), tr!("confirm.save_one", name = name))
            }
            Confirm::Window => {
                let n = self.tabs.iter().filter(|t| t.modified()).count();
                let text = if n == 1 {
                    let name = self
                        .tabs
                        .iter()
                        .find(|t| t.modified())
                        .map(Tab::title)
                        .unwrap_or_default();
                    tr!("confirm.save_one", name = name)
                } else {
                    tr!("confirm.save_many", n = n)
                };
                (None, text)
            }
        };
        let mut answer: Option<u8> = None;
        let open =
            w11ui::chrome::dialog_window(ctx, "confirm", &tr!("app.name"), [460.0, 170.0], |ui| {
                w11ui::chrome::dialog_body(
                    ui,
                    |ui| {
                        ui.label(
                            RichText::new(tr!("confirm.title"))
                                .size(tk::TEXT_SUBTITLE)
                                .strong(),
                        );
                        ui.add_space(tk::SPACE_8);
                        ui.add(egui::Label::new(&text).wrap());
                    },
                    |ui| {
                        // right to left: Cancel, Don't save, Save
                        if ui
                            .add(w11ui::button::standard(tr!("dlg.cancel")).dialog())
                            .clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            answer = Some(0);
                        }
                        if ui
                            .add(w11ui::button::standard(tr!("confirm.dont_save")).dialog())
                            .clicked()
                        {
                            answer = Some(1);
                        }
                        if ui
                            .add(w11ui::button::accent(tr!("act.save")).dialog())
                            .clicked()
                            || ui.input(|i| i.key_pressed(Key::Enter))
                        {
                            answer = Some(2);
                        }
                    },
                );
            });
        let answer = if open { answer } else { Some(0) };
        let Some(a) = answer else { return };
        self.confirm = None;
        match (tab_id, a) {
            (_, 0) => {}
            (Some(id), 1) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.close_tab(ctx, i);
                }
            }
            (Some(id), _) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.save(i, None, AfterSave::CloseTab);
                }
            }
            (None, 1) => {
                self.may_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            (None, _) => {
                let ids: Vec<usize> = (0..self.tabs.len())
                    .filter(|i| self.tabs[*i].modified())
                    .collect();
                for i in ids {
                    self.save(i, None, AfterSave::CloseWindow);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pieces

/// SearchBox of the Find flyout: 240 wide, the search icon 14 at 8 from the left, the text
/// from 28. Enter: next hit, Shift+Enter: the one before. `true` on Esc.
fn search_box(ui: &mut Ui, v: &mut View, doc: &DocHandle, focus: bool) -> bool {
    let id = Id::unique("search");
    let mut close = false;
    let o = egui::TextEdit::singleline(&mut v.search.query)
        .id(id)
        .hint_text(tr!("act.find_hint"))
        .desired_width(240.0)
        .min_size(vec2(240.0, tk::CONTROL_H))
        .margin(egui::Margin { left: 28, right: 8, top: 0, bottom: 0 })
        .align(egui::Align2::LEFT_CENTER)
        .show(ui);
    textinput::field(ui, &o, &v.search.query);
    let field = o.response.rect;
    let r = Rect::from_min_size(
        pos2(field.min.x + 8.0, field.center().y - 7.0),
        vec2(tk::ICON_SM, tk::ICON_SM),
    );
    w11ui::icons::paint(ui.painter(), r, Icon::Search, tk::colors(ui.visuals()).text_secondary);
    if focus {
        o.response.request_focus();
        let mut st = o.state.clone();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(v.search.query.chars().count()),
        )));
        st.store(ui.ctx(), id);
    }
    if o.response.lost_focus() {
        let (enter, shift, esc) = ui.input(|i| {
            (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape))
        });
        if esc {
            close = true;
        } else if enter {
            v.find_step(doc, shift);
            // stays in the box for the next Enter
            o.response.request_focus();
        }
    }
    if o.response.changed() && v.search.query.trim().is_empty() {
        v.find(doc);
    }
    close
}

/// InfoBar over the pages when the document is a form: what can be done, Highlight, ×.
fn form_bar(ui: &mut Ui, v: &mut View, highlight: bool, out: &mut Vec<Action>) {
    let c = tk::colors(ui.visuals());
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: tk::INSET_PANE,
            right: tk::INSET_PANE,
            top: tk::INSET_PANE,
            bottom: 0,
        })
        .show(ui, |ui| {
            tk::infobar_frame(ui.visuals(), c.accent, true).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(vec2(tk::ICON_MD, tk::ICON_MD), Sense::hover());
                    w11ui::icons::paint(ui.painter(), r, Icon::Info, c.accent);
                    ui.label(RichText::new(tr!("form.title")).strong());
                    ui.label(tr!("form.hint"));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if draw::status_button(ui, PIcon::W(Icon::Close), &tr!("dlg.close"), false)
                            .clicked()
                        {
                            v.form_bar = false;
                        }
                        let label = if highlight {
                            tr!("form.unhighlight")
                        } else {
                            tr!("form.highlight")
                        };
                        if ui.add(w11ui::button::standard(label).compact()).clicked() {
                            out.push(Action::ToggleHighlight);
                        }
                    });
                });
            });
        });
}

/// Icon, title, line and one button in the middle of the pane; `true` when it is clicked.
fn message_page(
    ui: &mut Ui,
    icon: PIcon,
    error: bool,
    title: &str,
    line: Option<&str>,
    button: Option<String>,
) -> bool {
    let mut clicked = false;
    ui.add_space(tk::SPACE_48);
    ui.vertical_centered(|ui| {
        let c = tk::colors(ui.visuals());
        let (r, _) = ui.allocate_exact_size(vec2(tk::ICON_XL, tk::ICON_XL), Sense::hover());
        draw::paint(
            ui.painter(),
            r,
            icon,
            if error { c.danger } else { c.text_secondary },
        );
        ui.add_space(tk::SPACE_12);
        ui.label(RichText::new(title).strong().size(tk::TEXT_SUBTITLE));
        if let Some(l) = line {
            ui.label(RichText::new(l).color(c.text_secondary));
        }
        if let Some(b) = button {
            ui.add_space(tk::SPACE_16);
            clicked = ui
                .add(w11ui::button::standard(b).min_width(120.0))
                .clicked();
        }
    });
    clicked
}

/// The document is locked: the password box in the middle of the pane.
fn password_page(ui: &mut Ui, bad: bool, text: &mut String) -> Option<String> {
    let mut go = None;
    ui.add_space(tk::SPACE_48);
    ui.vertical_centered(|ui| {
        let c = tk::colors(ui.visuals());
        let (r, _) = ui.allocate_exact_size(vec2(tk::ICON_XL, tk::ICON_XL), Sense::hover());
        draw::paint(ui.painter(), r, PIcon::Lock, c.text_secondary);
        ui.add_space(tk::SPACE_12);
        ui.label(
            RichText::new(tr!("pw.title"))
                .strong()
                .size(tk::TEXT_SUBTITLE),
        );
        ui.label(RichText::new(tr!("pw.hint")).color(c.text_secondary));
        ui.add_space(tk::SPACE_16);
        let id = Id::unique("password");
        let o = egui::TextEdit::singleline(text)
            .id(id)
            .password(true)
            .hint_text(tr!("pw.placeholder"))
            .desired_width(260.0)
            .min_size(vec2(260.0, tk::CONTROL_H))
            .align(egui::Align2::LEFT_CENTER)
            .show(ui);
        textinput::field(ui, &o, text);
        // the box takes the keyboard when the page opens (not again after Enter let it go)
        if text.is_empty() && ui.memory(|m| m.focused().is_none()) {
            o.response.request_focus();
        }
        if bad {
            ui.add_space(tk::SPACE_4);
            ui.label(RichText::new(tr!("pw.wrong")).color(c.danger));
        }
        ui.add_space(tk::SPACE_12);
        let enter = o.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if ui
            .add(w11ui::button::accent(tr!("pw.open")).min_width(120.0))
            .clicked()
            || enter
        {
            go = Some(std::mem::take(text));
        }
    });
    go
}

/// Icon, title, hint and the Open button, then the documents opened lately.
fn start_page(ui: &mut Ui, recent: &[PathBuf], out: &mut Vec<Action>) -> Option<PathBuf> {
    let mut go = None;
    let list: Vec<&PathBuf> = recent.iter().filter(|p| p.is_file()).collect();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(if list.is_empty() { 96.0 } else { tk::SPACE_32 });
            ui.vertical_centered(|ui| {
                let size = if list.is_empty() { 96.0 } else { 64.0 };
                ui.add(
                    egui::Image::new(egui::include_image!("../assets/wpdf.svg"))
                        .fit_to_exact_size(vec2(size, size)),
                );
                let c = tk::colors(ui.visuals());
                ui.add_space(tk::SPACE_16);
                ui.label(
                    RichText::new(tr!("start.title"))
                        .size(tk::TEXT_TITLE)
                        .strong(),
                );
                ui.add_space(tk::SPACE_4);
                ui.label(RichText::new(tr!("start.hint")).color(c.text_secondary));
                ui.add_space(tk::SPACE_16);
                // the one accent button of the page
                if ui
                    .add(w11ui::button::accent(tr!("act.open")).min_width(140.0))
                    .clicked()
                {
                    out.push(Action::Open);
                }
            });
            if list.is_empty() {
                return;
            }
            ui.add_space(tk::SPACE_32);
            let col_w = ui.available_width().min(560.0);
            let margin = ((ui.available_width() - col_w) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(margin);
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(
                        RichText::new(tr!("start.recent"))
                            .strong()
                            .size(tk::TEXT_SUBTITLE),
                    );
                    ui.add_space(tk::SPACE_8);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, p) in list.iter().enumerate() {
                        if recent_row(ui, p, i) {
                            go = Some((*p).clone());
                        }
                    }
                });
            });
            ui.add_space(tk::SPACE_24);
        });
    go
}

/// A document of the Recent list: the PDF icon, its name and its folder; rounded hover.
fn recent_row(ui: &mut Ui, p: &Path, i: usize) -> bool {
    let h = 48.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let resp = ui.interact(rect, Id::unique(("recent", i)), Sense::click());
    if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
        ui.painter()
            .rect_filled(tk::row_fill_rect(rect), tk::RADIUS_MD, f);
    }
    let c = tk::colors(ui.visuals());
    let ir = Rect::from_min_size(
        pos2(rect.min.x + tk::SPACE_12, rect.center().y - 12.0),
        vec2(24.0, 24.0),
    );
    w11ui::icons::paint_file(
        ui.painter(),
        ir,
        FileKind::Pdf,
        "pdf",
        ui.visuals().dark_mode,
    );
    let x = ir.max.x + tk::SPACE_12;
    let w = rect.max.x - x - tk::SPACE_12;
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = p.parent().map(tilde).unwrap_or_default();
    for (text, y, size, color) in [
        (name, rect.center().y - 9.0, tk::TEXT_BODY, c.text_primary),
        (dir, rect.center().y + 9.0, tk::TEXT_SMALL, c.text_secondary),
    ] {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text, egui::FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, color);
    }
    resp.on_hover_text(tilde(p)).clicked()
}

fn entry_icon(a: Action) -> Option<PIcon> {
    use Action::*;
    Some(match a {
        Open => PIcon::W(Icon::Open),
        NewWindow => PIcon::W(Icon::NewTab),
        Save => PIcon::Save,
        SaveAs => PIcon::SaveAs,
        OpenFolder => PIcon::W(Icon::Folder),
        CopyPath => PIcon::W(Icon::Copy),
        CloseTab | CloseWindow => PIcon::W(Icon::Close),
        Find | FindNext | FindPrev => PIcon::W(Icon::Search),
        ZoomIn => PIcon::ZoomIn,
        ZoomOut => PIcon::ZoomOut,
        FitWidth => PIcon::FitWidth,
        FitPage => PIcon::FitPage,
        Actual => PIcon::Actual,
        Fullscreen => PIcon::Fullscreen,
        PrevPage => PIcon::ChevronUp,
        NextPage => PIcon::ChevronDown,
        FirstPage => PIcon::W(Icon::Up),
        LastPage => PIcon::W(Icon::Down),
        GoToPage => PIcon::Pdf,
        Shortcuts => PIcon::W(Icon::Keyboard),
        About => PIcon::W(Icon::Info),
        ToggleThumbnails => PIcon::Pages,
        ToggleHighlight => PIcon::Form,
        NextTab | PrevTab | SetLanguage(_) => return None,
    })
}

fn entries_ui(ui: &mut Ui, entries: &[Entry], out: &mut Vec<Action>) {
    for e in entries {
        match e {
            Entry::Sep => ctxmenu::separator(ui),
            Entry::Sub {
                label,
                children,
                enabled,
            } => {
                ui.add_enabled_ui(*enabled, |ui| {
                    let globe: Box<dyn Fn(&Ui, Rect, Color32)> = Box::new(|ui, r, c| {
                        draw::paint_color(ui.painter(), r, PIcon::Globe, c, ui.visuals().dark_mode)
                    });
                    ctxmenu::submenu_with(ui, Some(globe), label, |ui| {
                        entries_ui(ui, children, out)
                    });
                });
            }
            Entry::Item {
                label,
                action,
                keys,
                enabled,
                check,
                ..
            } => {
                let keys = menu::keys_text(keys);
                let r = match (check, entry_icon(*action)) {
                    // a check with an icon: the accent dot of w11ui
                    (Some(c), Some(PIcon::W(i))) => ctxmenu::check_icon(ui, *c, i, label, &keys),
                    (Some(c), Some(i)) => check_row(ui, *c, i, label, &keys, *enabled),
                    (Some(c), None) => ctxmenu::check(ui, *c, label),
                    (None, icon) => draw::menu_row(ui, icon, label, &keys, *enabled),
                };
                if r.clicked() && *enabled {
                    out.push(*action);
                    ui.close();
                }
            }
        }
    }
}

/// `ctxmenu::check_icon` for the reader's own icons: the icon, and an accent dot left of it
/// when on.
fn check_row(
    ui: &mut Ui,
    on: bool,
    icon: PIcon,
    label: &str,
    keys: &str,
    enabled: bool,
) -> egui::Response {
    let r = draw::menu_row(ui, Some(icon), label, keys, enabled);
    if on {
        let accent = tk::colors(ui.visuals()).accent;
        ui.painter()
            .circle_filled(pos2(r.rect.min.x + 5.5, r.rect.center().y), 3.0, accent);
    }
    r
}
