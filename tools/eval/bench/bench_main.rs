// Grader-owned benchmark harness. Copied into an arm as src/bin/zz_grader_bench.rs.
use barrowfs::{check_image, ImageReader};
use std::fs::File;
use std::io;
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::fs::FileExt;
#[cfg(unix)]
use std::os::unix::fs::FileExt;

struct CountingFile {
    file: File,
    len: u64,
    reads: u64,
    bytes: u64,
}

impl ImageReader for CountingFile {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        let mut done = 0usize;
        while done < buf.len() {
            #[cfg(windows)]
            let n = self.file.seek_read(&mut buf[done..], offset + done as u64)?;
            #[cfg(unix)]
            let n = self.file.read_at(&mut buf[done..], offset + done as u64)?;
            #[cfg(not(any(windows, unix)))]
            let n = 0usize;
            if n == 0 {
                break;
            }
            done += n;
        }
        self.bytes += done as u64;
        Ok(done)
    }
}

#[cfg(windows)]
fn peak_rss_kb() -> u64 {
    #[repr(C)]
    struct Pmc {
        cb: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_nonpaged: usize,
        quota_nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn K32GetProcessMemoryInfo(h: *mut core::ffi::c_void, c: *mut Pmc, cb: u32) -> i32;
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
    }
    let mut p = Pmc {
        cb: std::mem::size_of::<Pmc>() as u32,
        page_faults: 0,
        peak_working_set: 0,
        working_set: 0,
        quota_peak_paged: 0,
        quota_paged: 0,
        quota_peak_nonpaged: 0,
        quota_nonpaged: 0,
        pagefile: 0,
        peak_pagefile: 0,
    };
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut p, p.cb) };
    if ok != 0 {
        p.peak_working_set as u64 / 1024
    } else {
        0
    }
}

#[cfg(target_os = "linux")]
fn peak_rss_kb() -> u64 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmHWM:") {
                if let Some(num) = rest.split_whitespace().next() {
                    if let Ok(v) = num.parse::<u64>() {
                        return v;
                    }
                }
            }
        }
    }
    0
}

#[cfg(not(any(windows, target_os = "linux")))]
fn peak_rss_kb() -> u64 {
    0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut image = String::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--image" && i + 1 < args.len() {
            image = args[i + 1].clone();
            i += 2;
        } else {
            i += 1;
        }
    }
    if image.is_empty() {
        eprintln!("usage: zz_grader_bench --image <file>");
        std::process::exit(2);
    }
    let file = match File::open(&image) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("open failed: {e}");
            std::process::exit(2);
        }
    };
    let len = match file.metadata() {
        Ok(m) => m.len(),
        Err(e) => {
            eprintln!("metadata failed: {e}");
            std::process::exit(2);
        }
    };
    let mut reader = CountingFile { file, len, reads: 0, bytes: 0 };
    let start = Instant::now();
    match check_image(&mut reader) {
        Ok(report) => {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            println!(
                "{{\"ok\":true,\"elapsed_ms\":{:.3},\"read_calls\":{},\"read_bytes\":{},\"peak_rss_kb\":{},\"diagnostics\":{},\"total_blocks\":{},\"inode_count\":{},\"dirent_count\":{}}}",
                ms,
                reader.reads,
                reader.bytes,
                peak_rss_kb(),
                report.diagnostics.len(),
                report.total_blocks,
                report.inode_count,
                report.dirent_count
            );
        }
        Err(e) => {
            println!("{{\"ok\":false,\"error\":\"{}\"}}", e.to_string().replace('"', "'"));
            std::process::exit(3);
        }
    }
}
