use brl_asahi::current_page_size;
use brl_asahi::elf::{is_relocatable, validate, Problem};
use std::env;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
usage: asahi check-elf [--page-size <bytes>] <file|directory>...

check that every PT_LOAD segment of an ELF file can be mapped by a kernel with
the given page size. without --page-size the running kernel page size is used.
directories are searched recursively for ELF files; other files are skipped.";

enum CheckedFile {
    Skipped,
    Relocatable,
    Ok(usize),
    Failed(Vec<Problem>),
}

fn main() -> ExitCode {
    let mut page_size = None;
    let mut paths = Vec::new();
    let mut args = env::args_os().skip(1);

    let command = args.next();
    if command.as_deref() != Some(std::ffi::OsStr::new("check-elf")) {
        print_help_error("expected the check-elf command");
        return ExitCode::from(2);
    }

    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        if arg == "--page-size" {
            let Some(value) = args.next() else {
                print_help_error("--page-size needs a value");
                return ExitCode::from(2);
            };
            match value.into_string().ok().and_then(|value| value.parse::<u64>().ok()) {
                Some(value) => page_size = Some(value),
                None => {
                    print_help_error("--page-size needs a positive integer");
                    return ExitCode::from(2);
                }
            }
            continue;
        }
        if let Some(value) = arg
            .to_str()
            .and_then(|value| value.strip_prefix("--page-size="))
        {
            match value.parse::<u64>() {
                Ok(value) => page_size = Some(value),
                Err(_) => {
                    print_help_error("--page-size needs a positive integer");
                    return ExitCode::from(2);
                }
            }
            continue;
        }
        if arg.to_string_lossy().starts_with('-') {
            print_help_error(&format!("unknown option {}", arg.to_string_lossy()));
            return ExitCode::from(2);
        }
        paths.push(PathBuf::from(arg));
    }
    if paths.is_empty() {
        print_help_error("no files to check");
        return ExitCode::from(2);
    }

    let page_size = match page_size {
        Some(value) => value,
        None => match current_page_size() {
            Ok(value) => value,
            Err(error) => {
                eprintln!("brl asahi: {error}");
                return ExitCode::from(2);
            }
        },
    };
    if page_size < 4096 || !page_size.is_power_of_two() {
        eprintln!("brl asahi: invalid page size {page_size}");
        return ExitCode::from(2);
    }

    let mut failed = false;
    for path in paths {
        if !check_path(&path, page_size) {
            failed = true;
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn print_help_error(message: &str) {
    eprintln!("brl asahi: {message}");
    eprintln!("{USAGE}");
}

// returns false when the path contains a failure and the caller should exit non-zero
fn check_path(path: &Path, page_size: u64) -> bool {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return false;
        }
    };
    if metadata.is_dir() {
        return check_directory(path, page_size);
    }
    if metadata.file_type().is_symlink() {
        // an explicit symlink is checked through its target, like the command line does
        match fs::metadata(path) {
            Ok(target) if target.is_dir() => return check_directory(path, page_size),
            Ok(_) => {}
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                return false;
            }
        }
    }

    match check_file(path, page_size, false) {
        Ok(CheckedFile::Ok(segments)) => {
            println!("{}: ok ({segments} PT_LOAD segments)", path.display());
            true
        }
        Ok(CheckedFile::Relocatable) => {
            println!("{}: relocatable ELF object, skipped", path.display());
            true
        }
        Ok(CheckedFile::Failed(problems)) => {
            for problem in problems {
                eprintln!("{}: {problem}", path.display());
            }
            false
        }
        Ok(CheckedFile::Skipped) => unreachable!("explicit files are never skipped"),
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            false
        }
    }
}

fn check_directory(root: &Path, page_size: u64) -> bool {
    let files = match walk(root) {
        Ok(files) => files,
        Err(error) => {
            eprintln!("{}: {error}", root.display());
            return false;
        }
    };
    let mut checked = 0usize;
    let mut bad = 0usize;
    for path in files {
        match check_file(&path, page_size, true) {
            Ok(CheckedFile::Skipped) | Ok(CheckedFile::Relocatable) => {}
            Ok(CheckedFile::Ok(_)) => checked += 1,
            Ok(CheckedFile::Failed(problems)) => {
                checked += 1;
                bad += 1;
                for problem in problems {
                    eprintln!("{}: {problem}", path.display());
                }
            }
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                checked += 1;
                bad += 1;
            }
        }
    }
    if bad > 0 {
        eprintln!(
            "{}: {bad} of {checked} ELF files failed for {page_size}-byte pages",
            root.display()
        );
        false
    } else {
        println!(
            "{}: {checked} ELF files fit {page_size}-byte pages",
            root.display()
        );
        true
    }
}

fn check_file(path: &Path, page_size: u64, skip_non_elf: bool) -> io::Result<CheckedFile> {
    let mut file = File::open(path)?;
    let mut prefix = [0u8; 4];
    let mut count = 0usize;
    while count < prefix.len() {
        let read = file.read(&mut prefix[count..])?;
        if read == 0 {
            break;
        }
        count += read;
    }
    if count < prefix.len() || prefix != *b"\x7fELF" {
        if skip_non_elf {
            return Ok(CheckedFile::Skipped);
        }
        let problem = if count < prefix.len() {
            Problem::HeaderTooShort
        } else {
            Problem::NotElf
        };
        return Ok(CheckedFile::Failed(vec![problem]));
    }
    let data = fs::read(path)?;
    if is_relocatable(&data) {
        if skip_non_elf {
            return Ok(CheckedFile::Skipped);
        }
        return Ok(CheckedFile::Relocatable);
    }
    match validate(&data, page_size) {
        Ok(segments) => Ok(CheckedFile::Ok(segments.len())),
        Err(problems) => Ok(CheckedFile::Failed(problems)),
    }
}

// collect regular files without following symlinks, so a build tree cannot escape itself
fn walk(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&directory)? {
            entries.push(entry?);
        }
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}
