//! Pure-Rust `[MS-XCA]` LZMS decompressor for `Cabinet.dll` (`COMPRESS_ALGORITHM_LZMS`) chunks.
//!
//! Each chunk in a Windows Compression API LZMS buffer is a raw LZMS stream (up to 64 KiB
//! uncompressed) decoded with an adaptive range coder, a backward verbatim bitstream, and
//! canonical Huffman trees rebuilt periodically from symbol frequencies.

use anyhow::{Result, bail};

const NUM_MAIN_STATES: usize = 16;
const NUM_MATCH_STATES: usize = 32;
const NUM_LZ_REPEAT_STATES: usize = 64;
const NUM_DELTA_REPEAT_STATES: usize = 64;

const NUM_LITERAL_SYMS: usize = 256;
const NUM_LENGTH_SYMS: usize = 54;
const NUM_DELTA_POWER_SYMS: usize = 8;

const LITERAL_REBUILD_FREQ: u32 = 1024;
const LZ_OFFSET_REBUILD_FREQ: u32 = 1024;
const LENGTH_REBUILD_FREQ: u32 = 512;
const DELTA_OFFSET_REBUILD_FREQ: u32 = 1024;
const DELTA_POWER_REBUILD_FREQ: u32 = 512;

const MAX_CODEWORD_LEN: usize = 15;

/// Adaptive probability entry tracking the last 64 decoded bits.
#[derive(Clone, Copy)]
struct ProbEntry {
    num_zeroes: u32,
    recent_bits: u64,
}

impl ProbEntry {
    fn new() -> Self {
        Self { num_zeroes: 48, recent_bits: 0x0000_0000_5555_5555 }
    }

    fn prob(&self) -> u32 {
        self.num_zeroes.clamp(1, 63)
    }

    fn update(&mut self, bit: u32) {
        let oldest = ((self.recent_bits >> 63) & 1) as u32;
        self.num_zeroes = self.num_zeroes + oldest - bit;
        self.recent_bits = (self.recent_bits << 1) | (bit as u64);
    }
}

/// Forward range decoder reading 16-bit little-endian words.
struct RangeDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    range: u32,
    code: u32,
}

impl<'a> RangeDecoder<'a> {
    fn new(data: &'a [u8]) -> Result<Self> {
        if data.len() < 4 {
            bail!("LZMS stream too short for range coder");
        }
        let w0 = u16::from_le_bytes([data[0], data[1]]) as u32;
        let w1 = u16::from_le_bytes([data[2], data[3]]) as u32;
        Ok(Self { data, pos: 4, range: 0xffff_ffff, code: (w0 << 16) | w1 })
    }

    fn next_u16(&mut self) -> u32 {
        if self.pos + 1 < self.data.len() {
            let w = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]) as u32;
            self.pos += 2;
            w
        } else {
            0
        }
    }

    #[inline]
    fn decode_bit(&mut self, entry: &mut ProbEntry) -> u32 {
        let prob = entry.prob();
        let bound = (self.range >> 6) * prob;
        let bit = if self.code < bound {
            self.range = bound;
            0
        } else {
            self.code -= bound;
            self.range -= bound;
            1
        };
        while self.range <= 0xffff {
            self.range <<= 16;
            self.code = (self.code << 16) | self.next_u16();
        }
        entry.update(bit);
        bit
    }
}

/// Backward verbatim bitstream reading 16-bit little-endian words from the end of the buffer.
struct VerbatimReader<'a> {
    data: &'a [u8],
    pos: usize,
    bitbuf: u64,
    bits_left: u32,
}

impl<'a> VerbatimReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: data.len(), bitbuf: 0, bits_left: 0 }
    }

    fn ensure(&mut self, n: u32) -> Result<()> {
        while self.bits_left < n {
            if self.pos < 2 {
                bail!("LZMS verbatim bitstream underrun");
            }
            self.pos -= 2;
            let w = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]) as u64;
            self.bitbuf |= w << (48 - self.bits_left);
            self.bits_left += 16;
        }
        Ok(())
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let val = (self.bitbuf >> (64 - n)) as u32;
        self.bitbuf <<= n;
        self.bits_left -= n;
        Ok(val)
    }

    #[inline]
    fn peek_bits(&mut self, n: u32) -> Result<u32> {
        self.ensure(n)?;
        Ok((self.bitbuf >> (64 - n)) as u32)
    }

    #[inline]
    fn remove_bits(&mut self, n: u32) {
        self.bitbuf <<= n;
        self.bits_left -= n;
    }
}

/// Adaptive canonical Huffman decoder with `1 << MAX_CODEWORD_LEN` lookup table.
struct AdaptiveHuffman {
    num_syms: usize,
    rebuild_freq: u32,
    until_rebuild: u32,
    freqs: Vec<u32>,
    table: Vec<u16>,
}

impl AdaptiveHuffman {
    fn new(num_syms: usize, rebuild_freq: u32) -> Self {
        let mut h = Self {
            num_syms,
            rebuild_freq,
            until_rebuild: rebuild_freq,
            freqs: vec![1; num_syms],
            table: vec![0; 1 << MAX_CODEWORD_LEN],
        };
        h.rebuild();
        h
    }

    fn decode(&mut self, bits: &mut VerbatimReader<'_>) -> Result<usize> {
        bits.ensure(MAX_CODEWORD_LEN as u32)?;
        let idx = bits.peek_bits(MAX_CODEWORD_LEN as u32)? as usize;
        let entry = self.table[idx];
        let sym = (entry >> 4) as usize;
        let len = (entry & 0xf) as u32;
        bits.remove_bits(len);

        self.freqs[sym] += 1;
        self.until_rebuild -= 1;
        if self.until_rebuild == 0 {
            self.rebuild();
            for f in &mut self.freqs {
                *f = (*f >> 1) + 1;
            }
            self.until_rebuild = self.rebuild_freq;
        }
        Ok(sym)
    }

    fn rebuild(&mut self) {
        let lens = compute_huffman_lengths(&self.freqs, MAX_CODEWORD_LEN);
        let mut len_counts = [0usize; MAX_CODEWORD_LEN + 1];
        for &l in &lens {
            if l > 0 {
                len_counts[l] += 1;
            }
        }
        let mut offsets = [0usize; MAX_CODEWORD_LEN + 1];
        let mut total = 0usize;
        for l in 1..=MAX_CODEWORD_LEN {
            offsets[l] = total;
            total += len_counts[l];
        }
        let mut sorted = vec![0usize; self.num_syms];
        for (sym, &l) in lens.iter().enumerate() {
            if l > 0 {
                sorted[offsets[l]] = sym;
                offsets[l] += 1;
            }
        }
        let mut pos = 0usize;
        let mut sorted_idx = 0usize;
        for len in 1..=MAX_CODEWORD_LEN {
            let count = len_counts[len];
            let repeat = 1usize << (MAX_CODEWORD_LEN - len);
            for _ in 0..count {
                let sym = sorted[sorted_idx];
                sorted_idx += 1;
                let entry = ((sym as u16) << 4) | (len as u16);
                self.table[pos..pos + repeat].fill(entry);
                pos += repeat;
            }
        }
    }
}

/// Package-merge / heap-based length-limited canonical Huffman code length generator.
fn compute_huffman_lengths(freqs: &[u32], max_len: usize) -> Vec<usize> {
    let n = freqs.len();
    if n <= 1 {
        return vec![if n == 1 { 1 } else { 0 }; n];
    }

    let mut scale_shift = 0u32;
    loop {
        let mut nodes: Vec<(u64, i32, i32)> = Vec::with_capacity(2 * n);
        let mut active = Vec::with_capacity(n);
        for (i, &f) in freqs.iter().enumerate() {
            let w = ((f as u64) >> scale_shift).max(1);
            active.push((w, i as i32));
        }
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::with_capacity(n);
        for (i, &(w, _)) in active.iter().enumerate() {
            nodes.push((w, -1, -1));
            heap.push(Reverse((w, i)));
        }
        while heap.len() > 1 {
            let Reverse((w1, i1)) = heap.pop().unwrap();
            let Reverse((w2, i2)) = heap.pop().unwrap();
            let idx = nodes.len();
            nodes.push((w1 + w2, i1 as i32, i2 as i32));
            heap.push(Reverse((w1 + w2, idx)));
        }
        let root = heap.pop().unwrap().0.1;
        let mut depths = vec![0usize; 2 * n];
        let mut stack = vec![(root, 0usize)];
        let mut max_depth = 0usize;
        while let Some((idx, d)) = stack.pop() {
            let (_, left, right) = nodes[idx];
            if left < 0 {
                depths[idx] = d;
                max_depth = max_depth.max(d);
            } else {
                stack.push((left as usize, d + 1));
                stack.push((right as usize, d + 1));
            }
        }
        if max_depth <= max_len {
            return depths[..n].to_vec();
        }
        scale_shift += 1;
    }
}

/// `[MS-XCA]` LZMS length slot bases and extra bits (54 slots).
#[rustfmt::skip]
const LENGTH_SLOT_BASE: [u32; NUM_LENGTH_SYMS] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
    21, 22, 23, 24, 25, 26, 27, 29, 31, 33, 35, 39, 43, 47, 51, 55, 59, 67, 75, 83,
    91, 107, 123, 139, 155, 171, 203, 235, 299, 427, 683, 1195, 2219, 67755,
];

#[rustfmt::skip]
const LENGTH_EXTRA_BITS: [u8; NUM_LENGTH_SYMS] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3,
    4, 4, 4, 4, 4, 5, 5, 6, 7, 8, 9, 10, 16, 30,
];

#[rustfmt::skip]
const OFFSET_EXTRA_BITS: [u8; 171] = [
    0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4,
    4, 4, 4, 4, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6,
    6, 6, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8,
    8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9,
    9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10,
    10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 11, 11,
    11, 11,
];

/// Returns `(slot_base, extra_bits)` tables for the offset slots a `window_size` buffer can use (offsets up to
/// `window_size - 1`, as wimlib's `lzms_get_num_offset_slots`).
fn build_offset_tables(window_size: usize) -> (Vec<u32>, Vec<u8>) {
    let mut bases = Vec::with_capacity(OFFSET_EXTRA_BITS.len());
    let mut extra = Vec::with_capacity(OFFSET_EXTRA_BITS.len());
    let mut cur = 1u64;
    for &eb in &OFFSET_EXTRA_BITS {
        if cur >= window_size as u64 {
            break;
        }
        bases.push(cur as u32);
        extra.push(eb);
        cur += 1u64 << eb;
    }
    (bases, extra)
}

fn decode_reuse_idx(
    rc: &mut RangeDecoder<'_>,
    probs: &mut [[ProbEntry; NUM_LZ_REPEAT_STATES]; 2],
    states: &mut [usize; 2],
    start_idx: usize,
) -> usize {
    let mut idx = start_idx;
    for slot in 0..2 {
        let st = &mut states[slot];
        let b = rc.decode_bit(&mut probs[slot][*st]);
        *st = ((*st << 1) | (b as usize)) & (NUM_LZ_REPEAT_STATES - 1);
        if b == 0 {
            break;
        }
        idx += 1;
    }
    idx
}

/// Decompresses a single raw `[MS-XCA]` LZMS stream into `out`.
pub fn decompress(src: &[u8], out: &mut [u8]) -> Result<()> {
    if out.is_empty() {
        return Ok(());
    }
    let (offset_bases, offset_extra) = build_offset_tables(out.len());
    let num_offset_syms = offset_bases.len();

    let mut rc = RangeDecoder::new(src)?;
    let mut bits = VerbatimReader::new(src);

    let mut main_probs = [ProbEntry::new(); NUM_MAIN_STATES];
    let mut match_probs = [ProbEntry::new(); NUM_MATCH_STATES];
    let mut lz_repeat_probs = [ProbEntry::new(); NUM_LZ_REPEAT_STATES];
    let mut delta_repeat_probs = [ProbEntry::new(); NUM_DELTA_REPEAT_STATES];
    let mut lz_reuse_probs = [[ProbEntry::new(); NUM_LZ_REPEAT_STATES]; 2];
    let mut delta_reuse_probs = [[ProbEntry::new(); NUM_DELTA_REPEAT_STATES]; 2];

    let mut lit_huff = AdaptiveHuffman::new(NUM_LITERAL_SYMS, LITERAL_REBUILD_FREQ);
    let mut lz_off_huff = AdaptiveHuffman::new(num_offset_syms, LZ_OFFSET_REBUILD_FREQ);
    let mut len_huff = AdaptiveHuffman::new(NUM_LENGTH_SYMS, LENGTH_REBUILD_FREQ);
    let mut delta_off_huff = AdaptiveHuffman::new(num_offset_syms, DELTA_OFFSET_REBUILD_FREQ);
    let mut delta_pow_huff = AdaptiveHuffman::new(NUM_DELTA_POWER_SYMS, DELTA_POWER_REBUILD_FREQ);

    let mut recent_lz = [1u32, 2, 3, 4];
    let mut recent_delta = [(0u32, 1u32), (0, 2), (0, 3), (0, 4)];

    let mut main_state = 0usize;
    let mut match_state = 0usize;
    let mut lz_repeat_state = 0usize;
    let mut delta_repeat_state = 0usize;
    let mut lz_reuse_state = [0usize; 2];
    let mut delta_reuse_state = [0usize; 2];
    let mut prev_type = 0u8;

    let mut pos = 0usize;
    while pos < out.len() {
        if rc.decode_bit(&mut main_probs[main_state]) == 0 {
            let lit = lit_huff.decode(&mut bits)? as u8;
            out[pos] = lit;
            pos += 1;
            main_state = (main_state << 1) & (NUM_MAIN_STATES - 1);
            prev_type = 0;
            continue;
        }

        main_state = ((main_state << 1) | 1) & (NUM_MAIN_STATES - 1);
        if rc.decode_bit(&mut match_probs[match_state]) == 0 {
            match_state = (match_state << 1) & (NUM_MATCH_STATES - 1);
            let offset = if rc.decode_bit(&mut lz_repeat_probs[lz_repeat_state]) == 0 {
                let sym = lz_off_huff.decode(&mut bits)?;
                let eb = offset_extra[sym] as u32;
                let off = offset_bases[sym] + bits.read_bits(eb)?;
                recent_lz[3] = recent_lz[2];
                recent_lz[2] = recent_lz[1];
                recent_lz[1] = recent_lz[0];
                recent_lz[0] = off;
                lz_repeat_state = (lz_repeat_state << 1) & (NUM_LZ_REPEAT_STATES - 1);
                off
            } else {
                let idx =
                    decode_reuse_idx(&mut rc, &mut lz_reuse_probs, &mut lz_reuse_state, usize::from(prev_type == 1));
                let off = recent_lz[idx];
                for j in (1..=idx).rev() {
                    recent_lz[j] = recent_lz[j - 1];
                }
                recent_lz[0] = off;
                lz_repeat_state = ((lz_repeat_state << 1) | 1) & (NUM_LZ_REPEAT_STATES - 1);
                off
            };

            let len_sym = len_huff.decode(&mut bits)?;
            let length = (LENGTH_SLOT_BASE[len_sym] + bits.read_bits(LENGTH_EXTRA_BITS[len_sym] as u32)?) as usize;

            let off = offset as usize;
            if off == 0 || off > pos || pos + length > out.len() {
                bail!("invalid LZMS LZ match: pos={pos} off={off} len={length} out={}", out.len());
            }
            for i in 0..length {
                out[pos + i] = out[pos + i - off];
            }
            pos += length;
            prev_type = 1;
        } else {
            match_state = ((match_state << 1) | 1) & (NUM_MATCH_STATES - 1);
            let (power, raw_off) = if rc.decode_bit(&mut delta_repeat_probs[delta_repeat_state]) == 0 {
                let power = delta_pow_huff.decode(&mut bits)? as u32;
                let sym = delta_off_huff.decode(&mut bits)?;
                let eb = offset_extra[sym] as u32;
                let raw_off = offset_bases[sym] + bits.read_bits(eb)?;
                recent_delta[3] = recent_delta[2];
                recent_delta[2] = recent_delta[1];
                recent_delta[1] = recent_delta[0];
                recent_delta[0] = (power, raw_off);
                delta_repeat_state = (delta_repeat_state << 1) & (NUM_DELTA_REPEAT_STATES - 1);
                (power, raw_off)
            } else {
                let idx = decode_reuse_idx(
                    &mut rc,
                    &mut delta_reuse_probs,
                    &mut delta_reuse_state,
                    usize::from(prev_type == 2),
                );
                let pair = recent_delta[idx];
                for j in (1..=idx).rev() {
                    recent_delta[j] = recent_delta[j - 1];
                }
                recent_delta[0] = pair;
                delta_repeat_state = ((delta_repeat_state << 1) | 1) & (NUM_DELTA_REPEAT_STATES - 1);
                pair
            };

            let len_sym = len_huff.decode(&mut bits)?;
            let length = (LENGTH_SLOT_BASE[len_sym] + bits.read_bits(LENGTH_EXTRA_BITS[len_sym] as u32)?) as usize;

            let span = 1usize << power;
            let raw_off = (raw_off as usize) << power;
            if raw_off == 0 || raw_off > pos || span > pos || raw_off + span > pos || pos + length > out.len() {
                bail!("invalid LZMS delta match: pos={pos} span={span} raw_off={raw_off} len={length}");
            }
            for _ in 0..length {
                let b = out[pos - raw_off].wrapping_add(out[pos - span]).wrapping_sub(out[pos - raw_off - span]);
                out[pos] = b;
                pos += 1;
            }
            prev_type = 2;
        }
    }

    if out.len() > 17 {
        x86_unfilter(out);
    }

    Ok(())
}

/// Reverses `[MS-XCA]` LZMS x86 jump/address translation in-place.
fn x86_unfilter(buf: &mut [u8]) {
    if buf.len() <= 17 {
        return;
    }
    let mut last_target_usages = vec![-65536i32; 65536];
    let mut last_x86_pos = -1024i32;
    // Opcodes up to 17 bytes from the end are translated (wimlib's `tail_ptr`).
    let limit = buf.len() - 16;
    let mut i = 1usize;
    while i < limit {
        let b0 = buf[i];
        let (disp_off, max_dist) = match b0 {
            0xe8 => (1usize, 0x1ffi32),
            0xe9 => {
                i += 5;
                continue;
            }
            0xff if buf[i + 1] == 0x15 => (2usize, 0x3ffi32),
            0xf0 if buf[i + 1] == 0x83 && buf[i + 2] == 0x05 => (3usize, 0x3ffi32),
            0x48 | 0x4c
                if (buf[i + 2] & 0x7) == 5
                    && (buf[i + 1] == 0x8d || (b0 == 0x48 && buf[i + 1] == 0x8b && buf[i + 2] <= 0x0f)) =>
            {
                (3usize, 0x3ffi32)
            }
            _ => {
                i += 1;
                continue;
            }
        };

        let pos = i + disp_off;
        if (i as i32 - last_x86_pos) <= max_dist {
            let val = i32::from_le_bytes(buf[pos..pos + 4].try_into().unwrap());
            buf[pos..pos + 4].copy_from_slice(&val.wrapping_sub(i as i32).to_le_bytes());
        }
        let raw_lo = u16::from_le_bytes([buf[pos], buf[pos + 1]]) as i32;
        let target = ((raw_lo + i as i32) & 0xffff) as usize;
        let end_pos = (pos + 3) as i32;
        if end_pos - last_target_usages[target] <= 65535 {
            last_x86_pos = end_pos;
        }
        last_target_usages[target] = end_pos;
        i = pos + 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_output_is_ok() {
        let mut out = [];
        decompress(&[], &mut out).unwrap();
    }

    /// As wimlib's `lzms_get_num_offset_slots`: offsets go up to `size - 1`, so a slot based at `size` is left out.
    #[test]
    fn offset_slots_cover_size_minus_one() {
        assert_eq!(build_offset_tables(9).0.len(), 8);
        assert_eq!(build_offset_tables(10).0.len(), 9);
        assert_eq!(build_offset_tables(65536).0.len(), 171);
    }

    #[test]
    fn short_input_errors() {
        let mut out = [0u8; 4];
        assert!(decompress(&[0, 1, 2], &mut out).is_err());
    }
}
