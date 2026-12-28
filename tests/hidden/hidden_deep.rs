//! Hidden deep-traversal tests: the skewed shape and cycles far below any
//! shallow depth cut-off. Iterative traversal must handle them without
//! overflowing the stack and must not truncate reachability.

mod hidden_support;

use barrowfs::format::*;
use hidden_support::*;

fn chain(depth: u32, extra: Option<(u32, Vec<u8>)>, extra_inode: Option<u32>) -> Vec<u8> {
    let mut inode_count = depth + 2;
    if let Some(i) = extra_inode {
        inode_count = inode_count.max(i + 1);
    }
    let mut b = Builder::new(inode_count);
    for i in 1..depth {
        b.dir(i, vec![(i + 1, format!("n{i}").into_bytes())]);
    }
    let mut tail = vec![(depth + 1, b"leaf".to_vec())];
    if let Some(e) = extra {
        tail.push(e);
    }
    b.dir(depth, tail);
    b.file(depth + 1);
    if let Some(i) = extra_inode {
        b.file(i);
    }
    b.build()
}

#[test]
fn deep_chain_of_5000_is_valid_and_iterative() {
    let image = chain(5000, None, None);
    let report = check(&image);
    assert_eq!(report.diagnostics.len(), 0, "unexpected: {:?}", report.diagnostics);
    assert_eq!(report.dirent_count, 5000);
}

#[test]
fn deep_cycle_is_found_below_depth_64() {
    let image = chain(5000, Some((1, b"back".to_vec())), None);
    let report = check(&image);
    let cycles = codes_of(&report, ErrorCode::DirCycle);
    assert_eq!(
        cycles,
        vec![(5000, 0, "child=1".to_string())],
        "diagnostics: {:?}",
        report.diagnostics
    );
    assert!(!has(&report, ErrorCode::UnreachableInode), "{:?}", report.diagnostics);
}

#[test]
fn unreachable_inode_is_found_beyond_depth_64() {
    let image = chain(5000, None, Some(5002));
    let report = check(&image);
    let unreachable = codes_of(&report, ErrorCode::UnreachableInode);
    assert_eq!(
        unreachable,
        vec![(5002, 0, "type=1".to_string())],
        "diagnostics: {:?}",
        report.diagnostics
    );
}

#[test]
fn deep_chain_with_hard_links_remains_valid() {
    // A 300-deep chain whose bottom directory holds a 2000-entry directory
    // where every file has two links (40% extra links).
    let depth = 300u32;
    let files = 1000u32;
    let file_first = depth + 2;
    let inode_count = file_first + files;
    let mut b = Builder::new(inode_count);
    for i in 1..depth {
        b.dir(i, vec![(i + 1, format!("n{i}").into_bytes())]);
    }
    let mut tail: Vec<(u32, Vec<u8>)> = Vec::new();
    for k in 0..files {
        let f = file_first + k;
        tail.push((f, format!("a{f:08x}").into_bytes()));
        if k % 5 < 2 {
            tail.push((f, format!("b{f:08x}").into_bytes()));
        }
    }
    b.dir(depth, tail);
    for k in 0..files {
        b.file(file_first + k);
    }
    let image = b.build();
    let report = check(&image);
    assert_eq!(report.diagnostics.len(), 0, "unexpected: {:?}", report.diagnostics);
    let mut entries = (depth - 1) as u64;
    for k in 0..files {
        entries += if k % 5 < 2 { 2 } else { 1 };
    }
    assert_eq!(report.dirent_count, entries);
}
