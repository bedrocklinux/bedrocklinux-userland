//! checks shared by the Asahi Bedrock build and the installed `brl asahi` commands

pub mod elf;

/// reads the page size of the running kernel in bytes
pub fn current_page_size() -> Result<u64, String> {
    // linux exposes the page size through sysconf, including under musl and static glibc
    extern "C" {
        fn sysconf(name: i32) -> i64;
    }
    const SC_PAGESIZE: i32 = 30;

    let value = unsafe { sysconf(SC_PAGESIZE) };
    if value <= 0 {
        return Err("cannot read the kernel page size".to_string());
    }
    Ok(value as u64)
}
