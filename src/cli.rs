use std::env;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::archive::{ArchiveFormat, Compression};

const HELP: &str = "\
archive-compresser — archive each first-level folder, with live progress

Usage:
  archive-compresser [OPTIONS] [FOLDER]

Arguments:
  [FOLDER]                  Folder whose first-level subfolders are offered
                            for archiving [default: .]

Options:
  -o, --output <FOLDER>     Where archives are written
                            [default: <FOLDER>/archives]
  -f, --format <FORMAT>     zip or tar.gz [default: zip]
      --store               Store files without deflate compression (ZIP only)
      --overwrite           Replace an existing archive instead of adding -1, -2…
      --no-root             Do not include the folder name as the archive root
  -h, --help                Print this help
  -V, --version             Print the version

Keys:
  p      pause/resume scan   esc  stop scan       s  resume scan
  space  select folder       a  select all       n  select none
  f      change format       c  ZIP compression  b  archive root
  o      overwrite           d  output folder    r  root folder
  enter  start               q  quit

Examples:
  archive-compresser ~/Photos
  archive-compresser ~/Photos -f tar.gz -o /mnt/nas/backups
";

#[derive(Debug, Clone)]
pub struct Cli {
    pub root: PathBuf,
    pub output: Option<PathBuf>,
    pub format: ArchiveFormat,
    pub compression: Compression,
    pub overwrite: bool,
    pub include_root: bool,
}

pub enum Parsed {
    Run(Cli),
    Help,
    Version,
}

pub fn parse() -> Result<Parsed> {
    parse_from(env::args().skip(1))
}

fn parse_from(args: impl Iterator<Item = String>) -> Result<Parsed> {
    let mut root: Option<PathBuf> = None;
    let mut output = None;
    let mut format = ArchiveFormat::Zip;
    let mut compression = Compression::Deflate;
    let mut overwrite = false;
    let mut include_root = true;

    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "-o" | "--output" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("{arg} needs a folder argument"))?;
                output = Some(PathBuf::from(value));
            }
            "-f" | "--format" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("{arg} needs a format argument"))?;
                format = parse_format(&value)?;
            }
            "--store" => compression = Compression::Store,
            "--overwrite" => overwrite = true,
            "--no-root" | "--flatten" => include_root = false,
            "--" => {
                if let Some(value) = args.next() {
                    set_root(&mut root, value)?;
                }
                for value in args.by_ref() {
                    set_root(&mut root, value)?;
                }
            }
            value if value.starts_with("--output=") => {
                output = Some(PathBuf::from(&value["--output=".len()..]));
            }
            value if value.starts_with("--format=") => {
                format = parse_format(&value["--format=".len()..])?;
            }
            value if value.starts_with('-') && value != "-" => {
                bail!("unknown option `{value}` (try --help)");
            }
            value => set_root(&mut root, value.to_owned())?,
        }
    }

    Ok(Parsed::Run(Cli {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        output,
        format,
        compression,
        overwrite,
        include_root,
    }))
}

fn set_root(slot: &mut Option<PathBuf>, value: String) -> Result<()> {
    if slot.is_some() {
        bail!("unexpected extra argument `{value}`");
    }
    *slot = Some(PathBuf::from(value));
    Ok(())
}

fn parse_format(value: &str) -> Result<ArchiveFormat> {
    match value.to_ascii_lowercase().as_str() {
        "zip" => Ok(ArchiveFormat::Zip),
        "tar.gz" | "tgz" | "targz" => Ok(ArchiveFormat::TarGz),
        other => bail!("unknown format `{other}` (expected zip or tar.gz)"),
    }
}

pub fn help() -> &'static str {
    HELP
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Parsed> {
        parse_from(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn parses_defaults() {
        let Parsed::Run(cli) = parse_args(&[]).unwrap() else {
            panic!("expected run");
        };
        assert_eq!(cli.root, PathBuf::from("."));
        assert_eq!(cli.format, ArchiveFormat::Zip);
        assert_eq!(cli.compression, Compression::Deflate);
        assert!(cli.include_root);
        assert!(!cli.overwrite);
    }

    #[test]
    fn parses_options() {
        let Parsed::Run(cli) = parse_args(&[
            "--format=tar.gz",
            "--store",
            "--overwrite",
            "--no-root",
            "-o",
            "backups",
            "photos",
        ])
        .unwrap() else {
            panic!("expected run");
        };
        assert_eq!(cli.root, PathBuf::from("photos"));
        assert_eq!(cli.output, Some(PathBuf::from("backups")));
        assert_eq!(cli.format, ArchiveFormat::TarGz);
        assert_eq!(cli.compression, Compression::Store);
        assert!(cli.overwrite);
        assert!(!cli.include_root);
    }

    #[test]
    fn rejects_extra_positionals() {
        assert!(parse_args(&["one", "two"]).is_err());
    }
}
