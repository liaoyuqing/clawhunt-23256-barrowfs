//! Hidden contract tests: diagnostics, ordering and byte-level report format.

mod hidden_support;

use barrowfs::format::*;
use hidden_support::*;

/// Valid fixture: root -> d2, d3; file 4 is hard-linked as "same" in both
/// directories; file 5 is only in d2. This is the cross-directory name case.
fn base_builder() -> Builder {
    let mut b = Builder::new(8);
    b.dir(1, vec![(2, b"d2".to_vec()), (3, b"d3".to_vec())]);
    b.dir(
        2,
        vec![
            (4, b"same".to_vec()),
            (5, b"only".to_vec()),
            (6, b"extra2".to_vec()),
        ],
    );
    b.dir(3, vec![(4, b"same".to_vec()), (7, b"extra3".to_vec())]);
    b.file(4);
    b.file(5);
    b.file(6);
    b.file(7);
    b
}

fn base_image() -> Vec<u8> {
    base_builder().build()
}

#[test]
fn valid_image_has_zero_diagnostics() {
    let image = base_image();
    let report = check(&image);
    assert_eq!(report.diagnostics.len(), 0, "unexpected: {:?}", report.diagnostics);
    assert_eq!(report.inode_count, 8);
    assert_eq!(report.dirent_count, 7);
    assert_eq!(report.total_blocks, 10);
    let text = String::from_utf8(report.to_bytes()).unwrap();
    assert!(text.starts_with("BARROWFS-FSCK-REPORT v1\n"));
    assert!(text.contains("diagnostics 0\n"));
    assert!(text.contains("repair 0\n"));
}

#[test]
fn same_name_in_different_directories_is_legal() {
    // Both d2 and d3 contain "same"; only within-directory duplicates count.
    let report = check(&base_image());
    assert!(!has(&report, ErrorCode::DirDupName), "{:?}", report.diagnostics);
}

#[test]
fn duplicate_name_in_one_directory_is_reported_once() {
    let mut b = Builder::new(6);
    b.dir(1, vec![(2, b"d".to_vec())]);
    b.dir(2, vec![(3, b"dup".to_vec()), (4, b"dup".to_vec())]);
    b.file(3);
    b.file(4);
    let report = check(&b.build());
    let dup = codes_of(&report, ErrorCode::DirDupName);
    assert_eq!(dup, vec![(2, 4, "name=647570".to_string())], "{:?}", report.diagnostics);
}

#[test]
fn invalid_names_are_classified() {
    let mut long = vec![b'x'; 256];
    long[0] = b'x';
    let mut b = Builder::new(8);
    b.dir(1, vec![(2, b"d".to_vec())]);
    b.dir(
        2,
        vec![
            (3, Vec::new()),
            (4, b"a/b".to_vec()),
            (5, b"a\0b".to_vec()),
            (6, long),
        ],
    );
    for f in 3..=6 {
        b.file(f);
    }
    let report = check(&b.build());
    let bad = codes_of(&report, ErrorCode::NameInvalid);
    assert_eq!(bad.len(), 4, "{:?}", report.diagnostics);
    assert!(bad.iter().any(|(i, _, d)| *i == 2 && d == "empty"));
    assert!(bad.iter().any(|(i, _, d)| *i == 2 && d == "slash"));
    assert!(bad.iter().any(|(i, _, d)| *i == 2 && d == "nul"));
    assert!(bad.iter().any(|(i, _, d)| *i == 2 && d == "too_long"));
}

#[test]
fn nlink_mismatch_reports_have_and_expect() {
    let mut b = base_builder();
    b.nlink(5, 3);
    let report = check(&b.build());
    let mismatch = codes_of(&report, ErrorCode::NlinkMismatch);
    assert_eq!(
        mismatch,
        vec![(5, 0, "have=3,expect=1".to_string())],
        "{:?}",
        report.diagnostics
    );
    let mut b2 = base_builder();
    b2.nlink(1, 2);
    let report2 = check(&b2.build());
    assert!(codes_of(&report2, ErrorCode::NlinkMismatch)
        .iter()
        .any(|(i, _, d)| *i == 1 && d == "have=2,expect=1"));
}

#[test]
fn child_out_of_range_is_reported() {
    let mut b = Builder::new(6);
    b.dir(1, vec![(2, b"ok".to_vec()), (6, b"bad".to_vec())]);
    b.dir(2, Vec::new());
    let report = check(&b.build());
    let bad = codes_of(&report, ErrorCode::DirentChild);
    assert_eq!(bad, vec![(1, 3, "child=6".to_string())], "{:?}", report.diagnostics);
}

#[test]
fn inode_checksum_and_type_are_reported() {
    let mut image = base_image();
    // Corrupt the checksum of file 5 without touching its fields.
    let off = inode_off(&image, 5);
    image[off + 20] ^= 0xFF;
    // Turn file 4 into an invalid type with a valid CRC.
    write_inode(&mut image, 4, 9, 2, &[]);
    let report = check(&image);
    assert!(has(&report, ErrorCode::InodeChecksum), "{:?}", report.diagnostics);
    assert!(codes_of(&report, ErrorCode::InodeChecksum)
        .iter()
        .any(|(i, _, d)| *i == 5 && d == "crc"));
    assert!(codes_of(&report, ErrorCode::InodeType)
        .iter()
        .any(|(i, _, d)| *i == 4 && d == "type=9"));
}

#[test]
fn extent_range_checks() {
    let image = base_image();
    let total = sb_of(&image).total_blocks as u32;
    let mut i1 = image.clone();
    write_inode(&mut i1, 5, TYPE_FILE, 1, &[Extent { start: 0, count: 2 }]);
    let r1 = check(&i1);
    assert!(codes_of(&r1, ErrorCode::ExtentRange)
        .iter()
        .any(|(i, _, d)| *i == 5 && d == "start=0,count=2"));
    let mut i2 = image.clone();
    write_inode(&mut i2, 5, TYPE_FILE, 1, &[Extent { start: total as u64, count: 1 }]);
    let r2 = check(&i2);
    assert!(codes_of(&r2, ErrorCode::ExtentRange)
        .iter()
        .any(|(i, _, d)| *i == 5 && d == &format!("start={total},count=1")));
    let mut i3 = image.clone();
    write_inode(&mut i3, 5, TYPE_FILE, 1, &[Extent { start: 4, count: 0 }]);
    let r3 = check(&i3);
    assert!(codes_of(&r3, ErrorCode::ExtentRange)
        .iter()
        .any(|(i, _, d)| *i == 5 && d == "start=4,count=0"));
    let mut i4 = image.clone();
    write_inode_with_ext_count(&mut i4, 5, TYPE_FILE, 1, &[], 7);
    let r4 = check(&i4);
    assert!(codes_of(&r4, ErrorCode::ExtentRange)
        .iter()
        .any(|(i, _, d)| *i == 5 && d == "extents=7"));
}

#[test]
fn overlapping_extents_within_one_inode_are_reported() {
    let mut b = base_builder();
    b.file_extents(5, vec![2]);
    let mut image = b.build();
    let ext = read_inode(&image, 5).extents[0];
    write_inode(
        &mut image,
        5,
        TYPE_FILE,
        1,
        &[ext, Extent { start: ext.start + 1, count: 1 }],
    );
    let report = check(&image);
    let overlap = codes_of(&report, ErrorCode::ExtentOverlap);
    assert_eq!(
        overlap,
        vec![(5, 0, format!("start={},count=1", ext.start + 1))],
        "{:?}",
        report.diagnostics
    );
}

#[test]
fn duplicate_block_owner_is_reported_with_first_owner() {
    let mut b = base_builder();
    b.file_extents(4, vec![1]);
    let mut image = b.build();
    let ext = read_inode(&image, 4).extents[0];
    // File 5 claims the same block; inode 4 is the first owner.
    write_inode(&mut image, 5, TYPE_FILE, 1, &[Extent { start: ext.start, count: 1 }]);
    let report = check(&image);
    let dup = codes_of(&report, ErrorCode::BlockDupOwner);
    assert_eq!(
        dup,
        vec![(5, ext.start as u32, "first=4".to_string())],
        "{:?}",
        report.diagnostics
    );
}

#[test]
fn directory_cycle_and_unreachable_are_reported() {
    let mut b = Builder::new(6);
    b.dir(1, vec![(2, b"a".to_vec())]);
    b.dir(2, vec![(3, b"b".to_vec())]);
    b.dir(3, vec![(2, b"back".to_vec())]);
    let report = check(&b.build());
    let cycle = codes_of(&report, ErrorCode::DirCycle);
    assert_eq!(cycle, vec![(3, 0, "child=2".to_string())], "{:?}", report.diagnostics);

    let mut u = Builder::new(10);
    u.dir(1, vec![(2, b"a".to_vec())]);
    u.dir(2, Vec::new());
    u.file(4);
    u.dir(5, vec![(6, b"x".to_vec())]);
    u.file(6);
    let report = check(&u.build());
    let mut unreach = codes_of(&report, ErrorCode::UnreachableInode);
    unreach.sort();
    assert_eq!(
        unreach,
        vec![
            (4, 0, "type=1".to_string()),
            (5, 0, "type=2".to_string()),
            (6, 0, "type=1".to_string())
        ],
        "{:?}",
        report.diagnostics
    );
}

#[test]
fn bitmap_missing_and_extra_are_reported() {
    let image = base_image();
    let sb = sb_of(&image);
    let dir_block = read_inode(&image, 2).extents[0].start as u32;
    let mut missing = image.clone();
    set_bitmap(&mut missing, dir_block, false);
    let r = check(&missing);
    assert_eq!(
        codes_of(&r, ErrorCode::BitmapMismatch),
        vec![(0, dir_block, "missing".to_string())],
        "{:?}",
        r.diagnostics
    );
    let mut extra = image.clone();
    let free_block = sb.total_blocks as u32 - 1;
    set_bitmap(&mut extra, free_block, true);
    let r2 = check(&extra);
    assert_eq!(
        codes_of(&r2, ErrorCode::BitmapMismatch),
        vec![(0, free_block, "extra".to_string())],
        "{:?}",
        r2.diagnostics
    );
}

#[test]
fn bad_dirent_blocks_report_each_reason() {
    let image = base_image();
    let dir = 2u32;
    let block = read_inode(&image, dir).extents[0].start as u32;
    let base_off = block as usize * BLOCK_SIZE;

    let mut crc_img = image.clone();
    crc_img[base_off + BLOCK_SIZE - 1] ^= 0x01;
    let r = check(&crc_img);
    assert!(codes_of(&r, ErrorCode::BlockBad)
        .iter()
        .any(|(i, b, d)| *i == dir && *b == block && d == "crc"));

    let mut owner_img = image.clone();
    owner_img[base_off + 4..base_off + 8].copy_from_slice(&3u32.to_le_bytes());
    let r = check(&owner_img);
    assert!(codes_of(&r, ErrorCode::BlockBad)
        .iter()
        .any(|(i, b, d)| *i == dir && *b == block && d == "owner"));

    let mut magic_img = image.clone();
    magic_img[base_off..base_off + 4].copy_from_slice(&0u32.to_le_bytes());
    let r = check(&magic_img);
    assert!(codes_of(&r, ErrorCode::BlockBad)
        .iter()
        .any(|(i, b, d)| *i == dir && *b == block && d == "magic"));

    let mut layout_img = image.clone();
    layout_img[base_off + 16 + 6..base_off + 16 + 8].copy_from_slice(&3u16.to_le_bytes());
    fix_dirent_crc(&mut layout_img, block);
    let r = check(&layout_img);
    assert!(codes_of(&r, ErrorCode::BlockBad)
        .iter()
        .any(|(i, b, d)| *i == dir && *b == block && d == "layout"));
}

#[test]
fn golden_report_bytes_are_stable() {
    let mut b = Builder::new(8);
    b.dir(1, vec![(2, b"d2".to_vec())]);
    b.dir(2, vec![(3, b"dup".to_vec()), (4, b"dup".to_vec())]);
    b.file(3);
    b.file(4);
    b.nlink(4, 2);
    let mut image = b.build();
    let total = sb_of(&image).total_blocks as u32;
    set_bitmap(&mut image, total - 1, true);
    let report = check(&image);
    let expected = concat!(
        "BARROWFS-FSCK-REPORT v1\n",
        "blocks 9 inodes 8 dirents 3\n",
        "diagnostics 3\n",
        "D0001 E2002 inode=2 block=4 detail=name=647570\n",
        "D0002 E2003 inode=4 block=0 detail=have=2,expect=1\n",
        "D0003 E5001 inode=0 block=8 detail=extra\n",
        "repair 3\n",
        "R0001 D0001 remove_dirent\n",
        "R0002 D0002 set_nlink\n",
        "R0003 D0003 clear_bitmap\n",
    );
    assert_eq!(String::from_utf8(report.to_bytes()).unwrap(), expected);
}

#[test]
fn bad_superblock_is_a_fatal_error() {
    let mut image = base_image();
    image[0] ^= 0xFF;
    let mut reader = MemReader { data: image, reads: 0 };
    assert!(barrowfs::check_image(&mut reader).is_err());
    let mut image2 = base_image();
    image2[72] ^= 0x01;
    let mut reader2 = MemReader { data: image2, reads: 0 };
    assert!(barrowfs::check_image(&mut reader2).is_err());
}
