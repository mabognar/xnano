pub mod buffer;
pub mod edit;
pub mod file;
pub mod marks;
pub mod movement;
pub mod search;
pub mod spell;

use crate::config::{ConfigExt, UiColors};
use crate::editor::edit::EditExt;
use crate::ui::{HelpExt, RenderExt};

use buffer::BufferManagerExt;
pub use file::FileExt;
use marks::MarkExt;
pub use movement::MovementExt;
use search::SearchExt;
use spell::SpellExt;

use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
        EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
        MouseEvent, MouseEventKind,
    },
    execute, terminal,
};
use ropey::Rope;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use syntect::highlighting::{Style, ThemeSet};
use syntect::parsing::SyntaxSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallMethod {
    Homebrew {
        brew_bin: PathBuf,
        xnano_bin: PathBuf,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitAction {
    Quit,
    BrewUpgrade {
        brew_bin: PathBuf,
        xnano_bin: PathBuf,
        relaunch_args: Vec<String>,
    },
}

pub fn detect_install_method() -> InstallMethod {
    let Ok(exe) = env::current_exe() else {
        return InstallMethod::Other;
    };
    let canonical = fs::canonicalize(&exe).unwrap_or(exe);

    // Canonical Homebrew path: <prefix>/Cellar/xnano/<version>/bin/xnano
    let mut prefix = PathBuf::new();
    for component in canonical.components() {
        if component == Component::Normal("Cellar".as_ref()) {
            let brew_bin = prefix.join("bin").join("brew");
            if brew_bin.exists() {
                let xnano_bin = prefix.join("bin").join("xnano");
                return InstallMethod::Homebrew {
                    brew_bin,
                    xnano_bin,
                };
            }
            break;
        }
        prefix.push(component);
    }

    InstallMethod::Other
}

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum MenuState {
    Menu1,
    Menu2,
    Menu3,
    Menu4,
    YesNoCancel,
    ReplaceAction,
    CancelOnly,
    PromptWithBrowser,
    SpellCheck,
}

impl MenuState {
    fn next(self) -> Self {
        match self {
            Self::Menu1 => Self::Menu2,
            Self::Menu2 => Self::Menu3,
            Self::Menu3 => Self::Menu4,
            _ => Self::Menu1,
        }
    }
}

pub struct BufferState {
    pub buffer: Rope,
    pub cursor_x: usize,
    pub cursor_y: usize,
    pub desired_cursor_x: usize,
    pub undo_stack: Vec<(Rope, usize, usize)>,
    pub redo_stack: Vec<(Rope, usize, usize)>,
    pub mark: Option<usize>,
    pub row_offset: usize,
    pub col_offset: usize,
    pub filename: Option<String>,
    pub is_modified: bool,
    pub highlight_cache: HashMap<usize, Vec<(Style, String)>>,
    pub line_marks: BTreeSet<usize>,
}

pub struct Editor {
    pub buffer: Rope,
    pub cursor_x: usize,
    pub cursor_y: usize,
    pub desired_cursor_x: usize,
    pub undo_stack: Vec<(Rope, usize, usize)>,
    pub redo_stack: Vec<(Rope, usize, usize)>,
    pub mark: Option<usize>,
    pub row_offset: usize,
    pub col_offset: usize,
    pub filename: Option<String>,
    pub should_quit: bool,
    pub status_message: String,
    pub clipboard: String,
    pub dictionary: Option<HashSet<String>>,
    pub ignored_words: HashSet<String>,
    pub current_suggestions: Vec<String>,
    pub syntax_set: SyntaxSet,
    pub is_modified: bool,
    pub last_search: Option<String>,
    pub menu_state: MenuState,
    pub status_time: Option<Instant>,
    pub highlight_match: Option<(usize, usize, usize)>,
    pub highlight_cache: HashMap<usize, Vec<(Style, String)>>,
    pub current_theme: String,
    pub show_line_numbers: bool,
    pub soft_wrap: bool,
    pub previous_action_was_cut: bool,
    pub escape_pending: bool,
    pub update_rx: Option<Receiver<String>>,
    pub update_version: Option<String>,
    pub install_method: InstallMethod,
    pub exit_action: ExitAction,
    pub line_marks: BTreeSet<usize>,
    pub mouse_enabled: bool,
    pub inactive_buffers: VecDeque<BufferState>,
    pub active_buffer_index: usize,
    pub theme_set: ThemeSet,
    pub colors: UiColors,
}

fn load_rope(filename: Option<&str>) -> Rope {
    filename
        .and_then(|fname| File::open(Editor::expand_tilde(fname)).ok())
        .and_then(|file| Rope::from_reader(io::BufReader::new(file)).ok())
        .unwrap_or_default()
}

fn spawn_update_checker() -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let current_version = env!("CARGO_PKG_VERSION");
        let Ok(mut resp) =
            ureq::get("https://api.github.com/repos/mabognar/xnano/releases/latest")
                .header("User-Agent", "xnano-update-checker")
                .config()
                .timeout_global(Some(Duration::from_secs(3)))
                .build()
                .call()
        else {
            return;
        };

        if let Ok(json) = resp.body_mut().read_json::<serde_json::Value>() {
            if let Some(tag) = json["tag_name"].as_str() {
                let latest = tag.trim_start_matches('v');
                if latest != current_version {
                    let _ = tx.send(latest.to_string());
                }
            }
        }
    });
    rx
}

impl BufferState {
    pub fn new(filename: Option<String>) -> Self {
        let buffer = load_rope(filename.as_deref());
        Self {
            buffer,
            cursor_x: 0,
            cursor_y: 0,
            desired_cursor_x: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            mark: None,
            row_offset: 0,
            col_offset: 0,
            filename,
            is_modified: false,
            highlight_cache: HashMap::new(),
            line_marks: BTreeSet::new(),
        }
    }
}

impl Editor {
    pub fn is_homebrew(&self) -> bool {
        matches!(self.install_method, InstallMethod::Homebrew { .. })
    }

    pub fn new(filenames: Vec<String>) -> Self {
        let mut unique_files = Vec::new();
        let mut seen_paths = HashSet::new();
        let mut start_line = 0;

        for fname in filenames {
            // Intercept +LINE arguments passed by tools like less or vi
            if let Some(rest) = fname.strip_prefix('+') {
                if let Ok(line) = rest.parse::<usize>() {
                    start_line = line.saturating_sub(1);
                    continue;
                }
            }

            let expanded = Self::expand_tilde(&fname);
            let target = Path::new(&expanded);
            let canon = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
            if seen_paths.insert(canon) {
                unique_files.push(fname);
            }
        }

        let mut files = unique_files.into_iter();
        let first_file = files.next();
        let buffer = load_rope(first_file.as_deref());
        let inactive_buffers: VecDeque<BufferState> =
            files.map(|fname| BufferState::new(Some(fname))).collect();

        let initial_cursor_y = if buffer.len_lines() > 0 {
            start_line.min(buffer.len_lines().saturating_sub(1))
        } else {
            0
        };
        let initial_row_offset = initial_cursor_y.saturating_sub(15);

        let mut theme_set = ThemeSet::load_defaults();
        let mut themes_found = 0;
        let mut error_occurred = None;

        if let Some(theme_dir) = Self::get_themes_dir() {
            if let Ok(custom_themes) = ThemeSet::load_from_folder(&theme_dir) {
                themes_found += custom_themes.themes.len();
                theme_set.themes.extend(custom_themes.themes);
            }
        }

        match ThemeSet::load_from_folder("../../themes") {
            Ok(custom_themes) => {
                themes_found += custom_themes.themes.len();
                theme_set.themes.extend(custom_themes.themes);
            }
            Err(e) => error_occurred = Some(format!("Local themes not found: {e}")),
        }

        let initial_status = if themes_found == 0 {
            error_occurred.unwrap_or_default()
        } else {
            String::new()
        };
        let status_time = (!initial_status.is_empty()).then(Instant::now);

        let (mut starting_theme, show_line_numbers, soft_wrap, mouse_enabled) = Self::load_config();
        if !theme_set.themes.contains_key(&starting_theme) {
            starting_theme = String::from("base16-ocean.dark");
        }
        let colors = Self::get_theme_colors(&theme_set.themes[&starting_theme]);

        Self {
            buffer,
            cursor_x: 0,
            cursor_y: initial_cursor_y,
            desired_cursor_x: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            mark: None,
            row_offset: initial_row_offset,
            col_offset: 0,
            filename: first_file,
            should_quit: false,
            status_message: initial_status,
            status_time,
            clipboard: String::new(),
            dictionary: None,
            ignored_words: HashSet::new(),
            current_suggestions: Vec::new(),
            syntax_set: SyntaxSet::load_defaults_newlines(),
            theme_set,
            is_modified: false,
            last_search: None,
            menu_state: MenuState::Menu1,
            highlight_match: None,
            highlight_cache: HashMap::new(),
            current_theme: starting_theme,
            show_line_numbers,
            soft_wrap,
            previous_action_was_cut: false,
            escape_pending: false,
            update_rx: Some(spawn_update_checker()),
            update_version: None,
            install_method: detect_install_method(),
            exit_action: ExitAction::Quit,
            line_marks: BTreeSet::new(),
            mouse_enabled,
            inactive_buffers,
            active_buffer_index: 0,
            colors,
        }
    }

    pub fn run(&mut self) -> io::Result<ExitAction> {
        terminal::enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, terminal::EnterAlternateScreen, EnableBracketedPaste)?;
        if self.mouse_enabled {
            execute!(stdout, EnableMouseCapture)?;
        }
        self.apply_cursor_color();

        let mut needs_redraw = true;

        loop {
            if let Some(rx) = &self.update_rx {
                match rx.try_recv() {
                    Ok(version) => {
                        let msg = if self.is_homebrew() {
                            format!(
                                "Press Meta+V (Alt+V) to brew upgrade xnano to version {version}"
                            )
                        } else {
                            format!("Press Meta+V (Alt+V) to update xnano to version {version}")
                        };
                        self.set_status(msg);
                        self.update_version = Some(version);
                        self.update_rx = None;
                        needs_redraw = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => self.update_rx = None,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }

            if let Some(time) = self.status_time {
                if time.elapsed() >= Duration::from_secs(3) {
                    self.clear_status();
                    needs_redraw = true;
                }
            }

            if needs_redraw {
                self.draw_screen()?;
                needs_redraw = false;
            }

            if self.should_quit {
                break;
            }

            let mut timeout = self
                .status_time
                .map(|t| Duration::from_secs(3).saturating_sub(t.elapsed()))
                .unwrap_or(Duration::from_secs(3600));

            if self.update_rx.is_some() {
                timeout = timeout.min(Duration::from_millis(250));
            }

            if event::poll(timeout)? {
                self.process_keypress()?;
                needs_redraw = true;
            }
        }

        while event::poll(Duration::from_millis(0))? {
            let _ = event::read()?;
        }
        execute!(
            stdout,
            DisableBracketedPaste,
            DisableMouseCapture,
            terminal::LeaveAlternateScreen
        )?;
        terminal::disable_raw_mode()?;
        print!("\x1b]112\x07");
        let _ = stdout.flush();
        Ok(std::mem::replace(&mut self.exit_action, ExitAction::Quit))
    }

    pub(crate) fn process_keypress(&mut self) -> io::Result<()> {
        match event::read()? {
            Event::Key(key) => self.handle_key_event(key)?,
            Event::Mouse(mouse) => self.handle_mouse_event(mouse)?,
            Event::Paste(text) => {
                self.highlight_match = None;
                self.escape_pending = false;
                self.previous_action_was_cut = false;
                self.paste_text(&text);
            }
            _ => {}
        }

        self.scroll()?;
        Ok(())
    }

    fn handle_key_event(&mut self, key: KeyEvent) -> io::Result<()> {
        if key.kind != KeyEventKind::Press {
            return Ok(());
        }

        self.highlight_match = None;
        let is_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let mut is_alt = key.modifiers.contains(KeyModifiers::ALT);

        // macOS Esc-prefix fallback for Meta/Alt
        if self.escape_pending {
            is_alt = true;
            self.escape_pending = false;
        } else if key.code == KeyCode::Esc {
            if self.mark.is_some() {
                self.mark = None;
                self.set_status(String::from("Unselected text"));
            } else {
                self.escape_pending = true;
            }
            return Ok(());
        }

        let mut current_action_is_cut = false;

        match (key.code, is_ctrl, is_alt) {
            // File & app actions
            (KeyCode::Char('h'), true, _) | (KeyCode::F(1), _, _) => self.show_help()?,
            (KeyCode::Char('x'), true, _) | (KeyCode::F(2), _, _) => self.exit_editor()?,
            (KeyCode::Char('o'), true, _) | (KeyCode::F(3), _, _) => self.save_file()?,
            (KeyCode::Char('j'), true, _) | (KeyCode::F(4), _, _) => self.justify(),
            (KeyCode::Char('r'), true, _) | (KeyCode::F(5), _, _) => self.read_file()?,
            (KeyCode::Char('w'), true, _) | (KeyCode::F(6), _, _) => self.where_is()?,
            (KeyCode::Char('\\' | '4'), true, _) => self.replace()?,

            // Selection, clipboard & undo
            (KeyCode::Char('^'), true, _) | (KeyCode::Char('a'), _, true) => self.toggle_mark(),
            (KeyCode::Char('k'), true, _) | (KeyCode::F(9), _, _) => {
                self.cut_and_adjust_marks();
                current_action_is_cut = true;
            }
            (KeyCode::Char('u' | 'v'), true, _) | (KeyCode::F(10), _, _) => self.paste_line(),
            (KeyCode::Char('c'), true, _) => self.copy_selection(),
            (KeyCode::Char('u'), _, true) => self.undo(),
            (KeyCode::Char('r'), _, true) => self.redo(),

            // Marks, spell check & info (Alt+F11/F12 checked before plain F11/F12)
            (KeyCode::F(11) | KeyCode::Char(','), _, true) => self.goto_prev_mark()?,
            (KeyCode::F(12) | KeyCode::Char('.'), _, true) => self.goto_next_mark()?,
            (KeyCode::Char('m'), _, true) => self.toggle_line_mark(),
            (KeyCode::Char('t'), true, _) | (KeyCode::F(12), false, false) => self.spell_check()?,
            (KeyCode::Char('c'), _, true) | (KeyCode::F(11), false, false) => self.cur_pos(),
            (KeyCode::Char('l'), true, _) => self.go_to_line()?,

            // Settings, UI & buffers
            (KeyCode::Char('t'), _, true) => self.cycle_theme(),
            (KeyCode::Char('l'), _, true) => self.toggle_line_numbers(),
            (KeyCode::Char('e'), _, true) => self.toggle_mouse(),
            (KeyCode::Char('s'), _, true) => self.toggle_soft_wrap(),
            (KeyCode::Char('o'), _, true) => self.menu_state = self.menu_state.next(),
            (KeyCode::Char('v'), _, true) => self.open_update_url(),
            (KeyCode::Char('<'), _, true) => self.cycle_prev_buffer(),
            (KeyCode::Char('>'), _, true) => self.cycle_next_buffer(),
            (KeyCode::Char('i'), _, true) => self.open_new_buffer()?,

            // Navigation
            (KeyCode::Char('y'), true, _)
            | (KeyCode::Char('p'), _, true)
            | (KeyCode::F(7) | KeyCode::PageUp, _, _) => self.page_up()?,
            (KeyCode::Char(' '), true, _)
            | (KeyCode::Char('n'), _, true)
            | (KeyCode::F(8) | KeyCode::PageDown, _, _) => self.page_down()?,
            (KeyCode::Left, true, _) | (KeyCode::Left, _, true) | (KeyCode::Char('b'), _, true) => {
                self.move_word_left()
            }
            (KeyCode::Right, true, _)
            | (KeyCode::Right, _, true)
            | (KeyCode::Char('f'), _, true) => self.move_word_right(),
            (KeyCode::Char('b'), true, _) | (KeyCode::Left, false, false) => self.move_left(),
            (KeyCode::Char('f'), true, _) | (KeyCode::Right, false, false) => self.move_right(),
            (KeyCode::Char('p'), true, _) | (KeyCode::Up, _, _) => self.move_up(),
            (KeyCode::Char('n'), true, _) | (KeyCode::Down, _, _) => self.move_down(),
            (KeyCode::Char('a'), true, _) => self.move_to_start_of_line(),
            (KeyCode::Char('e'), true, _) => self.move_to_end_of_line(),
            (KeyCode::Char(']'), true, _) | (KeyCode::Char(']'), _, true) => {
                self.go_to_matching_bracket()
            }

            // Text editing
            (KeyCode::Char('d'), true, _) | (KeyCode::Delete, _, _) => self.delete_char(),
            (KeyCode::Char('i'), true, _) | (KeyCode::Tab, _, _) => self.insert_tab(),
            (KeyCode::Char(c), false, false) => self.handle_char_input(c),
            (KeyCode::Enter, _, _) => self.handle_enter(),
            (KeyCode::Backspace, _, _) => self.handle_backspace(),
            _ => self.clear_status(),
        }

        self.previous_action_was_cut = current_action_is_cut;
        Ok(())
    }

    fn handle_char_input(&mut self, c: char) {
        let idx = self.get_cursor_char_idx();

        // Step over a matching closing delimiter directly to the right
        let is_step_over = matches!(c, ')' | ']' | '}' | '"' | '\'')
            && idx < self.buffer.len_chars()
            && self.buffer.char(idx) == c;

        if is_step_over {
            self.move_right();
            return;
        }

        self.snapshot();
        self.delete_selection();

        // Electric dedent when typing a closing bracket after whitespace only
        if matches!(c, '}' | ']' | ')') {
            let line_start = self.buffer.line_to_char(self.cursor_y);
            let current_idx = self.get_cursor_char_idx();
            let text_before = self.buffer.slice(line_start..current_idx).to_string();

            if text_before.trim().is_empty() && !text_before.is_empty() {
                let spaces_to_remove = text_before
                    .chars()
                    .rev()
                    .take(4)
                    .take_while(|&ch| ch == ' ')
                    .count();

                if spaces_to_remove > 0 {
                    self.buffer.remove((current_idx - spaces_to_remove)..current_idx);
                    self.cursor_x -= spaces_to_remove;
                }
            }
        }

        let final_idx = self.get_cursor_char_idx();
        self.buffer.insert_char(final_idx, c);
        self.cursor_x += 1;
        self.desired_cursor_x = self.cursor_x;

        let closer = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            '"' => Some('"'),
            '\'' => Some('\''),
            _ => None,
        };

        if let Some(close_char) = closer {
            let next_idx = final_idx + 1;
            let next_char = if next_idx < self.buffer.len_chars() {
                self.buffer.char(next_idx)
            } else {
                ' '
            };
            if next_char.is_whitespace() || next_char.is_ascii_punctuation() {
                self.buffer.insert_char(next_idx, close_char);
            }
        }

        self.mark_modified();
    }

    fn handle_enter(&mut self) {
        self.snapshot();
        self.delete_selection();

        let idx = self.get_cursor_char_idx();
        let line_start = self.buffer.line_to_char(self.cursor_y);
        let text_before = self.buffer.slice(line_start..idx).to_string();

        let mut indent: String = text_before
            .chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .collect();

        if matches!(text_before.trim_end().chars().last(), Some('{' | '[' | '(' | ':')) {
            indent.push_str("    ");
        }

        let payload = format!("\n{indent}");
        self.buffer.insert(idx, &payload);
        self.cursor_y += 1;
        self.cursor_x = indent.chars().count();
        self.desired_cursor_x = self.cursor_x;
        self.mark_modified();
    }

    fn handle_backspace(&mut self) {
        self.snapshot();
        if self.delete_selection() {
            return;
        }

        let idx = self.get_cursor_char_idx();
        if idx == 0 {
            return;
        }

        let char_behind = self.buffer.char(idx - 1);
        let char_at_cursor = (idx < self.buffer.len_chars()).then(|| self.buffer.char(idx));
        let is_empty_pair = matches!(
            (char_behind, char_at_cursor),
            ('(', Some(')'))
                | ('[', Some(']'))
                | ('{', Some('}'))
                | ('"', Some('"'))
                | ('\'', Some('\''))
        );

        if is_empty_pair {
            self.buffer.remove((idx - 1)..=idx);
        } else {
            self.buffer.remove((idx - 1)..idx);
        }

        self.cursor_y = self.buffer.char_to_line(idx - 1);
        self.cursor_x = (idx - 1) - self.buffer.line_to_char(self.cursor_y);
        self.desired_cursor_x = self.cursor_x;
        self.mark_modified();
    }

    fn handle_mouse_event(&mut self, mouse: MouseEvent) -> io::Result<()> {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                for _ in 0..3 {
                    self.move_up();
                }
            }
            MouseEventKind::ScrollDown => {
                for _ in 0..3 {
                    self.move_down();
                }
            }
            MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => {
                let (cols, rows) = terminal::size()?;

                if mouse.row >= rows.saturating_sub(2) {
                    if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                        let is_top_row = mouse.row == rows.saturating_sub(2);
                        let col_width = ((cols as usize) / 6).max(1);
                        let col_idx = (mouse.column as usize) / col_width;
                        if col_idx < 6 {
                            self.handle_menu_click(is_top_row, col_idx)?;
                        }
                    }
                } else {
                    self.handle_text_click(mouse, rows);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_menu_click(&mut self, is_top_row: bool, col_idx: usize) -> io::Result<()> {
        self.previous_action_was_cut = false;

        match (self.menu_state, is_top_row, col_idx) {
            // Common right-hand menu slots across Menus 1-4
            (MenuState::Menu1 | MenuState::Menu2 | MenuState::Menu3 | MenuState::Menu4, true, 5) => {
                self.menu_state = self.menu_state.next();
            }
            (MenuState::Menu1 | MenuState::Menu2 | MenuState::Menu3 | MenuState::Menu4, false, 5) => {
                self.show_help()?;
            }

            // Menu 1
            (MenuState::Menu1, true, 0) => self.save_file()?,
            (MenuState::Menu1, true, 1) => self.read_file()?,
            (MenuState::Menu1, true, 2) => self.justify(),
            (MenuState::Menu1, true, 3) => {
                self.cut_and_adjust_marks();
                self.previous_action_was_cut = true;
            }
            (MenuState::Menu1, true, 4) => self.toggle_mark(),
            (MenuState::Menu1, false, 0) => self.exit_editor()?,
            (MenuState::Menu1, false, 1) => self.where_is()?,
            (MenuState::Menu1, false, 2) => self.replace()?,
            (MenuState::Menu1, false, 3) => self.copy_selection(),
            (MenuState::Menu1, false, 4) => self.paste_line(),

            // Menu 2
            (MenuState::Menu2, true, 0) => self.undo(),
            (MenuState::Menu2, true, 1) => self.cur_pos(),
            (MenuState::Menu2, true, 2) => self.spell_check()?,
            (MenuState::Menu2, true, 3) => self.toggle_line_mark(),
            (MenuState::Menu2, true, 4) => self.goto_prev_mark()?,
            (MenuState::Menu2, false, 0) => self.redo(),
            (MenuState::Menu2, false, 1) => self.go_to_line()?,
            (MenuState::Menu2, false, 2) => self.delete_char(),
            (MenuState::Menu2, false, 4) => self.goto_next_mark()?,

            // Menu 3
            (MenuState::Menu3, true, 0) => self.move_up(),
            (MenuState::Menu3, true, 1) => self.page_up()?,
            (MenuState::Menu3, true, 2) => self.move_left(),
            (MenuState::Menu3, true, 3) => self.move_word_left(),
            (MenuState::Menu3, true, 4) => self.move_to_start_of_line(),
            (MenuState::Menu3, false, 0) => self.move_down(),
            (MenuState::Menu3, false, 1) => self.page_down()?,
            (MenuState::Menu3, false, 2) => self.move_right(),
            (MenuState::Menu3, false, 3) => self.move_word_right(),
            (MenuState::Menu3, false, 4) => self.move_to_end_of_line(),

            // Menu 4
            (MenuState::Menu4, true, 0) => self.toggle_soft_wrap(),
            (MenuState::Menu4, true, 1) => self.cycle_theme(),
            (MenuState::Menu4, true, 2) => self.open_new_buffer()?,
            (MenuState::Menu4, true, 3) => self.cycle_next_buffer(),
            (MenuState::Menu4, true, 4) => self.open_update_url(),
            (MenuState::Menu4, false, 0) => self.toggle_line_numbers(),
            (MenuState::Menu4, false, 1) => self.toggle_mouse(),
            (MenuState::Menu4, false, 3) => self.cycle_prev_buffer(),
            _ => {}
        }

        Ok(())
    }

    fn handle_text_click(&mut self, mouse: MouseEvent, rows: u16) {
        let visible_rows = rows.saturating_sub(3);
        if mouse.row == 0 || mouse.row > visible_rows {
            return;
        }

        if self.soft_wrap {
            self.set_status(String::from("Mouse jump disabled while Soft Wrap is active"));
            return;
        }

        let gutter_width = self.gutter_width() as u16;

        let clicked_y = self.row_offset + (mouse.row.saturating_sub(1) as usize);
        let target_y = clicked_y.min(self.buffer.len_lines().saturating_sub(1));

        // Click inside the gutter toggles a line mark
        if mouse.column < gutter_width {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                if self.line_marks.remove(&target_y) {
                    self.set_status(format!("Mark removed from line {}", target_y + 1));
                } else {
                    self.line_marks.insert(target_y);
                    self.set_status(format!("Mark set on line {}", target_y + 1));
                }
            }
            return;
        }

        // Update selection state before moving cursor
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            self.mark = None;
        } else if self.mark.is_none() {
            self.mark = Some(self.get_cursor_char_idx());
        }

        let target_visual_x = self.col_offset + mouse.column.saturating_sub(gutter_width) as usize;
        let line = self.buffer.line(target_y);
        let mut current_visual_x = 0;
        let mut char_x = 0;

        for ch in line.chars() {
            if ch == '\n' || ch == '\r' || current_visual_x >= target_visual_x {
                break;
            }
            current_visual_x += if ch == '\t' {
                4 - (current_visual_x % 4)
            } else {
                1
            };
            char_x += 1;
        }

        self.cursor_y = target_y;
        self.cursor_x = char_x;
        self.desired_cursor_x = char_x;
        self.highlight_match = None;
    }

    fn cut_and_adjust_marks(&mut self) {
        self.cut_line();
        self.adjust_marks_on_delete(self.cursor_y);
    }

    fn toggle_line_numbers(&mut self) {
        self.show_line_numbers = !self.show_line_numbers;
        self.save_config();
        let msg = if self.show_line_numbers {
            "Line numbers enabled"
        } else {
            "Line numbers disabled"
        };
        self.set_status(msg.into());
    }

    fn toggle_soft_wrap(&mut self) {
        self.soft_wrap = !self.soft_wrap;
        self.save_config();
        let msg = if self.soft_wrap {
            "Soft wrap enabled"
        } else {
            "Soft wrap disabled"
        };
        self.set_status(msg.into());
    }

    fn open_update_url(&mut self) {
        if self.update_version.is_some() {
            match &self.install_method {
                InstallMethod::Homebrew {
                    brew_bin,
                    xnano_bin,
                } => {
                    let has_unsaved = self.is_modified
                        || self.inactive_buffers.iter().any(|b| b.is_modified);
                    if has_unsaved {
                        self.set_status(String::from(
                            "Save modified buffer(s) before upgrading via Homebrew.",
                        ));
                        return;
                    }

                    let mut relaunch_args = Vec::new();
                    if let Some(ref fname) = self.filename {
                        if self.cursor_y > 0 {
                            relaunch_args.push(format!("+{}", self.cursor_y + 1));
                        }
                        relaunch_args.push(fname.clone());
                    }
                    for buf in &self.inactive_buffers {
                        if let Some(ref fname) = buf.filename {
                            relaunch_args.push(fname.clone());
                        }
                    }

                    self.exit_action = ExitAction::BrewUpgrade {
                        brew_bin: brew_bin.clone(),
                        xnano_bin: xnano_bin.clone(),
                        relaunch_args,
                    };
                    self.should_quit = true;
                }
                InstallMethod::Other => {
                    let _ = webbrowser::open("https://github.com/mabognar/xnano/releases/latest");
                    self.set_status(String::from("Opened browser to download update."));
                }
            }
        } else {
            self.set_status(String::from("xnano is the latest version"));
        }
    }

    pub(crate) fn toggle_mouse(&mut self) {
        self.mouse_enabled = !self.mouse_enabled;
        let mut stdout = io::stdout();

        if self.mouse_enabled {
            let _ = execute!(stdout, EnableMouseCapture);
            self.set_status(String::from("Mouse capture enabled"));
        } else {
            let _ = execute!(stdout, DisableMouseCapture);
            self.set_status(String::from(
                "Mouse capture disabled. Native OS copy/paste enabled.",
            ));
        }

        self.save_config();
    }

    pub(crate) fn gutter_width(&self) -> usize {
        if self.show_line_numbers {
            self.buffer.len_lines().to_string().len() + 2
        } else if !self.line_marks.is_empty() {
            2
        } else {
            0
        }
    }
}

// pub mod buffer;
// pub mod edit;
// pub mod file;
// pub mod marks;
// pub mod movement;
// pub mod search;
// pub mod spell;
//
// use crate::config::{ConfigExt, UiColors};
// use crate::editor::edit::EditExt;
// use crate::ui::{HelpExt, RenderExt};
//
// use buffer::BufferManagerExt;
// pub use file::FileExt;
// use marks::MarkExt;
// pub use movement::MovementExt;
// use search::SearchExt;
// use spell::SpellExt;
//
// use crossterm::{
//     event::{
//         self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
//         EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
//         MouseEvent, MouseEventKind,
//     },
//     execute, terminal,
// };
// use ropey::Rope;
// use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
// use std::fs::{self, File};
// use std::io::{self, Write};
// use std::path::Path;
// use std::sync::mpsc::{self, Receiver};
// use std::thread;
// use std::time::{Duration, Instant};
// use syntect::highlighting::{Style, ThemeSet};
// use syntect::parsing::SyntaxSet;
//
// #[derive(PartialEq, Clone, Copy)]
// pub(crate) enum MenuState {
//     Menu1,
//     Menu2,
//     Menu3,
//     Menu4,
//     YesNoCancel,
//     ReplaceAction,
//     CancelOnly,
//     PromptWithBrowser,
//     SpellCheck,
// }
//
// impl MenuState {
//     fn next(self) -> Self {
//         match self {
//             Self::Menu1 => Self::Menu2,
//             Self::Menu2 => Self::Menu3,
//             Self::Menu3 => Self::Menu4,
//             _ => Self::Menu1,
//         }
//     }
// }
//
// pub struct BufferState {
//     pub buffer: Rope,
//     pub cursor_x: usize,
//     pub cursor_y: usize,
//     pub desired_cursor_x: usize,
//     pub undo_stack: Vec<(Rope, usize, usize)>,
//     pub redo_stack: Vec<(Rope, usize, usize)>,
//     pub mark: Option<usize>,
//     pub row_offset: usize,
//     pub col_offset: usize,
//     pub filename: Option<String>,
//     pub is_modified: bool,
//     pub highlight_cache: HashMap<usize, Vec<(Style, String)>>,
//     pub line_marks: BTreeSet<usize>,
// }
//
// pub struct Editor {
//     pub buffer: Rope,
//     pub cursor_x: usize,
//     pub cursor_y: usize,
//     pub desired_cursor_x: usize,
//     pub undo_stack: Vec<(Rope, usize, usize)>,
//     pub redo_stack: Vec<(Rope, usize, usize)>,
//     pub mark: Option<usize>,
//     pub row_offset: usize,
//     pub col_offset: usize,
//     pub filename: Option<String>,
//     pub should_quit: bool,
//     pub status_message: String,
//     pub clipboard: String,
//     pub dictionary: Option<HashSet<String>>,
//     pub ignored_words: HashSet<String>,
//     pub current_suggestions: Vec<String>,
//     pub syntax_set: SyntaxSet,
//     pub is_modified: bool,
//     pub last_search: Option<String>,
//     pub menu_state: MenuState,
//     pub status_time: Option<Instant>,
//     pub highlight_match: Option<(usize, usize, usize)>,
//     pub highlight_cache: HashMap<usize, Vec<(Style, String)>>,
//     pub current_theme: String,
//     pub show_line_numbers: bool,
//     pub soft_wrap: bool,
//     pub previous_action_was_cut: bool,
//     pub escape_pending: bool,
//     pub update_rx: Option<Receiver<String>>,
//     pub update_version: Option<String>,
//     pub line_marks: BTreeSet<usize>,
//     pub mouse_enabled: bool,
//     pub inactive_buffers: VecDeque<BufferState>,
//     pub active_buffer_index: usize,
//     pub theme_set: ThemeSet,
//     pub colors: UiColors,
// }
//
// fn load_rope(filename: Option<&str>) -> Rope {
//     filename
//         .and_then(|fname| File::open(Editor::expand_tilde(fname)).ok())
//         .and_then(|file| Rope::from_reader(io::BufReader::new(file)).ok())
//         .unwrap_or_default()
// }
//
// fn spawn_update_checker() -> Receiver<String> {
//     let (tx, rx) = mpsc::channel();
//     thread::spawn(move || {
//         let current_version = env!("CARGO_PKG_VERSION");
//         let Ok(mut resp) =
//             ureq::get("https://api.github.com/repos/mabognar/xnano/releases/latest")
//                 .header("User-Agent", "xnano-update-checker")
//                 .config()
//                 .timeout_global(Some(Duration::from_secs(3)))
//                 .build()
//                 .call()
//         else {
//             return;
//         };
//
//         if let Ok(json) = resp.body_mut().read_json::<serde_json::Value>() {
//             if let Some(tag) = json["tag_name"].as_str() {
//                 let latest = tag.trim_start_matches('v');
//                 if latest != current_version {
//                     let _ = tx.send(latest.to_string());
//                 }
//             }
//         }
//     });
//     rx
// }
//
// impl BufferState {
//     pub fn new(filename: Option<String>) -> Self {
//         let buffer = load_rope(filename.as_deref());
//         Self {
//             buffer,
//             cursor_x: 0,
//             cursor_y: 0,
//             desired_cursor_x: 0,
//             undo_stack: Vec::new(),
//             redo_stack: Vec::new(),
//             mark: None,
//             row_offset: 0,
//             col_offset: 0,
//             filename,
//             is_modified: false,
//             highlight_cache: HashMap::new(),
//             line_marks: BTreeSet::new(),
//         }
//     }
// }
//
// impl Editor {
//     pub fn new(filenames: Vec<String>) -> Self {
//         let mut unique_files = Vec::new();
//         let mut seen_paths = HashSet::new();
//         let mut start_line = 0;
//
//         for fname in filenames {
//             // Intercept +LINE arguments passed by tools like less or vi
//             if let Some(rest) = fname.strip_prefix('+') {
//                 if let Ok(line) = rest.parse::<usize>() {
//                     start_line = line.saturating_sub(1);
//                     continue;
//                 }
//             }
//
//             let expanded = Self::expand_tilde(&fname);
//             let target = Path::new(&expanded);
//             let canon = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
//             if seen_paths.insert(canon) {
//                 unique_files.push(fname);
//             }
//         }
//
//         let mut files = unique_files.into_iter();
//         let first_file = files.next();
//         let buffer = load_rope(first_file.as_deref());
//         let inactive_buffers: VecDeque<BufferState> =
//             files.map(|fname| BufferState::new(Some(fname))).collect();
//
//         let initial_cursor_y = if buffer.len_lines() > 0 {
//             start_line.min(buffer.len_lines().saturating_sub(1))
//         } else {
//             0
//         };
//         let initial_row_offset = initial_cursor_y.saturating_sub(15);
//
//         let mut theme_set = ThemeSet::load_defaults();
//         let mut themes_found = 0;
//         let mut error_occurred = None;
//
//         if let Some(theme_dir) = Self::get_themes_dir() {
//             if let Ok(custom_themes) = ThemeSet::load_from_folder(&theme_dir) {
//                 themes_found += custom_themes.themes.len();
//                 theme_set.themes.extend(custom_themes.themes);
//             }
//         }
//
//         match ThemeSet::load_from_folder("../../themes") {
//             Ok(custom_themes) => {
//                 themes_found += custom_themes.themes.len();
//                 theme_set.themes.extend(custom_themes.themes);
//             }
//             Err(e) => error_occurred = Some(format!("Local themes not found: {e}")),
//         }
//
//         let initial_status = if themes_found == 0 {
//             error_occurred.unwrap_or_default()
//         } else {
//             String::new()
//         };
//         let status_time = (!initial_status.is_empty()).then(Instant::now);
//
//         let (mut starting_theme, show_line_numbers, soft_wrap, mouse_enabled) = Self::load_config();
//         if !theme_set.themes.contains_key(&starting_theme) {
//             starting_theme = String::from("base16-ocean.dark");
//         }
//         let colors = Self::get_theme_colors(&theme_set.themes[&starting_theme]);
//
//         Self {
//             buffer,
//             cursor_x: 0,
//             cursor_y: initial_cursor_y,
//             desired_cursor_x: 0,
//             undo_stack: Vec::new(),
//             redo_stack: Vec::new(),
//             mark: None,
//             row_offset: initial_row_offset,
//             col_offset: 0,
//             filename: first_file,
//             should_quit: false,
//             status_message: initial_status,
//             status_time,
//             clipboard: String::new(),
//             dictionary: None,
//             ignored_words: HashSet::new(),
//             current_suggestions: Vec::new(),
//             syntax_set: SyntaxSet::load_defaults_newlines(),
//             theme_set,
//             is_modified: false,
//             last_search: None,
//             menu_state: MenuState::Menu1,
//             highlight_match: None,
//             highlight_cache: HashMap::new(),
//             current_theme: starting_theme,
//             show_line_numbers,
//             soft_wrap,
//             previous_action_was_cut: false,
//             escape_pending: false,
//             update_rx: Some(spawn_update_checker()),
//             update_version: None,
//             line_marks: BTreeSet::new(),
//             mouse_enabled,
//             inactive_buffers,
//             active_buffer_index: 0,
//             colors,
//         }
//     }
//
//     pub fn run(&mut self) -> io::Result<()> {
//         terminal::enable_raw_mode()?;
//         let mut stdout = io::stdout();
//         execute!(stdout, terminal::EnterAlternateScreen, EnableBracketedPaste)?;
//         if self.mouse_enabled {
//             execute!(stdout, EnableMouseCapture)?;
//         }
//         self.apply_cursor_color();
//
//         let mut needs_redraw = true;
//
//         loop {
//             if let Some(rx) = &self.update_rx {
//                 match rx.try_recv() {
//                     Ok(version) => {
//                         self.set_status(format!(
//                             "Press Meta+V (Alt+V) to update xnano to version {version}"
//                         ));
//                         self.update_version = Some(version);
//                         self.update_rx = None;
//                         needs_redraw = true;
//                     }
//                     Err(mpsc::TryRecvError::Disconnected) => self.update_rx = None,
//                     Err(mpsc::TryRecvError::Empty) => {}
//                 }
//             }
//
//             if let Some(time) = self.status_time {
//                 if time.elapsed() >= Duration::from_secs(3) {
//                     self.clear_status();
//                     needs_redraw = true;
//                 }
//             }
//
//             if needs_redraw {
//                 self.draw_screen()?;
//                 needs_redraw = false;
//             }
//
//             if self.should_quit {
//                 break;
//             }
//
//             let mut timeout = self
//                 .status_time
//                 .map(|t| Duration::from_secs(3).saturating_sub(t.elapsed()))
//                 .unwrap_or(Duration::from_secs(3600));
//
//             if self.update_rx.is_some() {
//                 timeout = timeout.min(Duration::from_millis(250));
//             }
//
//             if event::poll(timeout)? {
//                 self.process_keypress()?;
//                 needs_redraw = true;
//             }
//         }
//
//         while event::poll(Duration::from_millis(0))? {
//             let _ = event::read()?;
//         }
//         execute!(
//             stdout,
//             DisableBracketedPaste,
//             DisableMouseCapture,
//             terminal::LeaveAlternateScreen
//         )?;
//         terminal::disable_raw_mode()?;
//         print!("\x1b]112\x07");
//         let _ = stdout.flush();
//         Ok(())
//     }
//
//     pub(crate) fn process_keypress(&mut self) -> io::Result<()> {
//         match event::read()? {
//             Event::Key(key) => self.handle_key_event(key)?,
//             Event::Mouse(mouse) => self.handle_mouse_event(mouse)?,
//             Event::Paste(text) => {
//                 self.highlight_match = None;
//                 self.escape_pending = false;
//                 self.previous_action_was_cut = false;
//                 self.paste_text(&text);
//             }
//             _ => {}
//         }
//
//         self.scroll()?;
//         Ok(())
//     }
//
//     fn handle_key_event(&mut self, key: KeyEvent) -> io::Result<()> {
//         if key.kind != KeyEventKind::Press {
//             return Ok(());
//         }
//
//         self.highlight_match = None;
//         let is_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
//         let mut is_alt = key.modifiers.contains(KeyModifiers::ALT);
//
//         // macOS Esc-prefix fallback for Meta/Alt
//         if self.escape_pending {
//             is_alt = true;
//             self.escape_pending = false;
//         } else if key.code == KeyCode::Esc {
//             if self.mark.is_some() {
//                 self.mark = None;
//                 self.set_status(String::from("Unselected text"));
//             } else {
//                 self.escape_pending = true;
//             }
//             return Ok(());
//         }
//
//         let mut current_action_is_cut = false;
//
//         match (key.code, is_ctrl, is_alt) {
//             // File & app actions
//             (KeyCode::Char('h'), true, _) | (KeyCode::F(1), _, _) => self.show_help()?,
//             (KeyCode::Char('x'), true, _) | (KeyCode::F(2), _, _) => self.exit_editor()?,
//             (KeyCode::Char('o'), true, _) | (KeyCode::F(3), _, _) => self.save_file()?,
//             (KeyCode::Char('j'), true, _) | (KeyCode::F(4), _, _) => self.justify(),
//             (KeyCode::Char('r'), true, _) | (KeyCode::F(5), _, _) => self.read_file()?,
//             (KeyCode::Char('w'), true, _) | (KeyCode::F(6), _, _) => self.where_is()?,
//             (KeyCode::Char('\\' | '4'), true, _) => self.replace()?,
//
//             // Selection, clipboard & undo
//             (KeyCode::Char('^'), true, _) | (KeyCode::Char('a'), _, true) => self.toggle_mark(),
//             (KeyCode::Char('k'), true, _) | (KeyCode::F(9), _, _) => {
//                 self.cut_and_adjust_marks();
//                 current_action_is_cut = true;
//             }
//             (KeyCode::Char('u' | 'v'), true, _) | (KeyCode::F(10), _, _) => self.paste_line(),
//             (KeyCode::Char('c'), true, _) => self.copy_selection(),
//             (KeyCode::Char('u'), _, true) => self.undo(),
//             (KeyCode::Char('r'), _, true) => self.redo(),
//
//             // Marks, spell check & info (Alt+F11/F12 checked before plain F11/F12)
//             (KeyCode::F(11) | KeyCode::Char(','), _, true) => self.goto_prev_mark()?,
//             (KeyCode::F(12) | KeyCode::Char('.'), _, true) => self.goto_next_mark()?,
//             (KeyCode::Char('m'), _, true) => self.toggle_line_mark(),
//             (KeyCode::Char('t'), true, _) | (KeyCode::F(12), false, false) => self.spell_check()?,
//             (KeyCode::Char('c'), _, true) | (KeyCode::F(11), false, false) => self.cur_pos(),
//             (KeyCode::Char('l'), true, _) => self.go_to_line()?,
//
//             // Settings, UI & buffers
//             (KeyCode::Char('t'), _, true) => self.cycle_theme(),
//             (KeyCode::Char('l'), _, true) => self.toggle_line_numbers(),
//             (KeyCode::Char('e'), _, true) => self.toggle_mouse(),
//             (KeyCode::Char('s'), _, true) => self.toggle_soft_wrap(),
//             (KeyCode::Char('o'), _, true) => self.menu_state = self.menu_state.next(),
//             (KeyCode::Char('v'), _, true) => self.open_update_url(),
//             (KeyCode::Char('<'), _, true) => self.cycle_prev_buffer(),
//             (KeyCode::Char('>'), _, true) => self.cycle_next_buffer(),
//             (KeyCode::Char('i'), _, true) => self.open_new_buffer()?,
//
//             // Navigation
//             (KeyCode::Char('y'), true, _)
//             | (KeyCode::Char('p'), _, true)
//             | (KeyCode::F(7) | KeyCode::PageUp, _, _) => self.page_up()?,
//             (KeyCode::Char(' '), true, _)
//             | (KeyCode::Char('n'), _, true)
//             | (KeyCode::F(8) | KeyCode::PageDown, _, _) => self.page_down()?,
//             (KeyCode::Left, true, _) | (KeyCode::Left, _, true) | (KeyCode::Char('b'), _, true) => {
//                 self.move_word_left()
//             }
//             (KeyCode::Right, true, _)
//             | (KeyCode::Right, _, true)
//             | (KeyCode::Char('f'), _, true) => self.move_word_right(),
//             (KeyCode::Char('b'), true, _) | (KeyCode::Left, false, false) => self.move_left(),
//             (KeyCode::Char('f'), true, _) | (KeyCode::Right, false, false) => self.move_right(),
//             (KeyCode::Char('p'), true, _) | (KeyCode::Up, _, _) => self.move_up(),
//             (KeyCode::Char('n'), true, _) | (KeyCode::Down, _, _) => self.move_down(),
//             (KeyCode::Char('a'), true, _) => self.move_to_start_of_line(),
//             (KeyCode::Char('e'), true, _) => self.move_to_end_of_line(),
//             (KeyCode::Char(']'), true, _) | (KeyCode::Char(']'), _, true) => {
//                 self.go_to_matching_bracket()
//             }
//
//             // Text editing
//             (KeyCode::Char('d'), true, _) | (KeyCode::Delete, _, _) => self.delete_char(),
//             (KeyCode::Char('i'), true, _) | (KeyCode::Tab, _, _) => self.insert_tab(),
//             (KeyCode::Char(c), false, false) => self.handle_char_input(c),
//             (KeyCode::Enter, _, _) => self.handle_enter(),
//             (KeyCode::Backspace, _, _) => self.handle_backspace(),
//             _ => self.clear_status(),
//         }
//
//         self.previous_action_was_cut = current_action_is_cut;
//         Ok(())
//     }
//
//     fn handle_char_input(&mut self, c: char) {
//         let idx = self.get_cursor_char_idx();
//
//         // Step over a matching closing delimiter directly to the right
//         let is_step_over = matches!(c, ')' | ']' | '}' | '"' | '\'')
//             && idx < self.buffer.len_chars()
//             && self.buffer.char(idx) == c;
//
//         if is_step_over {
//             self.move_right();
//             return;
//         }
//
//         self.snapshot();
//         self.delete_selection();
//
//         // Electric dedent when typing a closing bracket after whitespace only
//         if matches!(c, '}' | ']' | ')') {
//             let line_start = self.buffer.line_to_char(self.cursor_y);
//             let current_idx = self.get_cursor_char_idx();
//             let text_before = self.buffer.slice(line_start..current_idx).to_string();
//
//             if text_before.trim().is_empty() && !text_before.is_empty() {
//                 let spaces_to_remove = text_before
//                     .chars()
//                     .rev()
//                     .take(4)
//                     .take_while(|&ch| ch == ' ')
//                     .count();
//
//                 if spaces_to_remove > 0 {
//                     self.buffer.remove((current_idx - spaces_to_remove)..current_idx);
//                     self.cursor_x -= spaces_to_remove;
//                 }
//             }
//         }
//
//         let final_idx = self.get_cursor_char_idx();
//         self.buffer.insert_char(final_idx, c);
//         self.cursor_x += 1;
//         self.desired_cursor_x = self.cursor_x;
//
//         let closer = match c {
//             '(' => Some(')'),
//             '[' => Some(']'),
//             '{' => Some('}'),
//             '"' => Some('"'),
//             '\'' => Some('\''),
//             _ => None,
//         };
//
//         if let Some(close_char) = closer {
//             let next_idx = final_idx + 1;
//             let next_char = if next_idx < self.buffer.len_chars() {
//                 self.buffer.char(next_idx)
//             } else {
//                 ' '
//             };
//             if next_char.is_whitespace() || next_char.is_ascii_punctuation() {
//                 self.buffer.insert_char(next_idx, close_char);
//             }
//         }
//
//         self.mark_modified();
//     }
//
//     fn handle_enter(&mut self) {
//         self.snapshot();
//         self.delete_selection();
//
//         let idx = self.get_cursor_char_idx();
//         let line_start = self.buffer.line_to_char(self.cursor_y);
//         let text_before = self.buffer.slice(line_start..idx).to_string();
//
//         let mut indent: String = text_before
//             .chars()
//             .take_while(|&c| c == ' ' || c == '\t')
//             .collect();
//
//         if matches!(text_before.trim_end().chars().last(), Some('{' | '[' | '(' | ':')) {
//             indent.push_str("    ");
//         }
//
//         let payload = format!("\n{indent}");
//         self.buffer.insert(idx, &payload);
//         self.cursor_y += 1;
//         self.cursor_x = indent.chars().count();
//         self.desired_cursor_x = self.cursor_x;
//         self.mark_modified();
//     }
//
//     fn handle_backspace(&mut self) {
//         self.snapshot();
//         if self.delete_selection() {
//             return;
//         }
//
//         let idx = self.get_cursor_char_idx();
//         if idx == 0 {
//             return;
//         }
//
//         let char_behind = self.buffer.char(idx - 1);
//         let char_at_cursor = (idx < self.buffer.len_chars()).then(|| self.buffer.char(idx));
//         let is_empty_pair = matches!(
//             (char_behind, char_at_cursor),
//             ('(', Some(')'))
//                 | ('[', Some(']'))
//                 | ('{', Some('}'))
//                 | ('"', Some('"'))
//                 | ('\'', Some('\''))
//         );
//
//         if is_empty_pair {
//             self.buffer.remove((idx - 1)..=idx);
//         } else {
//             self.buffer.remove((idx - 1)..idx);
//         }
//
//         self.cursor_y = self.buffer.char_to_line(idx - 1);
//         self.cursor_x = (idx - 1) - self.buffer.line_to_char(self.cursor_y);
//         self.desired_cursor_x = self.cursor_x;
//         self.mark_modified();
//     }
//
//     fn handle_mouse_event(&mut self, mouse: MouseEvent) -> io::Result<()> {
//         match mouse.kind {
//             MouseEventKind::ScrollUp => {
//                 for _ in 0..3 {
//                     self.move_up();
//                 }
//             }
//             MouseEventKind::ScrollDown => {
//                 for _ in 0..3 {
//                     self.move_down();
//                 }
//             }
//             MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => {
//                 let (cols, rows) = terminal::size()?;
//
//                 if mouse.row >= rows.saturating_sub(2) {
//                     if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
//                         let is_top_row = mouse.row == rows.saturating_sub(2);
//                         let col_width = ((cols as usize) / 6).max(1);
//                         let col_idx = (mouse.column as usize) / col_width;
//                         if col_idx < 6 {
//                             self.handle_menu_click(is_top_row, col_idx)?;
//                         }
//                     }
//                 } else {
//                     self.handle_text_click(mouse, rows);
//                 }
//             }
//             _ => {}
//         }
//         Ok(())
//     }
//
//     fn handle_menu_click(&mut self, is_top_row: bool, col_idx: usize) -> io::Result<()> {
//         self.previous_action_was_cut = false;
//
//         match (self.menu_state, is_top_row, col_idx) {
//             // Common right-hand menu slots across Menus 1-4
//             (MenuState::Menu1 | MenuState::Menu2 | MenuState::Menu3 | MenuState::Menu4, true, 5) => {
//                 self.menu_state = self.menu_state.next();
//             }
//             (MenuState::Menu1 | MenuState::Menu2 | MenuState::Menu3 | MenuState::Menu4, false, 5) => {
//                 self.show_help()?;
//             }
//
//             // Menu 1
//             (MenuState::Menu1, true, 0) => self.save_file()?,
//             (MenuState::Menu1, true, 1) => self.read_file()?,
//             (MenuState::Menu1, true, 2) => self.justify(),
//             (MenuState::Menu1, true, 3) => {
//                 self.cut_and_adjust_marks();
//                 self.previous_action_was_cut = true;
//             }
//             (MenuState::Menu1, true, 4) => self.toggle_mark(),
//             (MenuState::Menu1, false, 0) => self.exit_editor()?,
//             (MenuState::Menu1, false, 1) => self.where_is()?,
//             (MenuState::Menu1, false, 2) => self.replace()?,
//             (MenuState::Menu1, false, 3) => self.copy_selection(),
//             (MenuState::Menu1, false, 4) => self.paste_line(),
//
//             // Menu 2
//             (MenuState::Menu2, true, 0) => self.undo(),
//             (MenuState::Menu2, true, 1) => self.cur_pos(),
//             (MenuState::Menu2, true, 2) => self.spell_check()?,
//             (MenuState::Menu2, true, 3) => self.toggle_line_mark(),
//             (MenuState::Menu2, true, 4) => self.goto_prev_mark()?,
//             (MenuState::Menu2, false, 0) => self.redo(),
//             (MenuState::Menu2, false, 1) => self.go_to_line()?,
//             (MenuState::Menu2, false, 2) => self.delete_char(),
//             (MenuState::Menu2, false, 4) => self.goto_next_mark()?,
//
//             // Menu 3
//             (MenuState::Menu3, true, 0) => self.move_up(),
//             (MenuState::Menu3, true, 1) => self.page_up()?,
//             (MenuState::Menu3, true, 2) => self.move_left(),
//             (MenuState::Menu3, true, 3) => self.move_word_left(),
//             (MenuState::Menu3, true, 4) => self.move_to_start_of_line(),
//             (MenuState::Menu3, false, 0) => self.move_down(),
//             (MenuState::Menu3, false, 1) => self.page_down()?,
//             (MenuState::Menu3, false, 2) => self.move_right(),
//             (MenuState::Menu3, false, 3) => self.move_word_right(),
//             (MenuState::Menu3, false, 4) => self.move_to_end_of_line(),
//
//             // Menu 4
//             (MenuState::Menu4, true, 0) => self.toggle_soft_wrap(),
//             (MenuState::Menu4, true, 1) => self.cycle_theme(),
//             (MenuState::Menu4, true, 2) => self.open_new_buffer()?,
//             (MenuState::Menu4, true, 3) => self.cycle_next_buffer(),
//             (MenuState::Menu4, true, 4) => self.open_update_url(),
//             (MenuState::Menu4, false, 0) => self.toggle_line_numbers(),
//             (MenuState::Menu4, false, 1) => self.toggle_mouse(),
//             (MenuState::Menu4, false, 3) => self.cycle_prev_buffer(),
//             _ => {}
//         }
//
//         Ok(())
//     }
//
//     fn handle_text_click(&mut self, mouse: MouseEvent, rows: u16) {
//         let visible_rows = rows.saturating_sub(3);
//         if mouse.row == 0 || mouse.row > visible_rows {
//             return;
//         }
//
//         if self.soft_wrap {
//             self.set_status(String::from("Mouse jump disabled while Soft Wrap is active"));
//             return;
//         }
//
//         let gutter_width = self.gutter_width() as u16;
//
//         let clicked_y = self.row_offset + (mouse.row.saturating_sub(1) as usize);
//         let target_y = clicked_y.min(self.buffer.len_lines().saturating_sub(1));
//
//         // Click inside the gutter toggles a line mark
//         if mouse.column < gutter_width {
//             if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
//                 if self.line_marks.remove(&target_y) {
//                     self.set_status(format!("Mark removed from line {}", target_y + 1));
//                 } else {
//                     self.line_marks.insert(target_y);
//                     self.set_status(format!("Mark set on line {}", target_y + 1));
//                 }
//             }
//             return;
//         }
//
//         // Update selection state before moving cursor
//         if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
//             self.mark = None;
//         } else if self.mark.is_none() {
//             self.mark = Some(self.get_cursor_char_idx());
//         }
//
//         let target_visual_x = self.col_offset + mouse.column.saturating_sub(gutter_width) as usize;
//         let line = self.buffer.line(target_y);
//         let mut current_visual_x = 0;
//         let mut char_x = 0;
//
//         for ch in line.chars() {
//             if ch == '\n' || ch == '\r' || current_visual_x >= target_visual_x {
//                 break;
//             }
//             current_visual_x += if ch == '\t' {
//                 4 - (current_visual_x % 4)
//             } else {
//                 1
//             };
//             char_x += 1;
//         }
//
//         self.cursor_y = target_y;
//         self.cursor_x = char_x;
//         self.desired_cursor_x = char_x;
//         self.highlight_match = None;
//     }
//
//     fn cut_and_adjust_marks(&mut self) {
//         self.cut_line();
//         self.adjust_marks_on_delete(self.cursor_y);
//     }
//
//     fn toggle_line_numbers(&mut self) {
//         self.show_line_numbers = !self.show_line_numbers;
//         self.save_config();
//         let msg = if self.show_line_numbers {
//             "Line numbers enabled"
//         } else {
//             "Line numbers disabled"
//         };
//         self.set_status(msg.into());
//     }
//
//     fn toggle_soft_wrap(&mut self) {
//         self.soft_wrap = !self.soft_wrap;
//         self.save_config();
//         let msg = if self.soft_wrap {
//             "Soft wrap enabled"
//         } else {
//             "Soft wrap disabled"
//         };
//         self.set_status(msg.into());
//     }
//
//     fn open_update_url(&mut self) {
//         if self.update_version.is_some() {
//             let _ = webbrowser::open("https://github.com/mabognar/xnano/releases/latest");
//             self.set_status(String::from("Opened browser to download update."));
//         } else {
//             self.set_status(String::from("xnano is the latest version"));
//         }
//     }
//
//     pub(crate) fn toggle_mouse(&mut self) {
//         self.mouse_enabled = !self.mouse_enabled;
//         let mut stdout = io::stdout();
//
//         if self.mouse_enabled {
//             let _ = execute!(stdout, EnableMouseCapture);
//             self.set_status(String::from("Mouse capture enabled"));
//         } else {
//             let _ = execute!(stdout, DisableMouseCapture);
//             self.set_status(String::from(
//                 "Mouse capture disabled. Native OS copy/paste enabled.",
//             ));
//         }
//
//         self.save_config();
//     }
//
//     pub(crate) fn gutter_width(&self) -> usize {
//         if self.show_line_numbers {
//             self.buffer.len_lines().to_string().len() + 2
//         } else if !self.line_marks.is_empty() {
//             2
//         } else {
//             0
//         }
//     }
// }
//
//
