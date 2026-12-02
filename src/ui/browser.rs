use crate::config::{UiColors};
use crate::editor::Editor;
use crate::ui::{HelpExt, PromptExt, RenderExt};

use crossterm::{
    cursor,
    event::{
        self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
    },
    queue,
    style::{Color, Print, SetBackgroundColor, SetForegroundColor},
    terminal::{self, ClearType},
};
use std::env;
use std::fs;
use std::io::{self, stdout, Write};
use std::path::{Path, PathBuf, MAIN_SEPARATOR};

pub trait BrowserExt {
    fn run_file_browser(&mut self, is_save_context: bool) -> io::Result<Option<String>>;
}

fn initial_browser_dir(filename: Option<&str>) -> PathBuf {
    let mut dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(fname) = filename {
        let path = Path::new(fname);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            dir.join(path)
        };
        if let Some(parent) = full.parent() {
            dir = parent.to_path_buf();
        }
    }
    dir.canonicalize().unwrap_or(dir)
}

fn read_browser_entries(dir: &Path, is_save_context: bool) -> Vec<(String, bool)> {
    let mut entries = Vec::new();
    if is_save_context {
        entries.push((String::from("."), true));
    }
    if dir.parent().is_some() {
        entries.push((String::from(".."), true));
    }

    if let Ok(read_dir) = fs::read_dir(dir) {
        let mut items: Vec<(String, bool)> = read_dir
            .flatten()
            .map(|entry| {
                let is_dir = entry.path().is_dir();
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, is_dir)
            })
            .collect();

        // Order: dirs, files, dot-dirs, dot-files (case-insensitive)
        items.sort_by_cached_key(|(name, is_dir)| {
            (name.starts_with('.'), !*is_dir, name.to_lowercase())
        });
        entries.extend(items);
    }

    entries
}

fn draw_browser(
    out: &mut io::Stdout,
    cols: u16,
    rows: u16,
    colors: UiColors,
    current_dir: &Path,
    entries: &[(String, bool)],
    selected: usize,
    scroll: usize,
) -> io::Result<()> {
    let visible_rows = rows.saturating_sub(3) as usize;
    let title_fg = if colors.is_dark {
        Color::Reset
    } else {
        Color::Rgb { r: 0, g: 50, b: 150 }
    };

    let title = " xnano File Browser ";
    let path_str = current_dir.to_string_lossy();
    let title_len = title.chars().count();
    let path_len = path_str.chars().count();
    let center_start = (cols as usize).saturating_sub(path_len) / 2;
    let pad1_len = center_start.saturating_sub(title_len);
    let pad2_len = (cols as usize).saturating_sub(title_len + pad1_len + path_len);

    queue!(
        out,
        SetBackgroundColor(colors.bg),
        terminal::Clear(ClearType::All),
        cursor::MoveTo(0, 0),
        SetBackgroundColor(colors.menu_bg),
        SetForegroundColor(colors.accent),
        Print(title),
        SetForegroundColor(title_fg),
        Print(" ".repeat(pad1_len)),
        Print(path_str.as_ref()),
        Print(" ".repeat(pad2_len))
    )?;

    for i in 0..visible_rows {
        queue!(out, cursor::MoveTo(0, (i + 1) as u16))?;
        let idx = scroll + i;

        if let Some((name, is_dir)) = entries.get(idx) {
            let prefix = if *is_dir { "(dir)  " } else { "       " };
            let mut truncated = String::with_capacity(cols as usize);
            let mut char_count = 0;
            for ch in prefix.chars().chain(name.chars()).take(cols as usize) {
                truncated.push(ch);
                char_count += 1;
            }
            let pad = " ".repeat((cols as usize).saturating_sub(char_count));
            let row_bg = if idx == selected { colors.selected_bg } else { colors.bg };

            queue!(
                out,
                SetBackgroundColor(row_bg),
                SetForegroundColor(colors.fg),
                Print(&truncated),
                Print(pad)
            )?;
        } else {
            queue!(out, SetBackgroundColor(colors.bg), terminal::Clear(ClearType::UntilNewLine))?;
        }
    }

    let col_width = (cols as usize) / 6;
    Editor::draw_menu_line(
        out,
        rows.saturating_sub(2),
        cols,
        col_width,
        &[("Enter", " Select"), ("  ^Y", " Prev Pg")],
        colors.menu_bg,
        colors.accent,
        colors.fg,
    )?;
    Editor::draw_menu_line(
        out,
        rows.saturating_sub(1),
        cols,
        col_width,
        &[("   ^C", " Cancel"), ("^Spc", " Next Pg")],
        colors.menu_bg,
        colors.accent,
        colors.fg,
    )?;

    out.flush()
}

impl BrowserExt for Editor {
    fn run_file_browser(&mut self, is_save_context: bool) -> io::Result<Option<String>> {
        let mut current_dir = initial_browser_dir(self.filename.as_deref());
        let colors = self.colors;
        // let colors = Self::get_theme_colors(&self.theme_set.themes[&self.current_theme]);
        let mut selected = 0;
        let mut scroll = 0;

        loop {
            let entries = read_browser_entries(&current_dir, is_save_context);
            let max_idx = entries.len().saturating_sub(1);
            selected = selected.min(max_idx);

            loop {
                let mut out = stdout();
                let (cols, rows) = terminal::size()?;
                let visible_rows = rows.saturating_sub(3) as usize;

                if selected < scroll {
                    scroll = selected;
                } else if visible_rows > 0 && selected >= scroll + visible_rows {
                    scroll = selected + 1 - visible_rows;
                }

                draw_browser(&mut out, cols, rows, colors, &current_dir, &entries, selected, scroll)?;

                let mut trigger_enter = false;
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        let is_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                        match (key.code, is_ctrl) {
                            (KeyCode::Esc, _) | (KeyCode::Char('c'), true) => return Ok(None),
                            (KeyCode::Up, _) | (KeyCode::Char('p'), true) => {
                                selected = selected.saturating_sub(1);
                            }
                            (KeyCode::Down, _) | (KeyCode::Char('n'), true) => {
                                selected = (selected + 1).min(max_idx);
                            }
                            (KeyCode::PageUp | KeyCode::F(7), _) | (KeyCode::Char('y'), true) => {
                                selected = selected.saturating_sub(visible_rows);
                            }
                            (KeyCode::PageDown | KeyCode::F(8), _) | (KeyCode::Char(' '), true) => {
                                selected = (selected + visible_rows).min(max_idx);
                            }
                            (KeyCode::Enter, _) => trigger_enter = true,
                            _ => {}
                        }
                    }
                    Event::Mouse(mouse) => match mouse.kind {
                        MouseEventKind::ScrollUp => selected = selected.saturating_sub(1),
                        MouseEventKind::ScrollDown => selected = (selected + 1).min(max_idx),
                        MouseEventKind::Down(MouseButton::Left) => {
                            let (cols, rows) = terminal::size()?;
                            let visible_rows = rows.saturating_sub(3) as usize;
                            let top_menu_row = rows.saturating_sub(2);

                            if mouse.row >= top_menu_row {
                                let is_top = mouse.row == top_menu_row;
                                let col_width = ((cols as usize) / 6).max(1);
                                let col_idx = (mouse.column as usize) / col_width;
                                match (is_top, col_idx) {
                                    (true, 0) => trigger_enter = true,
                                    (true, 1) => selected = selected.saturating_sub(visible_rows),
                                    (false, 0) => return Ok(None),
                                    (false, 1) => selected = (selected + visible_rows).min(max_idx),
                                    _ => {}
                                }
                            } else if mouse.row > 0 && (mouse.row as usize) <= visible_rows {
                                let clicked_idx = scroll + (mouse.row as usize) - 1;
                                if clicked_idx < entries.len() {
                                    if selected == clicked_idx {
                                        trigger_enter = true;
                                    } else {
                                        selected = clicked_idx;
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }

                if trigger_enter {
                    let Some((name, is_dir)) = entries.get(selected) else {
                        continue;
                    };

                    if *is_dir {
                        if name == "." {
                            let mut prefill = current_dir.to_string_lossy().into_owned();
                            if !prefill.ends_with(MAIN_SEPARATOR) {
                                prefill.push(MAIN_SEPARATOR);
                            }
                            if let Some(input) = self.inline_prompt("File name to write: ", &prefill)? {
                                let target = PathBuf::from(&input);
                                if let Some(parent) = target.parent() {
                                    if !parent.as_os_str().is_empty() && !parent.exists() {
                                        self.set_status(String::from(
                                            "File not saved. Directory does not exist.",
                                        ));
                                        return Ok(None);
                                    }
                                }
                                return Ok(Some(input));
                            }
                            continue;
                        } else if name == ".." {
                            if let Some(parent) = current_dir.parent() {
                                current_dir = parent.to_path_buf();
                            }
                        } else {
                            let next = current_dir.join(name);
                            current_dir = next.canonicalize().unwrap_or(next);
                        }
                        selected = 0;
                        scroll = 0;
                        break;
                    } else {
                        return Ok(Some(
                            current_dir.join(name).to_string_lossy().into_owned(),
                        ));
                    }
                }
            }
        }
    }
}

