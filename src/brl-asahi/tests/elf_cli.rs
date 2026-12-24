use std::fs;
use std::path::PathBuf;
use std::process::Command;

const PT_LOAD: u32 = 1;

fn segment(offset: u64, vaddr: u64, size: u64) -> (u64, u64, u64, u64) {
    (offset, vaddr, size, size)
}

fn elf64(segments: &[(u64, u64, u64, u64)], file_len: usize) -> Vec<u8> {
    let mut data = vec![0u8; file_len.max(64 + segments.len() * 56)];
    data[..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    data[4] = 2;
    data[5] = 1;
    data[6] = 1;
    data[16..18].copy_from_slice(&3u16.to_le_bytes());
    data[18..20].copy_from_slice(&183u16.to_le_bytes());
    data[20..24].copy_from_slice(&1u32.to_le_bytes());
    data[32..40].copy_from_slice(&64u64.to_le_bytes());
    data[52..54].copy_from_slice(&64u16.to_le_bytes());
    data[54..56].copy_from_slice(&56u16.to_le_bytes());
    data[56..58].copy_from_slice(&(segments.len() as u16).to_le_bytes());
    for (slot, (offset, vaddr, filesz, memsz)) in segments.iter().enumerate() {
        let base = 64 + slot * 56;
        data[base..base + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
        data[base + 4..base + 8].copy_from_slice(&5u32.to_le_bytes());
        data[base + 8..base + 16].copy_from_slice(&offset.to_le_bytes());
        data[base + 16..base + 24].copy_from_slice(&vaddr.to_le_bytes());
        data[base + 32..base + 40].copy_from_slice(&filesz.to_le_bytes());
        data[base + 40..base + 48].copy_from_slice(&memsz.to_le_bytes());
    }
    data
}

fn scratch(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    dir.push(format!("brl-asahi-test-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn check(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_brl-asahi-check-elf"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn reports_misaligned_segment() {
    let dir = scratch("misaligned");
    let path = dir.join("fourk");
    let data = elf64(&[segment(0x1000, 0x4000, 0x1000)], 0x3000);
    fs::write(&path, data).unwrap();

    let output = check(&["check-elf", "--page-size", "16384", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("segment 0"));
    assert!(stderr.contains("differ modulo 16384-byte pages"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn accepts_aligned_file_and_skips_non_elf_in_directory() {
    let dir = scratch("directory");
    let good = dir.join("good");
    fs::write(&good, elf64(&[segment(0, 0, 0x1000)], 0x2000)).unwrap();
    fs::write(dir.join("script"), b"#!/bin/sh\n").unwrap();

    let output = check(&["check-elf", "--page-size=16384", dir.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 ELF files"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn explicit_non_elf_file_fails() {
    let dir = scratch("non-elf");
    let path = dir.join("script");
    fs::write(&path, b"#!/bin/sh\n").unwrap();
    let output = check(&["check-elf", "--page-size", "16384", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not an ELF file"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn relocatable_object_is_accepted_and_skipped_in_directories() {
    let dir = scratch("relocatable");
    let object = dir.join("object.o");
    let mut data = elf64(&[], 0x1000);
    data[16..18].copy_from_slice(&1u16.to_le_bytes());
    fs::write(&object, data).unwrap();

    let explicit = check(&["check-elf", "--page-size", "16384", object.to_str().unwrap()]);
    assert!(explicit.status.success(), "{explicit:?}");
    assert!(String::from_utf8_lossy(&explicit.stdout).contains("relocatable ELF object"));

    fs::write(dir.join("good"), elf64(&[segment(0, 0, 0x1000)], 0x2000)).unwrap();
    let scanned = check(&["check-elf", "--page-size", "16384", dir.to_str().unwrap()]);
    assert!(scanned.status.success(), "{scanned:?}");
    assert!(String::from_utf8_lossy(&scanned.stdout).contains("1 ELF files"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bad_page_size_is_a_usage_error() {
    let dir = scratch("page");
    let path = dir.join("good");
    fs::write(&path, elf64(&[segment(0, 0, 0x1000)], 0x2000)).unwrap();
    let output = check(&["check-elf", "--page-size", "4095", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn help_exits_successfully() {
    let output = check(&["check-elf", "--help"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("usage:"));
}

#[test]
fn missing_path_fails() {
    let output = check(&["check-elf", "/nonexistent/brl-asahi-test"]);
    assert_eq!(output.status.code(), Some(1));
}
