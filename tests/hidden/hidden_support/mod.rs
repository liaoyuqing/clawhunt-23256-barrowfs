//! Shared in-memory fixture builder for the hidden tests (never shipped to solvers).
#![allow(dead_code)]

use barrowfs::format::*;
use barrowfs::{check_image, ImageReader};

pub struct MemReader {
    pub data: Vec<u8>,
    pub reads: usize,
}

impl ImageReader for MemReader {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reads += 1;
        let off = offset as usize;
        if off >= self.data.len() {
            return Ok(0);
        }
        let n = buf.len().min(self.data.len() - off);
        buf[..n].copy_from_slice(&self.data[off..off + n]);
        Ok(n)
    }
}

pub fn check(data: &[u8]) -> Report {
    let mut reader = MemReader { data: data.to_vec(), reads: 0 };
    check_image(&mut reader).expect("fixture must have a valid superblock")
}

pub fn codes_of(report: &Report, code: ErrorCode) -> Vec<(u32, u32, String)> {
    report
        .diagnostics
        .iter()
        .filter(|d| d.code == code)
        .map(|d| (d.inode, d.block, d.detail.clone()))
        .collect()
}

pub fn has(report: &Report, code: ErrorCode) -> bool {
    report.diagnostics.iter().any(|d| d.code == code)
}

pub fn raw_dirent_block(owner: u32, entries: &[(u32, &[u8])]) -> [u8; BLOCK_SIZE] {
    let mut block = [0u8; BLOCK_SIZE];
    block[0..4].copy_from_slice(&DIRENT_MAGIC.to_le_bytes());
    block[4..8].copy_from_slice(&owner.to_le_bytes());
    let mut off = DIRENT_HEADER;
    let mut count = 0u16;
    for (child, name) in entries {
        let reclen = 8 + (name.len() + 3) / 4 * 4;
        assert!(off + reclen <= BLOCK_SIZE, "fixture entry does not fit");
        block[off..off + 4].copy_from_slice(&child.to_le_bytes());
        block[off + 4..off + 6].copy_from_slice(&(name.len() as u16).to_le_bytes());
        block[off + 6..off + 8].copy_from_slice(&(reclen as u16).to_le_bytes());
        block[off + 8..off + 8 + name.len()].copy_from_slice(name);
        off += reclen;
        count += 1;
    }
    block[8..10].copy_from_slice(&count.to_le_bytes());
    let crc = crc32c_parts(&[&block[0..12], &block[16..BLOCK_SIZE]]);
    block[12..16].copy_from_slice(&crc.to_le_bytes());
    block
}

pub struct DirSpec {
    pub inode: u32,
    pub entries: Vec<(u32, Vec<u8>)>,
}

pub struct FileSpec {
    pub inode: u32,
    pub extent_counts: Vec<u32>,
}

pub struct Builder {
    pub inode_count: u32,
    pub dirs: Vec<DirSpec>,
    pub files: Vec<FileSpec>,
    pub nlink_override: Vec<(u32, u32)>,
    pub tail_free: u32,
}

fn pack_chunks(entries: &[(u32, Vec<u8>)]) -> Vec<Vec<(u32, Vec<u8>)>> {
    let mut chunks: Vec<Vec<(u32, Vec<u8>)>> = Vec::new();
    let mut current: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut off = DIRENT_HEADER;
    for (child, name) in entries {
        let reclen = 8 + (name.len() + 3) / 4 * 4;
        if off + reclen > BLOCK_SIZE {
            chunks.push(std::mem::take(&mut current));
            off = DIRENT_HEADER;
        }
        current.push((*child, name.clone()));
        off += reclen;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

impl Builder {
    pub fn new(inode_count: u32) -> Builder {
        Builder {
            inode_count,
            dirs: Vec::new(),
            files: Vec::new(),
            nlink_override: Vec::new(),
            tail_free: 4,
        }
    }

    pub fn dir(&mut self, inode: u32, entries: Vec<(u32, Vec<u8>)>) -> &mut Builder {
        self.dirs.retain(|d| d.inode != inode);
        self.dirs.push(DirSpec { inode, entries });
        self
    }

    pub fn file(&mut self, inode: u32) -> &mut Builder {
        self.files.retain(|f| f.inode != inode);
        self.files.push(FileSpec { inode, extent_counts: Vec::new() });
        self
    }

    pub fn file_extents(&mut self, inode: u32, extent_counts: Vec<u32>) -> &mut Builder {
        self.files.retain(|f| f.inode != inode);
        self.files.push(FileSpec { inode, extent_counts });
        self
    }

    pub fn nlink(&mut self, inode: u32, nlink: u32) -> &mut Builder {
        self.nlink_override.push((inode, nlink));
        self
    }

    pub fn build(&self) -> Vec<u8> {
        let inode_count = self.inode_count;
        let inode_table_blocks = Superblock::required_inode_table_blocks(inode_count as u64);

        let mut dir_chunks: Vec<(u32, Vec<Vec<(u32, Vec<u8>)>>)> = Vec::new();
        let mut data_blocks = 0u64;
        for d in &self.dirs {
            let chunks = pack_chunks(&d.entries);
            data_blocks += chunks.len() as u64;
            dir_chunks.push((d.inode, chunks));
        }
        let file_blocks: u64 = self
            .files
            .iter()
            .map(|f| f.extent_counts.iter().map(|c| *c as u64).sum::<u64>())
            .sum();
        data_blocks += file_blocks;

        let mut bitmap_blocks = 1u64;
        let total_blocks;
        let data_start;
        loop {
            let inode_table_start = 1 + bitmap_blocks;
            let ds = inode_table_start + inode_table_blocks;
            let total = ds + data_blocks + self.tail_free as u64;
            let needed = Superblock::required_bitmap_blocks(total);
            if needed == bitmap_blocks {
                total_blocks = total;
                data_start = ds;
                break;
            }
            bitmap_blocks = needed;
        }

        let mut next = data_start;
        let mut dir_extents: Vec<(u32, Option<Extent>)> = Vec::new();
        let mut dir_blocks: Vec<(u32, Vec<Vec<(u32, Vec<u8>)>>, u32)> = Vec::new();
        for (inode, chunks) in dir_chunks {
            let count = chunks.len() as u32;
            let start = next;
            next += count as u64;
            let extent = if count > 0 {
                Some(Extent { start, count })
            } else {
                None
            };
            dir_extents.push((inode, extent));
            dir_blocks.push((inode, chunks, start as u32));
        }
        let mut file_extents: Vec<(u32, Vec<Extent>)> = Vec::new();
        for f in &self.files {
            let mut exts = Vec::new();
            for c in &f.extent_counts {
                exts.push(Extent { start: next, count: *c });
                next += *c as u64;
            }
            file_extents.push((f.inode, exts));
        }

        let mut image = vec![0u8; total_blocks as usize * BLOCK_SIZE];
        let sb = Superblock {
            version: FORMAT_VERSION,
            block_size: BLOCK_SIZE as u32,
            total_blocks,
            bitmap_start: 1,
            bitmap_blocks,
            inode_table_start: 1 + bitmap_blocks,
            inode_count: inode_count as u64,
            inode_table_blocks,
            root_inode: ROOT_INODE,
            flags: 1,
        };
        let mut block = [0u8; BLOCK_SIZE];
        encode_superblock(&mut block, &sb);
        image[0..BLOCK_SIZE].copy_from_slice(&block);

        // Bitmap: metadata, dir blocks and file blocks allocated; tail free.
        let allocated = data_start + data_blocks;
        for b in 0..allocated {
            image[BLOCK_SIZE + (b / 8) as usize] |= 1 << (b % 8);
        }

        // Reference counts for auto nlink.
        let mut refs = vec![0u32; inode_count as usize];
        for d in &self.dirs {
            for (child, _) in &d.entries {
                if (*child as usize) < refs.len() {
                    refs[*child as usize] += 1;
                }
            }
        }

        // Inodes.
        for i in 1..inode_count {
            let mut raw = [0u8; INODE_SIZE];
            if let Some((_, ext)) = dir_extents.iter().find(|(inode, _)| *inode == i) {
                let exts: Vec<Extent> = ext.iter().copied().collect();
                let mut nlink = if i == ROOT_INODE { refs[i as usize] + 1 } else { refs[i as usize] };
                if let Some((_, v)) = self.nlink_override.iter().find(|(inode, _)| *inode == i) {
                    nlink = *v;
                }
                encode_inode(&mut raw, TYPE_DIR, nlink, 0, &exts);
            } else if let Some((_, exts)) = file_extents.iter().find(|(inode, _)| *inode == i) {
                let mut nlink = refs[i as usize];
                if let Some((_, v)) = self.nlink_override.iter().find(|(inode, _)| *inode == i) {
                    nlink = *v;
                }
                encode_inode(&mut raw, TYPE_FILE, nlink, 0, exts);
            } else {
                continue;
            }
            let off = sb.inode_table_offset() as usize + i as usize * INODE_SIZE;
            image[off..off + INODE_SIZE].copy_from_slice(&raw);
        }

        // Directory blocks.
        for (inode, chunks, start) in &dir_blocks {
            for (k, chunk) in chunks.iter().enumerate() {
                let entries: Vec<(u32, &[u8])> =
                    chunk.iter().map(|(c, n)| (*c, n.as_slice())).collect();
                let blk = raw_dirent_block(*inode, &entries);
                let off = (*start as usize + k) * BLOCK_SIZE;
                image[off..off + BLOCK_SIZE].copy_from_slice(&blk);
            }
        }
        image
    }
}

pub fn sb_of(image: &[u8]) -> Superblock {
    parse_superblock(&image[..BLOCK_SIZE]).expect("fixture superblock")
}

pub fn inode_off(image: &[u8], inode: u32) -> usize {
    let sb = sb_of(image);
    (sb.inode_table_offset() + inode as u64 * INODE_SIZE as u64) as usize
}

pub fn read_inode(image: &[u8], inode: u32) -> Inode {
    decode_inode(&image[inode_off(image, inode)..inode_off(image, inode) + INODE_SIZE])
}

pub fn write_inode(image: &mut [u8], inode: u32, itype: u16, nlink: u32, extents: &[Extent]) {
    let off = inode_off(image, inode);
    let mut raw = [0u8; INODE_SIZE];
    encode_inode(&mut raw, itype, nlink, 0, extents);
    image[off..off + INODE_SIZE].copy_from_slice(&raw);
}

pub fn set_bitmap(image: &mut [u8], block: u32, set: bool) {
    let sb = sb_of(image);
    let byte = (sb.bitmap_start * BLOCK_SIZE as u64 + (block as u64) / 8) as usize;
    let mask = 1u8 << (block % 8);
    if set {
        image[byte] |= mask;
    } else {
        image[byte] &= !mask;
    }
}

pub fn dirent_block_bytes(image: &mut [u8], block: u32) -> &mut [u8] {
    let off = block as usize * BLOCK_SIZE;
    &mut image[off..off + BLOCK_SIZE]
}

/// Recompute a directory-entry block CRC after a test edited its bytes.
pub fn fix_dirent_crc(image: &mut [u8], block: u32) {
    let off = block as usize * BLOCK_SIZE;
    let crc = crc32c_parts(&[&image[off..off + 12], &image[off + 16..off + BLOCK_SIZE]]);
    image[off + 12..off + 16].copy_from_slice(&crc.to_le_bytes());
}

/// Write an inode whose extent count field claims `ext_count` entries.
pub fn write_inode_with_ext_count(
    image: &mut [u8],
    inode: u32,
    itype: u16,
    nlink: u32,
    extents: &[Extent],
    ext_count: u16,
) {
    let off = inode_off(image, inode);
    let mut raw = [0u8; INODE_SIZE];
    encode_inode(&mut raw, itype, nlink, 0, extents);
    raw[2..4].copy_from_slice(&ext_count.to_le_bytes());
    let crc = crc32c_parts(&[&raw[0..16], &raw[20..128]]);
    raw[16..20].copy_from_slice(&crc.to_le_bytes());
    image[off..off + INODE_SIZE].copy_from_slice(&raw);
}
