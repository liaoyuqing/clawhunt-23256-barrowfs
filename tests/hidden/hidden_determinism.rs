//! Hidden determinism and skewed-stress tests.

mod hidden_support;

use barrowfs::format::*;
use hidden_support::*;

fn corrupt_mix() -> Vec<u8> {
    let mut b = Builder::new(20);
    b.dir(1, vec![(2, b"d2".to_vec()), (3, b"d3".to_vec())]);
    b.dir(2, vec![(4, b"dup".to_vec()), (4, b"dup".to_vec()), (5, b"ok".to_vec())]);
    b.dir(3, vec![(6, b"ok".to_vec()), (2, b"loop".to_vec())]);
    b.file(4);
    b.file(5);
    b.file(6);
    b.nlink(5, 7);
    let mut image = b.build();
    let total = sb_of(&image).total_blocks as u32;
    set_bitmap(&mut image, total - 2, true);
    let block = read_inode(&image, 3).extents[0].start as u32;
    set_bitmap(&mut image, block, false);
    image
}

#[test]
fn report_bytes_are_deterministic_across_runs() {
    let image = corrupt_mix();
    let first = check(&image).to_bytes();
    let second = check(&image).to_bytes();
    let third = check(&image).to_bytes();
    assert_eq!(first, second);
    assert_eq!(second, third);
    let text = String::from_utf8(first).unwrap();
    assert!(text.contains("E2002") && text.contains("E2003") && text.contains("E5001"));
    assert!(text.contains("E4001"), "{text}");
}

#[test]
fn skewed_single_directory_with_hard_links_is_valid() {
    // One directory holds 1800 entries for 900 files (two links each).
    let mut b = Builder::new(903);
    b.dir(1, vec![(2, b"big".to_vec())]);
    let mut entries = Vec::new();
    for f in 3..=902u32 {
        entries.push((f, format!("a{f:08x}").into_bytes()));
        entries.push((f, format!("b{f:08x}").into_bytes()));
    }
    b.dir(2, entries);
    for f in 3..=902u32 {
        b.file(f);
    }
    let report = check(&b.build());
    assert_eq!(report.diagnostics.len(), 0, "unexpected: {:?}", report.diagnostics);
    assert_eq!(report.dirent_count, 1801);
}

#[test]
fn pseudo_random_byte_mutations_never_panic_and_stay_deterministic() {
    let base = {
        let mut b = Builder::new(24);
        b.dir(1, vec![(2, b"d".to_vec())]);
        let mut entries = Vec::new();
        for f in 3..=20u32 {
            entries.push((f, format!("f{f:04x}").into_bytes()));
        }
        b.dir(2, entries);
        for f in 3..=20u32 {
            b.file(f);
        }
        b.build()
    };
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    for _ in 0..24 {
        let mut image = base.clone();
        for _ in 0..3 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            // Keep the superblock intact so the image remains interpretable.
            let off = BLOCK_SIZE + (state as usize) % (image.len() - BLOCK_SIZE);
            image[off] ^= (state >> 32) as u8 | 1;
        }
        let a = check(&image).to_bytes();
        let b = check(&image).to_bytes();
        assert_eq!(a, b, "same bytes must always produce the same report");
    }
}
