use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use flate2::Compression as GzipLevel;
use flate2::write::GzEncoder;
use walkdir::WalkDir;
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(65);
const COPY_BUFFER_SIZE: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
}

impl ArchiveFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::TarGz => "TAR.GZ",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Zip => Self::TarGz,
            Self::TarGz => Self::Zip,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    Deflate,
    Store,
}

impl Compression {
    pub fn label(self) -> &'static str {
        match self {
            Self::Deflate => "deflate",
            Self::Store => "store",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Deflate => Self::Store,
            Self::Store => Self::Deflate,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ArchiveTask {
    pub name: String,
    pub source: PathBuf,
}

#[derive(Clone, Debug)]
pub struct ArchiveOptions {
    pub output_dir: PathBuf,
    pub format: ArchiveFormat,
    pub compression: Compression,
    pub overwrite: bool,
    pub include_root: bool,
}

#[derive(Debug)]
pub enum WorkerMsg {
    Started {
        index: usize,
        output: PathBuf,
    },
    Progress {
        index: usize,
        done_bytes: u64,
        current_file: Option<String>,
    },
    FolderFinished {
        index: usize,
        output: PathBuf,
        output_bytes: u64,
        duration: Duration,
        warnings: usize,
        last_warning: Option<String>,
    },
    FolderFailed {
        index: usize,
        error: String,
        warnings: usize,
        last_warning: Option<String>,
    },
    FolderCanceled {
        index: usize,
    },
    AllDone {
        canceled: bool,
    },
}

struct ArchiveOutcome {
    output_bytes: u64,
    warnings: Warnings,
}

#[derive(Default)]
struct Warnings {
    count: usize,
    last: Option<String>,
}

impl Warnings {
    fn push(&mut self, message: impl Into<String>) {
        self.count += 1;
        self.last = Some(message.into());
    }
}

pub fn run_worker(
    tasks: Vec<ArchiveTask>,
    options: ArchiveOptions,
    tx: Sender<WorkerMsg>,
    cancel: Arc<AtomicBool>,
) {
    if let Err(error) = fs::create_dir_all(&options.output_dir) {
        let message = format!(
            "Could not create output folder {}: {error}",
            options.output_dir.display()
        );
        for index in 0..tasks.len() {
            let _ = tx.send(WorkerMsg::FolderFailed {
                index,
                error: message.clone(),
                warnings: 0,
                last_warning: None,
            });
        }
        let _ = tx.send(WorkerMsg::AllDone { canceled: false });
        return;
    }

    for (index, task) in tasks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let output = match resolve_output_path(
            &options.output_dir,
            &task.name,
            options.format,
            options.overwrite,
        ) {
            Ok(path) => path,
            Err(error) => {
                let _ = tx.send(WorkerMsg::FolderFailed {
                    index,
                    error: error.to_string(),
                    warnings: 0,
                    last_warning: None,
                });
                continue;
            }
        };

        let _ = tx.send(WorkerMsg::Started {
            index,
            output: output.clone(),
        });

        let started = Instant::now();
        match archive_one(task, &output, &options, index, &tx, &cancel) {
            Ok(outcome) => {
                let _ = tx.send(WorkerMsg::FolderFinished {
                    index,
                    output,
                    output_bytes: outcome.output_bytes,
                    duration: started.elapsed(),
                    warnings: outcome.warnings.count,
                    last_warning: outcome.warnings.last,
                });
            }
            Err(error) => {
                if cancel.load(Ordering::Relaxed) || error.downcast_ref::<Cancelled>().is_some() {
                    let _ = tx.send(WorkerMsg::FolderCanceled { index });
                } else {
                    let _ = tx.send(WorkerMsg::FolderFailed {
                        index,
                        error: format!("{error:#}"),
                        warnings: 0,
                        last_warning: None,
                    });
                }
            }
        }
    }

    let _ = tx.send(WorkerMsg::AllDone {
        canceled: cancel.load(Ordering::Relaxed),
    });
}

fn archive_one(
    task: &ArchiveTask,
    output: &Path,
    options: &ArchiveOptions,
    index: usize,
    tx: &Sender<WorkerMsg>,
    cancel: &Arc<AtomicBool>,
) -> Result<ArchiveOutcome> {
    check_canceled(cancel)?;

    let mut temp = TempFile::new(unique_temp_path(output));
    let mut reporter = Reporter::new(tx.clone(), index);
    let mut warnings = Warnings::default();

    match options.format {
        ArchiveFormat::Zip => write_zip(
            task,
            &temp.path,
            options,
            cancel,
            &mut reporter,
            &mut warnings,
        )?,
        ArchiveFormat::TarGz => write_tar_gz(
            task,
            &temp.path,
            options,
            cancel,
            &mut reporter,
            &mut warnings,
        )?,
    }

    check_canceled(cancel)?;
    reporter.finish();

    #[cfg(not(unix))]
    if options.overwrite && output.exists() {
        fs::remove_file(output)
            .with_context(|| format!("could not replace {}", output.display()))?;
    }

    fs::rename(&temp.path, output).with_context(|| {
        format!(
            "could not move finished archive into place at {}",
            output.display()
        )
    })?;
    temp.keep();

    let output_bytes = fs::metadata(output)
        .with_context(|| format!("could not read archive size for {}", output.display()))?
        .len();

    Ok(ArchiveOutcome {
        output_bytes,
        warnings,
    })
}

fn write_zip(
    task: &ArchiveTask,
    destination: &Path,
    options: &ArchiveOptions,
    cancel: &AtomicBool,
    reporter: &mut Reporter,
    warnings: &mut Warnings,
) -> Result<()> {
    let file = File::create(destination)
        .with_context(|| format!("could not create {}", destination.display()))?;
    let mut archive = zip::ZipWriter::new(BufWriter::new(file));
    let method = match options.compression {
        Compression::Deflate => CompressionMethod::Deflated,
        Compression::Store => CompressionMethod::Stored,
    };

    for entry in WalkDir::new(&task.source)
        .follow_links(false)
        .sort_by_file_name()
    {
        check_canceled(cancel)?;
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                warnings.push(format!("Skipped unreadable entry: {error}"));
                continue;
            }
        };

        let path = entry.path();
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                warnings.push(format!("Skipped {}: {error}", path.display()));
                continue;
            }
        };

        let Some(name) = archive_name(task, path, options.include_root)? else {
            continue;
        };
        let file_type = metadata.file_type();

        if file_type.is_dir() {
            let directory = format!("{}/", name.trim_end_matches('/'));
            let permissions = if cfg!(unix) {
                file_mode(&metadata)
            } else {
                0o755
            };
            let mut zip_options = SimpleFileOptions::default().unix_permissions(permissions);
            if let Some(modified) = zip_mtime(&metadata) {
                zip_options = zip_options.last_modified_time(modified);
            }
            archive
                .add_directory(directory, zip_options)
                .with_context(|| format!("could not add directory {name}"))?;
        } else if file_type.is_file() {
            let permissions = if cfg!(unix) {
                file_mode(&metadata)
            } else {
                0o644
            };
            let mut zip_options = SimpleFileOptions::default()
                .compression_method(method)
                .unix_permissions(permissions)
                .large_file(true);
            if let Some(modified) = zip_mtime(&metadata) {
                zip_options = zip_options.last_modified_time(modified);
            }
            archive
                .start_file(name.clone(), zip_options)
                .with_context(|| format!("could not add {name}"))?;

            reporter.begin(name.clone());
            let source =
                File::open(path).with_context(|| format!("could not open {}", path.display()))?;
            let mut reader = BufReader::with_capacity(COPY_BUFFER_SIZE, source);
            copy_with_progress(&mut reader, &mut archive, reporter, cancel)
                .with_context(|| format!("could not archive {}", path.display()))?;
        } else if file_type.is_symlink() {
            warnings.push(format!(
                "Skipped symlink {} (ZIP does not preserve links; use tar.gz)",
                path.display()
            ));
        } else {
            warnings.push(format!(
                "Skipped special file {} (not a regular file)",
                path.display()
            ));
        }
    }

    check_canceled(cancel)?;
    let mut output = archive.finish().context("could not finish ZIP archive")?;
    output.flush().context("could not flush ZIP archive")?;
    Ok(())
}

fn write_tar_gz(
    task: &ArchiveTask,
    destination: &Path,
    options: &ArchiveOptions,
    cancel: &AtomicBool,
    reporter: &mut Reporter,
    warnings: &mut Warnings,
) -> Result<()> {
    let file = File::create(destination)
        .with_context(|| format!("could not create {}", destination.display()))?;
    let encoder = GzEncoder::new(BufWriter::new(file), GzipLevel::default());
    let mut archive = tar::Builder::new(encoder);
    archive.follow_symlinks(false);

    for entry in WalkDir::new(&task.source)
        .follow_links(false)
        .sort_by_file_name()
    {
        check_canceled(cancel)?;
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                warnings.push(format!("Skipped unreadable entry: {error}"));
                continue;
            }
        };

        let path = entry.path();
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                warnings.push(format!("Skipped {}: {error}", path.display()));
                continue;
            }
        };

        let Some(name) = archive_name(task, path, options.include_root)? else {
            continue;
        };
        let file_type = metadata.file_type();
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&metadata);

        if file_type.is_dir() {
            let directory = format!("{}/", name.trim_end_matches('/'));
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            header.set_cksum();
            archive
                .append_data(&mut header, directory, io::empty())
                .with_context(|| format!("could not add directory {name}"))?;
        } else if file_type.is_file() {
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(metadata.len());
            header.set_cksum();

            reporter.begin(name.clone());
            let source =
                File::open(path).with_context(|| format!("could not open {}", path.display()))?;
            let mut reader = ProgressReader::new(
                BufReader::with_capacity(COPY_BUFFER_SIZE, source),
                reporter,
                cancel,
            );
            archive
                .append_data(&mut header, name.clone(), &mut reader)
                .with_context(|| format!("could not archive {}", path.display()))?;
        } else if file_type.is_symlink() {
            let target = fs::read_link(path)
                .with_context(|| format!("could not read symlink {}", path.display()))?;
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header
                .set_link_name(&target)
                .with_context(|| format!("could not store symlink {}", path.display()))?;
            header.set_cksum();
            archive
                .append_data(&mut header, name, io::empty())
                .with_context(|| format!("could not add symlink {}", path.display()))?;
        } else {
            warnings.push(format!(
                "Skipped special file {} (not a regular file)",
                path.display()
            ));
        }
    }

    check_canceled(cancel)?;
    let encoder = archive
        .into_inner()
        .context("could not finish tar archive")?;
    let mut output = encoder.finish().context("could not finish gzip stream")?;
    output.flush().context("could not flush tar.gz archive")?;
    Ok(())
}

fn copy_with_progress<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    reporter: &mut Reporter,
    cancel: &AtomicBool,
) -> io::Result<u64> {
    let mut buffer = vec![0_u8; COPY_BUFFER_SIZE];
    let mut total = 0_u64;

    loop {
        check_canceled_io(cancel)?;
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        writer.write_all(&buffer[..read])?;
        reporter.advance(read as u64);
        total += read as u64;
    }

    Ok(total)
}

struct Reporter {
    tx: Sender<WorkerMsg>,
    index: usize,
    done_bytes: u64,
    current_file: Option<String>,
    last_emit: Instant,
}

impl Reporter {
    fn new(tx: Sender<WorkerMsg>, index: usize) -> Self {
        Self {
            tx,
            index,
            done_bytes: 0,
            current_file: None,
            last_emit: Instant::now() - PROGRESS_INTERVAL,
        }
    }

    fn begin(&mut self, file: String) {
        self.current_file = Some(file);
        self.emit(false);
    }

    fn advance(&mut self, bytes: u64) {
        self.done_bytes += bytes;
        self.emit(false);
    }

    fn finish(&mut self) {
        self.emit(true);
    }

    fn emit(&mut self, force: bool) {
        if !force && self.last_emit.elapsed() < PROGRESS_INTERVAL {
            return;
        }
        let _ = self.tx.send(WorkerMsg::Progress {
            index: self.index,
            done_bytes: self.done_bytes,
            current_file: self.current_file.clone(),
        });
        self.last_emit = Instant::now();
    }
}

struct ProgressReader<'a, R> {
    inner: R,
    reporter: &'a mut Reporter,
    cancel: &'a AtomicBool,
}

impl<'a, R> ProgressReader<'a, R> {
    fn new(inner: R, reporter: &'a mut Reporter, cancel: &'a AtomicBool) -> Self {
        Self {
            inner,
            reporter,
            cancel,
        }
    }
}

impl<R: Read> Read for ProgressReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        check_canceled_io(self.cancel)?;
        let read = self.inner.read(buffer)?;
        if read > 0 {
            self.reporter.advance(read as u64);
        }
        Ok(read)
    }
}

fn archive_name(task: &ArchiveTask, path: &Path, include_root: bool) -> Result<Option<String>> {
    let relative = path
        .strip_prefix(&task.source)
        .with_context(|| format!("{} is outside the archive root", path.display()))?;

    let mut archive_path = PathBuf::new();
    if include_root {
        archive_path.push(&task.name);
    }
    if !relative.as_os_str().is_empty() {
        archive_path.push(relative);
    }

    if archive_path.as_os_str().is_empty() {
        return Ok(None);
    }

    Ok(Some(archive_path.to_string_lossy().replace('\\', "/")))
}

pub fn pristine_output_path(
    output_dir: &Path,
    folder_name: &str,
    format: ArchiveFormat,
) -> PathBuf {
    output_dir.join(archive_file_name(folder_name, format))
}

pub fn resolve_output_path(
    output_dir: &Path,
    folder_name: &str,
    format: ArchiveFormat,
    overwrite: bool,
) -> Result<PathBuf> {
    let direct = pristine_output_path(output_dir, folder_name, format);
    if overwrite || !direct.exists() {
        return Ok(direct);
    }

    let extension = format.extension();
    for suffix in 1..=9_999 {
        let candidate = output_dir.join(format!("{folder_name}-{suffix}.{extension}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }

    bail!(
        "could not find a free archive name for `{folder_name}` in {}",
        output_dir.display()
    )
}

fn archive_file_name(folder_name: &str, format: ArchiveFormat) -> String {
    format!("{folder_name}.{}", format.extension())
}

fn unique_temp_path(output: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let name = output
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".to_owned());
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    output.with_file_name(format!(".{name}.{}.{id}.part", std::process::id()))
}

struct TempFile {
    path: PathBuf,
    keep: bool,
}

impl TempFile {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Debug)]
struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("archive canceled")
    }
}

impl std::error::Error for Cancelled {}

fn check_canceled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow::Error::new(Cancelled));
    }
    Ok(())
}

fn check_canceled_io(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        // Not Interrupted: read/write helpers may retry Interrupted forever.
        return Err(io::Error::other("archive canceled"));
    }
    Ok(())
}

fn zip_mtime(metadata: &fs::Metadata) -> Option<zip::DateTime> {
    let modified = metadata.modified().ok()?;
    let seconds = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    zip_datetime_from_unix(seconds as i64)
}

fn zip_datetime_from_unix(seconds: i64) -> Option<zip::DateTime> {
    #[cfg(unix)]
    if let Some(datetime) = zip_datetime_local(seconds) {
        return Some(datetime);
    }

    zip_datetime_from_unix_utc(seconds)
}

#[cfg(unix)]
fn zip_datetime_local(seconds: i64) -> Option<zip::DateTime> {
    // localtime_r is thread-safe and returns NULL for values that do not fit time_t.
    let timestamp = libc::time_t::try_from(seconds).ok()?;
    let mut broken_down = std::mem::MaybeUninit::<libc::tm>::uninit();
    let result = unsafe { libc::localtime_r(&timestamp, broken_down.as_mut_ptr()) };
    if result.is_null() {
        return None;
    }
    let time = unsafe { broken_down.assume_init() };

    zip::DateTime::from_date_and_time(
        u16::try_from(time.tm_year + 1900).ok()?,
        u8::try_from(time.tm_mon + 1).ok()?,
        u8::try_from(time.tm_mday).ok()?,
        u8::try_from(time.tm_hour).ok()?,
        u8::try_from(time.tm_min).ok()?,
        u8::try_from(time.tm_sec).ok()?,
    )
    .ok()
}

fn zip_datetime_from_unix_utc(seconds: i64) -> Option<zip::DateTime> {
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    zip::DateTime::from_date_and_time(
        u16::try_from(year).ok()?,
        month,
        day,
        (time / 3_600) as u8,
        ((time % 3_600) / 60) as u8,
        (time % 60) as u8,
    )
    .ok()
}

// Howard Hinnant's civil-from-days algorithm, with day zero at 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month as u8, day as u8)
}

#[cfg(unix)]
fn file_mode(metadata: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode()
}

#[cfg(not(unix))]
fn file_mode(_metadata: &fs::Metadata) -> u32 {
    0o644
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::Cursor;
    use std::sync::mpsc;

    use tempfile::TempDir;

    fn fixture() -> (TempDir, ArchiveTask) {
        let temp = TempDir::new().unwrap();
        let source = temp.path().join("alpha");
        fs::create_dir_all(source.join("nested/empty")).unwrap();
        fs::write(source.join("hello.txt"), b"hello from the archive\n").unwrap();
        fs::write(source.join("nested/second.txt"), b"second file").unwrap();

        let task = ArchiveTask {
            name: "alpha".to_owned(),
            source,
        };
        (temp, task)
    }

    fn run(tasks: Vec<ArchiveTask>, options: ArchiveOptions) -> Vec<WorkerMsg> {
        let (tx, rx) = mpsc::channel();
        run_worker(tasks, options, tx, Arc::new(AtomicBool::new(false)));
        rx.try_iter().collect()
    }

    fn zip_options(temp: &TempDir, overwrite: bool) -> ArchiveOptions {
        ArchiveOptions {
            output_dir: temp.path().join("out"),
            format: ArchiveFormat::Zip,
            compression: Compression::Deflate,
            overwrite,
            include_root: true,
        }
    }

    #[test]
    fn archives_folder_as_zip() {
        let (temp, task) = fixture();
        let messages = run(vec![task], zip_options(&temp, false));

        assert!(matches!(
            messages.last(),
            Some(WorkerMsg::AllDone { canceled: false })
        ));
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, WorkerMsg::FolderFinished { warnings: 0, .. }))
        );

        let path = temp.path().join("out/alpha.zip");
        let file = File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names = (0..archive.len())
            .map(|index| {
                archive
                    .by_index(index)
                    .unwrap()
                    .name()
                    .unwrap()
                    .into_owned()
            })
            .collect::<Vec<_>>();

        assert!(names.contains(&"alpha/hello.txt".to_owned()));
        assert!(names.contains(&"alpha/nested/second.txt".to_owned()));
        assert!(names.contains(&"alpha/nested/empty/".to_owned()));

        let mut contents = String::new();
        let mut entry = archive.by_name("alpha/hello.txt").unwrap();
        entry.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "hello from the archive\n");
        assert!(entry.last_modified().unwrap().year() >= 2020);
    }

    #[test]
    fn archives_folder_as_tar_gz() {
        let (temp, task) = fixture();
        let mut options = zip_options(&temp, false);
        options.format = ArchiveFormat::TarGz;
        run(vec![task], options);

        let file = File::open(temp.path().join("out/alpha.tar.gz")).unwrap();
        let decoder = flate2::read::GzDecoder::new(file);
        let mut archive = tar::Archive::new(decoder);
        let mut found_hello = false;

        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let path = entry.path().unwrap().to_string_lossy().into_owned();
            if path == "alpha/hello.txt" {
                let mut contents = String::new();
                entry.read_to_string(&mut contents).unwrap();
                assert_eq!(contents, "hello from the archive\n");
                found_hello = true;
            }
        }

        assert!(found_hello);
    }

    #[test]
    fn skips_zip_symlinks_with_warning() {
        #[cfg(unix)]
        {
            let (temp, task) = fixture();
            std::os::unix::fs::symlink("hello.txt", task.source.join("link.txt")).unwrap();

            let messages = run(vec![task], zip_options(&temp, false));
            assert!(
                messages.iter().any(|message| matches!(
                    message,
                    WorkerMsg::FolderFinished { warnings: 1, .. }
                ))
            );
        }
    }

    #[test]
    fn tar_preserves_symlinks() {
        #[cfg(unix)]
        {
            let (temp, task) = fixture();
            std::os::unix::fs::symlink("hello.txt", task.source.join("link.txt")).unwrap();

            let mut options = zip_options(&temp, false);
            options.format = ArchiveFormat::TarGz;
            run(vec![task], options);

            let file = File::open(temp.path().join("out/alpha.tar.gz")).unwrap();
            let decoder = flate2::read::GzDecoder::new(file);
            let mut archive = tar::Archive::new(decoder);
            let mut found_link = false;

            for entry in archive.entries().unwrap() {
                let entry = entry.unwrap();
                if entry.path().unwrap() == Path::new("alpha/link.txt") {
                    assert!(entry.header().entry_type().is_symlink());
                    assert_eq!(
                        entry.header().link_name().unwrap().unwrap().as_ref(),
                        Path::new("hello.txt")
                    );
                    found_link = true;
                }
            }

            assert!(found_link);
        }
    }

    #[test]
    fn picks_non_colliding_names() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("alpha.zip"), b"x").unwrap();
        fs::write(temp.path().join("alpha-1.zip"), b"x").unwrap();

        let path = resolve_output_path(temp.path(), "alpha", ArchiveFormat::Zip, false).unwrap();
        assert_eq!(path, temp.path().join("alpha-2.zip"));

        let path = resolve_output_path(temp.path(), "alpha", ArchiveFormat::Zip, true).unwrap();
        assert_eq!(path, temp.path().join("alpha.zip"));
    }

    #[test]
    fn flatten_omits_root_folder() {
        let (temp, task) = fixture();
        let mut options = zip_options(&temp, false);
        options.include_root = false;
        run(vec![task], options);

        let file = File::open(temp.path().join("out/alpha.zip")).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("hello.txt").is_ok());
        assert!(archive.by_name("alpha/hello.txt").is_err());
    }

    #[test]
    fn overwrite_replaces_existing_archive() {
        let (temp, task) = fixture();
        fs::create_dir_all(temp.path().join("out")).unwrap();
        fs::write(temp.path().join("out/alpha.zip"), b"old archive").unwrap();

        let messages = run(vec![task], zip_options(&temp, true));
        assert!(matches!(
            messages.last(),
            Some(WorkerMsg::AllDone { canceled: false })
        ));
        assert!(!temp.path().join("out/alpha-1.zip").exists());

        let file = File::open(temp.path().join("out/alpha.zip")).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("alpha/hello.txt").is_ok());
    }

    #[test]
    fn canceled_worker_does_not_finish_archives() {
        let (temp, task) = fixture();
        let (tx, rx) = mpsc::channel();
        run_worker(
            vec![task],
            zip_options(&temp, false),
            tx,
            Arc::new(AtomicBool::new(true)),
        );

        let messages: Vec<_> = rx.try_iter().collect();
        assert!(matches!(
            messages.last(),
            Some(WorkerMsg::AllDone { canceled: true })
        ));
        assert!(!temp.path().join("out/alpha.zip").exists());
    }

    #[test]
    fn converts_unix_time_to_zip_time() {
        let datetime = zip_datetime_from_unix_utc(1_700_000_000).unwrap();
        assert_eq!(datetime.year(), 2023);
        assert_eq!(datetime.month(), 11);
        assert_eq!(datetime.day(), 14);
        assert_eq!(datetime.hour(), 22);
        assert_eq!(datetime.minute(), 13);
        assert_eq!(datetime.second(), 20);
    }

    #[test]
    fn canceled_progress_reader_does_not_retry() {
        let (tx, _rx) = mpsc::channel();
        let mut reporter = Reporter::new(tx, 0);
        let cancel = AtomicBool::new(true);
        let mut reader = ProgressReader::new(Cursor::new(vec![1_u8; 16]), &mut reporter, &cancel);
        let mut buffer = [0_u8; 8];
        let error = reader.read(&mut buffer).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn copy_reports_bytes() {
        let (tx, rx) = mpsc::channel();
        let mut reporter = Reporter::new(tx, 0);
        let mut source = Cursor::new(b"0123456789");
        let mut destination = Vec::new();
        let copied = copy_with_progress(
            &mut source,
            &mut destination,
            &mut reporter,
            &AtomicBool::new(false),
        )
        .unwrap();

        assert_eq!(copied, 10);
        assert_eq!(destination, b"0123456789");
        let progress = rx.try_iter().find_map(|message| match message {
            WorkerMsg::Progress { done_bytes, .. } => Some(done_bytes),
            _ => None,
        });
        assert!(progress.unwrap_or(0) <= 10);
    }
}
