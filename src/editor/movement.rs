use crate::editor::Editor;
use crate::ui::{HelpExt, PromptExt};

use crossterm::terminal;
use std::io;

pub trait MovementExt {
    fn cur_pos(&mut self);
    fn get_cursor_char_idx(&self) -> usize;
    fn get_visual_cursor_x(&self) -> usize;
    fn get_visual_line_width(&self, y: usize) -> usize;
    fn go_to_line(&mut self) -> io::Result<()>;
    fn go_to_matching_bracket(&mut self);
    fn line_len(&self, y: usize) -> usize;
    fn move_down(&mut self);
    fn move_left(&mut self);
    fn move_right(&mut self);
    fn move_to_end_of_line(&mut self);
    fn move_to_start_of_line(&mut self);
    fn move_up(&mut self);
    fn move_word_left(&mut self);
    fn move_word_right(&mut self);
    fn page_down(&mut self) -> io::Result<()>;
    fn page_up(&mut self) -> io::Result<()>;
    fn scroll(&mut self) -> io::Result<()>;
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn visual_width(chars: impl Iterator<Item = char>) -> usize {
    let mut width = 0;
    for ch in chars {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        width += if ch == '\t' { 4 - (width % 4) } else { 1 };
    }
    width
}

impl Editor {
    pub(crate) fn set_cursor_from_char_idx(&mut self, idx: usize) {
        let safe_idx = idx.min(self.buffer.len_chars());
        self.cursor_y = self.buffer.char_to_line(safe_idx);
        self.cursor_x = safe_idx - self.buffer.line_to_char(self.cursor_y);
        self.desired_cursor_x = self.cursor_x;
    }
}

impl MovementExt for Editor {
    fn cur_pos(&mut self) {
        self.set_status(format!(
            "line {}/{}, col {}, char {}",
            self.cursor_y + 1,
            self.buffer.len_lines(),
            self.cursor_x + 1,
            self.buffer.len_chars()
        ));
    }

    fn get_cursor_char_idx(&self) -> usize {
        self.buffer.line_to_char(self.cursor_y) + self.cursor_x
    }

    fn get_visual_cursor_x(&self) -> usize {
        if self.cursor_y >= self.buffer.len_lines() {
            return 0;
        }
        visual_width(self.buffer.line(self.cursor_y).chars().take(self.cursor_x))
    }

    fn get_visual_line_width(&self, y: usize) -> usize {
        if y >= self.buffer.len_lines() {
            return 0;
        }
        visual_width(self.buffer.line(y).chars())
    }

    fn go_to_line(&mut self) -> io::Result<()> {
        if let Some(input) = self.prompt("Enter line number: ", false)? {
            if let Ok(line) = input.trim().parse::<usize>() {
                self.cursor_y = line
                    .saturating_sub(1)
                    .min(self.buffer.len_lines().saturating_sub(1));
                self.cursor_x = 0;
                self.desired_cursor_x = 0;
                self.clear_status();
            } else {
                self.set_status(String::from("Invalid line number"));
            }
        }
        Ok(())
    }

    fn go_to_matching_bracket(&mut self) {
        let len = self.buffer.len_chars();
        let idx = self.get_cursor_char_idx();
        if idx >= len {
            return;
        }

        let current = self.buffer.char(idx);
        let (target, forward) = match current {
            '(' => (')', true),
            '[' => (']', true),
            '{' => ('}', true),
            ')' => ('(', false),
            ']' => ('[', false),
            '}' => ('{', false),
            _ => {
                self.set_status(String::from("Not on a bracket"));
                return;
            }
        };

        let mut depth = 1usize;
        let mut i = idx;
        loop {
            if forward {
                i += 1;
                if i >= len {
                    break;
                }
            } else {
                if i == 0 {
                    break;
                }
                i -= 1;
            }

            let c = self.buffer.char(i);
            if c == current {
                depth += 1;
            } else if c == target {
                depth -= 1;
                if depth == 0 {
                    self.set_cursor_from_char_idx(i);
                    self.set_status(String::from("Jumped to matching bracket"));
                    return;
                }
            }
        }

        let msg = if forward {
            "No matching closing bracket found"
        } else {
            "No matching opening bracket found"
        };
        self.set_status(String::from(msg));
    }

    fn line_len(&self, y: usize) -> usize {
        if y >= self.buffer.len_lines() {
            return 0;
        }
        let line = self.buffer.line(y);
        let mut len = line.len_chars();
        if len > 0 && line.char(len - 1) == '\n' {
            len -= 1;
        }
        if len > 0 && line.char(len - 1) == '\r' {
            len -= 1;
        }
        len
    }

    fn move_down(&mut self) {
        if self.cursor_y < self.buffer.len_lines().saturating_sub(1) {
            self.cursor_y += 1;
            self.cursor_x = self.desired_cursor_x.min(self.line_len(self.cursor_y));
        }
    }

    fn move_left(&mut self) {
        let idx = self.get_cursor_char_idx();
        if idx > 0 {
            self.set_cursor_from_char_idx(idx - 1);
        }
    }

    fn move_right(&mut self) {
        let idx = self.get_cursor_char_idx();
        if idx < self.buffer.len_chars() {
            self.set_cursor_from_char_idx(idx + 1);
        }
    }

    fn move_to_end_of_line(&mut self) {
        self.cursor_x = self.line_len(self.cursor_y);
        self.desired_cursor_x = self.cursor_x;
    }

    fn move_to_start_of_line(&mut self) {
        self.cursor_x = 0;
        self.desired_cursor_x = 0;
    }

    fn move_up(&mut self) {
        if self.cursor_y > 0 {
            self.cursor_y -= 1;
            self.cursor_x = self.desired_cursor_x.min(self.line_len(self.cursor_y));
        }
    }

    fn move_word_left(&mut self) {
        let mut idx = self.get_cursor_char_idx();
        if idx == 0 {
            return;
        }

        while idx > 0 && !is_word_char(self.buffer.char(idx - 1)) {
            idx -= 1;
        }
        while idx > 0 && is_word_char(self.buffer.char(idx - 1)) {
            idx -= 1;
        }
        self.set_cursor_from_char_idx(idx);
    }

    fn move_word_right(&mut self) {
        let mut idx = self.get_cursor_char_idx();
        let len = self.buffer.len_chars();
        if idx >= len {
            return;
        }

        while idx < len && is_word_char(self.buffer.char(idx)) {
            idx += 1;
        }
        while idx < len && !is_word_char(self.buffer.char(idx)) {
            idx += 1;
        }
        self.set_cursor_from_char_idx(idx);
    }

    fn page_down(&mut self) -> io::Result<()> {
        let (_, rows) = terminal::size()?;
        let visible_rows = rows.saturating_sub(4) as usize;
        let max_y = self.buffer.len_lines().saturating_sub(1);
        self.cursor_y = (self.cursor_y + visible_rows).min(max_y);
        self.cursor_x = self.desired_cursor_x.min(self.line_len(self.cursor_y));
        Ok(())
    }

    fn page_up(&mut self) -> io::Result<()> {
        let (_, rows) = terminal::size()?;
        let visible_rows = rows.saturating_sub(4) as usize;
        self.cursor_y = self.cursor_y.saturating_sub(visible_rows);
        self.cursor_x = self.desired_cursor_x.min(self.line_len(self.cursor_y));
        Ok(())
    }

    fn scroll(&mut self) -> io::Result<()> {
        let (cols, rows) = terminal::size()?;
        let visible_rows = rows.saturating_sub(4) as usize;

        let gutter_width = self.gutter_width();
        let available_width = (cols as usize).saturating_sub(gutter_width).max(1);

        if self.soft_wrap {
            self.col_offset = 0;

            if self.cursor_y < self.row_offset {
                self.row_offset = self.cursor_y;
            } else {
                let mut screen_rows_used = self.get_visual_cursor_x() / available_width;
                let mut required_row_offset = self.cursor_y;

                while required_row_offset > 0 {
                    let prev_line = required_row_offset - 1;
                    let w = self.get_visual_line_width(prev_line);
                    let line_rows = if w == 0 { 1 } else { (w - 1) / available_width + 1 };

                    if screen_rows_used + line_rows >= visible_rows {
                        break;
                    }
                    screen_rows_used += line_rows;
                    required_row_offset -= 1;
                }

                if self.row_offset < required_row_offset {
                    self.row_offset = required_row_offset;
                }
            }
        } else {
            if self.cursor_y < self.row_offset {
                self.row_offset = self.cursor_y;
            } else if self.cursor_y >= self.row_offset + visible_rows {
                self.row_offset = self.cursor_y.saturating_sub(visible_rows.saturating_sub(1));
            }

            // Horizontal scrolling: jump half a page when cursor leaves viewport
            let visual_x = self.get_visual_cursor_x();
            if visual_x < self.col_offset || visual_x >= self.col_offset + available_width {
                self.col_offset = visual_x.saturating_sub(available_width / 2);
            }
        }

        Ok(())
    }
}

