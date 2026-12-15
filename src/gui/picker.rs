//! A small file browser. Wayland has no native drag and drop in winit and
//! OpenBSD has no desktop portal, so choosing files is done in the app.

use super::icons::{icon, Icon};
use super::theme::{self, Colors, Kind};
use crate::util::format_bytes;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Element, Fill, Length};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Pick any number of files and folders to send.
    Items,
    /// Pick one folder (the download folder).
    Folder,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
}

pub struct Picker {
    pub mode: Mode,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub selected: BTreeSet<PathBuf>,
    pub hidden: bool,
    pub input: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(PathBuf),
    Toggle(PathBuf),
    Up,
    Home,
    Hidden,
    Input(String),
    Go,
    Confirm,
    Cancel,
}

/// Directories first, then names, ignoring case.
pub fn list_dir(dir: &Path, hidden: bool) -> std::io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !hidden && name.starts_with('.') {
                return None;
            }
            // Follows symlinks: a link to a folder is a folder.
            let meta = std::fs::metadata(e.path()).ok()?;
            Some(Entry { name, path: e.path(), is_dir: meta.is_dir(), size: if meta.is_file() { meta.len() } else { 0 } })
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(entries)
}

impl Picker {
    pub fn new(mode: Mode, start: PathBuf) -> Self {
        let start = if start.is_dir() { start } else { dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")) };
        let mut picker = Self {
            mode,
            dir: start.clone(),
            entries: Vec::new(),
            selected: BTreeSet::new(),
            hidden: false,
            input: String::new(),
            error: None,
        };
        picker.go(start);
        picker
    }

    pub fn go(&mut self, dir: PathBuf) {
        match list_dir(&dir, self.hidden) {
            Ok(entries) => {
                self.entries = entries;
                self.input = dir.display().to_string();
                self.dir = dir;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Cannot open {}: {e}", dir.display())),
        }
    }

    /// Returns `Some(result)` when the browser is done.
    pub fn update(&mut self, msg: Msg) -> Option<Option<Vec<PathBuf>>> {
        match msg {
            Msg::Open(dir) => self.go(dir),
            Msg::Toggle(path) => {
                if self.mode == Mode::Items && !self.selected.remove(&path) {
                    self.selected.insert(path);
                }
            }
            Msg::Up => {
                if let Some(parent) = self.dir.parent() {
                    self.go(parent.to_path_buf());
                }
            }
            Msg::Home => {
                if let Some(home) = dirs::home_dir() {
                    self.go(home);
                }
            }
            Msg::Hidden => {
                self.hidden = !self.hidden;
                let dir = self.dir.clone();
                self.go(dir);
            }
            Msg::Input(s) => self.input = s,
            Msg::Go => {
                let target = expand_home(self.input.trim());
                if target.is_dir() {
                    self.go(target);
                } else {
                    self.error = Some(format!("{} is not a folder.", target.display()));
                }
            }
            Msg::Cancel => return Some(None),
            Msg::Confirm => {
                return Some(Some(match self.mode {
                    Mode::Folder => vec![self.dir.clone()],
                    Mode::Items => self.selected.iter().cloned().collect(),
                }));
            }
        }
        None
    }

    pub fn view(&self, c: Colors) -> Element<'_, Msg> {
        let title = match self.mode {
            Mode::Items => "Choose files and folders",
            Mode::Folder => "Choose a folder",
        };
        let nav = |label: &'static str, msg: Msg| {
            button(text(label).size(14)).padding([6, 12]).style(theme::button_style(c, Kind::Secondary)).on_press(msg)
        };
        let header = column![
            text(title).size(20),
            row![
                nav("Up", Msg::Up),
                nav("Home", Msg::Home),
                text_input("Path", &self.input).on_input(Msg::Input).on_submit(Msg::Go).padding(8).size(14).width(Fill),
                nav(if self.hidden { "Hide hidden" } else { "Show hidden" }, Msg::Hidden),
            ]
            .spacing(8)
            .align_y(iced::Center),
        ]
        .spacing(12);

        let mut list = column![].spacing(2);
        if self.entries.is_empty() {
            list = list.push(container(text("This folder is empty.").size(14).color(c.muted)).padding(16));
        }
        for e in &self.entries {
            let selected = self.selected.contains(&e.path);
            let mark = if selected { icon(Icon::Check, 16.0, c.accent) } else { Space::new().width(16).height(16).into() };
            let kind_icon = icon(if e.is_dir { Icon::Folder } else { Icon::File }, 18.0, if e.is_dir { c.accent } else { c.muted });
            let size = if e.is_dir { String::new() } else { format_bytes(e.size) };
            let label = row![
                mark,
                kind_icon,
                text(e.name.clone()).size(15).width(Fill),
                text(size).size(13).color(c.muted),
            ]
            .spacing(10)
            .align_y(iced::Center);
            // A folder opens on click; the check mark column toggles it.
            let main = button(label)
                .width(Fill)
                .padding([7, 10])
                .style(theme::row_button(c, selected))
                .on_press(if e.is_dir && self.mode == Mode::Items {
                    Msg::Open(e.path.clone())
                } else if e.is_dir {
                    Msg::Open(e.path.clone())
                } else {
                    Msg::Toggle(e.path.clone())
                });
            let row_el: Element<Msg> = if e.is_dir && self.mode == Mode::Items {
                row![
                    main,
                    button(text(if selected { "Selected" } else { "Select" }).size(13))
                        .padding([6, 10])
                        .style(theme::button_style(c, if selected { Kind::Primary } else { Kind::Ghost }))
                        .on_press(Msg::Toggle(e.path.clone()))
                ]
                .spacing(6)
                .align_y(iced::Center)
                .into()
            } else if self.mode == Mode::Folder && !e.is_dir {
                continue;
            } else {
                main.into()
            };
            list = list.push(row_el);
        }

        let n = self.selected.len();
        let summary = match self.mode {
            Mode::Items if n == 0 => "Nothing selected".to_string(),
            Mode::Items => format!("{n} selected"),
            Mode::Folder => self.dir.display().to_string(),
        };
        let confirm_label = match self.mode {
            Mode::Items => "Add",
            Mode::Folder => "Use this folder",
        };
        let can_confirm = self.mode == Mode::Folder || n > 0;
        let mut confirm = button(text(confirm_label).size(15)).padding([9, 20]).style(theme::button_style(c, Kind::Primary));
        if can_confirm {
            confirm = confirm.on_press(Msg::Confirm);
        }
        let footer = row![
            text(summary).size(14).color(c.muted).width(Fill),
            button(text("Cancel").size(15)).padding([9, 18]).style(theme::button_style(c, Kind::Ghost)).on_press(Msg::Cancel),
            confirm,
        ]
        .spacing(10)
        .align_y(iced::Center);

        let mut body = column![header].spacing(14);
        if let Some(err) = &self.error {
            body = body.push(text(err.clone()).size(13).color(c.danger));
        }
        body = body
            .push(container(scrollable(container(list).padding(6)).height(Fill)).style(theme::card(c)).height(Fill).width(Fill))
            .push(footer);
        container(body).padding(24).width(Length::Fill).height(Length::Fill).into()
    }
}

fn expand_home(input: &str) -> PathBuf {
    if let Some(rest) = input.strip_prefix('~') {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest.trim_start_matches('/'));
        }
    }
    PathBuf::from(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_first_and_hides_dotfiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.txt"), "x").unwrap();
        std::fs::write(dir.path().join("A.txt"), "x").unwrap();
        std::fs::write(dir.path().join(".hidden"), "x").unwrap();
        std::fs::create_dir(dir.path().join("zdir")).unwrap();
        let names: Vec<String> = list_dir(dir.path(), false).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["zdir", "A.txt", "b.txt"]);
        assert_eq!(list_dir(dir.path(), true).unwrap().len(), 4);
    }

    #[test]
    fn selection_and_confirm() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let mut p = Picker::new(Mode::Items, dir.path().to_path_buf());
        assert!(p.update(Msg::Toggle(file.clone())).is_none());
        assert_eq!(p.update(Msg::Confirm), Some(Some(vec![file.clone()])));
        p.update(Msg::Toggle(file));
        assert!(p.selected.is_empty());
        assert_eq!(p.update(Msg::Cancel), Some(None));
    }

    #[test]
    fn folder_mode_returns_the_current_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Picker::new(Mode::Folder, dir.path().to_path_buf());
        assert_eq!(p.update(Msg::Confirm), Some(Some(vec![dir.path().to_path_buf()])));
    }
}
