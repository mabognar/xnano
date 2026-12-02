mod config;
mod editor;
mod ui;

use crate::config::ConfigExt;
use crate::editor::Editor;
use std::env;
use std::io;

fn main() -> io::Result<()> {
    let _ = Editor::initialize_themes();
    let args: Vec<String> = env::args().collect();
    // grab all arguments after 'xnano' on command line
    let filenames: Vec<String> = args.into_iter().skip(1).collect();

    // pass vector of 'xnano' and arguments
    let mut editor = Editor::new(filenames);
    editor.run()
}
