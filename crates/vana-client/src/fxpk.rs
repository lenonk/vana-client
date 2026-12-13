//! Reader for Square Enix's `FXPK` (`lzms-block`) split archive and inner TAR stream.
//!
//! `FFXIDownloaderUS.exe` downloads `manifest_us.json` and parts `FFXI_US.p01`..`p05`, which
//! concatenate into a single `FXPK` stream:
//! - 16-byte stream header: `"FXPK"` magic, `u32` LE version (`1`), `u64` LE `block_size` (`8 MiB`).
//! - Repeated blocks: `u32` LE `compressed_size`, `u32` LE `uncompressed_size`, followed by a
//!   Windows Compression API (`Cabinet.dll`, `COMPRESS_ALGORITHM_LZMS = 5`) buffer of 64 KiB chunks.
//! - Decompressed blocks concatenate into a standard TAR archive.

use crate::install::Progress;
use crate::lzms;
use anyhow::{Context, Result, bail};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;

const FXPK_MAGIC: &[u8; 4] = b"FXPK";
const COMPAPI_MAGIC: u32 = 0xc0e5_510a;
const COMPAPI_ALG_LZMS: u16 = 5;

/// Streaming reader over a concatenated `FXPK` (`lzms-block`) archive.
pub struct FxpkReader<R: Read> {
    inner: R,
    block_size: usize,
    comp_buf: Vec<u8>,
    out_buf: Vec<u8>,
    out_pos: usize,
    eof: bool,
}

impl<R: Read> FxpkReader<R> {
    pub fn new(mut inner: R) -> Result<Self> {
        let mut hdr = [0u8; 16];
        inner.read_exact(&mut hdr).context("reading FXPK header")?;
        if &hdr[0..4] != FXPK_MAGIC {
            bail!("not an FXPK stream (bad magic)");
        }
        let version = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
        if version != 1 {
            bail!("unsupported FXPK version {version}");
        }
        let block_size = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
        if block_size == 0 || block_size > 64 * 1024 * 1024 {
            bail!("invalid FXPK block size {block_size}");
        }
        Ok(Self {
            inner,
            block_size: block_size as usize,
            comp_buf: Vec::new(),
            out_buf: Vec::new(),
            out_pos: 0,
            eof: false,
        })
    }

    fn read_next_block(&mut self) -> Result<bool> {
        let mut blk_hdr = [0u8; 8];
        let mut got = 0usize;
        while got < 8 {
            match self.inner.read(&mut blk_hdr[got..]) {
                Ok(0) if got == 0 => {
                    self.eof = true;
                    return Ok(false);
                }
                Ok(0) => bail!("truncated FXPK block header"),
                Ok(n) => got += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e).context("reading FXPK block header"),
            }
        }
        let comp_len = u32::from_le_bytes(blk_hdr[0..4].try_into().unwrap()) as usize;
        let uncomp_len = u32::from_le_bytes(blk_hdr[4..8].try_into().unwrap()) as usize;
        if uncomp_len == 0 || uncomp_len > self.block_size {
            bail!("invalid FXPK block uncompressed size {uncomp_len} (max {})", self.block_size);
        }
        if comp_len < 24 || comp_len > self.block_size * 2 {
            bail!("invalid FXPK block compressed size {comp_len}");
        }
        self.comp_buf.resize(comp_len, 0);
        self.inner.read_exact(&mut self.comp_buf).context("reading FXPK block payload")?;
        self.out_buf.resize(uncomp_len, 0);
        decompress_compapi_lzms(&self.comp_buf, &mut self.out_buf)?;
        self.out_pos = 0;
        Ok(true)
    }
}

impl<R: Read> Read for FxpkReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.eof {
            return Ok(0);
        }
        if self.out_pos >= self.out_buf.len() {
            match self.read_next_block() {
                Ok(true) => {}
                Ok(false) => return Ok(0),
                Err(e) => return Err(std::io::Error::new(ErrorKind::InvalidData, e)),
            }
        }
        let n = buf.len().min(self.out_buf.len() - self.out_pos);
        buf[..n].copy_from_slice(&self.out_buf[self.out_pos..self.out_pos + n]);
        self.out_pos += n;
        Ok(n)
    }
}

/// Decodes a Windows Compression API (`Cabinet.dll`, `COMPRESS_ALGORITHM_LZMS = 5`) buffer
/// into `out`, whose length must match the header's `total_uncompressed` size.
pub fn decompress_compapi_lzms(src: &[u8], out: &mut [u8]) -> Result<()> {
    if src.len() < 24 {
        bail!("Compression API buffer too short");
    }
    let magic = u32::from_le_bytes(src[0..4].try_into().unwrap());
    if magic != COMPAPI_MAGIC {
        bail!("bad Compression API magic: {magic:#010x}");
    }
    let hdr_sz = u16::from_le_bytes(src[4..6].try_into().unwrap()) as usize;
    let alg_flags = u16::from_le_bytes(src[6..8].try_into().unwrap());
    if (alg_flags >> 8) != COMPAPI_ALG_LZMS {
        bail!("unexpected Compression API algorithm {alg_flags:#06x}");
    }
    let total_uncomp = u64::from_le_bytes(src[8..16].try_into().unwrap()) as usize;
    let chunk_sz = u64::from_le_bytes(src[16..24].try_into().unwrap()) as usize;
    if total_uncomp != out.len() {
        bail!("Compression API size mismatch: header {total_uncomp}, expected {}", out.len());
    }
    if hdr_sz < 24 || hdr_sz > src.len() || chunk_sz == 0 {
        bail!("invalid Compression API header (hdr_sz={hdr_sz}, chunk_sz={chunk_sz})");
    }

    let mut pos = hdr_sz;
    let mut written = 0usize;
    while written < total_uncomp {
        if pos + 4 > src.len() {
            bail!("truncated Compression API chunk length");
        }
        let comp_sz = u32::from_le_bytes(src[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if pos + comp_sz > src.len() {
            bail!("truncated Compression API chunk payload");
        }
        let want = chunk_sz.min(total_uncomp - written);
        let chunk = &src[pos..pos + comp_sz];
        let dst = &mut out[written..written + want];
        // A chunk as long as its output is stored: some stored chunks also decode as LZMS without an error.
        if comp_sz == want {
            dst.copy_from_slice(chunk);
        } else {
            lzms::decompress(chunk, dst).with_context(|| format!("decompressing LZMS chunk at offset {written}"))?;
        }
        pos += comp_sz;
        written += want;
    }
    Ok(())
}

/// Extracts wanted files from a TAR stream into `dest`, updating `progress.done`.
pub fn extract_tar<R: Read>(
    mut reader: R,
    dest: &Path,
    progress: &Progress,
    wanted: impl Fn(&Path) -> bool,
) -> Result<()> {
    let mut hdr = [0u8; 512];
    let mut long_name: Option<String> = None;
    let mut pax_path: Option<String> = None;

    loop {
        if !read_exact_or_eof(&mut reader, &mut hdr)? {
            break;
        }
        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        verify_tar_checksum(&hdr)?;

        let typeflag = hdr[156];
        let size = parse_tar_size(&hdr[124..136])?;
        let raw_name = parse_tar_path(&hdr);
        let mut rel_str = pax_path.take().or_else(|| long_name.take()).unwrap_or(raw_name);

        if typeflag == b'L' {
            let mut buf = vec![0u8; size as usize];
            reader.read_exact(&mut buf).context("reading GNU longname")?;
            skip_tar_padding(&mut reader, size)?;
            long_name = Some(String::from_utf8_lossy(&buf).trim_end_matches('\0').to_string());
            continue;
        }
        if typeflag == b'x' {
            let mut buf = vec![0u8; size as usize];
            reader.read_exact(&mut buf).context("reading PAX header")?;
            skip_tar_padding(&mut reader, size)?;
            if let Some(p) = parse_pax_path(&buf) {
                pax_path = Some(p);
            }
            continue;
        }

        rel_str = rel_str.trim_start_matches("./").trim_start_matches('/').to_string();
        let rel = sanitize_rel_path(&rel_str)?;
        let is_file = typeflag == b'0' || typeflag == 0;

        if is_file && !rel.as_os_str().is_empty() && wanted(&rel) {
            let out_path = dest.join(&rel);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out =
                std::fs::File::create(&out_path).with_context(|| format!("creating {}", out_path.display()))?;
            copy_exact(&mut reader, &mut out, size, progress)?;
            skip_tar_padding(&mut reader, size)?;
        } else {
            skip_exact(&mut reader, size)?;
            skip_tar_padding(&mut reader, size)?;
        }
    }
    Ok(())
}

fn read_exact_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<bool> {
    let mut got = 0usize;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) if got == 0 => return Ok(false),
            Ok(0) => bail!("unexpected EOF in TAR header"),
            Ok(n) => got += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e).context("reading TAR header"),
        }
    }
    Ok(true)
}

fn verify_tar_checksum(hdr: &[u8; 512]) -> Result<()> {
    let want = parse_octal(&hdr[148..156])?;
    let sum: u64 =
        hdr.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { b' ' as u64 } else { b as u64 }).sum();
    if sum != want {
        bail!("invalid TAR header checksum (got {sum}, expected {want})");
    }
    Ok(())
}

fn parse_octal(field: &[u8]) -> Result<u64> {
    let s =
        std::str::from_utf8(field).context("non-UTF8 TAR octal field")?.trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).with_context(|| format!("invalid TAR octal {s:?}"))
}

fn parse_tar_size(field: &[u8]) -> Result<u64> {
    if field[0] & 0x80 != 0 {
        let mut val = (field[0] & 0x7f) as u64;
        for &b in &field[1..] {
            val = (val << 8) | (b as u64);
        }
        return Ok(val);
    }
    parse_octal(field)
}

fn parse_tar_path(hdr: &[u8; 512]) -> String {
    let name = cstr(&hdr[0..100]);
    if &hdr[257..262] == b"ustar" {
        let prefix = cstr(&hdr[345..500]);
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn parse_pax_path(buf: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(buf).ok()?;
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once(' ')
            && let Some(val) = rest.strip_prefix("path=")
        {
            return Some(val.to_string());
        }
    }
    None
}

fn sanitize_rel_path(s: &str) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for comp in Path::new(s).components() {
        match comp {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => bail!("unsafe TAR entry path: {s:?}"),
        }
    }
    Ok(out)
}

fn skip_tar_padding<R: Read>(r: &mut R, size: u64) -> Result<()> {
    let rem = (512 - (size % 512)) % 512;
    skip_exact(r, rem)
}

fn skip_exact<R: Read>(r: &mut R, mut n: u64) -> Result<()> {
    let mut buf = [0u8; 16 * 1024];
    while n > 0 {
        let want = (n as usize).min(buf.len());
        r.read_exact(&mut buf[..want]).context("skipping TAR bytes")?;
        n -= want as u64;
    }
    Ok(())
}

fn copy_exact<R: Read, W: Write>(r: &mut R, w: &mut W, mut n: u64, progress: &Progress) -> Result<()> {
    let mut buf = [0u8; 64 * 1024];
    while n > 0 {
        let want = (n as usize).min(buf.len());
        r.read_exact(&mut buf[..want]).context("reading TAR file data")?;
        w.write_all(&buf[..want]).context("writing TAR file data")?;
        progress.done.fetch_add(want as u64, Ordering::Relaxed);
        n -= want as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_entry(name: &str, data: &[u8]) -> Vec<u8> {
        let mut hdr = [0u8; 512];
        hdr[..name.len()].copy_from_slice(name.as_bytes());
        hdr[100..108].copy_from_slice(b"0000644\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let sz_str = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(sz_str.as_bytes());
        hdr[136..148].copy_from_slice(b"00000000000\0");
        hdr[148..156].fill(b' ');
        hdr[156] = b'0';
        hdr[257..263].copy_from_slice(b"ustar\0");
        let sum: u64 = hdr.iter().map(|&b| b as u64).sum();
        let csum = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(csum.as_bytes());

        let mut out = hdr.to_vec();
        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        out.resize(out.len() + pad, 0);
        out
    }

    #[test]
    fn fxpk_extracts_wanted_tar_entries() {
        let mut tar = tar_entry("FINAL_FANTASY_XI/test.txt", b"hello fxpk");
        tar.extend_from_slice(&tar_entry("skip.txt", b"ignored"));
        tar.resize(tar.len() + 1024, 0);

        let mut compapi = Vec::new();
        compapi.extend_from_slice(&COMPAPI_MAGIC.to_le_bytes());
        compapi.extend_from_slice(&24u16.to_le_bytes());
        compapi.extend_from_slice(&0x051cu16.to_le_bytes());
        compapi.extend_from_slice(&(tar.len() as u64).to_le_bytes());
        compapi.extend_from_slice(&65536u64.to_le_bytes());
        compapi.extend_from_slice(&(tar.len() as u32).to_le_bytes());
        compapi.extend_from_slice(&tar);

        let mut stream = Vec::new();
        stream.extend_from_slice(FXPK_MAGIC);
        stream.extend_from_slice(&1u32.to_le_bytes());
        stream.extend_from_slice(&(8 * 1024 * 1024u64).to_le_bytes());
        stream.extend_from_slice(&(compapi.len() as u32).to_le_bytes());
        stream.extend_from_slice(&(tar.len() as u32).to_le_bytes());
        stream.extend_from_slice(&compapi);

        let dest = std::env::temp_dir().join(format!("vana-fxpk-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        let progress = Progress::default();
        let fxpk = FxpkReader::new(std::io::Cursor::new(stream)).unwrap();
        extract_tar(fxpk, &dest, &progress, |p| p.starts_with("FINAL_FANTASY_XI")).unwrap();

        assert_eq!(std::fs::read(dest.join("FINAL_FANTASY_XI/test.txt")).unwrap(), b"hello fxpk");
        assert!(!dest.join("skip.txt").exists());
        let _ = std::fs::remove_dir_all(&dest);
    }
}
