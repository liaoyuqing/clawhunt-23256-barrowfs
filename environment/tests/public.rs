//! Public smoke tests shipped with the starter environment.

use barrowfs::format::*;
use barrowfs::image_gen;
use barrowfs::{check_image, ImageReader};

struct MemReader {
    data: Vec<u8>,
}

impl ImageReader for MemReader {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let off = offset as usize;
        if off >= self.data.len() {
            return Ok(0);
        }
        let n = buf.len().min(self.data.len() - off);
        buf[..n].copy_from_slice(&self.data[off..off + n]);
        Ok(n)
    }
}

fn tiny_image() -> Vec<u8> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "barrowfs-public-{}-{}-{}.img",
        std::process::id(),
        n,
        nanos
    ));
    let _ = std::fs::remove_file(&path);
    let summary = image_gen::generate("tiny", 7, &path).expect("generate tiny");
    let data = std::fs::read(&path).expect("read tiny image");
    let _ = std::fs::remove_file(&path);
    assert_eq!(data.len() as u64, summary.bytes);
    data
}

fn check(data: &[u8]) -> Report {
    check_image(&mut MemReader {
        data: data.to_vec(),
    })
    .expect("superblock must be readable")
}

#[test]
fn tiny_image_has_no_diagnostics() {
    let report = check(&tiny_image());
    assert_eq!(report.inode_count, 64);
    assert_eq!(report.dirent_count, 65);
    assert_eq!(report.diagnostics.len(), 0, "{:?}", report.diagnostics);
}

#[test]
fn report_bytes_are_repeatable() {
    let data = tiny_image();
    let a = check(&data).to_bytes();
    let b = check(&data).to_bytes();
    assert_eq!(a, b);
    let text = String::from_utf8(a).expect("utf8 report");
    assert!(text.starts_with("BARROWFS-FSCK-REPORT v1\n"));
    assert!(text.contains("diagnostics 0\n"));
    assert!(text.contains("repair 0\n"));
}

#[test]
fn bitmap_extra_bit_is_detected() {
    let mut data = tiny_image();
    let sb = parse_superblock(&data[..BLOCK_SIZE]).expect("superblock");
    let free_block = sb.total_blocks as u32 - 1;
    let byte = (sb.bitmap_start * BLOCK_SIZE as u64 + (free_block / 8) as u64) as usize;
    data[byte] |= 1 << (free_block % 8);
    let report = check(&data);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == ErrorCode::BitmapMismatch
                && d.block == free_block
                && d.detail == "extra"),
        "{:?}",
        report.diagnostics
    );
}

#[test]
fn inode_checksum_corruption_is_detected() {
    let mut data = tiny_image();
    let sb = parse_superblock(&data[..BLOCK_SIZE]).expect("superblock");
    let off = (sb.inode_table_offset() + 5 * INODE_SIZE as u64) as usize;
    data[off + 20] ^= 0xFF;
    let report = check(&data);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == ErrorCode::InodeChecksum && d.inode == 5),
        "{:?}",
        report.diagnostics
    );
}
