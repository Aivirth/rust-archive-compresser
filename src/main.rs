mod app;
mod archive;
mod cli;
mod scan;
mod ui;

use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};

use crate::app::{App, Phase, Settings, Status};
use crate::cli::Parsed;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    match cli::parse()? {
        Parsed::Help => {
            print!("{}", cli::help());
            Ok(())
        }
        Parsed::Version => {
            println!("archive-compresser {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Parsed::Run(cli) => run_app(cli),
    }
}

fn run_app(cli: cli::Cli) -> Result<()> {
    let root = fs::canonicalize(&cli.root)
        .with_context(|| format!("could not open {}", cli.root.display()))?;
    if !root.is_dir() {
        bail!("{} is not a folder", root.display());
    }

    let requested_output = match cli.output {
        Some(path) if path.is_absolute() => path,
        Some(path) => env::current_dir()
            .context("could not determine the current folder")?
            .join(path),
        None => root.join("archives"),
    };
    fs::create_dir_all(&requested_output)
        .with_context(|| format!("could not create {}", requested_output.display()))?;
    let output_dir = fs::canonicalize(&requested_output)
        .with_context(|| format!("could not open {}", requested_output.display()))?;

    if output_dir == root {
        eprintln!(
            "note: archives will be written directly into {} (the output folder is not excluded)",
            root.display()
        );
    } else if output_dir.starts_with(&root) {
        warn_if_output_is_nested(&root, &output_dir);
    }

    let folders = app::discover_folders(&root, &output_dir)?;
    let settings = Settings {
        format: cli.format,
        compression: cli.compression,
        overwrite: cli.overwrite,
        include_root: cli.include_root,
    };

    let app = App::new(root, output_dir, folders, settings)?;
    let app = ui::run(app)?;
    print_summary(&app);
    Ok(())
}

fn warn_if_output_is_nested(root: &Path, output: &Path) {
    let depth = output
        .strip_prefix(root)
        .ok()
        .map(|relative| relative.components().count())
        .unwrap_or(0);
    if depth > 1 {
        eprintln!(
            "note: output is nested below the folder being archived; its top-level parent was excluded"
        );
    }
}

fn print_summary(app: &App) {
    if app.phase != Phase::Finished {
        return;
    }

    let failed = app.failed_count();
    if app.done_count() == 0 {
        println!("No archives were completed.");
        if failed > 0 {
            eprintln!("{failed} folder(s) failed or were canceled.");
            print_failure_details(app);
        }
        return;
    }

    println!(
        "Archived {} of {} folder(s) to {}.",
        app.done_count(),
        app.run_folder_count,
        app.output_dir.display()
    );
    if failed > 0 {
        eprintln!("{failed} folder(s) failed or were canceled; run again to retry them.");
        print_failure_details(app);
    }
}

fn print_failure_details(app: &App) {
    for &index in &app.active_indices {
        let folder = &app.folders[index];
        match folder.status {
            Status::Failed => eprintln!(
                "  ! {}: {}",
                folder.name,
                folder.problem().unwrap_or("archive failed")
            ),
            Status::Canceled => eprintln!("  ! {}: canceled", folder.name),
            _ => {}
        }
    }
}
