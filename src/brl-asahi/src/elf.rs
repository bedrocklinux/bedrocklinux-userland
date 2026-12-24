//! ELF program header validation for kernels with larger pages than the linker
//! used for the binary
//!
//! a kernel maps PT_LOAD segments by page. Two segments can pass alignment
//! checks and still fail to load on a 16 KiB kernel when their page-rounded
//! ranges overlap or when a segment starts at a file offset that is not
//! congruent to its virtual address modulo the page size.

use std::fmt;

const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const PT_LOAD: u32 = 1;
const ET_REL: u16 = 1;
const PN_XNUM: u16 = 0xffff;
const MAX_PROGRAM_HEADERS: u32 = 4096;
const ELF32_HEADER_SIZE: usize = 52;
const ELF64_HEADER_SIZE: usize = 64;
const ELF32_PROGRAM_HEADER_SIZE: usize = 32;
const ELF64_PROGRAM_HEADER_SIZE: usize = 56;
const ELF32_SECTION_HEADER_SIZE: usize = 40;
const ELF64_SECTION_HEADER_SIZE: usize = 64;

/// one PT_LOAD segment that passed validation
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadSegment {
    /// index in the ELF program header table, zero based
    pub index: usize,
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub flags: u32,
}

/// a reason an ELF file cannot be loaded with the given page size
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NotElf,
    HeaderTooShort,
    UnsupportedClass(u8),
    UnsupportedEndianness(u8),
    InvalidPageSize(u64),
    NoLoadSegments,
    ProgramHeaderTableOutOfRange,
    ProgramHeaderEntryTooSmall {
        size: u64,
        expected: usize,
    },
    ExtendedProgramHeaderCountMissing,
    TooManyProgramHeaders(u32),
    SegmentOutOfFile {
        index: usize,
        offset: u64,
        filesz: u64,
    },
    FileszExceedsMemsz {
        index: usize,
        filesz: u64,
        memsz: u64,
    },
    AddressRangeOverflow {
        index: usize,
        vaddr: u64,
        memsz: u64,
    },
    MisalignedSegment {
        index: usize,
        offset: u64,
        vaddr: u64,
        page_size: u64,
    },
    SegmentRangeOverlap {
        first: usize,
        second: usize,
        page_size: u64,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NotElf => write!(f, "not an ELF file"),
            Problem::HeaderTooShort => write!(f, "ELF header is truncated"),
            Problem::UnsupportedClass(class) => {
                write!(f, "unsupported ELF class {class}")
            }
            Problem::UnsupportedEndianness(endianness) => {
                write!(f, "unsupported ELF data encoding {endianness}")
            }
            Problem::InvalidPageSize(page_size) => {
                write!(f, "invalid page size {page_size}")
            }
            Problem::NoLoadSegments => write!(f, "no PT_LOAD segments"),
            Problem::ProgramHeaderTableOutOfRange => {
                write!(f, "program header table extends past the end of the file")
            }
            Problem::ProgramHeaderEntryTooSmall { size, expected } => {
                write!(
                    f,
                    "program header entry size {size} is smaller than {expected}"
                )
            }
            Problem::ExtendedProgramHeaderCountMissing => {
                write!(f, "PN_XNUM requires section header 0")
            }
            Problem::TooManyProgramHeaders(count) => {
                write!(f, "too many program headers ({count})")
            }
            Problem::SegmentOutOfFile {
                index,
                offset,
                filesz,
            } => write!(
                f,
                "segment {index}: file range [{offset:#x}, +{filesz:#x}) extends past the end of the file"
            ),
            Problem::FileszExceedsMemsz {
                index,
                filesz,
                memsz,
            } => write!(
                f,
                "segment {index}: p_filesz {filesz:#x} exceeds p_memsz {memsz:#x}"
            ),
            Problem::AddressRangeOverflow {
                index,
                vaddr,
                memsz,
            } => write!(
                f,
                "segment {index}: virtual range {vaddr:#x} + {memsz:#x} overflows"
            ),
            Problem::MisalignedSegment {
                index,
                offset,
                vaddr,
                page_size,
            } => write!(
                f,
                "segment {index}: p_offset {offset:#x} and p_vaddr {vaddr:#x} differ modulo {page_size}-byte pages"
            ),
            Problem::SegmentRangeOverlap {
                first,
                second,
                page_size,
            } => write!(
                f,
                "segments {first} and {second} overlap after rounding to {page_size}-byte pages"
            ),
        }
    }
}

/// true for relocatable objects, which the kernel never maps
pub fn is_relocatable(data: &[u8]) -> bool {
    if data.len() < 18 || data[..4] != ELF_MAGIC || data[5] != ELFDATA2LSB {
        return false;
    }
    if data[4] != ELFCLASS32 && data[4] != ELFCLASS64 {
        return false;
    }
    u16::from_le_bytes([data[16], data[17]]) == ET_REL
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Option<u64> {
    let bytes = data.get(offset..offset.checked_add(8)?)?;
    let mut value = [0u8; 8];
    value.copy_from_slice(bytes);
    Some(u64::from_le_bytes(value))
}

fn table_range(offset: u64, size: u64, file_len: u64) -> Option<(usize, usize)> {
    let end = offset.checked_add(size)?;
    if end > file_len {
        return None;
    }
    let start = usize::try_from(offset).ok()?;
    let end = usize::try_from(end).ok()?;
    Some((start, end))
}

fn validate_page_size(page_size: u64) -> Result<(), Problem> {
    if page_size < 4096 || !page_size.is_power_of_two() {
        return Err(Problem::InvalidPageSize(page_size));
    }
    Ok(())
}

/// validates every PT_LOAD segment against the page size the kernel will use
///
/// returns the load segments when the file is safe to load, or every problem
/// found in the program header table
pub fn validate(data: &[u8], page_size: u64) -> Result<Vec<LoadSegment>, Vec<Problem>> {
    validate_page_size(page_size).map_err(|problem| vec![problem])?;

    if data.len() < 4 {
        return Err(vec![Problem::HeaderTooShort]);
    }
    if data[..4] != ELF_MAGIC {
        return Err(vec![Problem::NotElf]);
    }
    let ident = match data.get(..16) {
        Some(ident) => ident,
        None => return Err(vec![Problem::HeaderTooShort]),
    };
    let class = ident[4];
    let (is_64, header_size, program_header_size, section_header_size, section_info_offset) =
        match class {
            ELFCLASS64 => (true, ELF64_HEADER_SIZE, ELF64_PROGRAM_HEADER_SIZE, ELF64_SECTION_HEADER_SIZE, 44),
            ELFCLASS32 => (false, ELF32_HEADER_SIZE, ELF32_PROGRAM_HEADER_SIZE, ELF32_SECTION_HEADER_SIZE, 28),
            other => return Err(vec![Problem::UnsupportedClass(other)]),
        };
    if ident[5] != ELFDATA2LSB {
        return Err(vec![Problem::UnsupportedEndianness(ident[5])]);
    }
    if data.len() < header_size {
        return Err(vec![Problem::HeaderTooShort]);
    }

    let file_len = data.len() as u64;
    let (phoff, shoff, phentsize, phnum, shentsize) = if is_64 {
        (
            read_u64(data, 32).unwrap(),
            read_u64(data, 40).unwrap(),
            read_u16(data, 54).unwrap(),
            read_u16(data, 56).unwrap(),
            read_u16(data, 58).unwrap(),
        )
    } else {
        (
            u64::from(read_u32(data, 28).unwrap()),
            u64::from(read_u32(data, 32).unwrap()),
            read_u16(data, 42).unwrap(),
            read_u16(data, 44).unwrap(),
            read_u16(data, 46).unwrap(),
        )
    };
    if (phentsize as usize) < program_header_size {
        return Err(vec![Problem::ProgramHeaderEntryTooSmall {
            size: u64::from(phentsize),
            expected: program_header_size,
        }]);
    }

    let phnum = if phnum == PN_XNUM {
        if shoff == 0 || (shentsize as usize) < section_header_size {
            return Err(vec![Problem::ExtendedProgramHeaderCountMissing]);
        }
        let (start, end) = table_range(shoff, u64::from(shentsize), file_len)
            .ok_or(Problem::ExtendedProgramHeaderCountMissing)
            .map_err(|problem| vec![problem])?;
        let sh0 = &data[start..end];
        read_u32(sh0, section_info_offset).ok_or(vec![Problem::ExtendedProgramHeaderCountMissing])?
    } else {
        u32::from(phnum)
    };
    if phnum > MAX_PROGRAM_HEADERS {
        return Err(vec![Problem::TooManyProgramHeaders(phnum)]);
    }
    if phnum == 0 {
        return Err(vec![Problem::NoLoadSegments]);
    }

    let table_size = u64::from(phnum)
        .checked_mul(u64::from(phentsize))
        .ok_or(vec![Problem::ProgramHeaderTableOutOfRange])?;
    let (table_start, table_end) = table_range(phoff, table_size, file_len)
        .ok_or(vec![Problem::ProgramHeaderTableOutOfRange])?;
    let table = &data[table_start..table_end];

    let mut problems = Vec::new();
    let mut segments = Vec::new();
    let mut spans: Vec<(usize, u64, u64)> = Vec::new();

    for slot in 0..phnum as usize {
        let base = slot * phentsize as usize;
        let header = &table[base..base + program_header_size];
        let (p_type, flags, offset, vaddr, filesz, memsz) = if is_64 {
            (
                read_u32(header, 0).unwrap(),
                read_u32(header, 4).unwrap(),
                read_u64(header, 8).unwrap(),
                read_u64(header, 16).unwrap(),
                read_u64(header, 32).unwrap(),
                read_u64(header, 40).unwrap(),
            )
        } else {
            (
                read_u32(header, 0).unwrap(),
                read_u32(header, 24).unwrap(),
                u64::from(read_u32(header, 4).unwrap()),
                u64::from(read_u32(header, 8).unwrap()),
                u64::from(read_u32(header, 16).unwrap()),
                u64::from(read_u32(header, 20).unwrap()),
            )
        };
        if p_type != PT_LOAD {
            continue;
        }
        let index = slot;

        if filesz > memsz {
            problems.push(Problem::FileszExceedsMemsz {
                index,
                filesz,
                memsz,
            });
        }
        match offset.checked_add(filesz) {
            Some(end) if end <= file_len => {}
            _ => problems.push(Problem::SegmentOutOfFile {
                index,
                offset,
                filesz,
            }),
        }
        let vaddr_end = match vaddr.checked_add(memsz) {
            Some(end) => end,
            None => {
                problems.push(Problem::AddressRangeOverflow {
                    index,
                    vaddr,
                    memsz,
                });
                continue;
            }
        };
        if offset % page_size != vaddr % page_size {
            problems.push(Problem::MisalignedSegment {
                index,
                offset,
                vaddr,
                page_size,
            });
        }
        if memsz == 0 {
            segments.push(LoadSegment {
                index,
                offset,
                vaddr,
                filesz,
                memsz,
                flags,
            });
            continue;
        }

        let start = vaddr - vaddr % page_size;
        // page_size is a power of two of at least 4096, so the mask rounds down
        let end = match vaddr_end.checked_add(page_size - 1) {
            Some(rounded) => rounded & !(page_size - 1),
            None => {
                problems.push(Problem::AddressRangeOverflow {
                    index,
                    vaddr,
                    memsz,
                });
                continue;
            }
        };
        for (other, other_start, other_end) in &spans {
            if start < *other_end && *other_start < end {
                problems.push(Problem::SegmentRangeOverlap {
                    first: *other,
                    second: index,
                    page_size,
                });
            }
        }
        spans.push((index, start, end));
        segments.push(LoadSegment {
            index,
            offset,
            vaddr,
            filesz,
            memsz,
            flags,
        });
    }

    if segments.is_empty() && problems.is_empty() {
        problems.push(Problem::NoLoadSegments);
    }
    if problems.is_empty() {
        Ok(segments)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_relocatable_objects() {
        let mut data = elf64(&[], 0x1000);
        data[16..18].copy_from_slice(&ET_REL.to_le_bytes());
        assert!(is_relocatable(&data));
        data[16..18].copy_from_slice(&3u16.to_le_bytes());
        assert!(!is_relocatable(&data));
    }

    const PAGE16: u64 = 16384;
    const PAGE4: u64 = 4096;

    #[derive(Clone, Copy)]
    struct Segment {
        offset: u64,
        vaddr: u64,
        filesz: u64,
        memsz: u64,
        flags: u32,
    }

    fn segment(offset: u64, vaddr: u64, size: u64) -> Segment {
        Segment {
            offset,
            vaddr,
            filesz: size,
            memsz: size,
            flags: 5,
        }
    }

    fn elf64(segments: &[Segment], file_len: usize) -> Vec<u8> {
        let mut data = vec![0u8; file_len.max(64 + segments.len() * 56)];
        data[..4].copy_from_slice(&ELF_MAGIC);
        data[4] = ELFCLASS64;
        data[5] = ELFDATA2LSB;
        data[6] = 1;
        data[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        data[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
        data[20..24].copy_from_slice(&1u32.to_le_bytes());
        data[32..40].copy_from_slice(&64u64.to_le_bytes());
        data[52..54].copy_from_slice(&64u16.to_le_bytes());
        data[54..56].copy_from_slice(&56u16.to_le_bytes());
        data[56..58].copy_from_slice(&(segments.len() as u16).to_le_bytes());
        for (slot, segment) in segments.iter().enumerate() {
            let base = 64 + slot * 56;
            data[base..base + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
            data[base + 4..base + 8].copy_from_slice(&segment.flags.to_le_bytes());
            data[base + 8..base + 16].copy_from_slice(&segment.offset.to_le_bytes());
            data[base + 16..base + 24].copy_from_slice(&segment.vaddr.to_le_bytes());
            data[base + 32..base + 40].copy_from_slice(&segment.filesz.to_le_bytes());
            data[base + 40..base + 48].copy_from_slice(&segment.memsz.to_le_bytes());
        }
        data
    }

    #[test]
    fn accepts_contiguous_segments_on_16k() {
        let data = elf64(
            &[
                segment(0, 0, 0x2000),
                segment(0x4000, 0x4000, 0x1000),
            ],
            0x5000,
        );
        let segments = validate(&data, PAGE16).unwrap();
        assert_eq!(segments.len(), 2);
    }

    #[test]
    fn rejects_offset_and_vaddr_with_different_remainders() {
        let data = elf64(&[segment(0x1000, 0x4000, 0x1000)], 0x3000);
        let problems = validate(&data, PAGE16).unwrap_err();
        assert!(problems.contains(&Problem::MisalignedSegment {
            index: 0,
            offset: 0x1000,
            vaddr: 0x4000,
            page_size: PAGE16,
        }));
    }

    #[test]
    fn same_remainder_still_checks_bounds() {
        let data = elf64(&[segment(0x1000, 0x5000, 0x1000)], 0x1800);
        let problems = validate(&data, PAGE16).unwrap_err();
        assert!(problems.contains(&Problem::SegmentOutOfFile {
            index: 0,
            offset: 0x1000,
            filesz: 0x1000,
        }));
        assert!(!problems
            .iter()
            .any(|problem| matches!(problem, Problem::MisalignedSegment { .. })));

        let data = elf64(&[segment(0x1000, 0x5000, 0x1000)], 0x2000);
        assert!(validate(&data, PAGE16).is_ok());
    }

    #[test]
    fn rejects_truncated_segment() {
        let data = elf64(&[segment(0, 0, 0x1000)], 64);
        let problems = validate(&data, PAGE16).unwrap_err();
        assert!(problems.contains(&Problem::SegmentOutOfFile {
            index: 0,
            offset: 0,
            filesz: 0x1000,
        }));
    }

    #[test]
    fn rejects_filesz_larger_than_memsz() {
        let mut segments = [segment(0, 0, 0x1000)];
        segments[0].memsz = 0x800;
        let data = elf64(&segments, 0x3000);
        let problems = validate(&data, PAGE16).unwrap_err();
        assert!(problems.contains(&Problem::FileszExceedsMemsz {
            index: 0,
            filesz: 0x1000,
            memsz: 0x800,
        }));
    }

    #[test]
    fn rejects_segments_that_overlap_after_page_rounding() {
        let data = elf64(
            &[
                segment(0, 0, 0x1000),
                segment(0x2000, 0x2000, 0x1000),
            ],
            0x4000,
        );
        assert!(validate(&data, PAGE4).is_ok());
        let problems = validate(&data, PAGE16).unwrap_err();
        assert!(problems.contains(&Problem::SegmentRangeOverlap {
            first: 0,
            second: 1,
            page_size: PAGE16,
        }));
    }

    #[test]
    fn rejects_program_header_table_past_eof() {
        let mut data = elf64(&[segment(0, 0, 0x1000)], 0x2000);
        data[32..40].copy_from_slice(&0x1ff0u64.to_le_bytes());
        let problems = validate(&data, PAGE16).unwrap_err();
        assert_eq!(problems, vec![Problem::ProgramHeaderTableOutOfRange]);
    }

    #[test]
    fn rejects_bad_headers() {
        assert_eq!(validate(b"", PAGE16).unwrap_err(), vec![Problem::HeaderTooShort]);
        assert_eq!(validate(&[0u8; 16], PAGE16).unwrap_err(), vec![Problem::NotElf]);
        let mut data = elf64(&[segment(0, 0, 0x1000)], 0x2000);
        data[4] = 9;
        assert_eq!(validate(&data, PAGE16).unwrap_err(), vec![Problem::UnsupportedClass(9)]);
        data[4] = ELFCLASS64;
        data[5] = 2;
        assert_eq!(validate(&data, PAGE16).unwrap_err(), vec![Problem::UnsupportedEndianness(2)]);
        assert_eq!(
            validate(&data, 0).unwrap_err(),
            vec![Problem::InvalidPageSize(0)]
        );
    }

    #[test]
    fn rejects_objects_without_load_segments() {
        let data = elf64(&[], 0x1000);
        assert_eq!(validate(&data, PAGE16).unwrap_err(), vec![Problem::NoLoadSegments]);
    }

    #[test]
    fn accepts_bss_segment() {
        let data = elf64(
            &[Segment {
                offset: 0,
                vaddr: 0,
                filesz: 0x1000,
                memsz: 0x3000,
                flags: 6,
            }],
            0x1000,
        );
        assert!(validate(&data, PAGE16).is_ok());
    }

    #[test]
    fn checks_big_endian_and_short_headers() {
        let data = elf64(&[segment(0, 0, 0x1000)], 0x2000);
        assert!(validate(&data[..20], PAGE16).is_err());
        let mut truncated = data;
        truncated.truncate(40);
        assert_eq!(
            validate(&truncated, PAGE16).unwrap_err(),
            vec![Problem::HeaderTooShort]
        );
    }
}
