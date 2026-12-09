mod config;
mod editor;
mod ui;

use crate::config::ConfigExt;
use crate::editor::{Editor, ExitAction};
use std::{
    env, fs, io,
    path::Path,
    process::Command,
};

fn run_brew_upgrade_and_relaunch(brew_bin: &Path, xnano_bin: &Path, relaunch_args: &[String]) {
    let old_canonical = fs::canonicalize(xnano_bin).ok();

    println!("Updating xnano via Homebrew...\n");

    let update_ok = Command::new(brew_bin)
        .arg("update")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !update_ok {
        eprintln!(
            "\nHomebrew update failed. Try running: brew update && brew upgrade mabognar/tap/xnano"
        );
        return;
    }

    let upgrade_ok = Command::new(brew_bin)
        .args(["upgrade", "mabognar/tap/xnano"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !upgrade_ok {
        eprintln!("\nHomebrew upgrade failed. Try running: brew upgrade mabognar/tap/xnano");
        return;
    }

    // Avoid relaunching into the same version if the tap formula hasn't been updated yet
    let new_canonical = fs::canonicalize(xnano_bin).ok();
    if old_canonical.is_some() && new_canonical == old_canonical {
        eprintln!(
            "\nHomebrew formula has not been updated to the new release yet. \
             Try again shortly with: brew update && brew upgrade mabognar/tap/xnano"
        );
        return;
    }

    println!("\nRelaunching xnano...");
    relaunch(xnano_bin, relaunch_args);
}

#[cfg(unix)]
fn relaunch(xnano_bin: &Path, relaunch_args: &[String]) {
    use std::os::unix::process::CommandExt;

    let bin = if xnano_bin.exists() {
        xnano_bin
    } else {
        Path::new("xnano")
    };
    let err = Command::new(bin).args(relaunch_args).exec();
    eprintln!("Failed to relaunch {}: {}", bin.display(), err);
}

#[cfg(not(unix))]
fn relaunch(xnano_bin: &Path, relaunch_args: &[String]) {
    let bin = if xnano_bin.exists() {
        xnano_bin
    } else {
        Path::new("xnano")
    };
    if let Err(err) = Command::new(bin).args(relaunch_args).status() {
        eprintln!("Failed to relaunch {}: {}", bin.display(), err);
    }
}

fn main() -> io::Result<()> {
    let _ = Editor::initialize_themes();
    let args: Vec<String> = env::args().collect();
    // grab all arguments after 'xnano' on command line
    let filenames: Vec<String> = args.into_iter().skip(1).collect();

    // pass vector of 'xnano' and arguments
    let mut editor = Editor::new(filenames);
    let exit_action = editor.run()?;
    drop(editor);

    match exit_action {
        ExitAction::Quit => {}
        ExitAction::BrewUpgrade {
            brew_bin,
            xnano_bin,
            relaunch_args,
        } => {
            run_brew_upgrade_and_relaunch(&brew_bin, &xnano_bin, &relaunch_args);
        }
    }

    Ok(())
}

// mod config;
// mod editor;
// mod ui;
//
// use crate::config::ConfigExt;
// use crate::editor::Editor;
// use std::env;
// use std::io;
//
// fn main() -> io::Result<()> {
//     let _ = Editor::initialize_themes();
//     let args: Vec<String> = env::args().collect();
//     // grab all arguments after 'xnano' on command line
//     let filenames: Vec<String> = args.into_iter().skip(1).collect();
//
//     // pass vector of 'xnano' and arguments
//     let mut editor = Editor::new(filenames);
//     editor.run()
// }
