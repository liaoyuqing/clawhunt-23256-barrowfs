use barrowfs::{check_image, ImageReader};
use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(unix)]
use std::os::unix::fs::FileExt;
#[cfg(windows)]
use std::os::windows::fs::FileExt;

struct FileImage {
    file: File,
    len: u64,
}

impl FileImage {
    fn open(path: &PathBuf) -> io::Result<FileImage> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(FileImage { file, len })
    }
}

impl ImageReader for FileImage {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let mut done = 0usize;
        while done < buf.len() {
            #[cfg(windows)]
            let n = self
                .file
                .seek_read(&mut buf[done..], offset + done as u64)?;
            #[cfg(unix)]
            let n = self.file.read_at(&mut buf[done..], offset + done as u64)?;
            #[cfg(not(any(windows, unix)))]
            let n = 0usize;
            if n == 0 {
                break;
            }
            done += n;
        }
        Ok(done)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: bfsck <image> [--out <report-file>]");
        return ExitCode::from(2);
    }
    let image_path = PathBuf::from(&args[1]);
    let mut out_path: Option<PathBuf> = None;
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out_path = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            eprintln!("unknown argument: {}", args[i]);
            return ExitCode::from(2);
        }
    }
    let mut reader = match FileImage::open(&image_path) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("cannot open image: {err}");
            return ExitCode::from(2);
        }
    };
    match check_image(&mut reader) {
        Ok(report) => {
            let bytes = report.to_bytes();
            if let Some(path) = out_path {
                if let Err(err) = std::fs::write(&path, &bytes) {
                    eprintln!("cannot write report: {err}");
                    return ExitCode::from(2);
                }
            } else if let Err(err) = io::stdout().write_all(&bytes) {
                eprintln!("cannot write report: {err}");
                return ExitCode::from(2);
            }
            if report.diagnostics.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(err) => {
            eprintln!("fsck failed: {err}");
            ExitCode::from(2)
        }
    }
}
