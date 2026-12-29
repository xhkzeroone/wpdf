//! User preferences, shared by all windows (`~/.config/wpdf/settings.json`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Files kept in the start page's "Recent" list.
const RECENT_MAX: usize = 12;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The page thumbnails on the left.
    pub thumbnails: bool,
    /// Form fields drawn with a tint, so they are easy to find.
    pub highlight_fields: bool,
    /// Language code; empty = from the environment.
    pub language: String,
    /// Documents opened lately, newest first.
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            thumbnails: false,
            highlight_fields: true,
            language: String::new(),
            recent: vec![],
        }
    }
}

fn path() -> PathBuf {
    w11ui::xdg::config_home()
        .join(crate::APP_ID)
        .join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Settings as another window may have saved them, with this window's changes in `f`.
    pub fn update(&mut self, f: impl FnOnce(&mut Settings)) {
        let mut s = Settings::load();
        f(&mut s);
        s.save();
        *self = s;
    }

    fn save(&self) {
        let p = path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    pub fn add_recent(&mut self, p: &Path) {
        let p = p.to_path_buf();
        self.update(|s| {
            s.recent.retain(|q| *q != p);
            s.recent.insert(0, p);
            s.recent.truncate(RECENT_MAX);
        });
    }
}

pub fn init_language(s: &Settings) {
    let codes: Vec<&str> = w11ui::i18n::LANGUAGES.iter().map(|(c, _)| *c).collect();
    let lang = if codes.contains(&s.language.as_str()) {
        s.language.clone()
    } else {
        w11ui::i18n::detect(&codes)
    };
    w11ui::i18n::set(&lang);
}
