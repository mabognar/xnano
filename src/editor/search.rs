use crate::editor::{EditExt, Editor, MovementExt};
use crate::ui::{HelpExt, PromptExt};
use std::io;

pub trait SearchExt {
    fn replace(&mut self) -> io::Result<()>;
    fn where_is(&mut self) -> io::Result<()>;
}

impl Editor {
    fn prompt_regex(&mut self, label: &str) -> io::Result<Option<(String, regex::Regex)>> {
        let prompt_text = match self.last_search.as_deref() {
            Some(last) => format!("{label} [{last}]: "),
            None => format!("{label}: "),
        };

        let Some(mut query) = self.prompt(&prompt_text, false)? else {
            return Ok(None);
        };

        if query.is_empty() {
            let Some(ref last) = self.last_search else {
                self.set_status(String::from("Cancelled"));
                return Ok(None);
            };
            query = last.clone();
        } else {
            self.last_search = Some(query.clone());
        }

        match regex::Regex::new(&query) {
            Ok(re) => Ok(Some((query, re))),
            Err(_) => {
                self.set_status(String::from("Invalid RegEx pattern"));
                Ok(None)
            }
        }
    }
}

impl SearchExt for Editor {
    fn replace(&mut self) -> io::Result<()> {
        let Some((query, re)) = self.prompt_regex("Search to replace")? else {
            return Ok(());
        };

        let Some(replacement) = self.prompt(&format!("Replace \"{query}\" with: "), false)? else {
            return Ok(());
        };

        let mut current_idx = self.get_cursor_char_idx();
        let mut changes_made = 0;
        let mut replace_all = false;
        let mut wrapped = false;

        loop {
            let text = self.buffer.to_string();
            let current_byte = self.buffer.char_to_byte(current_idx);

            let Some(mat) = re.find_at(&text, current_byte) else {
                if current_idx > 0 && !wrapped {
                    current_idx = 0;
                    wrapped = true;
                    continue;
                }
                break;
            };

            let start_idx = self.buffer.byte_to_char(mat.start());
            let end_idx = self.buffer.byte_to_char(mat.end());

            self.set_cursor_from_char_idx(start_idx);
            self.scroll()?;

            let expanded = re.replace(mat.as_str(), replacement.as_str()).into_owned();

            let do_replace = if replace_all {
                true
            } else {
                let match_len = end_idx - start_idx;
                self.highlight_match = Some((self.cursor_y, self.cursor_x, self.cursor_x + match_len));
                let action = self.prompt_replace("Replace this instance?")?;
                self.highlight_match = None;

                match action {
                    Some('y') => true,
                    Some('n') => false,
                    Some('a') => {
                        replace_all = true;
                        true
                    }
                    Some(_) => unreachable!(),
                    None => {
                        self.set_status(String::from("Cancelled"));
                        return Ok(());
                    }
                }
            };

            if do_replace {
                self.snapshot();
                self.buffer.remove(start_idx..end_idx);
                self.buffer.insert(start_idx, &expanded);
                let repl_len = expanded.chars().count();
                current_idx = start_idx + repl_len;
                if repl_len == 0 && start_idx == end_idx {
                    if current_idx < self.buffer.len_chars() {
                        current_idx += 1;
                    } else {
                        break;
                    }
                }
                changes_made += 1;
                self.mark_modified();
            } else if end_idx > start_idx {
                current_idx = end_idx;
            } else if current_idx < self.buffer.len_chars() {
                current_idx += 1;
            } else {
                break;
            }
        }

        if changes_made > 0 {
            self.set_status(format!("Replaced {changes_made} occurrences"));
        } else {
            self.set_status(String::from("No matches found"));
        }
        Ok(())
    }

    fn where_is(&mut self) -> io::Result<()> {
        let Some((query, re)) = self.prompt_regex("Search")? else {
            return Ok(());
        };

        let text = self.buffer.to_string();
        let total_chars = self.buffer.len_chars();
        let mut current_idx = self.get_cursor_char_idx();
        let mut found_any = false;
        let mut wrapped = false;

        // If standing on a match from a previous search, bump forward 1 char to cycle
        let initial_byte = self.buffer.char_to_byte(current_idx);
        if let Some(mat) = re.find_at(&text, initial_byte) {
            if mat.start() == initial_byte && current_idx < total_chars {
                current_idx += 1;
            }
        }

        loop {
            let current_byte = self.buffer.char_to_byte(current_idx);
            let Some(mat) = re.find_at(&text, current_byte) else {
                if current_idx > 0 && !wrapped {
                    current_idx = 0;
                    wrapped = true;
                    self.set_status(String::from("Search wrapped to top"));
                    continue;
                }
                let msg = if found_any {
                    String::from("No more matches found")
                } else {
                    format!("Pattern \"{query}\" not found")
                };
                self.set_status(msg);
                break;
            };

            let start_idx = self.buffer.byte_to_char(mat.start());
            let end_idx = self.buffer.byte_to_char(mat.end());

            self.set_cursor_from_char_idx(start_idx);
            self.scroll()?;

            let match_len = end_idx - start_idx;
            self.highlight_match = Some((self.cursor_y, self.cursor_x, self.cursor_x + match_len));
            let action = self.prompt_yn(&format!("Find next instance \"{query}\"? "))?;
            self.highlight_match = None;
            found_any = true;

            match action {
                Some(true) => {
                    self.clear_status();
                    if end_idx > start_idx {
                        current_idx = end_idx;
                    } else if current_idx < total_chars {
                        current_idx += 1;
                    } else {
                        break;
                    }
                }
                Some(false) => {
                    self.clear_status();
                    break;
                }
                None => {
                    self.set_status(String::from("Search cancelled"));
                    break;
                }
            }
        }

        Ok(())
    }
}

