# wpdf

Windows 11 style PDF reader for Linux (KDE Plasma 6 on Wayland first), built on
[`w11ui`](https://github.com/xhkzeroone/w11ui) + egui, with [Poppler](https://poppler.freedesktop.org/)
(through [`poppler-rs`](https://crates.io/crates/poppler-rs)) for rendering. Every document is a tab
in the title bar, like the other w11ui apps. **PDF forms can be filled in and saved.** The binary is
`wpdf`.

![A form being filled in](docs/screenshots/form.png)

| Find in the document | Page thumbnails |
| --- | --- |
| ![Find: results highlighted, the current one framed](docs/screenshots/search.png) | ![Thumbnails on the left](docs/screenshots/thumbnails.png) |
| **Unsaved changes are asked about** | |
| ![Save your changes?](docs/screenshots/save-changes.png) | |

```sh
git clone --recursive https://github.com/xhkzeroone/wpdf.git   # w11ui is a submodule
cd wpdf
cargo run --release -- ~/Documents/form.pdf
./install.sh                     # install for this user (~/.local/bin/wpdf, menu entry, icon)
```

Needs `poppler-glib` (≥ 24.12) and `cairo` with their development files (Arch: `poppler-glib`;
Debian/Ubuntu: `libpoppler-glib-dev libcairo2-dev`).

Command line: `wpdf [FILE.pdf…]`. When a window is already open, the documents open in it as new
tabs (in the window used last). That window is brought to the front; when it cannot be (on Wayland, started without an activation token, e.g. from a terminal), a new window opens instead. `wpdf --new-window` opens a new window. `wpdf` without arguments,
when no window is open, opens again the documents of the window closed last, each at its page and
zoom (`~/.config/wpdf/session.json`); with a window open, it opens a new one.

**Live tile** on the [wdock](https://github.com/xhkzeroone/wdock) Start screen: the first page of
the last three documents, each then its name, the page the reader stopped at (when the window
closed last remembers it) or the number of pages, and its folder. Small PNGs of the first page
are kept in `~/.cache/wpdf/tile/`. `wpdf --tile` writes it; the dock runs it every hour
(`X-W11-Tile`), a window writes it when a document opens and when it closes.

## Forms

Text fields (one line, several lines, passwords, a maximum length), check boxes, radio buttons,
combo boxes and list boxes (one or several items) are filled in where they are on the page:

- A click on a text field opens an editor over it, in the field's own font size; Enter (one-line
  fields) or a click elsewhere keeps the text, Esc puts it back.
- Tab / Shift+Tab go from field to field in reading order; Space or Enter checks a box, picks a
  radio button or opens a combo box's list.
- A click on a list box's row picks it; Ctrl+click adds or removes a row (multiple choice).
- Read-only fields are not editable. Fields are tinted so they are easy to find (View →
  Highlight form fields, or the button in the toolbar).

Poppler draws the fields' new appearance after every change, and Save (Ctrl+S) / Save as write it
into the file, so any other reader shows the same thing. A dot on the tab marks a document with
changes; closing the tab or the window asks to save them first.

## Other features

- Continuous pages, opened with the first page whole in the window; fit width (Ctrl+2), fit page (Ctrl+0), 100 % (Ctrl+1), Ctrl+wheel or a pinch
  zooms around the pointer; only the pages in view are rendered, at the screen's resolution.
- Find (the search button or Ctrl+F opens its flyout; Enter / F3 / Shift+F3; Esc closes it) with every result highlighted; page thumbnails (F4); go to page
  (Ctrl+G or the page box of the status bar); full screen (F11).
- Password-protected documents ask for the password.
- A document changed by another program opens again (unless it has changes of its own).
- Plasma's global menu, the desktop's file dialogs, tabs dragged between windows, English and
  Vietnamese.

Not there yet: selecting and copying text, links, the outline, printing, annotations.

## Development

`cargo test` fills in, saves and opens again a form made by `tools/make-form-pdf.py`. Debug builds
read input steps from `WPDF_SCRIPT` (see `src/script.rs`), to try the window without a person.

License: GPL-3.0-or-later.
