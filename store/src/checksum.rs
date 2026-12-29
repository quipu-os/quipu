// SPDX-License-Identifier: GPL-3.0-or-later

//! CRC-32C, the checksum of each block.

/// The polynomial of CRC-32C, with the bits in reverse order.
const POLYNOMIAL: u32 = 0x82f6_3b78;

/// Table `n` has the checksum of each byte that `n` zero bytes follow. Thus the
/// function below does eight bytes in one step.
static TABLES: [[u32; 256]; 8] = tables();

#[expect(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    reason = "this runs only in the compiler, which stops at an overflow or a wrong index"
)]
const fn tables() -> [[u32; 256]; 8] {
    let mut tables = [[0; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let mut value = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                (value >> 1) ^ POLYNOMIAL
            } else {
                value >> 1
            };
            bit += 1;
        }
        tables[0][byte] = value;
        byte += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut byte = 0;
        while byte < 256 {
            let before = tables[table - 1][byte];
            tables[table][byte] = (before >> 8) ^ tables[0][(before & 0xff) as usize];
            byte += 1;
        }
        table += 1;
    }
    tables
}

/// Returns the CRC-32C of `data`.
pub(crate) fn crc32c(data: &[u8]) -> u32 {
    let at = |table: &[u32; 256], byte: u8| table.get(usize::from(byte)).copied().unwrap_or(0);
    let [t0, t1, t2, t3, t4, t5, t6, t7] = &TABLES;
    let mut value = u32::MAX;
    let (groups, rest) = data.as_chunks::<8>();
    for [a, b, c, d, e, f, g, h] in groups {
        let [a, b, c, d] = (value ^ u32::from_le_bytes([*a, *b, *c, *d])).to_le_bytes();
        value = at(t7, a)
            ^ at(t6, b)
            ^ at(t5, c)
            ^ at(t4, d)
            ^ at(t3, *e)
            ^ at(t2, *f)
            ^ at(t1, *g)
            ^ at(t0, *h);
    }
    for byte in rest {
        let [low, ..] = value.to_le_bytes();
        value = (value >> 8) ^ at(t0, low ^ byte);
    }
    !value
}

#[cfg(test)]
mod tests {
    use super::crc32c;

    #[test]
    fn published_check_values() {
        // The check value of CRC-32C, and two examples of RFC 3720, B.4.
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
        assert_eq!(crc32c(&[0; 32]), 0x8a91_36aa);
        assert_eq!(crc32c(&[0xff; 32]), 0x62a8_ab43);
    }
}
