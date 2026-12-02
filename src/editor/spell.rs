use crate::config::ConfigExt;
use crate::editor::{EditExt, Editor, MenuState, MovementExt};
use crate::ui::{HelpExt, PromptExt, RenderExt};

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

pub trait SpellExt {
    fn find_next_misspelled(&self, start_idx: usize) -> Option<(String, usize, usize)>;
    fn get_suggestions(word: &str, dict: &HashSet<String>) -> Vec<String>;
    fn get_distance(a: &str, b: &str) -> usize;
    fn load_dictionary() -> HashSet<String>;
    fn spell_check(&mut self) -> io::Result<()>;
}

fn load_words_from_file(path: &Path, dict: &mut HashSet<String>) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        dict.insert(line.trim().to_lowercase());
    }
    true
}

fn capitalize_like(original: &str, suggestion: String) -> String {
    if !original.chars().next().is_some_and(char::is_uppercase) {
        return suggestion;
    }
    let mut chars = suggestion.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

impl SpellExt for Editor {
    fn find_next_misspelled(&self, start_idx: usize) -> Option<(String, usize, usize)> {
        let dict = self.dictionary.as_ref()?;
        let total = self.buffer.len_chars();
        if start_idx >= total {
            return None;
        }

        let mut word_start = None;
        let mut word = String::new();

        for (i, c) in self.buffer.chars_at(start_idx).enumerate() {
            let actual_idx = start_idx + i;
            if c.is_alphabetic() {
                if word_start.is_none() {
                    word_start = Some(actual_idx);
                }
                word.push(c);
            } else if let Some(start) = word_start.take() {
                if !dict.contains(&word.to_lowercase()) {
                    return Some((word, start, actual_idx));
                }
                word.clear();
            }
        }

        if let Some(start) = word_start {
            if !dict.contains(&word.to_lowercase()) {
                return Some((word, start, total));
            }
        }
        None
    }

    fn get_suggestions(word: &str, dict: &HashSet<String>) -> Vec<String> {
        let mut scored: Vec<(&str, usize)> = dict
            .iter()
            .filter(|w| (w.len() as isize - word.len() as isize).abs() <= 2)
            .filter_map(|w| {
                let dist = Self::get_distance(word, w);
                (dist <= 3).then_some((w.as_str(), dist))
            })
            .collect();

        scored.sort_unstable_by_key(|&(_, dist)| dist);
        scored.into_iter().take(6).map(|(w, _)| w.to_string()).collect()
    }

    fn get_distance(a: &str, b: &str) -> usize {
        let a: Vec<char> = a.chars().collect();
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        let mut curr = vec![0; b.len() + 1];

        for (i, &a_char) in a.iter().enumerate() {
            curr[0] = i + 1;
            for (j, &b_char) in b.iter().enumerate() {
                let cost = usize::from(a_char != b_char);
                curr[j + 1] = (curr[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
            }
            std::mem::swap(&mut prev, &mut curr);
        }
        prev[b.len()]
    }

    fn load_dictionary() -> HashSet<String> {
        let mut dict = HashSet::new();

        for path in ["/usr/share/dict/words", "/usr/dict/words"] {
            if load_words_from_file(Path::new(path), &mut dict) {
                break;
            }
        }

        if let Some(base) = Self::get_base_dir() {
            load_words_from_file(&base.join("custom_dict.txt"), &mut dict);
        }

        dict
    }

    fn spell_check(&mut self) -> io::Result<()> {
        let original_menu = self.menu_state;
        self.dictionary.get_or_insert_with(Self::load_dictionary);

        let mut current_idx = 0;
        let mut corrections = 0;

        while let Some((word, start, end)) = self.find_next_misspelled(current_idx) {
            let lower_word = word.to_lowercase();
            if self.ignored_words.contains(&lower_word) {
                current_idx = end;
                continue;
            }

            self.set_cursor_from_char_idx(start);
            self.scroll()?;

            let word_len = word.chars().count();
            self.highlight_match = Some((self.cursor_y, self.cursor_x, self.cursor_x + word_len));
            self.draw_screen()?;

            let dict = self.dictionary.as_ref().unwrap();
            self.current_suggestions = Self::get_suggestions(&lower_word, dict)
                .into_iter()
                .take(5)
                .map(|s| capitalize_like(&word, s))
                .collect();

            self.menu_state = MenuState::SpellCheck;
            let choice_result = self.prompt("Replace with: ", false)?;
            self.menu_state = original_menu;

            let suggestions = std::mem::take(&mut self.current_suggestions);
            self.highlight_match = None;

            let Some(choice) = choice_result else {
                self.set_status(String::from("Spell check cancelled"));
                return Ok(());
            };

            let choice_clean = choice.trim().to_lowercase();
            if choice_clean == "i" {
                self.ignored_words.insert(lower_word);
                current_idx = end;
            } else if choice_clean == "a" {
                self.dictionary.as_mut().unwrap().insert(lower_word.clone());
                if let Some(base) = Self::get_base_dir() {
                    if let Ok(mut file) = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(base.join("custom_dict.txt"))
                    {
                        let _ = writeln!(file, "{lower_word}");
                    }
                }
                current_idx = end;
            } else {
                let replacement = match choice_clean.parse::<usize>() {
                    Ok(num) if num > 0 && num <= suggestions.len() => Some(suggestions[num - 1].as_str()),
                    Ok(_) => None,
                    Err(_) if !choice.is_empty() => Some(choice.as_str()),
                    Err(_) => None,
                };

                if let Some(repl) = replacement {
                    self.snapshot();
                    self.buffer.remove(start..end);
                    self.buffer.insert(start, repl);
                    current_idx = start + repl.chars().count();
                    corrections += 1;
                    self.mark_modified();
                } else {
                    current_idx = end;
                }
            }
        }

        self.set_status(format!(
            "Spell check complete. {corrections} corrections made."
        ));
        Ok(())
    }
}

