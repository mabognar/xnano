use crate::editor::edit::EditExt;
use crate::editor::Editor;

use crossterm::style::Color;
use include_dir::{include_dir, Dir};
use std::env;
use std::fs;
// use std::io::Write;
use std::path::{Path, PathBuf};
use syntect::highlighting::Theme;

static BUNDLED_THEMES: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/themes");

#[derive(Clone, Copy)]
pub struct UiColors {
    pub bg: Color,
    pub fg: Color,
    pub menu_bg: Color,
    pub selected_bg: Color,
    pub accent: Color,
    pub is_dark: bool,
    pub indicator: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

fn shift_color(c: syntect::highlighting::Color, delta: u8, lighten: bool) -> Color {
    if lighten {
        rgb(c.r.saturating_add(delta), c.g.saturating_add(delta), c.b.saturating_add(delta))
    } else {
        rgb(c.r.saturating_sub(delta), c.g.saturating_sub(delta), c.b.saturating_sub(delta))
    }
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

        // Wipe highlight caches for active and inactive buffers so they redraw with the new theme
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

        let is_dark = (raw_bg.r as u32 + raw_bg.g as u32 + raw_bg.b as u32) < 384;
        let menu_bg = shift_color(raw_bg, 20, is_dark);
        let selected_bg = shift_color(raw_bg, 40, raw_bg.r < 128);

        let find_scope_color = |keys: &[&str]| -> Option<Color> {
            theme.scopes.iter().find_map(|item| {
                let fg = item.style.foreground?;
                let scope = format!("{:?}", item.scope).to_lowercase();
                keys.iter().any(|k| scope.contains(k)).then(|| rgb(fg.r, fg.g, fg.b))
            })
        };

        let lower_name = theme.name.as_deref().unwrap_or_default().to_lowercase();
        let accent = if lower_name.contains("catppuccin") {
            if is_dark { rgb(249, 226, 175) } else { rgb(223, 142, 29) }
        } else if lower_name.contains("base16") {
            if is_dark { rgb(250, 188, 45) } else { rgb(200, 60, 20) }
        } else {
            find_scope_color(&["entity.name.function", "variable"])
                .unwrap_or(if is_dark { rgb(100, 200, 255) } else { rgb(20, 100, 180) })
        };

        let indicator = find_scope_color(&["constant.numeric", "markup.inserted", "support.type"])
            .unwrap_or(rgb(255, 100, 100));

        // let cursor_hex = if is_dark { "#646464" } else { "#b4b4b4" };
        // print!("\x1b]12;{cursor_hex}\x07");
        // let _ = std::io::stdout().flush();

        UiColors {
            bg: rgb(raw_bg.r, raw_bg.g, raw_bg.b),
            fg: rgb(raw_fg.r, raw_fg.g, raw_fg.b),
            menu_bg,
            selected_bg,
            accent,
            indicator,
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

