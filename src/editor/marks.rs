use crate::editor::{Editor, MovementExt};
use crate::ui::HelpExt;
use std::cmp::Ordering;
use std::io;

pub trait MarkExt {
    fn adjust_marks_on_delete(&mut self, deleted_line: usize);
    fn goto_next_mark(&mut self) -> io::Result<()>;
    fn goto_prev_mark(&mut self) -> io::Result<()>;
    fn toggle_line_mark(&mut self);
    fn toggle_mark(&mut self);
}

impl Editor {
    fn goto_mark(&mut self, next: bool) -> io::Result<()> {
        if self.line_marks.is_empty() {
            self.set_status(String::from("No marks set"));
            return Ok(());
        }

        let target = if next {
            self.line_marks
                .range((self.cursor_y + 1)..)
                .next()
                .or_else(|| self.line_marks.first())
                .copied()
        } else {
            self.line_marks
                .range(..self.cursor_y)
                .next_back()
                .or_else(|| self.line_marks.last())
                .copied()
        };

        if let Some(line) = target {
            self.cursor_y = line;
            self.cursor_x = 0;
            self.desired_cursor_x = 0;
            self.scroll()?;
            let msg = if next {
                "Jumped to next mark"
            } else {
                "Jumped to previous mark"
            };
            self.set_status(String::from(msg));
        }
        Ok(())
    }
}

impl MarkExt for Editor {
    fn adjust_marks_on_delete(&mut self, deleted_line: usize) {
        self.line_marks = self
            .line_marks
            .iter()
            .filter_map(|&mark| match mark.cmp(&deleted_line) {
                Ordering::Less => Some(mark),
                Ordering::Equal => None,
                Ordering::Greater => Some(mark - 1),
            })
            .collect();
    }

    fn goto_next_mark(&mut self) -> io::Result<()> {
        self.goto_mark(true)
    }

    fn goto_prev_mark(&mut self) -> io::Result<()> {
        self.goto_mark(false)
    }

    fn toggle_line_mark(&mut self) {
        if self.line_marks.remove(&self.cursor_y) {
            self.set_status(String::from("Mark removed"));
        } else {
            self.line_marks.insert(self.cursor_y);
            self.set_status(String::from("Mark set"));
        }
    }

    fn toggle_mark(&mut self) {
        if self.mark.is_some() {
            self.mark = None;
            self.set_status(String::from("Unselected text"));
        } else {
            self.mark = Some(self.get_cursor_char_idx());
            self.set_status(String::from("Mark Set"));
        }
    }
}

