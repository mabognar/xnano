use crate::config::{UiColors};
use crate::editor::{Editor, MenuState, MovementExt};

use crossterm::{
    cursor, queue,
    style::{Color, Print, SetBackgroundColor, SetForegroundColor},
    terminal::{self, ClearType},
};
use std::env;
use std::fs;
use std::io::{self, stdout, Write};
use std::path::Path;
use syntect::easy::HighlightLines;
use syntect::highlighting::Style;

pub trait RenderExt {
    fn draw_menu_line(
        writer: &mut io::Stdout,
        row: u16,
        cols: u16,
        col_width: usize,
        items: &[(&str, &str)],
        ui_bg: Color,
        key_fg: Color,
        text_fg: Color,
    ) -> io::Result<()>;
    fn draw_screen(&mut self) -> io::Result<()>;
    fn get_soft_wrap_metrics(
        line_chars: &[char],
        target_visual_x: Option<usize>,
        available_width: usize,
    ) -> (usize, usize, usize);
}

struct ColorWriter<'a> {
    bg: Option<Color>,
    fg: Option<Color>,
    out: &'a mut io::Stdout,
}

impl<'a> ColorWriter<'a> {
    fn new(out: &'a mut io::Stdout) -> Self {
        Self {
            out,
            fg: None,
            bg: None,
        }
    }

    fn set_fg(&mut self, color: Color) -> io::Result<()> {
        if self.fg != Some(color) {
            queue!(self.out, SetForegroundColor(color))?;
            self.fg = Some(color);
        }
        Ok(())
    }

    fn set_bg(&mut self, color: Color) -> io::Result<()> {
        if self.bg != Some(color) {
            queue!(self.out, SetBackgroundColor(color))?;
            self.bg = Some(color);
        }
        Ok(())
    }

    fn set_colors(&mut self, fg: Color, bg: Color) -> io::Result<()> {
        self.set_fg(fg)?;
        self.set_bg(bg)
    }
}

fn should_wrap_before_word(
    line_chars: &[char],
    idx: usize,
    current_x: usize,
    available_width: usize,
) -> bool {
    if current_x == 0 || current_x >= available_width || idx == 0 || idx >= line_chars.len() {
        return false;
    }
    if line_chars[idx].is_whitespace() || !line_chars[idx - 1].is_whitespace() {
        return false;
    }
    let word_width = line_chars[idx..]
        .iter()
        .take_while(|c| !c.is_whitespace())
        .count();
    current_x + word_width > available_width
}

impl Editor {
    fn draw_title_bar(&self, out: &mut io::Stdout, cols: u16, colors: UiColors) -> io::Result<()> {
        let title = format!("xnano ({})   ", env!("CARGO_PKG_VERSION"));
        let file_display = match self.filename.as_deref() {
            Some(name) => {
                let path = Path::new(name);
                if path.is_absolute() {
                    name.to_string()
                } else if let Ok(cwd) = env::current_dir() {
                    let full = cwd.join(path);
                    fs::canonicalize(&full)
                        .unwrap_or(full)
                        .to_string_lossy()
                        .into_owned()
                } else {
                    name.to_string()
                }
            }
            None => String::from("New Buffer"),
        };

        let mod_star = if self.is_modified { "*" } else { "" };
        let total_bufs = self.inactive_buffers.len() + 1;
        let buf_indicator = if total_bufs > 1 {
            format!("Buf:{}/{} ", self.active_buffer_index + 1, total_bufs)
        } else {
            String::new()
        };

        let cursor_str = format!("   {}L:{} C:{}", buf_indicator, self.cursor_y + 1, self.cursor_x + 1);
        let right_len = cursor_str.chars().count() + 5; // " SLME"
        let max_left_len = (cols as usize).saturating_sub(right_len);
        let title_len = title.chars().count();
        let star_len = mod_star.len();

        let final_file = if title_len + file_display.chars().count() + star_len > max_left_len {
            let allowed = max_left_len.saturating_sub(title_len + star_len);
            if allowed > 1 {
                let keep = allowed - 1;
                let skip = file_display.chars().count().saturating_sub(keep);
                let tail: String = file_display.chars().skip(skip).collect();
                format!("…{tail}")
            } else {
                String::new()
            }
        } else {
            file_display
        };

        let left_len = title_len + final_file.chars().count() + star_len;
        let pad = " ".repeat((cols as usize).saturating_sub(left_len + right_len));

        let inactive = if colors.is_dark {
            Color::Rgb { r: 100, g: 100, b: 100 }
        } else {
            Color::Rgb { r: 180, g: 180, b: 180 }
        };
        let flag_color = |active: bool| if active { colors.title } else { inactive };

        queue!(
            out,
            cursor::MoveTo(0, 0),
            SetBackgroundColor(colors.menu_bg),
            SetForegroundColor(colors.accent),
            Print(&title),
            SetForegroundColor(colors.title),
            Print(&final_file),
            Print(mod_star),
            Print(pad),
            SetForegroundColor(colors.accent),
            Print(&cursor_str),
            Print(" "),
            SetForegroundColor(flag_color(self.soft_wrap)),
            Print("S"),
            SetForegroundColor(flag_color(self.show_line_numbers)),
            Print("L"),
            SetForegroundColor(flag_color(!self.line_marks.is_empty())),
            Print("M"),
            SetForegroundColor(flag_color(self.mouse_enabled)),
            Print("E"),
            SetForegroundColor(Color::Reset),
            SetBackgroundColor(Color::Reset)
        )
    }

    fn draw_buffer_lines(
        &mut self,
        out: &mut io::Stdout,
        cols: u16,
        visible_rows: usize,
        colors: UiColors,
        max_line_num_len: usize,
        gutter_width: usize,
        available_width: usize,
    ) -> io::Result<()> {
        let cursor_absolute = self.get_cursor_char_idx();
        let mark_range = self.mark.map(|m| (m.min(cursor_absolute), m.max(cursor_absolute)));

        let theme = &self.theme_set.themes[&self.current_theme];
        let syntax = self
            .filename
            .as_deref()
            .and_then(|n| Path::new(n).extension())
            .and_then(|e| e.to_str())
            .and_then(|ext| self.syntax_set.find_syntax_by_extension(ext))
            .unwrap_or_else(|| self.syntax_set.find_syntax_plain_text());

        let (dollar_bg, dollar_fg) = if colors.is_dark {
            (Color::Rgb { r: 180, g: 180, b: 180 }, Color::Black)
        } else {
            (Color::Rgb { r: 80, g: 80, b: 80 }, Color::White)
        };

        let mut cw = ColorWriter::new(out);
        let mut fallback_highlighter = None;
        let mut terminal_y = 0;
        let mut file_y = self.row_offset;

        while terminal_y < visible_rows {
            queue!(cw.out, cursor::MoveTo(0, (terminal_y + 1) as u16))?;

            if file_y >= self.buffer.len_lines() {
                cw.set_bg(colors.bg)?;
                if self.show_line_numbers {
                    queue!(cw.out, Print(" ".repeat(gutter_width)))?;
                }
                queue!(cw.out, terminal::Clear(ClearType::UntilNewLine))?;
                terminal_y += 1;
                file_y += 1;
                continue;
            }

            if !self.highlight_cache.contains_key(&file_y) {
                let hl = fallback_highlighter
                    .get_or_insert_with(|| HighlightLines::new(syntax, theme));
                let line_str = self.buffer.line(file_y).to_string();
                let owned_ranges: Vec<(Style, String)> = hl
                    .highlight_line(&line_str, &self.syntax_set)
                    .map(|r| r.into_iter().map(|(s, t)| (s, t.to_string())).collect())
                    .unwrap_or_default();
                self.highlight_cache.insert(file_y, owned_ranges);
            }

            if gutter_width > 0 {
                let has_mark = self.line_marks.contains(&file_y);
                if self.show_line_numbers {
                    cw.set_colors(colors.accent, colors.bg)?;
                    queue!(
                        cw.out,
                        Print(format!("{:>width$}", file_y + 1, width = max_line_num_len))
                    )?;
                } else {
                    cw.set_bg(colors.bg)?;
                }

                if has_mark {
                    cw.set_colors(colors.title, colors.bg)?;
                    queue!(cw.out, Print("* "))?;
                } else {
                    queue!(cw.out, Print("  "))?;
                }
            }

            let ranges = &self.highlight_cache[&file_y];
            let line_chars: Vec<char> = if self.soft_wrap {
                self.buffer
                    .line(file_y)
                    .chars()
                    .filter(|&c| c != '\n' && c != '\r')
                    .collect()
            } else {
                Vec::new()
            };

            let line_start_char = self.buffer.line_to_char(file_y);
            let search_range = self
                .highlight_match
                .and_then(|(h_y, start, end)| (h_y == file_y).then_some((start, end)));

            let mut visual_x = 0;
            let mut line_char_idx = 0;
            let mut printed_on_line = 0;

            'char_loop: for (style, text) in ranges {
                let token_fg = Color::Rgb {
                    r: style.foreground.r,
                    g: style.foreground.g,
                    b: style.foreground.b,
                };
                let token_bg = Color::Rgb {
                    r: style.background.r,
                    g: style.background.g,
                    b: style.background.b,
                };

                for ch in text.chars() {
                    if ch == '\n' || ch == '\r' {
                        line_char_idx += 1;
                        continue;
                    }

                    if self.soft_wrap {
                        let is_wrap_space = (printed_on_line == 0 || printed_on_line >= available_width)
                            && line_char_idx > 0
                            && ch.is_whitespace();
                        if is_wrap_space {
                            line_char_idx += 1;
                            continue;
                        }
                        if should_wrap_before_word(
                            &line_chars,
                            line_char_idx,
                            printed_on_line,
                            available_width,
                        ) {
                            printed_on_line = available_width;
                        }
                    }

                    let is_highlighted = if let Some((h_start, h_end)) = search_range {
                        line_char_idx >= h_start && line_char_idx < h_end
                    } else if let Some((m_start, m_end)) = mark_range {
                        let abs_idx = line_start_char + line_char_idx;
                        abs_idx >= m_start && abs_idx < m_end
                    } else {
                        false
                    };

                    let (fg, bg) = if is_highlighted {
                        (Color::White, Color::Red)
                    } else {
                        (token_fg, token_bg)
                    };

                    let (display_ch, repeat_count) = if ch == '\t' {
                        (' ', 4 - (visual_x % 4))
                    } else {
                        (ch, 1)
                    };

                    for _ in 0..repeat_count {
                        if self.soft_wrap {
                            if printed_on_line >= available_width {
                                cw.set_bg(colors.bg)?;
                                queue!(cw.out, terminal::Clear(ClearType::UntilNewLine))?;
                                terminal_y += 1;
                                if terminal_y >= visible_rows {
                                    break 'char_loop;
                                }
                                queue!(cw.out, cursor::MoveTo(0, (terminal_y + 1) as u16))?;
                                if gutter_width > 0 {
                                    queue!(cw.out, Print(" ".repeat(gutter_width)))?;
                                }
                                printed_on_line = 0;
                            }
                            cw.set_colors(fg, bg)?;
                            queue!(cw.out, Print(display_ch))?;
                            printed_on_line += 1;
                        } else if visual_x >= self.col_offset && printed_on_line < available_width {
                            cw.set_colors(fg, bg)?;
                            queue!(cw.out, Print(display_ch))?;
                            printed_on_line += 1;
                        }
                        visual_x += 1;
                    }
                    line_char_idx += 1;
                }
            }

            cw.set_bg(colors.bg)?;
            queue!(cw.out, terminal::Clear(ClearType::UntilNewLine))?;

            if !self.soft_wrap {
                if self.col_offset > 0 {
                    cw.set_colors(dollar_fg, dollar_bg)?;
                    queue!(cw.out, cursor::MoveTo(gutter_width as u16, (terminal_y + 1) as u16), Print('$'))?;
                }
                if visual_x > self.col_offset + available_width {
                    cw.set_colors(dollar_fg, dollar_bg)?;
                    queue!(cw.out, cursor::MoveTo(cols.saturating_sub(1), (terminal_y + 1) as u16), Print('$'))?;
                }
            }

            cw.set_colors(Color::Reset, colors.bg)?;
            terminal_y += 1;
            file_y += 1;
        }

        Ok(())
    }

    fn draw_status_bar(
        &self,
        out: &mut io::Stdout,
        cols: u16,
        rows: u16,
        colors: UiColors,
    ) -> io::Result<()> {
        if self.status_message.is_empty() {
            return Ok(());
        }
        let pad = " ".repeat((cols as usize).saturating_sub(self.status_message.chars().count()));
        queue!(
            out,
            cursor::MoveTo(0, rows.saturating_sub(3)),
            SetBackgroundColor(colors.menu_bg),
            SetForegroundColor(colors.accent),
            Print(&self.status_message),
            Print(pad),
            SetBackgroundColor(Color::Reset),
            SetForegroundColor(Color::Reset)
        )
    }

    fn draw_bottom_menu(
        &self,
        out: &mut io::Stdout,
        cols: u16,
        rows: u16,
        colors: UiColors,
    ) -> io::Result<()> {
        let mut draw_pair = |width: usize, top: &[(&str, &str)], bot: &[(&str, &str)]| -> io::Result<()> {
            Self::draw_menu_line(
                out,
                rows.saturating_sub(2),
                cols,
                width,
                top,
                colors.menu_bg,
                colors.accent,
                colors.fg,
            )?;
            Self::draw_menu_line(
                out,
                rows.saturating_sub(1),
                cols,
                width,
                bot,
                colors.menu_bg,
                colors.accent,
                colors.fg,
            )
        };

        let col_width = (cols as usize) / 6;

        match self.menu_state {
            MenuState::Menu1 => {
                let (cut_lbl, copy_lbl, mark_lbl) = if self.mark.is_some() {
                    (" Cut Sel", " Copy Sel", " Unmark")
                } else {
                    (" Cut Line", " Copy Line", " Mark Beg")
                };
                draw_pair(
                    col_width,
                    &[
                        ("^O", " Write Out"),
                        ("^R", " Read File"),
                        ("^J", " Justify"),
                        ("^K", cut_lbl),
                        ("M+A", mark_lbl),
                        ("M+O", " Other 1/4"),
                    ],
                    &[
                        ("^X", " Exit"),
                        ("^W", " Where Is"),
                        ("^\\", " Replace"),
                        ("^C", copy_lbl),
                        (" ^V", " Paste"),
                        (" ^H", " Help"),
                    ],
                )
            }
            MenuState::Menu2 => draw_pair(
                col_width,
                &[
                    ("M+U", " Undo"),
                    ("M+C", " Cur Pos"),
                    ("^T", " To Spell"),
                    ("M+M", " Line Mrk"),
                    ("M+,", " Prev Mrk"),
                    ("M+O", " Other 2/4"),
                ],
                &[
                    ("M+R", " Redo"),
                    (" ^L", " To Line"),
                    ("^D", " Delete"),
                    ("M+]", " Go Brkt"),
                    ("M+.", " Next Mrk"),
                    (" ^H", " Help"),
                ],
            ),
            MenuState::Menu3 => draw_pair(
                col_width,
                &[
                    ("^P", " Prv Lne"),
                    ("  ^Y", " Prv Pg"),
                    ("^B", " Back Chr"),
                    ("M+B", " Back Wrd"),
                    ("^A", " Beg Line"),
                    ("M+O", " Other 3/4"),
                ],
                &[
                    ("^N", " Nxt Line"),
                    ("^Spc", " Nxt Pg"),
                    ("^F", " Frwd Chr"),
                    ("M+F", " Frwd Wrd"),
                    ("^E", " End Line"),
                    (" ^H", " Help"),
                ],
            ),
            MenuState::Menu4 => draw_pair(
                col_width,
                &[
                    ("M+S", " Soft Wrp"),
                    ("M+T", " Theme"),
                    ("M+I", " New Buf"),
                    ("M+>", " Next Buf"),
                    ("M+V", " Update"),
                    ("M+O", " Other 4/4"),
                ],
                &[
                    ("M+L", " Line Num"),
                    ("M+E", " Mouse"),
                    ("", ""),
                    ("M+<", " Prev Buf"),
                    ("", ""),
                    (" ^H", " Help"),
                ],
            ),
            MenuState::YesNoCancel => draw_pair(
                col_width,
                &[(" Y", " Yes")],
                &[(" N", " No"), ("^C", " Cancel")],
            ),
            MenuState::ReplaceAction => draw_pair(
                col_width,
                &[(" Y", " Yes"), (" A", " All")],
                &[(" N", " No"), ("^C", " Cancel")],
            ),
            MenuState::CancelOnly => draw_pair(col_width, &[], &[("^C", " Cancel")]),
            MenuState::PromptWithBrowser => {
                draw_pair(col_width, &[("^T", " To Files")], &[("^C", " Cancel")])
            }
            MenuState::SpellCheck => {
                let keys = ["1", "2", "3", "4", "5"];
                let formatted: Vec<String> = self
                    .current_suggestions
                    .iter()
                    .map(|s| format!(" {s}"))
                    .collect();

                let top_items: Vec<(&str, &str)> = if formatted.is_empty() {
                    vec![("", "No suggestions")]
                } else {
                    formatted
                        .iter()
                        .enumerate()
                        .map(|(i, sug)| (*keys.get(i).unwrap_or(&""), sug.as_str()))
                        .collect()
                };

                draw_pair(
                    (cols as usize) / 5,
                    &top_items,
                    &[("^C", " Cancel"), ("I", " Ignore"), ("A", " Add to Dict")],
                )
            }
        }
    }

    fn position_cursor(
        &self,
        out: &mut io::Stdout,
        cols: u16,
        visible_rows: usize,
        gutter_width: usize,
        available_width: usize,
    ) -> io::Result<()> {
        let (cursor_screen_y, cursor_screen_x) = if self.soft_wrap {
            let mut screen_y = 0;
            for i in self.row_offset..self.cursor_y {
                let chars: Vec<char> = self
                    .buffer
                    .line(i)
                    .chars()
                    .filter(|&c| c != '\n' && c != '\r')
                    .collect();
                let (lines, _, _) = Self::get_soft_wrap_metrics(&chars, None, available_width);
                screen_y += lines;
            }

            let cursor_chars: Vec<char> = self
                .buffer
                .line(self.cursor_y)
                .chars()
                .filter(|&c| c != '\n' && c != '\r')
                .collect();
            let (_, target_y, target_x) = Self::get_soft_wrap_metrics(
                &cursor_chars,
                Some(self.get_visual_cursor_x()),
                available_width,
            );
            (screen_y + target_y, gutter_width + target_x)
        } else {
            (
                self.cursor_y.saturating_sub(self.row_offset),
                gutter_width + self.get_visual_cursor_x().saturating_sub(self.col_offset),
            )
        };

        let safe_y = cursor_screen_y.min(visible_rows.saturating_sub(1)) + 1;
        let safe_x = cursor_screen_x.min((cols as usize).saturating_sub(1));
        queue!(out, cursor::MoveTo(safe_x as u16, safe_y as u16))
    }
}

impl RenderExt for Editor {
    fn draw_menu_line(
        writer: &mut io::Stdout,
        row: u16,
        cols: u16,
        col_width: usize,
        items: &[(&str, &str)],
        ui_bg: Color,
        key_fg: Color,
        text_fg: Color,
    ) -> io::Result<()> {
        queue!(writer, cursor::MoveTo(0, row), SetBackgroundColor(ui_bg))?;
        let mut printed = 0;

        for &(cmd, desc) in items {
            let cmd_chars = cmd.chars().count();
            let desc_chars = desc.chars().count();
            let total_chars = cmd_chars + desc_chars;

            queue!(
                writer,
                SetForegroundColor(key_fg),
                Print(cmd),
                SetForegroundColor(text_fg)
            )?;
            if total_chars <= col_width {
                queue!(writer, Print(desc), Print(" ".repeat(col_width - total_chars)))?;
            } else {
                let max_desc = col_width.saturating_sub(cmd_chars);
                let truncated: String = desc.chars().take(max_desc).collect();
                queue!(writer, Print(truncated))?;
            }
            printed += col_width;
        }

        let end_pad = " ".repeat((cols as usize).saturating_sub(printed));
        queue!(writer, Print(end_pad), SetBackgroundColor(Color::Reset))
    }

    fn draw_screen(&mut self) -> io::Result<()> {
        let mut out = stdout();
        let (cols, rows) = terminal::size()?;
        let visible_rows = rows.saturating_sub(3) as usize;
        let colors = self.colors;

        let max_line_num_len = self.buffer.len_lines().to_string().len();
        let gutter_width = self.gutter_width();
        let available_width = (cols as usize)
            .saturating_sub(gutter_width)
            .saturating_sub(1);

        self.draw_title_bar(&mut out, cols, colors)?;
        self.draw_buffer_lines(
            &mut out,
            cols,
            visible_rows,
            colors,
            max_line_num_len,
            gutter_width,
            available_width,
        )?;
        self.draw_status_bar(&mut out, cols, rows, colors)?;
        self.draw_bottom_menu(&mut out, cols, rows, colors)?;
        self.position_cursor(&mut out, cols, visible_rows, gutter_width, available_width)?;

        out.flush()
    }

    fn get_soft_wrap_metrics(
        line_chars: &[char],
        target_visual_x: Option<usize>,
        available_width: usize,
    ) -> (usize, usize, usize) {
        let mut current_y = 0;
        let mut current_x = 0;
        let mut target_y = 0;
        let mut target_x = 0;
        let mut visual_x = 0;

        let record_target = |vx: usize, cx: usize, cy: usize, ty: &mut usize, tx: &mut usize| {
            if Some(vx) == target_visual_x {
                if cx >= available_width {
                    *ty = cy + 1;
                    *tx = 0;
                } else {
                    *ty = cy;
                    *tx = cx;
                }
            }
        };

        for (i, &ch) in line_chars.iter().enumerate() {
            if should_wrap_before_word(line_chars, i, current_x, available_width) {
                current_x = available_width;
            }

            let is_wrap_space =
                (current_x == 0 || current_x >= available_width) && i > 0 && ch.is_whitespace();
            let display_chars = if ch == '\t' { 4 - (visual_x % 4) } else { 1 };

            if is_wrap_space {
                for _ in 0..display_chars {
                    record_target(visual_x, current_x, current_y, &mut target_y, &mut target_x);
                    visual_x += 1;
                }
                continue;
            }

            for _ in 0..display_chars {
                record_target(visual_x, current_x, current_y, &mut target_y, &mut target_x);
                if current_x >= available_width {
                    current_y += 1;
                    current_x = 0;
                }
                current_x += 1;
                visual_x += 1;
            }
        }

        record_target(visual_x, current_x, current_y, &mut target_y, &mut target_x);
        (current_y + 1, target_y, target_x)
    }
}

