//! Fixed BarrowFS on-disk format, public result types and canonical report encoding.
//!
//! Layout (all integers little-endian):
//!
//! `text
//! block 0                    superblock (4 KiB, CRC32C over bytes 0..72)
//! blocks 1..1+bitmap_blocks  allocation bitmap, one bit per block, LSB first
//! inode_table_start..        fixed 128-byte inodes, 32 per block
//! data_start..               data blocks: directory-entry blocks and file extents
//! `
//!
//! Directory entries live in 4 KiB blocks whose 16-byte header carries magic,
//! owning directory inode, entry count and a CRC32C over bytes 0..12 plus 16..4096.
//! Every inode carries its own CRC32C over bytes 0..16 and 20..128.

use std::fmt;
use std::io;

pub const BLOCK_SIZE: usize = 4096;
pub const INODE_SIZE: usize = 128;
pub const INODES_PER_BLOCK: usize = BLOCK_SIZE / INODE_SIZE;
pub const MAX_EXTENTS: usize = 6;
pub const MAX_NAME: usize = 255;
pub const SUPERBLOCK_MAGIC: &[u8; 8] = b"BARROWFS";
pub const FORMAT_VERSION: u32 = 1;
pub const DIRENT_MAGIC: u32 = 0x4246_5344;
pub const DIRENT_HEADER: usize = 16;
pub const BITMAP_BITS_PER_BLOCK: u64 = (BLOCK_SIZE as u64) * 8;
pub const ROOT_INODE: u32 = 1;

// Inode types.
pub const TYPE_FREE: u16 = 0;
pub const TYPE_FILE: u16 = 1;
pub const TYPE_DIR: u16 = 2;

const CRC32C_POLY: u32 = 0x82F6_3B78;

/// CRC32C (Castagnoli) slicing-by-8 tables, built once.
pub fn crc32c_table() -> &'static [[u32; 256]; 8] {
    static TABLE: std::sync::OnceLock<[[u32; 256]; 8]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [[0u32; 256]; 8];
        for (i, slot) in table[0].iter_mut().enumerate() {
            let mut crc = i as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ CRC32C_POLY
                } else {
                    crc >> 1
                };
            }
            *slot = crc;
        }
        for k in 1..8 {
            for i in 0..256 {
                let prev = table[k - 1][i];
                table[k][i] = (prev >> 8) ^ table[0][(prev & 0xFF) as usize];
            }
        }
        table
    })
}

/// Continue a raw (pre/post-conditioned) CRC32C state over `data`.
pub fn crc32c_update(mut state: u32, data: &[u8]) -> u32 {
    let t = crc32c_table();
    let mut chunks = data.chunks_exact(8);
    for c in &mut chunks {
        let lo = u32::from_le_bytes([c[0], c[1], c[2], c[3]]) ^ state;
        let hi = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
        state = t[7][(lo & 0xFF) as usize]
            ^ t[6][((lo >> 8) & 0xFF) as usize]
            ^ t[5][((lo >> 16) & 0xFF) as usize]
            ^ t[4][((lo >> 24) & 0xFF) as usize]
            ^ t[3][(hi & 0xFF) as usize]
            ^ t[2][((hi >> 8) & 0xFF) as usize]
            ^ t[1][((hi >> 16) & 0xFF) as usize]
            ^ t[0][((hi >> 24) & 0xFF) as usize];
    }
    for &byte in chunks.remainder() {
        state = t[0][((state ^ byte as u32) & 0xFF) as usize] ^ (state >> 8);
    }
    state
}

/// CRC32C of a byte slice.
pub fn crc32c(data: &[u8]) -> u32 {
    crc32c_update(0xFFFF_FFFF, data) ^ 0xFFFF_FFFF
}

/// CRC32C over several disjoint byte slices, in order.
pub fn crc32c_parts(parts: &[&[u8]]) -> u32 {
    let mut state = 0xFFFF_FFFFu32;
    for part in parts {
        state = crc32c_update(state, part);
    }
    state ^ 0xFFFF_FFFF
}

fn u16le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}
fn u32le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}
fn u64le(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}
fn put_u16le(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32le(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u64le(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

/// Fatal errors: the image cannot even be interpreted.
#[derive(Debug)]
pub enum FsError {
    Io(io::Error),
    Superblock(&'static str),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FsError::Io(err) => write!(f, "io error: {err}"),
            FsError::Superblock(why) => write!(f, "invalid superblock: {why}"),
        }
    }
}

impl std::error::Error for FsError {}

impl From<io::Error> for FsError {
    fn from(err: io::Error) -> Self {
        FsError::Io(err)
    }
}

/// Parsed superblock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Superblock {
    pub version: u32,
    pub block_size: u32,
    pub total_blocks: u64,
    pub bitmap_start: u64,
    pub bitmap_blocks: u64,
    pub inode_table_start: u64,
    pub inode_count: u64,
    pub inode_table_blocks: u64,
    pub root_inode: u32,
    pub flags: u32,
}

impl Superblock {
    /// First data block.
    pub fn data_start(&self) -> u64 {
        self.inode_table_start + self.inode_table_blocks
    }
    /// Byte offset of the inode table.
    pub fn inode_table_offset(&self) -> u64 {
        self.inode_table_start * BLOCK_SIZE as u64
    }
    /// Number of blocks in the bitmap covering `total_blocks`.
    pub fn required_bitmap_blocks(total_blocks: u64) -> u64 {
        total_blocks.div_ceil(BITMAP_BITS_PER_BLOCK)
    }
    /// Number of inode-table blocks needed for `inode_count` inodes.
    pub fn required_inode_table_blocks(inode_count: u64) -> u64 {
        (inode_count * INODE_SIZE as u64).div_ceil(BLOCK_SIZE as u64)
    }
}

/// Decode and validate the superblock. Fatal on any structural inconsistency.
pub fn parse_superblock(block: &[u8]) -> Result<Superblock, FsError> {
    if block.len() < BLOCK_SIZE {
        return Err(FsError::Superblock("short block"));
    }
    if &block[0..8] != SUPERBLOCK_MAGIC {
        return Err(FsError::Superblock("magic"));
    }
    let stored_crc = u32le(block, 72);
    if crc32c(&block[0..72]) != stored_crc {
        return Err(FsError::Superblock("crc"));
    }
    let version = u32le(block, 8);
    let block_size = u32le(block, 12);
    if version != FORMAT_VERSION {
        return Err(FsError::Superblock("version"));
    }
    if block_size != BLOCK_SIZE as u32 {
        return Err(FsError::Superblock("block_size"));
    }
    let sb = Superblock {
        version,
        block_size,
        total_blocks: u64le(block, 16),
        bitmap_start: u64le(block, 24),
        bitmap_blocks: u64le(block, 32),
        inode_table_start: u64le(block, 40),
        inode_count: u64le(block, 48),
        inode_table_blocks: u64le(block, 56),
        root_inode: u32le(block, 64),
        flags: u32le(block, 68),
    };
    if sb.total_blocks == 0 || sb.total_blocks > u32::MAX as u64 {
        return Err(FsError::Superblock("total_blocks"));
    }
    if sb.inode_count < 2 || sb.inode_count > u32::MAX as u64 {
        return Err(FsError::Superblock("inode_count"));
    }
    if sb.bitmap_start != 1 {
        return Err(FsError::Superblock("bitmap_start"));
    }
    if sb.bitmap_blocks != Superblock::required_bitmap_blocks(sb.total_blocks) {
        return Err(FsError::Superblock("bitmap_blocks"));
    }
    if sb.inode_table_start != 1 + sb.bitmap_blocks {
        return Err(FsError::Superblock("inode_table_start"));
    }
    if sb.inode_table_blocks != Superblock::required_inode_table_blocks(sb.inode_count) {
        return Err(FsError::Superblock("inode_table_blocks"));
    }
    if sb.data_start() > sb.total_blocks {
        return Err(FsError::Superblock("data_start"));
    }
    if sb.root_inode == 0 || sb.root_inode as u64 >= sb.inode_count {
        return Err(FsError::Superblock("root_inode"));
    }
    Ok(sb)
}

/// Encode a superblock into a zeroed 4 KiB block.
pub fn encode_superblock(block: &mut [u8; BLOCK_SIZE], sb: &Superblock) {
    block.fill(0);
    block[0..8].copy_from_slice(SUPERBLOCK_MAGIC);
    put_u32le(block, 8, sb.version);
    put_u32le(block, 12, sb.block_size);
    put_u64le(block, 16, sb.total_blocks);
    put_u64le(block, 24, sb.bitmap_start);
    put_u64le(block, 32, sb.bitmap_blocks);
    put_u64le(block, 40, sb.inode_table_start);
    put_u64le(block, 48, sb.inode_count);
    put_u64le(block, 56, sb.inode_table_blocks);
    put_u32le(block, 64, sb.root_inode);
    put_u32le(block, 68, sb.flags);
    let crc = crc32c(&block[0..72]);
    put_u32le(block, 72, crc);
}

/// One extent: `count` consecutive blocks starting at `start`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    pub start: u64,
    pub count: u32,
}

/// Decoded inode slot.
#[derive(Clone, Debug)]
pub struct Inode {
    pub itype: u16,
    pub ext_count: u16,
    pub nlink: u32,
    pub size: u64,
    pub crc_ok: bool,
    pub extents: [Extent; MAX_EXTENTS],
}

impl Default for Inode {
    fn default() -> Self {
        Inode {
            itype: 0,
            ext_count: 0,
            nlink: 0,
            size: 0,
            crc_ok: true,
            extents: [Extent::default(); MAX_EXTENTS],
        }
    }
}

/// Decode one 128-byte inode slot and verify its CRC32C.
pub fn decode_inode(raw: &[u8]) -> Inode {
    let itype = u16le(raw, 0);
    let ext_count = u16le(raw, 2);
    let nlink = u32le(raw, 4);
    let size = u64le(raw, 8);
    let stored_crc = u32le(raw, 16);
    let crc_ok = crc32c_parts(&[&raw[0..16], &raw[20..128]]) == stored_crc;
    let mut extents = [Extent::default(); MAX_EXTENTS];
    for (i, slot) in extents.iter_mut().enumerate() {
        let base = 24 + i * 16;
        slot.start = u64le(raw, base);
        slot.count = u32le(raw, base + 8);
    }
    Inode {
        itype,
        ext_count,
        nlink,
        size,
        crc_ok,
        extents,
    }
}

/// Encode one 128-byte inode slot with a valid CRC32C.
pub fn encode_inode(
    raw: &mut [u8; INODE_SIZE],
    itype: u16,
    nlink: u32,
    size: u64,
    extents: &[Extent],
) {
    raw.fill(0);
    put_u16le(raw, 0, itype);
    put_u16le(raw, 2, extents.len().min(MAX_EXTENTS) as u16);
    put_u32le(raw, 4, nlink);
    put_u64le(raw, 8, size);
    for (i, ext) in extents.iter().take(MAX_EXTENTS).enumerate() {
        let base = 24 + i * 16;
        put_u64le(raw, base, ext.start);
        put_u32le(raw, base + 8, ext.count);
    }
    let crc = crc32c_parts(&[&raw[0..16], &raw[20..128]]);
    put_u32le(raw, 16, crc);
}

/// One live directory entry borrowed from a decoded block.
#[derive(Clone, Copy, Debug)]
pub struct RawEntry<'a> {
    pub child: u32,
    pub name: &'a [u8],
}

/// Decode and checksum one directory-entry block.
///
/// Returns `Err(reason)` for a bad magic, wrong owner, bad CRC32C or a layout
/// violation; in that case no entry from the block may be trusted.
pub fn parse_dirent_block(
    block: &[u8],
    expected_owner: u32,
) -> Result<Vec<RawEntry<'_>>, &'static str> {
    if block.len() < BLOCK_SIZE {
        return Err("layout");
    }
    let magic = u32le(block, 0);
    let owner = u32le(block, 4);
    let stored_crc = u32le(block, 12);
    if magic != DIRENT_MAGIC {
        return Err("magic");
    }
    if owner != expected_owner {
        return Err("owner");
    }
    if crc32c_parts(&[&block[0..12], &block[16..BLOCK_SIZE]]) != stored_crc {
        return Err("crc");
    }
    let mut entries = Vec::new();
    let mut off = DIRENT_HEADER;
    while off < BLOCK_SIZE {
        if off + 8 > BLOCK_SIZE {
            return Err("layout");
        }
        let child = u32le(block, off);
        let name_len = u16le(block, off + 4) as usize;
        let reclen = u16le(block, off + 6) as usize;
        if reclen == 0 {
            break;
        }
        if reclen < 8 || reclen % 4 != 0 || off + reclen > BLOCK_SIZE || 8 + name_len > reclen {
            return Err("layout");
        }
        if child != 0 {
            entries.push(RawEntry {
                child,
                name: &block[off + 8..off + 8 + name_len],
            });
        }
        off += reclen;
    }
    Ok(entries)
}

/// Encode one directory-entry block. Returns the number of entries written.
/// Fails with `layout` if the entries do not fit in a single block.
pub fn encode_dirent_block(
    block: &mut [u8; BLOCK_SIZE],
    owner: u32,
    entries: &[(u32, &[u8])],
) -> Result<usize, &'static str> {
    block.fill(0);
    put_u32le(block, 0, DIRENT_MAGIC);
    put_u32le(block, 4, owner);
    put_u16le(block, 8, 0);
    put_u16le(block, 10, 0);
    let mut off = DIRENT_HEADER;
    for (child, name) in entries {
        if name.is_empty() || name.len() > MAX_NAME {
            return Err("name");
        }
        let reclen = 8 + (name.len() + 3) / 4 * 4;
        if off + reclen > BLOCK_SIZE {
            return Err("layout");
        }
        put_u32le(block, off, *child);
        put_u16le(block, off + 4, name.len() as u16);
        put_u16le(block, off + 6, reclen as u16);
        block[off + 8..off + 8 + name.len()].copy_from_slice(name);
        off += reclen;
    }
    put_u16le(block, 8, entries.len() as u16);
    let crc = crc32c_parts(&[&block[0..12], &block[16..BLOCK_SIZE]]);
    put_u32le(block, 12, crc);
    Ok(entries.len())
}

/// Number of bytes a directory entry with a name of `name_len` bytes occupies.
pub fn dirent_record_len(name_len: usize) -> usize {
    8 + (name_len + 3) / 4 * 4
}

/// A single fsck diagnostic. Ordering is defined by the field order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ErrorCode {
    InodeChecksum,
    InodeType,
    NameInvalid,
    DirDupName,
    NlinkMismatch,
    DirentChild,
    ExtentRange,
    ExtentOverlap,
    BlockDupOwner,
    DirCycle,
    UnreachableInode,
    BitmapMismatch,
    BlockBad,
}

impl ErrorCode {
    /// Stable wire code.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InodeChecksum => "E1001",
            ErrorCode::InodeType => "E1002",
            ErrorCode::NameInvalid => "E2001",
            ErrorCode::DirDupName => "E2002",
            ErrorCode::NlinkMismatch => "E2003",
            ErrorCode::DirentChild => "E2004",
            ErrorCode::ExtentRange => "E3001",
            ErrorCode::ExtentOverlap => "E3002",
            ErrorCode::BlockDupOwner => "E3003",
            ErrorCode::DirCycle => "E4001",
            ErrorCode::UnreachableInode => "E4002",
            ErrorCode::BitmapMismatch => "E5001",
            ErrorCode::BlockBad => "E5002",
        }
    }

    /// Human-readable name used in the rubric and instruction.
    pub fn name(self) -> &'static str {
        match self {
            ErrorCode::InodeChecksum => "INODE_CHECKSUM",
            ErrorCode::InodeType => "INODE_TYPE",
            ErrorCode::NameInvalid => "NAME_INVALID",
            ErrorCode::DirDupName => "DIR_DUP_NAME",
            ErrorCode::NlinkMismatch => "NLINK_MISMATCH",
            ErrorCode::DirentChild => "DIRENT_CHILD",
            ErrorCode::ExtentRange => "EXTENT_RANGE",
            ErrorCode::ExtentOverlap => "EXTENT_OVERLAP",
            ErrorCode::BlockDupOwner => "BLOCK_DUP_OWNER",
            ErrorCode::DirCycle => "DIR_CYCLE",
            ErrorCode::UnreachableInode => "UNREACHABLE_INODE",
            ErrorCode::BitmapMismatch => "BITMAP_MISMATCH",
            ErrorCode::BlockBad => "BLOCK_BAD",
        }
    }

    /// Repair action suggested for a diagnostic with the given detail.
    pub fn repair_action(self, detail: &str) -> &'static str {
        match self {
            ErrorCode::InodeChecksum => "quarantine_inode",
            ErrorCode::InodeType => "quarantine_inode",
            ErrorCode::NameInvalid => "remove_dirent",
            ErrorCode::DirDupName => "remove_dirent",
            ErrorCode::NlinkMismatch => "set_nlink",
            ErrorCode::DirentChild => "remove_dirent",
            ErrorCode::ExtentRange => "truncate_extent",
            ErrorCode::ExtentOverlap => "truncate_extent",
            ErrorCode::BlockDupOwner => "dedupe_block",
            ErrorCode::DirCycle => "remove_dirent",
            ErrorCode::UnreachableInode => "link_or_free_inode",
            ErrorCode::BitmapMismatch => {
                if detail == "missing" {
                    "set_bitmap"
                } else {
                    "clear_bitmap"
                }
            }
            ErrorCode::BlockBad => "rebuild_dirent_block",
        }
    }
}

/// One diagnostic row. `detail` never contains whitespace.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Diagnostic {
    pub code: ErrorCode,
    pub inode: u32,
    pub block: u32,
    pub detail: String,
}

impl Diagnostic {
    pub fn new(code: ErrorCode, inode: u32, block: u32, detail: impl Into<String>) -> Self {
        Diagnostic {
            code,
            inode,
            block,
            detail: detail.into(),
        }
    }
}

/// Canonical fsck report: diagnostics sorted, deduplicated and numbered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub total_blocks: u32,
    pub inode_count: u32,
    pub dirent_count: u64,
    pub diagnostics: Vec<Diagnostic>,
}

impl Report {
    /// Sort and deduplicate diagnostics, producing the canonical report.
    pub fn new(
        total_blocks: u32,
        inode_count: u32,
        dirent_count: u64,
        mut diagnostics: Vec<Diagnostic>,
    ) -> Report {
        diagnostics.sort();
        diagnostics.dedup();
        Report {
            total_blocks,
            inode_count,
            dirent_count,
            diagnostics,
        }
    }

    /// Count diagnostics of one code.
    pub fn count(&self, code: ErrorCode) -> usize {
        self.diagnostics.iter().filter(|d| d.code == code).count()
    }

    /// Byte-level canonical encoding. Identical inputs must produce identical bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        out.push_str("BARROWFS-FSCK-REPORT v1\n");
        out.push_str(&format!(
            "blocks {} inodes {} dirents {}\n",
            self.total_blocks, self.inode_count, self.dirent_count
        ));
        out.push_str(&format!("diagnostics {}\n", self.diagnostics.len()));
        for (i, d) in self.diagnostics.iter().enumerate() {
            out.push_str(&format!(
                "D{:04} {} inode={} block={} detail={}\n",
                i + 1,
                d.code.as_str(),
                d.inode,
                d.block,
                d.detail
            ));
        }
        out.push_str(&format!("repair {}\n", self.diagnostics.len()));
        for (i, d) in self.diagnostics.iter().enumerate() {
            out.push_str(&format!(
                "R{:04} D{:04} {}\n",
                i + 1,
                i + 1,
                d.code.repair_action(&d.detail)
            ));
        }
        out.into_bytes()
    }
}
