//! `zmdtool` - command line interface for ZMD archives.
//!
//! Exit codes:
//! - 0: success
//! - 1: I/O or usage failure
//! - 2: invalid ZMD structure / manifest
//! - 3: integrity failure
//! - 4: operation refused for safety (overwrite, unsafe path, ...)

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use serde_json::json;
use zmd_core::edit::{ArchiveEditor, EditOptions, EntrySource};
use zmd_core::extract::{extract_all, extract_entry, ExtractOptions};
use zmd_core::limits::Limits;
use zmd_core::manifest::{Manifest, MANIFEST_ENTRY, SUPPORTED_SPEC_VERSION};
use zmd_core::verify::{sha256_file, verify_archive};
use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};
use zmd_core::{Result, ZmdArchive, ZmdError};

#[derive(Parser)]
#[command(
    name = "zmdtool",
    version,
    about = "ZMD (ZIP Multi Disc) archive tool - One Game, One File.",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a ZMD archive from a manifest and files.
    Create(CreateArgs),
    /// Lightweight identification of a ZMD archive.
    Probe(ProbeArgs),
    /// Show manifest, probe and entry information.
    Info(ArchiveArgs),
    /// List entries.
    List(ArchiveArgs),
    /// Extract entries.
    Extract(ExtractArgs),
    /// Validate structure, manifest and references.
    Validate(ArchiveArgs),
    /// Verify CRC32 and compute SHA-256 for every entry.
    Verify(ArchiveArgs),
    /// Add or replace entries (archive is rebuilt atomically).
    Add(AddArgs),
    /// Remove entries (archive is rebuilt atomically).
    Remove(RemoveArgs),
    /// Update manifest fields (archive is rebuilt atomically).
    Update(UpdateArgs),
}

#[derive(Args)]
struct ArchiveArgs {
    /// ZMD archive.
    archive: PathBuf,
    /// Machine readable output.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct ProbeArgs {
    /// ZMD archive.
    archive: PathBuf,
    /// Machine readable output.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct CreateArgs {
    /// Output archive.
    output: PathBuf,
    /// Manifest JSON file.
    #[arg(long)]
    manifest: PathBuf,
    /// Entry to add, as NAME=PATH. May be repeated.
    #[arg(long = "file", value_name = "NAME=PATH")]
    files: Vec<String>,
    /// DEFLATE non-media entries.
    #[arg(long)]
    compress: bool,
    /// Replace an existing output file.
    #[arg(long)]
    overwrite: bool,
    /// Force ZIP64 records.
    #[arg(long)]
    zip64: bool,
    /// Machine readable output.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct ExtractArgs {
    /// ZMD archive.
    archive: PathBuf,
    /// Destination directory (or file path with --entry).
    dest: PathBuf,
    /// Extract one entry instead of everything.
    #[arg(long)]
    entry: Option<String>,
    /// Replace existing files.
    #[arg(long)]
    overwrite: bool,
    /// Do not extract manifest.json.
    #[arg(long)]
    no_manifest: bool,
    /// Machine readable output.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct AddArgs {
    /// ZMD archive to edit.
    archive: PathBuf,
    /// Entry to add, as NAME=PATH. May be repeated.
    #[arg(long = "file", required = true, value_name = "NAME=PATH")]
    files: Vec<String>,
    /// Replace the manifest with this file before adding.
    #[arg(long)]
    manifest: Option<PathBuf>,
    /// DEFLATE non-media entries.
    #[arg(long)]
    compress: bool,
}

#[derive(Args)]
struct RemoveArgs {
    /// ZMD archive to edit.
    archive: PathBuf,
    /// Entry names to remove.
    #[arg(required = true)]
    entries: Vec<String>,
    /// Replace the manifest with this file before removing.
    #[arg(long)]
    manifest: Option<PathBuf>,
}

#[derive(Args)]
struct UpdateArgs {
    /// ZMD archive to edit.
    archive: PathBuf,
    /// Replace the whole manifest.
    #[arg(long)]
    manifest: Option<PathBuf>,
    /// Set a localized title, as LANG=TITLE.
    #[arg(long = "title", value_name = "LANG=TITLE")]
    titles: Vec<String>,
    /// Set the platform identifier.
    #[arg(long)]
    platform: Option<String>,
    /// Set a media label, as ID=LABEL.
    #[arg(long = "label", value_name = "ID=LABEL")]
    labels: Vec<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Create(args) => cmd_create(args),
        Command::Probe(args) => cmd_probe(args),
        Command::Info(args) => cmd_info(args),
        Command::List(args) => cmd_list(args),
        Command::Extract(args) => cmd_extract(args),
        Command::Validate(args) => cmd_validate(args),
        Command::Verify(args) => cmd_verify(args),
        Command::Add(args) => cmd_add(args),
        Command::Remove(args) => cmd_remove(args),
        Command::Update(args) => cmd_update(args),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("zmdtool: {err}");
            ExitCode::from(exit_code(&err))
        }
    }
}

fn exit_code(err: &ZmdError) -> u8 {
    match err {
        ZmdError::Io(_)
        | ZmdError::Zip(_)
        | ZmdError::Unsupported(_)
        | ZmdError::NotImplemented(_) => 1,
        ZmdError::Json(_)
        | ZmdError::DuplicateJsonKey { .. }
        | ZmdError::Manifest(_)
        | ZmdError::NotZmd(_)
        | ZmdError::UnsupportedVersion(_)
        | ZmdError::LimitExceeded { .. }
        | ZmdError::EntryNotFound(_)
        | ZmdError::EntryUnusable { .. }
        | ZmdError::UnsupportedCompression { .. }
        | ZmdError::Encrypted(_)
        | ZmdError::SplitArchive
        | ZmdError::UnresolvedReference { .. }
        | ZmdError::DuplicateEntry(_)
        | ZmdError::EntryNameCollision { .. } => 2,
        ZmdError::Integrity { .. } => 3,
        ZmdError::UnsafePath { .. }
        | ZmdError::WouldOverwrite(_)
        | ZmdError::UnsafeDestination { .. }
        | ZmdError::EntryNotSeekable(_) => 4,
        _ => 1,
    }
}

fn parse_assignments(values: &[String]) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for value in values {
        let (key, val) = value
            .split_once('=')
            .ok_or_else(|| ZmdError::Manifest(format!("expected KEY=VALUE, got {value:?}")))?;
        if key.is_empty() {
            return Err(ZmdError::Manifest(format!("empty key in {value:?}")));
        }
        out.push((key.to_string(), val.to_string()));
    }
    Ok(out)
}

fn role_for(manifest: &Manifest, name: &str) -> EntryRole {
    if manifest.media.iter().any(|m| m.entry == name) {
        EntryRole::Media
    } else if manifest
        .media
        .iter()
        .any(|m| m.files.iter().any(|f| f == name))
    {
        EntryRole::Companion
    } else if manifest
        .manuals
        .iter()
        .any(|m| m.entry.as_deref() == Some(name) || m.pages.iter().any(|p| p == name))
    {
        EntryRole::Manual
    } else if manifest.assets.iter().any(|a| a.entry == name) {
        EntryRole::Asset
    } else if manifest.documents.iter().any(|d| d.entry == name) {
        EntryRole::Document
    } else {
        EntryRole::Other
    }
}

fn read_manifest(path: &PathBuf, limits: &Limits) -> Result<Manifest> {
    let text = std::fs::read_to_string(path)?;
    Manifest::from_json(&text, limits)
}

fn cmd_create(args: CreateArgs) -> Result<u8> {
    let limits = Limits::default();
    let manifest = read_manifest(&args.manifest, &limits)?;
    let options = WriteOptions {
        compress_non_media: args.compress,
        overwrite: args.overwrite,
        limits,
        timestamp: None,
        force_zip64: args.zip64,
    };
    let mut writer = ArchiveWriter::create(&args.output, manifest, options)?;
    for spec in &args.files {
        let (name, path) = spec
            .split_once('=')
            .ok_or_else(|| ZmdError::Manifest(format!("expected NAME=PATH, got {spec:?}")))?;
        let role = role_for(writer.manifest(), name);
        writer.add_file(name, path, role)?;
    }
    let report = writer.finish()?;
    if args.json {
        print_json(json!({
            "ok": true,
            "output": args.output,
            "entries": report.entries.len(),
            "bytes": report.bytes_written,
            "manifest_sha256": report.manifest_sha256,
            "media": report.media_count,
        }))?;
    } else {
        println!(
            "created {} ({} entries, {} bytes, {} media)",
            args.output.display(),
            report.entries.len(),
            report.bytes_written,
            report.media_count
        );
    }
    Ok(0)
}

fn cmd_probe(args: ProbeArgs) -> Result<u8> {
    let archive = ZmdArchive::open(&args.archive)?;
    let probe = archive.probe();
    if args.json {
        print_json(json!({
            "ok": true,
            "format": probe.format,
            "spec_version": probe.spec_version,
            "platform": probe.platform,
            "title": probe.title,
            "titles": probe.titles,
            "media_count": probe.media_count,
            "media_formats": probe.media_formats,
            "manifest_entry": probe.manifest_entry,
        }))?;
    } else {
        println!("format:  {}", probe.format);
        println!("spec:    {}", probe.spec_version);
        println!("platform: {}", probe.platform);
        println!("title:   {}", probe.title);
        println!(
            "media:   {} ({})",
            probe.media_count,
            probe.media_formats.join(", ")
        );
    }
    Ok(0)
}

fn cmd_info(args: ArchiveArgs) -> Result<u8> {
    let archive = ZmdArchive::open(&args.archive)?;
    let probe = archive.probe();
    if args.json {
        let entries: Vec<_> = archive
            .entries()
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "size": e.size,
                    "compressed_size": e.compressed_size,
                    "method": e.method.as_str(),
                    "crc32": format!("{:08x}", e.crc32),
                    "directory": e.is_dir,
                })
            })
            .collect();
        print_json(json!({
            "ok": true,
            "probe": {
                "format": probe.format,
                "spec_version": probe.spec_version,
                "platform": probe.platform,
                "title": probe.title,
                "media_count": probe.media_count,
                "media_formats": probe.media_formats,
            },
            "manifest": archive.manifest(),
            "entries": entries,
            "zip": {
                "entry_count": archive.audit().entry_count,
                "central_directory_start": archive.audit().central_directory_start,
                "archive_offset": archive.audit().archive_offset,
            }
        }))?;
    } else {
        println!(
            "{} - {} ({})",
            probe.title, probe.platform, probe.spec_version
        );
        println!("media: {}", probe.media_count);
        for media in &archive.manifest().media {
            println!(
                "  {} [{}] {} -> {}",
                media.id,
                media
                    .sequence
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "-".into()),
                media.media_type,
                media.entry
            );
        }
        println!("entries: {}", archive.entries().len());
        for entry in archive.entries() {
            println!(
                "  {} {:>12} {}",
                entry.name,
                entry.size,
                entry.method.as_str()
            );
        }
    }
    Ok(0)
}

fn cmd_list(args: ArchiveArgs) -> Result<u8> {
    let archive = ZmdArchive::open(&args.archive)?;
    if args.json {
        let entries: Vec<_> = archive
            .entries()
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "size": e.size,
                    "compressed_size": e.compressed_size,
                    "method": e.method.as_str(),
                    "crc32": format!("{:08x}", e.crc32),
                    "directory": e.is_dir,
                    "seekable": e.is_seekable(),
                })
            })
            .collect();
        print_json(json!({"ok": true, "entries": entries}))?;
    } else {
        for entry in archive.entries() {
            println!(
                "{}\t{}\t{}\t{:08x}",
                entry.name,
                entry.size,
                entry.method.as_str(),
                entry.crc32
            );
        }
    }
    Ok(0)
}

fn cmd_extract(args: ExtractArgs) -> Result<u8> {
    let mut archive = ZmdArchive::open(&args.archive)?;
    let options = ExtractOptions {
        overwrite: args.overwrite,
        include_manifest: !args.no_manifest,
        limits: Limits::default(),
    };
    if let Some(entry) = &args.entry {
        let extracted = extract_entry(&mut archive, entry, &args.dest, &options)?;
        if args.json {
            print_json(
                json!({"ok": true, "entry": extracted.name, "path": extracted.path, "size": extracted.size}),
            )?;
        } else {
            println!(
                "extracted {} -> {} ({})",
                extracted.name,
                extracted.path.display(),
                extracted.size
            );
        }
        return Ok(0);
    }
    let report = extract_all(&mut archive, &args.dest, &options)?;
    if args.json {
        let files: Vec<_> = report
            .files
            .iter()
            .map(|f| json!({"name": f.name, "path": f.path, "size": f.size}))
            .collect();
        print_json(json!({"ok": true, "bytes": report.bytes, "files": files}))?;
    } else {
        println!(
            "extracted {} files ({} bytes) to {}",
            report.files.len(),
            report.bytes,
            args.dest.display()
        );
    }
    Ok(0)
}

fn cmd_validate(args: ArchiveArgs) -> Result<u8> {
    let archive = ZmdArchive::open(&args.archive)?;
    archive.validate_manifest()?;
    if args.json {
        print_json(json!({
            "ok": true,
            "spec_version": archive.manifest().version,
            "entries": archive.entries().len(),
            "media": archive.manifest().media.len(),
        }))?;
    } else {
        println!(
            "valid ZMD archive ({} entries, {} media, spec {})",
            archive.entries().len(),
            archive.manifest().media.len(),
            archive.manifest().version
        );
    }
    Ok(0)
}

fn cmd_verify(args: ArchiveArgs) -> Result<u8> {
    let mut archive = ZmdArchive::open(&args.archive)?;
    let report = verify_archive(&mut archive)?;
    if args.json {
        let entries: Vec<_> = report
            .entries
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "size": e.size,
                    "crc32": format!("{:08x}", e.crc32_actual),
                    "crc_ok": e.crc_ok,
                    "sha256": e.sha256,
                })
            })
            .collect();
        let failures: Vec<_> = report
            .failures
            .iter()
            .map(|f| json!({"name": f.name, "reason": f.reason}))
            .collect();
        print_json(json!({"ok": report.is_ok(), "entries": entries, "failures": failures}))?;
    } else {
        for entry in &report.entries {
            println!(
                "{}  {}  {}",
                entry.sha256,
                entry.name,
                if entry.crc_ok { "OK" } else { "CRC-MISMATCH" }
            );
        }
        for failure in &report.failures {
            eprintln!("FAILED {}: {}", failure.name, failure.reason);
        }
        println!(
            "{} entries verified, {} failures",
            report.entries.len(),
            report.failures.len()
        );
    }
    if report.is_ok() {
        Ok(0)
    } else {
        Ok(3)
    }
}

fn cmd_add(args: AddArgs) -> Result<u8> {
    let options = EditOptions {
        write: WriteOptions {
            overwrite: true,
            compress_non_media: args.compress,
            ..WriteOptions::default()
        },
        ..EditOptions::default()
    };
    let mut editor = ArchiveEditor::open(&args.archive, options)?;
    if let Some(path) = &args.manifest {
        let manifest = read_manifest(path, &Limits::default())?;
        editor.set_manifest(manifest);
    }
    for spec in &args.files {
        let (name, path) = spec
            .split_once('=')
            .ok_or_else(|| ZmdError::Manifest(format!("expected NAME=PATH, got {spec:?}")))?;
        let role = role_for(editor.manifest(), name);
        if editor.entry_names().iter().any(|e| e == name) {
            editor.replace_entry(name, EntrySource::File(PathBuf::from(path)))?;
        } else {
            editor.add_entry(name, EntrySource::File(PathBuf::from(path)), role)?;
        }
    }
    let report = editor.commit()?;
    println!(
        "updated: added {}, replaced {}, removed {}",
        report.added.len(),
        report.replaced.len(),
        report.removed.len()
    );
    Ok(0)
}

fn cmd_remove(args: RemoveArgs) -> Result<u8> {
    let mut editor = ArchiveEditor::open(&args.archive, EditOptions::default())?;
    if let Some(path) = &args.manifest {
        let manifest = read_manifest(path, &Limits::default())?;
        editor.set_manifest(manifest);
    }
    for entry in &args.entries {
        editor.remove_entry(entry.clone())?;
    }
    let report = editor.commit()?;
    println!("removed {} entries", report.removed.len());
    Ok(0)
}

fn cmd_update(args: UpdateArgs) -> Result<u8> {
    let mut editor = ArchiveEditor::open(&args.archive, EditOptions::default())?;
    if let Some(path) = &args.manifest {
        let manifest = read_manifest(path, &Limits::default())?;
        editor.set_manifest(manifest);
    }
    {
        let manifest = editor.manifest_mut();
        for (lang, title) in parse_assignments(&args.titles)? {
            manifest.game.titles.insert(lang, title);
        }
        if let Some(platform) = &args.platform {
            manifest.game.platform = platform.clone();
        }
        for (id, label) in parse_assignments(&args.labels)? {
            let media = manifest
                .media
                .iter_mut()
                .find(|m| m.id == id)
                .ok_or_else(|| ZmdError::Manifest(format!("unknown media id {id:?}")))?;
            media.label = Some(label);
        }
    }
    let report = editor.commit()?;
    println!(
        "updated manifest ({} entries rewritten)",
        report.write.entries.len()
    );
    Ok(0)
}

fn print_json(value: serde_json::Value) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &value)?;
    stdout.write_all(b"\n")?;
    Ok(())
}

#[allow(dead_code)]
fn version_banner() -> String {
    format!(
        "zmdtool {} (ZMD spec {})",
        env!("CARGO_PKG_VERSION"),
        SUPPORTED_SPEC_VERSION
    )
}

#[allow(dead_code)]
fn sha(path: &PathBuf) -> Result<String> {
    sha256_file(path)
}

#[allow(dead_code)]
fn _manifest_entry() -> &'static str {
    MANIFEST_ENTRY
}
