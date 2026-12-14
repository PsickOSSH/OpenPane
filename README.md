# OpenPane

> **AI-assisted project.** The code of this project was written with the help of an AI assistant,
> directed and tested by the author. Expect rough edges and please report any bug you find.

A free, open source dual-pane file manager for Windows, written in Rust with
[egui](https://github.com/emilk/egui).

🇬🇧 English · 🇫🇷 Français · 🇪🇸 Español · 🇩🇪 Deutsch · 🇮🇹 Italiano

## Features

**Browsing**
- Two panes (source in blue, destination in red), tabs, history, favorites
- Customizable folder tree: Windows pinned folders, This PC, network, Recycle Bin, Linux (WSL),
  cloud folders, libraries, FTP sites, file collections
- Details, list, thumbnail and flat views; sorting and grouping remembered for each folder
- Selectable columns, optional folder sizes, color comparison of the two panes
- Preview pane (images, text, PDF, documents, video, audio, archives) and metadata pane

**Files**
- Copy, move, delete, rename and drag and drop, including to and from Windows Explorer
- Job queue with progress and pause; undo (Ctrl+Z) and redo (Ctrl+Y)
- Advanced rename: wildcards, regular expressions, letter case, numbering
- Instant search (Windows index), duplicate finder, folder synchronization
- ZIP, 7z and RAR archives browsed like folders; ZIP and 7z creation
- FTP, FTPS and SFTP servers, with interrupted downloads resumed automatically
- Phones connected over USB

**Windows integration**
- The Windows right-click menu, including its extensions
- An "OpenPane" submenu in the Windows right-click menu (files, folders, drives, desktop),
  enabled in *Settings*; on Windows 11 it is under "Show more options"
- Can replace Explorer to open folders, drives and the Recycle Bin
- Color labels, OneDrive and Git badges

**Updates**
- Checks the GitHub releases at startup (can be turned off in *Settings*), shows the new version
  and its release notes, and opens the installer download when you ask for it
- To publish a new version: raise `version` in `Cargo.toml`, build the installer, then create a
  release tagged `v<version>` with the installer attached

**Customization**
- Follows the system language by default, changeable in *Settings → Language*
- Light, dark or system theme
- Toolbar, keyboard shortcuts, custom buttons, layouts and tab groups

## Building

You need Windows 10 or 11 and [Rust](https://www.rust-lang.org/tools/install), with the Visual
Studio C++ build tools (offered by the Rust installer).

```sh
git clone <repository-url>
cd <repository-folder>
cargo build --release
```

The program is then in `target/release/openpane.exe`. The "Help" button lists the keyboard
shortcuts.

If you use it in place of Explorer, enable the setting once the program is in its final location:
Windows remembers its path.

## Creating the installer

Install [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`),
then run:

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

The result is `installer\output\OpenPane-Setup-<version>.exe`. It installs for the current user,
without administrator rights, and uninstalling gives folders and the right-click menu back to
Windows.

## Limitations

- RAR and 7z archives cannot be modified, and RAR archives cannot be created.
- Automatic resume only applies to downloads from a server.
- "Open file location" opens the folder but does not select the file.
- Another file manager that hooks into Explorer can still take over some of these actions, even
  when OpenPane is the default.
- Only tested on Windows.

## Scripts and extensions

A PowerShell (`.ps1`) or Python (`.py`) script placed in `%APPDATA%\OpenPane\scripts` becomes a
command (Tools menu, or right-click → Scripts). It receives the selected paths as arguments, and its
output is displayed.

Options are set with comments at the top of the script. Their keywords are in French:

| Comment | Meaning |
|---|---|
| `# nom: …` | name of the command |
| `# description: …` | description |
| `# fichiers: jpg, png` | file types it applies to (`dossier` for folders) |
| `# barre: oui` | adds a toolbar button |
| `# fenetre: oui` | runs in its own window |

The folder shown in the other pane is available in the `OPENPANE_AUTRE_DOSSIER` environment variable.

## Translating

The source code and its comments are in French, and French strings are the translation keys. All
translations are in [`lang/translations.tsv`](lang/translations.tsv): one line per string, with
tab-separated columns (French, English, Spanish, German, Italian).

- **Fix a translation**: edit its column, then rebuild. Keep the parts in braces, such as `{}` or
  `{name}`, as they are.
- **Add a string**: write it in French in the code with `tr("…")`, or `tf!("… {}", value)` instead
  of `format!`, then add its line to the table.
- **Add a language**: add a column to the table, the language to `LANGS` and its flag to
  `paint_flag` (`src/i18n.rs`).

## Project layout

| Folder | Content |
|---|---|
| `src/` | the application |
| `lang/` | translations |
| `i18n-macro/` | the small `tf!` macro for translated text |
| `assets/` | icons |
| `vendor/` | two slightly modified libraries |

In `vendor/`, `egui_glow` adds a text contrast setting (sharper light theme) and `egui-winit` fixes
drag and drop from 7-Zip. Both are licensed under MIT / Apache-2.0.

## License

[MIT](LICENSE)
