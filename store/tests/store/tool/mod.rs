// SPDX-License-Identifier: GPL-3.0-or-later

//! A small second implementation of the disk format. It follows
//! docs/specs/milestone-1.md, section "Disk format", and uses nothing from the
//! library. Thus an error in the library cannot hide an error on the disk.

use std::sync::LazyLock;

pub(crate) mod check;
pub(crate) mod write;

pub(crate) const BLOCK: usize = 4096;
/// The two places of the header. Each one has two blocks.
pub(crate) const HEADERS: [[u64; 2]; 2] = [[0, 1], [256, 257]];

/// The sizes in the header, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) node: u32,
    pub(crate) pointer_block: u32,
    pub(crate) version: u32,
    pub(crate) counter_block: u32,
    pub(crate) index_block: u32,
    pub(crate) inline: u32,
}

/// The sizes that a store in real use has.
pub(crate) const FULL: Layout = Layout {
    node: 4096,
    pointer_block: 341,
    version: 32,
    counter_block: 1024,
    index_block: 256,
    inline: 1024,
};

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut value = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                value >> 1 ^ 0x82f6_3b78
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[byte] = value;
        byte += 1;
    }
    table
};

/// Two bytes at a time: a table with the checksum of each pair.
static PAIRS: LazyLock<Vec<u32>> = LazyLock::new(|| {
    let next = |sum: u32| sum >> 8 ^ TABLE[usize::from(sum as u8)];
    (0..1 << 16).map(|pair| next(next(pair))).collect()
});

/// CRC-32C.
pub(crate) fn checksum(data: &[u8]) -> u32 {
    let (pairs, rest) = data.as_chunks();
    let table = PAIRS.as_slice();
    let sum = pairs.iter().fold(!0, |sum: u32, pair| {
        sum >> 16 ^ table[usize::from(sum as u16 ^ u16::from_le_bytes(*pair))]
    });
    !rest.iter().fold(sum, |sum, byte| {
        sum >> 8 ^ TABLE[usize::from(sum as u8 ^ byte)]
    })
}

pub(crate) fn u16_at(data: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes(data[at..at + 2].try_into().unwrap()))
}

pub(crate) fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub(crate) fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

/// A number in a key: the high byte is the first one.
pub(crate) fn key_u32(key: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(key[at..at + 4].try_into().unwrap())
}

pub(crate) fn key_u64(key: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(key[at..at + 8].try_into().unwrap())
}
