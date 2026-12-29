//! Actions and the menus (the in-window menu bar and Plasma's global menu share one list).

use w11ui::MenuItem as M;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    NewWindow,
    Save,
    SaveAs,
    OpenFolder,
    CopyPath,
    CloseTab,
    CloseWindow,
    Find,
    FindNext,
    FindPrev,
    ZoomIn,
    ZoomOut,
    FitWidth,
    FitPage,
    Actual,
    ToggleThumbnails,
    ToggleHighlight,
    Fullscreen,
    PrevPage,
    NextPage,
    FirstPage,
    LastPage,
    GoToPage,
    NextTab,
    PrevTab,
    SetLanguage(usize),
    Shortcuts,
    About,
}

pub struct MenuState {
    pub has_doc: bool,
    /// The document has changes not saved yet.
    pub modified: bool,
    pub has_fields: bool,
    pub thumbnails: bool,
    pub highlight: bool,
    pub fullscreen: bool,
    pub lang: String,
}

/// One entry of the menus.
pub enum Entry {
    Item {
        label: String,
        action: Action,
        keys: &'static [&'static str],
        enabled: bool,
        icon: &'static str,
        check: Option<bool>,
    },
    Sub {
        label: String,
        children: Vec<Entry>,
        enabled: bool,
    },
    Sep,
}

fn item(label: String, action: Action, keys: &'static [&'static str], icon: &'static str) -> Entry {
    Entry::Item {
        label,
        action,
        keys,
        enabled: true,
        icon,
        check: None,
    }
}

impl Entry {
    fn enabled(mut self, e: bool) -> Self {
        match &mut self {
            Entry::Item { enabled, .. } | Entry::Sub { enabled, .. } => *enabled = e,
            Entry::Sep => {}
        }
        self
    }
    fn checked(mut self, c: bool) -> Self {
        if let Entry::Item { check, .. } = &mut self {
            *check = Some(c);
        }
        self
    }
}

/// Shortcut text as shown in the in-window menu ("Ctrl+Shift+S").
pub fn keys_text(keys: &[&str]) -> String {
    keys.iter()
        .map(|k| match *k {
            "Control" => "Ctrl".to_string(),
            "=" => "+".to_string(),
            "Left" => "←".to_string(),
            "Right" => "→".to_string(),
            k if k.len() == 1 => k.to_uppercase(),
            k => k.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub fn build(st: &MenuState) -> Vec<(String, Vec<Entry>)> {
    use Action::*;
    let d = st.has_doc;
    let file = vec![
        item(tr!("act.open"), Open, &["Control", "o"], "document-open"),
        item(
            tr!("act.new_window"),
            NewWindow,
            &["Control", "Shift", "n"],
            "window-new",
        ),
        Entry::Sep,
        item(tr!("act.save"), Save, &["Control", "s"], "document-save").enabled(d && st.modified),
        item(
            tr!("act.save_as"),
            SaveAs,
            &["Control", "Shift", "s"],
            "document-save-as",
        )
        .enabled(d),
        Entry::Sep,
        item(
            tr!("act.open_folder"),
            OpenFolder,
            &[],
            "document-open-folder",
        )
        .enabled(d),
        item(
            tr!("act.copy_path"),
            CopyPath,
            &["Control", "Shift", "c"],
            "edit-copy-path",
        )
        .enabled(d),
        Entry::Sep,
        item(
            tr!("act.close_tab"),
            CloseTab,
            &["Control", "w"],
            "tab-close",
        ),
        item(
            tr!("act.close_window"),
            CloseWindow,
            &["Control", "Shift", "w"],
            "window-close",
        ),
    ];
    let edit = vec![
        item(tr!("act.find"), Find, &["Control", "f"], "edit-find").enabled(d),
        item(tr!("act.find_next"), FindNext, &["F3"], "go-down-search").enabled(d),
        item(
            tr!("act.find_prev"),
            FindPrev,
            &["Shift", "F3"],
            "go-up-search",
        )
        .enabled(d),
    ];
    let langs: Vec<Entry> = w11ui::i18n::LANGUAGES
        .iter()
        .enumerate()
        .map(|(i, (code, name))| {
            item((*name).into(), SetLanguage(i), &[], "").checked(st.lang == *code)
        })
        .collect();
    let view = vec![
        item(tr!("act.zoom_in"), ZoomIn, &["Control", "="], "zoom-in").enabled(d),
        item(tr!("act.zoom_out"), ZoomOut, &["Control", "-"], "zoom-out").enabled(d),
        item(
            tr!("act.actual"),
            Actual,
            &["Control", "1"],
            "zoom-original",
        )
        .enabled(d),
        item(
            tr!("act.fit_width"),
            FitWidth,
            &["Control", "2"],
            "zoom-fit-width",
        )
        .enabled(d),
        item(
            tr!("act.fit_page"),
            FitPage,
            &["Control", "0"],
            "zoom-fit-best",
        )
        .enabled(d),
        Entry::Sep,
        item(tr!("act.thumbnails"), ToggleThumbnails, &["F4"], "").checked(st.thumbnails),
        item(tr!("act.highlight"), ToggleHighlight, &[], "")
            .checked(st.highlight)
            .enabled(st.has_fields),
        Entry::Sep,
        item(
            tr!("act.fullscreen"),
            Fullscreen,
            &["F11"],
            "view-fullscreen",
        )
        .checked(st.fullscreen),
        Entry::Sep,
        Entry::Sub {
            label: tr!("menu.language"),
            children: langs,
            enabled: true,
        },
    ];
    let go = vec![
        item(tr!("act.prev_page"), PrevPage, &["Left"], "go-previous").enabled(d),
        item(tr!("act.next_page"), NextPage, &["Right"], "go-next").enabled(d),
        Entry::Sep,
        item(tr!("act.first_page"), FirstPage, &["Home"], "go-first").enabled(d),
        item(tr!("act.last_page"), LastPage, &["End"], "go-last").enabled(d),
        Entry::Sep,
        item(
            tr!("act.go_to_page"),
            GoToPage,
            &["Control", "g"],
            "go-jump",
        )
        .enabled(d),
    ];
    let help = vec![
        item(
            tr!("act.shortcuts"),
            Shortcuts,
            &[],
            "help-keyboard-shortcuts",
        ),
        item(tr!("act.about"), About, &[], "help-about"),
    ];
    vec![
        (tr!("menu.file"), file),
        (tr!("menu.edit"), edit),
        (tr!("menu.view"), view),
        (tr!("menu.go"), go),
        (tr!("menu.help"), help),
    ]
}

/// Same menus for the Plasma global menu.
pub fn global(menus: &[(String, Vec<Entry>)]) -> Vec<M<Action>> {
    fn conv(e: &Entry) -> M<Action> {
        match e {
            Entry::Sep => M::separator(),
            Entry::Sub {
                label,
                children,
                enabled,
            } => M::submenu(label.clone(), children.iter().map(conv).collect()).enabled(*enabled),
            Entry::Item {
                label,
                action,
                keys,
                enabled,
                icon,
                check,
            } => {
                let mut m = M::action(label.clone(), *action).enabled(*enabled);
                if !keys.is_empty() {
                    m = m.shortcut(keys);
                }
                if !icon.is_empty() {
                    m = m.icon(icon);
                }
                if let Some(c) = check {
                    m = m.checked(*c);
                }
                m
            }
        }
    }
    menus
        .iter()
        .map(|(l, items)| M::submenu(l.clone(), items.iter().map(conv).collect()))
        .collect()
}
