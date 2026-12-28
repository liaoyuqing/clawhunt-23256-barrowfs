//! Deterministic BarrowFS image generator used by the task harness.
//!
//! The benchmark presets are fixed by count, not by the seed: the seed only
//! changes the name prefix, so the checker sees the same shape every run.
//! Generated images are always valid (zero diagnostics) unless a test flips
//! bytes afterwards.

use crate::format::*;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Summary of one generated image.
#[derive(Clone, Debug)]
pub struct ImageSummary {
    pub preset: String,
    pub seed: u64,
    pub inode_count: u32,
    pub total_blocks: u32,
    pub dirent_count: u64,
    pub bytes: u64,
    pub crc32c: String,
}

const MIX_INODE_COUNT: u32 = 1_000_000;
const MIX_DIRS: u32 = 49_999;
const MIX_FILE_FIRST: u32 = 50_001;
const MIX_HEAVY_FILES: u32 = 100_004;
const MIX_TOTAL_LINKS: u64 = 2_950_001;
const MIX_BIG_LINKS: u64 = 400_016;

const SKEW_INODE_COUNT: u32 = 304_002;
const SKEW_CHAIN_DIRS: u32 = 4_000;
const SKEW_BIG_DIR: u32 = SKEW_CHAIN_DIRS + 1;
const SKEW_FILE_FIRST: u32 = 4_002;
const SKEW_HEAVY_FILES: u32 = 200_000;
const SKEW_LINKS: u64 = 500_000;

const TINY_INODE_COUNT: u32 = 64;
const TAIL_FREE_BLOCKS: u64 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Preset {
    Mixed,
    Skewed,
    Tiny,
}

fn parse_preset(name: &str) -> Result<Preset, String> {
    match name {
        "mixed" => Ok(Preset::Mixed),
        "skewed" => Ok(Preset::Skewed),
        "tiny" => Ok(Preset::Tiny),
        other => Err(format!("unknown preset: {other}")),
    }
}

fn tag(seed: u64) -> String {
    format!("{:04x}", seed & 0xffff)
}

fn dir_name(seed: u64, inode: u32) -> Vec<u8> {
    format!("d{}_{:08x}", tag(seed), inode).into_bytes()
}

fn link_name(seed: u64, prefix: char, k: u64) -> Vec<u8> {
    format!("{prefix}{}_{:08x}", tag(seed), k).into_bytes()
}

fn tiny_name(inode: u32) -> Vec<u8> {
    format!("f{:08x}", inode).into_bytes()
}

type EntryList = Vec<(u32, Vec<u8>)>;
type DirTable = Vec<(u32, EntryList)>;

fn tiny_entries() -> DirTable {
    let mut dirs: DirTable = Vec::new();
    let root = vec![(2, tiny_name(2)), (3, tiny_name(3))];
    dirs.push((1, root));
    let mut d2 = vec![(4, tiny_name(4))];
    for f in 5..=20u32 {
        d2.push((f, tiny_name(f)));
    }
    dirs.push((2, d2));
    let mut d3 = Vec::new();
    for f in 21..=40u32 {
        d3.push((f, tiny_name(f)));
    }
    // Same names as in directory 2: legal hard links, and a cross-directory
    // duplicate-name case that must not be reported as DIR_DUP_NAME.
    for f in 5..=7u32 {
        d3.push((f, tiny_name(f)));
    }
    dirs.push((3, d3));
    let mut d4 = Vec::new();
    for f in 41..=63u32 {
        d4.push((f, tiny_name(f)));
    }
    dirs.push((4, d4));
    dirs
}

fn is_dir(p: Preset, inode: u32) -> bool {
    match p {
        Preset::Mixed => (1..=1 + MIX_DIRS).contains(&inode),
        Preset::Skewed => (1..=SKEW_BIG_DIR).contains(&inode),
        Preset::Tiny => (1..=4).contains(&inode),
    }
}

fn inode_count_of(p: Preset) -> u32 {
    match p {
        Preset::Mixed => MIX_INODE_COUNT,
        Preset::Skewed => SKEW_INODE_COUNT,
        Preset::Tiny => TINY_INODE_COUNT,
    }
}

fn hash_prefix(p: Preset) -> char {
    match p {
        Preset::Mixed => 's',
        Preset::Skewed => 'h',
        Preset::Tiny => 'f',
    }
}

fn dir_entries(p: Preset, seed: u64, inode: u32) -> Vec<(u32, Vec<u8>)> {
    match p {
        Preset::Tiny => {
            for (dir, entries) in tiny_entries() {
                if dir == inode {
                    return entries;
                }
            }
            Vec::new()
        }
        Preset::Mixed => {
            let mut out = Vec::new();
            if inode == 1 {
                out.push((2, dir_name(seed, 2)));
            } else {
                let pi = (inode - 2) as u64;
                let first = 8 * pi + 1;
                let last = 8 * pi + 8;
                let mut j = first;
                while j <= last && j < MIX_DIRS as u64 {
                    let child = 2 + j as u32;
                    out.push((child, dir_name(seed, child)));
                    j += 1;
                }
            }
            let slot = (inode - 1) as u64;
            let mut k = slot;
            while k < MIX_TOTAL_LINKS {
                let file = if k < MIX_BIG_LINKS {
                    MIX_FILE_FIRST + (k / 4) as u32
                } else {
                    MIX_FILE_FIRST + MIX_HEAVY_FILES + ((k - MIX_BIG_LINKS) / 3) as u32
                };
                out.push((file, link_name(seed, hash_prefix(p), k)));
                k += 50_000;
            }
            out
        }
        Preset::Skewed => {
            let mut out = Vec::new();
            if inode == 1 {
                out.push((2, dir_name(seed, 2)));
            } else if inode < SKEW_BIG_DIR {
                out.push((inode + 1, dir_name(seed, inode + 1)));
            } else if inode == SKEW_BIG_DIR {
                let mut k = 0u64;
                while k < SKEW_LINKS {
                    let file = if k < 2 * SKEW_HEAVY_FILES as u64 {
                        SKEW_FILE_FIRST + (k / 2) as u32
                    } else {
                        SKEW_FILE_FIRST
                            + SKEW_HEAVY_FILES
                            + (k - 2 * SKEW_HEAVY_FILES as u64) as u32
                    };
                    out.push((file, link_name(seed, hash_prefix(p), k)));
                    k += 1;
                }
            }
            out
        }
    }
}

fn dir_entry_count(p: Preset, inode: u32) -> u64 {
    match p {
        Preset::Tiny => tiny_entries()
            .into_iter()
            .find(|(dir, _)| *dir == inode)
            .map(|(_, entries)| entries.len() as u64)
            .unwrap_or(0),
        Preset::Mixed => {
            let mut count = if inode == 1 {
                1
            } else {
                let pi = (inode - 2) as u64;
                let first = 8 * pi + 1;
                let last = (8 * pi + 8).min(MIX_DIRS as u64 - 1);
                if last >= first {
                    last - first + 1
                } else {
                    0
                }
            };
            let slot = (inode - 1) as u64;
            if slot < MIX_TOTAL_LINKS {
                count += (MIX_TOTAL_LINKS - 1 - slot) / 50_000 + 1;
            }
            count
        }
        Preset::Skewed => {
            if inode < SKEW_BIG_DIR {
                1
            } else {
                SKEW_LINKS
            }
        }
    }
}

fn file_nlink(p: Preset, inode: u32) -> u32 {
    match p {
        Preset::Mixed => {
            let j = inode - MIX_FILE_FIRST;
            if j < MIX_HEAVY_FILES {
                4
            } else {
                3
            }
        }
        Preset::Skewed => {
            let j = inode - SKEW_FILE_FIRST;
            if j < SKEW_HEAVY_FILES {
                2
            } else {
                1
            }
        }
        Preset::Tiny => {
            if (5..=7).contains(&inode) {
                2
            } else {
                1
            }
        }
    }
}

fn inode_nlink(p: Preset, inode: u32) -> u32 {
    if is_dir(p, inode) {
        1
    } else {
        file_nlink(p, inode)
    }
}

fn name_len_of(p: Preset) -> usize {
    match p {
        Preset::Tiny => 9,
        _ => 14,
    }
}

fn entries_per_block(p: Preset) -> u64 {
    ((BLOCK_SIZE - DIRENT_HEADER) / dirent_record_len(name_len_of(p))) as u64
}

fn round_blocks(count: u64, per_block: u64) -> u64 {
    if count == 0 {
        0
    } else {
        count.div_ceil(per_block)
    }
}

struct Writer {
    out: BufWriter<File>,
    crc_state: u32,
    bytes: u64,
}

impl Writer {
    fn write_block(&mut self, block: &[u8]) -> Result<(), String> {
        self.crc_state = crc32c_update(self.crc_state, block);
        self.bytes += block.len() as u64;
        self.out.write_all(block).map_err(|e| e.to_string())
    }
    fn finish(mut self) -> Result<(u64, String), String> {
        self.out.flush().map_err(|e| e.to_string())?;
        let crc = self.crc_state ^ 0xFFFF_FFFF;
        Ok((self.bytes, format!("{crc:08x}")))
    }
}

/// Generate one image at `path`. Deterministic for a given preset and seed.
pub fn generate(preset: &str, seed: u64, path: &Path) -> Result<ImageSummary, String> {
    let p = parse_preset(preset)?;
    let inode_count = inode_count_of(p);
    let inode_table_blocks = Superblock::required_inode_table_blocks(inode_count as u64);
    let epb = entries_per_block(p);

    let mut entry_counts = vec![0u64; inode_count as usize];
    let mut dir_blocks = vec![0u64; inode_count as usize];
    let mut data_blocks = 0u64;
    let mut dirent_count = 0u64;
    for inode in 1..inode_count {
        if is_dir(p, inode) {
            let ec = dir_entry_count(p, inode);
            let db = round_blocks(ec, epb);
            entry_counts[inode as usize] = ec;
            dir_blocks[inode as usize] = db;
            data_blocks += db;
            dirent_count += ec;
        }
    }

    // Solve the metadata sizes: bitmap_blocks depends on total_blocks.
    let mut bitmap_blocks = 1u64;
    let mut total_blocks;
    let data_start;
    loop {
        let inode_table_start = 1 + bitmap_blocks;
        let ds = inode_table_start + inode_table_blocks;
        total_blocks = ds + data_blocks + TAIL_FREE_BLOCKS;
        let needed = Superblock::required_bitmap_blocks(total_blocks);
        if needed == bitmap_blocks {
            data_start = ds;
            break;
        }
        bitmap_blocks = needed;
    }
    if total_blocks > u32::MAX as u64 {
        return Err("image too large for 32-bit block numbers".into());
    }
    let bitmap_start = 1u64;
    let inode_table_start = 1 + bitmap_blocks;

    // Assign contiguous dirent blocks to directories in inode order.
    let mut dir_start = vec![0u64; inode_count as usize];
    let mut next = data_start;
    for inode in 1..inode_count {
        if dir_blocks[inode as usize] > 0 {
            dir_start[inode as usize] = next;
            next += dir_blocks[inode as usize];
        }
    }

    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut w = Writer {
        out: BufWriter::with_capacity(1 << 20, file),
        crc_state: 0xFFFF_FFFF,
        bytes: 0,
    };

    // Superblock.
    let sb = Superblock {
        version: FORMAT_VERSION,
        block_size: BLOCK_SIZE as u32,
        total_blocks,
        bitmap_start,
        bitmap_blocks,
        inode_table_start,
        inode_count: inode_count as u64,
        inode_table_blocks,
        root_inode: ROOT_INODE,
        flags: 1,
    };
    let mut block = [0u8; BLOCK_SIZE];
    encode_superblock(&mut block, &sb);
    w.write_block(&block)?;

    // Bitmap: blocks 0..data_start+data_blocks are allocated; the tail is free.
    let allocated = data_start + data_blocks;
    let mut bitmap = vec![0u8; bitmap_blocks as usize * BLOCK_SIZE];
    for b in 0..allocated {
        bitmap[(b / 8) as usize] |= 1 << (b % 8);
    }
    for chunk in bitmap.chunks(BLOCK_SIZE) {
        w.write_block(chunk)?;
    }

    // Inode table.
    for ib in 0..inode_table_blocks {
        let mut block = [0u8; BLOCK_SIZE];
        for slot in 0..INODES_PER_BLOCK {
            let inode = ib * INODES_PER_BLOCK as u64 + slot as u64;
            if inode == 0 || inode >= inode_count as u64 {
                continue;
            }
            let inode = inode as u32;
            let mut raw = [0u8; INODE_SIZE];
            if is_dir(p, inode) {
                let mut exts = Vec::new();
                if dir_blocks[inode as usize] > 0 {
                    exts.push(Extent {
                        start: dir_start[inode as usize],
                        count: dir_blocks[inode as usize] as u32,
                    });
                }
                encode_inode(
                    &mut raw,
                    TYPE_DIR,
                    inode_nlink(p, inode),
                    entry_counts[inode as usize],
                    &exts,
                );
            } else {
                encode_inode(&mut raw, TYPE_FILE, inode_nlink(p, inode), 0, &[]);
            }
            block[slot * INODE_SIZE..(slot + 1) * INODE_SIZE].copy_from_slice(&raw);
        }
        w.write_block(&block)?;
    }

    // Directory-entry blocks.
    for inode in 1..inode_count {
        if !is_dir(p, inode) {
            continue;
        }
        let entries = dir_entries(p, seed, inode);
        if entries.len() as u64 != entry_counts[inode as usize] {
            return Err(format!(
                "internal entry count mismatch for inode {inode}: {} vs {}",
                entries.len(),
                entry_counts[inode as usize]
            ));
        }
        let want_blocks = dir_blocks[inode as usize];
        let mut written = 0u64;
        for chunk in entries.chunks(epb as usize) {
            let refs: Vec<(u32, &[u8])> = chunk.iter().map(|(c, n)| (*c, n.as_slice())).collect();
            let mut block = [0u8; BLOCK_SIZE];
            encode_dirent_block(&mut block, inode, &refs)?;
            w.write_block(&block)?;
            written += 1;
        }
        if written != want_blocks {
            return Err(format!(
                "internal block count mismatch for inode {inode}: {written} vs {want_blocks}"
            ));
        }
    }

    let (bytes, crc) = w.finish()?;
    Ok(ImageSummary {
        preset: preset.to_string(),
        seed,
        inode_count,
        total_blocks: total_blocks as u32,
        dirent_count,
        bytes,
        crc32c: crc,
    })
}

/// Preset names accepted by the generator.
pub fn presets() -> [&'static str; 3] {
    ["mixed", "skewed", "tiny"]
}
