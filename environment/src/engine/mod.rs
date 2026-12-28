//! Starter engine: correct but deliberately conservative.
//!
//! It reads one inode and one directory-entry block at a time through the
//! positional reader, allocates a fresh buffer for every name, uses a generic
//! HashMap for name deduplication and a BTreeMap for block ownership, and does
//! all decoding and CRC32C checks serially. The observable behaviour (diagnostic
//! set and canonical report bytes) is the specification; see instruction.md.

use crate::format::*;
use crate::{FsError, ImageReader};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;

fn read_exact_at(reader: &mut dyn ImageReader, offset: u64, buf: &mut [u8]) -> Result<(), FsError> {
    let mut done = 0;
    while done < buf.len() {
        let n = reader.read_at(offset + done as u64, &mut buf[done..])?;
        if n == 0 {
            return Err(FsError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "short read",
            )));
        }
        done += n;
    }
    Ok(())
}

fn inode_block(sb: &Superblock, inode: u32) -> u32 {
    (sb.inode_table_start + (inode as u64) / INODES_PER_BLOCK as u64) as u32
}

fn hex_name(name: &[u8]) -> String {
    let mut out = String::with_capacity(name.len() * 2);
    for b in name {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn name_problem(name: &[u8]) -> Option<&'static str> {
    if name.is_empty() {
        Some("empty")
    } else if name.len() > MAX_NAME {
        Some("too_long")
    } else if name.contains(&0) {
        Some("nul")
    } else if name.contains(&b'/') {
        Some("slash")
    } else {
        None
    }
}

fn ranges_overlap(a_start: u64, a_len: u64, b_start: u64, b_len: u64) -> bool {
    a_start < b_start + b_len && b_start < a_start + a_len
}

/// Run the fsck over the image exposed by `reader`.
pub fn check(reader: &mut dyn ImageReader) -> Result<Report, FsError> {
    let mut sb_block = [0u8; BLOCK_SIZE];
    read_exact_at(reader, 0, &mut sb_block)?;
    let sb = parse_superblock(&sb_block)?;
    let total_blocks = sb.total_blocks as u32;
    let inode_count = sb.inode_count as u32;
    let data_start = sb.data_start();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    // Bitmap: one positional read per bitmap block.
    let mut bitmap = vec![0u8; sb.bitmap_blocks as usize * BLOCK_SIZE];
    for b in 0..sb.bitmap_blocks {
        let off = (sb.bitmap_start + b) * BLOCK_SIZE as u64;
        let dst = &mut bitmap[b as usize * BLOCK_SIZE..(b as usize + 1) * BLOCK_SIZE];
        read_exact_at(reader, off, dst)?;
    }

    // Inodes: one positional read per inode.
    let mut itypes = vec![0u16; inode_count as usize];
    let mut nlinks = vec![0u32; inode_count as usize];
    let mut extents: Vec<Vec<Extent>> = vec![Vec::new(); inode_count as usize];
    let mut owners: BTreeMap<u32, u32> = BTreeMap::new();
    let mut i = 1u32;
    while i < inode_count {
        let mut raw = [0u8; INODE_SIZE];
        let off = sb.inode_table_offset() + i as u64 * INODE_SIZE as u64;
        read_exact_at(reader, off, &mut raw)?;
        let inode = decode_inode(&raw);
        itypes[i as usize] = inode.itype;
        nlinks[i as usize] = inode.nlink;
        if inode.itype == TYPE_FREE {
            i += 1;
            continue;
        }
        if !inode.crc_ok {
            diagnostics.push(Diagnostic::new(
                ErrorCode::InodeChecksum,
                i,
                inode_block(&sb, i),
                "crc",
            ));
        }
        if inode.itype != TYPE_FILE && inode.itype != TYPE_DIR {
            diagnostics.push(Diagnostic::new(
                ErrorCode::InodeType,
                i,
                inode_block(&sb, i),
                format!("type={}", inode.itype),
            ));
        }
        if inode.ext_count as usize > MAX_EXTENTS {
            diagnostics.push(Diagnostic::new(
                ErrorCode::ExtentRange,
                i,
                0,
                format!("extents={}", inode.ext_count),
            ));
        }
        let mut accepted: Vec<Extent> = Vec::new();
        for e in 0..(inode.ext_count as usize).min(MAX_EXTENTS) {
            let ext = inode.extents[e];
            let valid_range = ext.count > 0
                && ext.start >= data_start
                && ext
                    .start
                    .checked_add(ext.count as u64)
                    .is_some_and(|end| end <= sb.total_blocks);
            if !valid_range {
                diagnostics.push(Diagnostic::new(
                    ErrorCode::ExtentRange,
                    i,
                    0,
                    format!("start={},count={}", ext.start, ext.count),
                ));
                continue;
            }
            let mut overlap = false;
            for prev in &accepted {
                if ranges_overlap(prev.start, prev.count as u64, ext.start, ext.count as u64) {
                    overlap = true;
                }
            }
            if overlap {
                diagnostics.push(Diagnostic::new(
                    ErrorCode::ExtentOverlap,
                    i,
                    0,
                    format!("start={},count={}", ext.start, ext.count),
                ));
            }
            accepted.push(ext);
            for b in ext.start..ext.start + ext.count as u64 {
                let b = b as u32;
                match owners.get(&b) {
                    None => {
                        owners.insert(b, i);
                    }
                    Some(&first) if first != i => {
                        diagnostics.push(Diagnostic::new(
                            ErrorCode::BlockDupOwner,
                            i,
                            b,
                            format!("first={first}"),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
        extents[i as usize] = accepted;
        i += 1;
    }

    // Directory entries: one positional read per directory block, one owned
    // name buffer per entry.
    let mut dir_entries: Vec<Vec<(Vec<u8>, u32, u32)>> = vec![Vec::new(); inode_count as usize];
    let mut dirent_count: u64 = 0;
    let mut referenced = vec![0u32; inode_count as usize];
    let mut block_buf = [0u8; BLOCK_SIZE];
    for dir in 1..inode_count {
        if itypes[dir as usize] != TYPE_DIR {
            continue;
        }
        for ext in &extents[dir as usize] {
            for b in ext.start..ext.start + ext.count as u64 {
                read_exact_at(reader, b * BLOCK_SIZE as u64, &mut block_buf)?;
                match parse_dirent_block(&block_buf, dir) {
                    Err(reason) => diagnostics.push(Diagnostic::new(
                        ErrorCode::BlockBad,
                        dir,
                        b as u32,
                        reason,
                    )),
                    Ok(entries) => {
                        for entry in entries {
                            // Conservative reader: fetch the record header and then
                            // the name with a small positional read per entry, owning
                            // a fresh buffer for every name.
                            let name_at =
                                entry.name.as_ptr() as usize - block_buf.as_ptr() as usize;
                            let rec_off = name_at - 8;
                            let block_at = b * BLOCK_SIZE as u64;
                            let mut rec_hdr = [0u8; 8];
                            read_exact_at(reader, block_at + rec_off as u64, &mut rec_hdr)?;
                            let mut name = vec![0u8; entry.name.len()];
                            read_exact_at(reader, block_at + (rec_off + 8) as u64, &mut name)?;
                            if entry.child != 0 && (entry.child as usize) < inode_count as usize {
                                referenced[entry.child as usize] += 1;
                            }
                            dir_entries[dir as usize].push((name, entry.child, b as u32));
                            dirent_count += 1;
                        }
                    }
                }
            }
        }
    }

    for entries in dir_entries.iter_mut() {
        entries.sort_by_key(|(_, _, block)| *block);
    }

    // Breadth-first traversal from the root, stable queue order.
    let mut visited = vec![false; inode_count as usize];
    let mut queue: VecDeque<u32> = VecDeque::new();
    visited[sb.root_inode as usize] = true;
    queue.push_back(sb.root_inode);
    while let Some(dir) = queue.pop_front() {
        let mut seen: HashMap<&[u8], ()> = HashMap::new();
        let entries = &dir_entries[dir as usize];
        for (name, child, block) in entries {
            if let Some(reason) = name_problem(name) {
                diagnostics.push(Diagnostic::new(ErrorCode::NameInvalid, dir, *block, reason));
            }
            if seen.insert(name.as_slice(), ()).is_some() {
                diagnostics.push(Diagnostic::new(
                    ErrorCode::DirDupName,
                    dir,
                    *block,
                    format!("name={}", hex_name(name)),
                ));
            }
            let child = *child;
            if child == 0 || child >= inode_count {
                diagnostics.push(Diagnostic::new(
                    ErrorCode::DirentChild,
                    dir,
                    *block,
                    format!("child={child}"),
                ));
                continue;
            }
            let child_type = itypes[child as usize];
            if child_type == TYPE_DIR {
                if visited[child as usize] {
                    diagnostics.push(Diagnostic::new(
                        ErrorCode::DirCycle,
                        dir,
                        0,
                        format!("child={child}"),
                    ));
                } else {
                    visited[child as usize] = true;
                    queue.push_back(child);
                }
            } else {
                visited[child as usize] = true;
            }
        }
    }

    // Hard-link counts.
    for i in 1..inode_count {
        let itype = itypes[i as usize];
        if itype != TYPE_FILE && itype != TYPE_DIR {
            continue;
        }
        let mut expect = referenced[i as usize];
        if i == sb.root_inode {
            expect += 1;
        }
        if nlinks[i as usize] != expect {
            diagnostics.push(Diagnostic::new(
                ErrorCode::NlinkMismatch,
                i,
                0,
                format!("have={},expect={}", nlinks[i as usize], expect),
            ));
        }
    }

    // Unreachable allocated inodes.
    for i in 1..inode_count {
        let itype = itypes[i as usize];
        if (itype == TYPE_FILE || itype == TYPE_DIR) && !visited[i as usize] {
            diagnostics.push(Diagnostic::new(
                ErrorCode::UnreachableInode,
                i,
                0,
                format!("type={itype}"),
            ));
        }
    }

    // Bitmap consistency: metadata blocks must be allocated, data blocks are
    // allocated exactly when some inode owns them.
    for b in 0..total_blocks {
        let actual = (bitmap[b as usize / 8] >> (b % 8)) & 1 != 0;
        let expect = (b as u64) < data_start || owners.contains_key(&b);
        if expect && !actual {
            diagnostics.push(Diagnostic::new(ErrorCode::BitmapMismatch, 0, b, "missing"));
        } else if !expect && actual {
            diagnostics.push(Diagnostic::new(ErrorCode::BitmapMismatch, 0, b, "extra"));
        }
    }

    Ok(Report::new(
        total_blocks,
        inode_count,
        dirent_count,
        diagnostics,
    ))
}
