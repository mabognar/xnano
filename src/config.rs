use crate::editor::edit::EditExt;
use crate::editor::Editor;

use crossterm::style::Color;
use include_dir::{include_dir, Dir};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use syntect::highlighting::Theme;

static BUNDLED_THEMES: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/themes");

#[derive(Clone, Copy)]
pub struct UiColors {
    pub accent: Color,
    pub bg: Color,
    pub fg: Color,
    pub is_dark: bool,
    pub menu_bg: Color,
    pub selected_bg: Color,
    pub title: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

pub trait ConfigExt {
    fn apply_cursor_color(&self);
    fn cycle_theme(&mut self);
    fn get_base_dir() -> Option<PathBuf>;
    fn get_config_path() -> Option<PathBuf>;
    fn get_theme_colors(theme: &Theme) -> UiColors;
    fn get_themes_dir() -> Option<PathBuf>;
    fn initialize_themes() -> std::io::Result<()>;
    fn load_config() -> (String, bool, bool, bool);
    fn save_config(&self);
}

impl ConfigExt for Editor {
    fn apply_cursor_color(&self) {
        let cursor_hex = if self.colors.is_dark { "#646464" } else { "#b4b4b4" };
        print!("\x1b]12;{cursor_hex}\x07");
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    fn cycle_theme(&mut self) {
        let mut themes: Vec<&str> = self.theme_set.themes.keys().map(String::as_str).collect();
        themes.sort_unstable();

        let Some(idx) = themes.iter().position(|&t| t == self.current_theme) else {
            return;
        };

        self.current_theme = themes[(idx + 1) % themes.len()].to_string();
        self.colors = Self::get_theme_colors(&self.theme_set.themes[&self.current_theme]);
        self.apply_cursor_color();
        self.save_config();

        self.clear_cache();
        for state in &mut self.inactive_buffers {
            state.highlight_cache.clear();
        }

        self.status_message = format!("Theme changed to: {}", self.current_theme);
        self.status_time = Some(std::time::Instant::now());
    }
    
    fn get_base_dir() -> Option<PathBuf> {
        let home = env::var("HOME")
            .or_else(|_| env::var("USERPROFILE"))
            .ok()
            .filter(|h| !h.is_empty())?;

        let home_path = Path::new(&home);
        let new_dir = home_path.join(".config").join("xnano");
        let _ = fs::create_dir_all(&new_dir);

        // Migrate custom dictionary from the old location if it exists
        let old_dict = home_path.join(".xnano").join("custom_dict.txt");
        let new_dict = new_dir.join("custom_dict.txt");
        if old_dict.exists() && !new_dict.exists() {
            let _ = fs::rename(old_dict, new_dict);
        }

        Some(new_dir)
    }

    fn get_config_path() -> Option<PathBuf> {
        Self::get_base_dir().map(|p| p.join("xnanorc"))
    }

    fn get_theme_colors(theme: &Theme) -> UiColors {
        let raw_bg = theme.settings.background.unwrap_or(syntect::highlighting::Color { r: 0, g: 0, b: 0, a: 255 });
        let raw_fg = theme.settings.foreground.unwrap_or(syntect::highlighting::Color { r: 255, g: 255, b: 255, a: 255 });

        let bg = rgb(raw_bg.r, raw_bg.g, raw_bg.b);
        let fg = rgb(raw_fg.r, raw_fg.g, raw_fg.b);

        let is_dark = (raw_bg.r as u32 + raw_bg.g as u32 + raw_bg.b as u32) < 384;
        let menu_bg = shift_color(raw_bg, 20, is_dark);
        let selected_bg = shift_color(raw_bg, 40, raw_bg.r < 128);

        let find_theme_color = |keys: &[&str], exclude: &[Color], min_diff: i16| -> Option<Color> {
            for key in keys {
                for item in &theme.scopes {
                    let scope_str = format!("{:?}", item.scope).to_lowercase();
                    if scope_str.contains(key) {
                        if let Some(c) = item.style.foreground {
                            let col = rgb(c.r, c.g, c.b);
                            let too_close = exclude.iter().any(|&ex| match ex {
                                Color::Rgb { r, g, b } => {
                                    (c.r as i16 - r as i16).abs()
                                        + (c.g as i16 - g as i16).abs()
                                        + (c.b as i16 - b as i16).abs()
                                        < min_diff
                                }
                                _ => col == ex,
                            });
                            if !too_close {
                                return Some(col);
                            }
                        }
                    }
                }
            }
            None
        };

        let accent_keys = &["variable", "support", "storage"];
        let accent = find_theme_color(accent_keys, &[bg, fg], 60)
            .or_else(|| find_theme_color(accent_keys, &[bg, fg], 1))
            .unwrap_or(if is_dark { rgb(100, 200, 255) } else { rgb(20, 100, 180) });

        let title_keys = &[
            "keyword",
            "entity.name.tag",
            "string",
            "constant",
            "storage",
            "support",
        ];
        let title = find_theme_color(title_keys, &[bg, fg, accent], 60)
            .or_else(|| find_theme_color(title_keys, &[bg, fg, accent], 1))
            .unwrap_or(if is_dark { rgb(200, 200, 100) } else { rgb(100, 100, 50) });

        // let indicator = find_scope_color(&["constant.numeric", "markup.inserted", "support.type"])
        //     .unwrap_or(rgb(255, 100, 100));

        UiColors {
            bg,
            fg,
            menu_bg,
            selected_bg,
            accent,
            title,
            // indicator,
            is_dark,
        }
    }

    fn get_themes_dir() -> Option<PathBuf> {
        Self::get_base_dir().map(|p| {
            let themes_dir = p.join("themes");
            let _ = fs::create_dir_all(&themes_dir);
            themes_dir
        })
    }

    fn initialize_themes() -> std::io::Result<()> {
        if let Some(themes_dir) = Self::get_themes_dir() {
            if fs::read_dir(&themes_dir)?.next().is_none() {
                for file in BUNDLED_THEMES.files() {
                    fs::write(themes_dir.join(file.path()), file.contents())?;
                }
            }
        }
        Ok(())
    }

    fn load_config() -> (String, bool, bool, bool) {
        let mut theme = String::from("base16-ocean.dark");
        let mut line_numbers = false;
        let mut soft_wrap = false;
        let mut mouse_enabled = false;

        if let Some(content) = Self::get_config_path().and_then(|p| fs::read_to_string(p).ok()) {
            for line in content.lines() {
                if let Some((key, val)) = line.split_once('=') {
                    match key {
                        "theme" => theme = val.to_string(),
                        "line_numbers" => line_numbers = val == "true",
                        "soft_wrap" => soft_wrap = val == "true",
                        "mouse_enabled" => mouse_enabled = val == "true",
                        _ => {}
                    }
                }
            }
        }
        (theme, line_numbers, soft_wrap, mouse_enabled)
    }

    fn save_config(&self) {
        if let Some(path) = Self::get_config_path() {
            let content = format!(
                "theme={}\nline_numbers={}\nsoft_wrap={}\nmouse_enabled={}\n",
                self.current_theme, self.show_line_numbers, self.soft_wrap, self.mouse_enabled
            );
            let _ = fs::write(path, content);
        }
    }
}

fn shift_color(c: syntect::highlighting::Color, delta: u8, lighten: bool) -> Color {
    if lighten {
        rgb(c.r.saturating_add(delta), c.g.saturating_add(delta), c.b.saturating_add(delta))
    } else {
        rgb(c.r.saturating_sub(delta), c.g.saturating_sub(delta), c.b.saturating_sub(delta))
    }
}
