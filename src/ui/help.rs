use crate::editor::Editor;
use crate::ui::RenderExt;

use crossterm::{
    cursor,
    event::{
        self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
    },
    queue,
    style::{Print, SetBackgroundColor, SetForegroundColor},
    terminal::{self, ClearType},
};
use std::io::{self, stdout, Write};

fn help_lines(is_homebrew: bool) -> Vec<&'static str> {
    let update_line = if is_homebrew {
        "    M+V       Upgrade via Homebrew"
    } else {
        "    M+V       Open update URL"
    };

    vec![
        "  Notation:",
        "    ^T   ---> Ctrl+T ",
        "    M+T  ---> Meta+T (Alt+T)",
        "",
        "  - On MacOS, make sure you have 'Use Option as Meta' selected ",
        "    in your terminal settings",
        "",
        "  - Settings are stored in ~/.config/xnano/xnanorc",
        "  - Themes are stored in ~/.config/xnano/themes",
        "  - Additional .tmTheme themes can be added to ~/.config/xnano/themes",
        "",
        "  Movement:",
        "    ^P, Up                 Move up one line",
        "    ^N, Down               Move down one line",
        "    ^Y, M+P, PgUp, F7      Move up one page",
        "    ^Space, M+N, PgDn, F8  Move down one page",
        "    ^B, Left               Move left/back one character",
        "    ^F, Right              Move right/forward one character",
        "    M+B, M+Left            Move left/back one word",
        "    M+F, M+Right           Move right/forward one word",
        "    ^A                     Move to start of line",
        "    ^E                     Move to end of line",
        "    M+M                    Mark current line",
        "    M+,                    Move to previous mark",
        "    M+.                    Move to next mark",
        "    ^], M+]                Go to matching bracket",
        "",
        "  Editing:",
        "    M+U          Undo last action",
        "    M+R          Redo last undone action",
        "    ^C           Copy marked text or current line",
        "    ^K, F9       Cut current line into clipboard",
        "    ^V, ^U, F10  Paste contents of clipboard",
        "    ^D, Del      Delete character under cursor",
        "    Backspace    Delete character before cursor",
        "    ^J, F4       Justify current paragraph",
        "    ^I, Tab      Insert tab",
        "    ^^, M+A      Mark beginning of selected text.",
        "                 This key also unselects text.",
        "                 Note: ^^ = Ctrl+^ = Ctrl+Shift+6",
        "",
        "  Search & Replace:",
        "    ^W, F6  Where is (Search)",
        "    ^\\      Search and Replace",
        "",
        "  File & System:",
        "    ^O, F3  Write Out (Save)",
        "    ^R, F5  Read File (Insert)",
        "    ^H, F1  Get Help (this screen)",
        "    ^X, F2  Exit xnano",
        "",
        "  Tools:",
        "    M+C, F11  Current Position",
        "    ^L        Go to line number",
        "    ^T, F12   To Spell (Spell check)",
        "              Does NOT work in Windows",
        "    M+T       Cycle Syntax Theme",
        "    M+L       Toggle Line Numbers",
        "    M+S       Toggle Soft Wrap",
        "    M+O       Toggle Menu Pages",
        "    M+E       Toggle Mouse Capture",
        update_line,
        " ",
        "  Buffers:",
        "    M+I     New buffer",
        "    M+>,    Next buffer",
        "    M+<,    Previous buffer",
        "",
        "  Written by: Matt Bognar, https://github.com/mabognar",
        " ",
    ]
}

pub trait HelpExt {
    fn clear_status(&mut self);
    fn set_status(&mut self, message: String);
    fn show_help(&mut self) -> io::Result<()>;
}

fn truncate_to_cols(s: &str, max_cols: usize) -> &str {
    match s.char_indices().nth(max_cols) {
        Some((byte_idx, _)) => &s[..byte_idx],
        None => s,
    }
}

fn split_hotkey_line(line: &str) -> Option<(&str, &str)> {
    if !line.starts_with("    ") || line.starts_with("     ") {
        return None;
    }

    let mut found_double_space = false;
    let mut prev_space = false;

    for (idx, c) in line.char_indices().skip(4) {
        if c == ' ' {
            if prev_space {
                found_double_space = true;
            }
            prev_space = true;
        } else {
            if found_double_space {
                return Some(line.split_at(idx));
            }
            prev_space = false;
        }
    }

    None
}

impl HelpExt for Editor {
    fn clear_status(&mut self) {
        self.status_message.clear();
        self.status_time = None;
    }

    fn set_status(&mut self, message: String) {
        self.status_message = message;
        self.status_time = Some(std::time::Instant::now());
    }

    fn show_help(&mut self) -> io::Result<()> {
        let mut scroll_offset = 0;
        let colors = self.colors;
        let lines = help_lines(self.is_homebrew());

        loop {
            let mut out = stdout();
            let (cols, rows) = terminal::size()?;
            let visible_rows = rows.saturating_sub(3) as usize;
            let max_offset = lines.len().saturating_sub(visible_rows);
            scroll_offset = scroll_offset.min(max_offset);

            let title = " xnano Help Viewer ";
            let title_len = title.chars().count();
            let pad1_len = (cols as usize).saturating_sub(title_len) / 2;
            let pad2_len = (cols as usize).saturating_sub(title_len + pad1_len);

            queue!(
                out,
                SetBackgroundColor(colors.bg),
                terminal::Clear(ClearType::All),
                cursor::MoveTo(0, 0),
                SetBackgroundColor(colors.menu_bg),
                SetForegroundColor(colors.accent),
                Print(" ".repeat(pad1_len)),
                Print(title),
                Print(" ".repeat(pad2_len)),
                SetBackgroundColor(colors.bg),
                SetForegroundColor(colors.fg)
            )?;

            for i in 0..visible_rows {
                queue!(out, cursor::MoveTo(0, (i + 1) as u16))?;
                if let Some(&line) = lines.get(scroll_offset + i) {
                    let truncated = truncate_to_cols(line, cols as usize);
                    if let Some((hotkey, desc)) = split_hotkey_line(truncated) {
                        queue!(
                            out,
                            SetForegroundColor(colors.accent),
                            Print(hotkey),
                            SetForegroundColor(colors.fg),
                            Print(desc)
                        )?;
                    } else {
                        queue!(out, SetForegroundColor(colors.fg), Print(truncated))?;
                    }
                }
                queue!(out, terminal::Clear(ClearType::UntilNewLine))?;
            }

            let col_width = (cols as usize) / 6;
            Self::draw_menu_line(
                &mut out,
                rows.saturating_sub(2),
                cols,
                col_width,
                &[("", ""), ("  ^Y", " Prev Pg")],
                colors.menu_bg,
                colors.accent,
                colors.fg,
            )?;
            Self::draw_menu_line(
                &mut out,
                rows.saturating_sub(1),
                cols,
                col_width,
                &[("^X", " Exit Help"), ("^Spc", " Next Pg")],
                colors.menu_bg,
                colors.accent,
                colors.fg,
            )?;
            out.flush()?;

            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    let is_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                    match (key.code, is_ctrl) {
                        (KeyCode::Char('h' | 'x'), true) | (KeyCode::F(2) | KeyCode::Esc, _) => {
                            break;
                        }
                        (KeyCode::Up, _) | (KeyCode::Char('p'), true) => {
                            scroll_offset = scroll_offset.saturating_sub(1);
                        }
                        (KeyCode::Down, _) | (KeyCode::Char('n'), true) => {
                            scroll_offset = (scroll_offset + 1).min(max_offset);
                        }
                        (KeyCode::PageUp | KeyCode::F(7), _) | (KeyCode::Char('y'), true) => {
                            scroll_offset = scroll_offset.saturating_sub(visible_rows);
                        }
                        (KeyCode::PageDown | KeyCode::F(8), _) | (KeyCode::Char(' '), true) => {
                            scroll_offset = (scroll_offset + visible_rows).min(max_offset);
                        }
                        _ => {}
                    }
                }
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => scroll_offset = scroll_offset.saturating_sub(3),
                    MouseEventKind::ScrollDown => {
                        scroll_offset = (scroll_offset + 3).min(max_offset);
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        let (cols, rows) = terminal::size()?;
                        let top_menu_row = rows.saturating_sub(2);
                        if mouse.row >= top_menu_row {
                            let is_top = mouse.row == top_menu_row;
                            let col_width = ((cols as usize) / 6).max(1);
                            let col_idx = (mouse.column as usize) / col_width;
                            match (is_top, col_idx) {
                                (true, 1) => {
                                    scroll_offset = scroll_offset.saturating_sub(visible_rows);
                                }
                                (false, 0) => break,
                                (false, 1) => {
                                    scroll_offset = (scroll_offset + visible_rows).min(max_offset);
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        self.clear_status();
        self.draw_screen()?;
        Ok(())
    }
}

// use crate::editor::Editor;
// use crate::ui::RenderExt;
//
// use crossterm::{
//     cursor,
//     event::{
//         self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
//     },
//     queue,
//     style::{Print, SetBackgroundColor, SetForegroundColor},
//     terminal::{self, ClearType},
// };
// use std::io::{self, stdout, Write};
//
// const HELP_LINES: &[&str] = &[
//     "  Notation:",
//     "    ^T   ---> Ctrl+T ",
//     "    M+T  ---> Meta+T (Alt+T)",
//     "",
//     "  - On MacOS, make sure you have 'Use Option as Meta' selected ",
//     "    in your terminal settings",
//     "",
//     "  - Settings are stored in ~/.config/xnano/xnanorc",
//     "  - Themes are stored in ~/.config/xnano/themes",
//     "  - Additional .tmTheme themes can be added to ~/.config/xnano/themes",
//     "",
//     "  Movement:",
//     "    ^P, Up                 Move up one line",
//     "    ^N, Down               Move down one line",
//     "    ^Y, M+P, PgUp, F7      Move up one page",
//     "    ^Space, M+N, PgDn, F8  Move down one page",
//     "    ^B, Left               Move left/back one character",
//     "    ^F, Right              Move right/forward one character",
//     "    M+B, M+Left            Move left/back one word",
//     "    M+F, M+Right           Move right/forward one word",
//     "    ^A                     Move to start of line",
//     "    ^E                     Move to end of line",
//     "    M+M                    Mark current line",
//     "    M+,                    Move to previous mark",
//     "    M+.                    Move to next mark",
//     "    ^], M+]                Go to matching bracket",
//     "",
//     "  Editing:",
//     "    M+U          Undo last action",
//     "    M+R          Redo last undone action",
//     "    ^C           Copy marked text or current line",
//     "    ^K, F9       Cut current line into clipboard",
//     "    ^V, ^U, F10  Paste contents of clipboard",
//     "    ^D, Del      Delete character under cursor",
//     "    Backspace    Delete character before cursor",
//     "    ^J, F4       Justify current paragraph",
//     "    ^I, Tab      Insert tab",
//     "    ^^, M+A      Mark beginning of selected text.",
//     "                 This key also unselects text.",
//     "                 Note: ^^ = Ctrl+^ = Ctrl+Shift+6",
//     "",
//     "  Search & Replace:",
//     "    ^W, F6  Where is (Search)",
//     "    ^\\      Search and Replace",
//     "",
//     "  File & System:",
//     "    ^O, F3  Write Out (Save)",
//     "    ^R, F5  Read File (Insert)",
//     "    ^H, F1  Get Help (this screen)",
//     "    ^X, F2  Exit xnano",
//     "",
//     "  Tools:",
//     "    M+C, F11  Current Position",
//     "    ^L        Go to line number",
//     "    ^T, F12   To Spell (Spell check)",
//     "              Does NOT work in Windows",
//     "    M+T       Cycle Syntax Theme",
//     "    M+L       Toggle Line Numbers",
//     "    M+S       Toggle Soft Wrap",
//     "    M+O       Toggle Menu Pages",
//     "    M+E       Toggle Mouse Capture",
//     " ",
//     "  Buffers:",
//     "    M+I     New buffer",
//     "    M+>,    Next buffer",
//     "    M+<,    Previous buffer",
//     "",
//     "  Written by: Matt Bognar, https://github.com/mabognar",
//     " ",
// ];
//
// pub trait HelpExt {
//     fn clear_status(&mut self);
//     fn set_status(&mut self, message: String);
//     fn show_help(&mut self) -> io::Result<()>;
// }
//
// fn truncate_to_cols(s: &str, max_cols: usize) -> &str {
//     match s.char_indices().nth(max_cols) {
//         Some((byte_idx, _)) => &s[..byte_idx],
//         None => s,
//     }
// }
//
// fn split_hotkey_line(line: &str) -> Option<(&str, &str)> {
//     if !line.starts_with("    ") || line.starts_with("     ") {
//         return None;
//     }
//
//     let mut found_double_space = false;
//     let mut prev_space = false;
//
//     for (idx, c) in line.char_indices().skip(4) {
//         if c == ' ' {
//             if prev_space {
//                 found_double_space = true;
//             }
//             prev_space = true;
//         } else {
//             if found_double_space {
//                 return Some(line.split_at(idx));
//             }
//             prev_space = false;
//         }
//     }
//
//     None
// }
//
// impl HelpExt for Editor {
//     fn clear_status(&mut self) {
//         self.status_message.clear();
//         self.status_time = None;
//     }
//
//     fn set_status(&mut self, message: String) {
//         self.status_message = message;
//         self.status_time = Some(std::time::Instant::now());
//     }
//
//     fn show_help(&mut self) -> io::Result<()> {
//         let mut scroll_offset = 0;
//         let colors = self.colors;
//         // let colors = Self::get_theme_colors(&self.theme_set.themes[&self.current_theme]);
//
//         loop {
//             let mut out = stdout();
//             let (cols, rows) = terminal::size()?;
//             let visible_rows = rows.saturating_sub(3) as usize;
//             let max_offset = HELP_LINES.len().saturating_sub(visible_rows);
//             scroll_offset = scroll_offset.min(max_offset);
//
//             let title = " xnano Help Viewer ";
//             let title_len = title.chars().count();
//             let pad1_len = (cols as usize).saturating_sub(title_len) / 2;
//             let pad2_len = (cols as usize).saturating_sub(title_len + pad1_len);
//
//             queue!(
//                 out,
//                 SetBackgroundColor(colors.bg),
//                 terminal::Clear(ClearType::All),
//                 cursor::MoveTo(0, 0),
//                 SetBackgroundColor(colors.menu_bg),
//                 SetForegroundColor(colors.accent),
//                 Print(" ".repeat(pad1_len)),
//                 Print(title),
//                 Print(" ".repeat(pad2_len)),
//                 SetBackgroundColor(colors.bg),
//                 SetForegroundColor(colors.fg)
//             )?;
//
//             for i in 0..visible_rows {
//                 queue!(out, cursor::MoveTo(0, (i + 1) as u16))?;
//                 if let Some(&line) = HELP_LINES.get(scroll_offset + i) {
//                     let truncated = truncate_to_cols(line, cols as usize);
//                     if let Some((hotkey, desc)) = split_hotkey_line(truncated) {
//                         queue!(
//                             out,
//                             SetForegroundColor(colors.accent),
//                             Print(hotkey),
//                             SetForegroundColor(colors.fg),
//                             Print(desc)
//                         )?;
//                     } else {
//                         queue!(out, SetForegroundColor(colors.fg), Print(truncated))?;
//                     }
//                 }
//                 queue!(out, terminal::Clear(ClearType::UntilNewLine))?;
//             }
//
//             let col_width = (cols as usize) / 6;
//             Self::draw_menu_line(
//                 &mut out,
//                 rows.saturating_sub(2),
//                 cols,
//                 col_width,
//                 &[("", ""), ("  ^Y", " Prev Pg")],
//                 colors.menu_bg,
//                 colors.accent,
//                 colors.fg,
//             )?;
//             Self::draw_menu_line(
//                 &mut out,
//                 rows.saturating_sub(1),
//                 cols,
//                 col_width,
//                 &[("^X", " Exit Help"), ("^Spc", " Next Pg")],
//                 colors.menu_bg,
//                 colors.accent,
//                 colors.fg,
//             )?;
//             out.flush()?;
//
//             match event::read()? {
//                 Event::Key(key) if key.kind == KeyEventKind::Press => {
//                     let is_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
//                     match (key.code, is_ctrl) {
//                         (KeyCode::Char('h' | 'x'), true) | (KeyCode::F(2) | KeyCode::Esc, _) => {
//                             break;
//                         }
//                         (KeyCode::Up, _) | (KeyCode::Char('p'), true) => {
//                             scroll_offset = scroll_offset.saturating_sub(1);
//                         }
//                         (KeyCode::Down, _) | (KeyCode::Char('n'), true) => {
//                             scroll_offset = (scroll_offset + 1).min(max_offset);
//                         }
//                         (KeyCode::PageUp | KeyCode::F(7), _) | (KeyCode::Char('y'), true) => {
//                             scroll_offset = scroll_offset.saturating_sub(visible_rows);
//                         }
//                         (KeyCode::PageDown | KeyCode::F(8), _) | (KeyCode::Char(' '), true) => {
//                             scroll_offset = (scroll_offset + visible_rows).min(max_offset);
//                         }
//                         _ => {}
//                     }
//                 }
//                 Event::Mouse(mouse) => match mouse.kind {
//                     MouseEventKind::ScrollUp => scroll_offset = scroll_offset.saturating_sub(3),
//                     MouseEventKind::ScrollDown => {
//                         scroll_offset = (scroll_offset + 3).min(max_offset);
//                     }
//                     MouseEventKind::Down(MouseButton::Left) => {
//                         let (cols, rows) = terminal::size()?;
//                         let top_menu_row = rows.saturating_sub(2);
//                         if mouse.row >= top_menu_row {
//                             let is_top = mouse.row == top_menu_row;
//                             let col_width = ((cols as usize) / 6).max(1);
//                             let col_idx = (mouse.column as usize) / col_width;
//                             match (is_top, col_idx) {
//                                 (true, 1) => {
//                                     scroll_offset = scroll_offset.saturating_sub(visible_rows);
//                                 }
//                                 (false, 0) => break,
//                                 (false, 1) => {
//                                     scroll_offset = (scroll_offset + visible_rows).min(max_offset);
//                                 }
//                                 _ => {}
//                             }
//                         }
//                     }
//                     _ => {}
//                 },
//                 _ => {}
//             }
//         }
//
//         self.clear_status();
//         self.draw_screen()?;
//         Ok(())
//     }
// }
//
