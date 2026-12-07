use crate::{Canvas, Frame, color::Rgb};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

pub const RENDERER: &str = "legacy-look-1";

const MAGIC: &[u8; 8] = b"CPVIEW02";
const VERSION: u32 = 2;
const RENDERER_VERSION: u32 = 1;
const RENDERER_BYTES: &[u8; 16] = b"legacy-look-1\0\0\0";
const MAX_PIXELS: usize = 16_000_000;
const MAX_DIMENSION: usize = 9600;
const BLOCK_SIZE: usize = 65536;
const METADATA_LEN: usize = 148;
const HEADER_LEN: usize = METADATA_LEN + 32;

pub struct RenderSnapshot {
    frame: Frame,
    keep: (usize, usize, usize, usize),
    engine: u32,
    um_px: f32,
    revision: [u8; 32],
    runtime: [u8; 32],
    integrity: [u8; 32],
    content_id: [u8; 32],
    color: Vec<Rgb>,
    surface: Vec<f32>,
    wet: Vec<f32>,
}

fn invalid(msg: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, msg) }
fn word(b: &[u8]) -> u32 { u32::from_le_bytes(b.try_into().unwrap()) }

fn validate_metadata(f: Frame, keep: (usize, usize, usize, usize), engine: u32, um_px: f32) -> io::Result<usize> {
    let n = f.w.checked_mul(f.h).filter(|&n| n > 0 && n <= MAX_PIXELS)
        .ok_or_else(|| invalid("snapshot exceeds the held pixel budget"))?;
    if f.full_w == 0 || f.full_h == 0 || f.full_w > MAX_DIMENSION || f.full_h > MAX_DIMENSION
        || f.x0.checked_add(f.w).is_none_or(|v| v > f.full_w)
        || f.y0.checked_add(f.h).is_none_or(|v| v > f.full_h)
    {
        return Err(invalid("invalid snapshot frame bounds"));
    }
    if keep.0 >= keep.2 || keep.1 >= keep.3 || keep.2 > f.w || keep.3 > f.h {
        return Err(invalid("invalid snapshot keep bounds"));
    }
    if !f.scale.is_finite() || f.scale <= 0.0 || !um_px.is_finite() || um_px <= 0.0 || !crate::supported_engine(engine) {
        return Err(invalid("unsupported engine or invalid snapshot scale"));
    }
    Ok(n)
}

fn reserved<T>(n: usize) -> io::Result<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(io::Error::other)?;
    Ok(v)
}

impl RenderSnapshot {
    pub fn capture(canvas: &Canvas, revision: [u8; 32], runtime: [u8; 32]) -> io::Result<Self> {
        let (frame, um_px) = (canvas.window(), canvas.px_mm() * 1000.0);
        let n = validate_metadata(frame, canvas.keep, canvas.engine(), um_px)?;
        if canvas.px.len() != n || canvas.height.len() != n || canvas.wet.vol.len() != n
            || canvas.wet.lat.len() != n || canvas.wet.hide.len() != n || canvas.wet.cover.len() != n
            || (canvas.engine() >= 4 && canvas.gloss.len() != n)
        {
            return Err(invalid("invalid canvas optical buffer lengths"));
        }
        if canvas.wet.vol.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(invalid("invalid wet volume"));
        }
        let mut s = Self {
            frame, keep: canvas.keep, engine: canvas.engine(), um_px, revision, runtime,
            integrity: [0; 32], content_id: [0; 32],
            color: canvas.seen(), surface: canvas.wet_surface(), wet: canvas.wet.vol.clone(),
        };
        if s.color.iter().flatten().chain(&s.surface).any(|v| !v.is_finite()) {
            return Err(invalid("non-finite snapshot optical value"));
        }
        let meta = s.metadata();
        let mut integrity = Sha256::new();
        integrity.update(meta);
        s.payload(|b| { integrity.update(b); Ok(()) })?;
        s.integrity = integrity.finalize().into();
        let mut cid = Sha256::new();
        cid.update(meta);
        cid.update(s.integrity);
        s.payload(|b| { cid.update(b); Ok(()) })?;
        s.content_id = cid.finalize().into();
        Ok(s)
    }

    fn metadata(&self) -> [u8; METADATA_LEN] {
        let mut b = [0; METADATA_LEN];
        b[..8].copy_from_slice(MAGIC);
        b[8..12].copy_from_slice(&VERSION.to_le_bytes());
        b[12..16].copy_from_slice(&RENDERER_VERSION.to_le_bytes());
        b[16..32].copy_from_slice(RENDERER_BYTES);
        let vals = [
            self.frame.full_w as u32, self.frame.full_h as u32, self.frame.x0 as u32, self.frame.y0 as u32,
            self.frame.w as u32, self.frame.h as u32, self.frame.scale.to_bits(),
            self.keep.0 as u32, self.keep.1 as u32, self.keep.2 as u32, self.keep.3 as u32,
            self.engine, self.um_px.to_bits(),
        ];
        for (slot, v) in b[32..84].chunks_exact_mut(4).zip(vals) { slot.copy_from_slice(&v.to_le_bytes()); }
        b[84..116].copy_from_slice(&self.revision);
        b[116..148].copy_from_slice(&self.runtime);
        b
    }

    fn payload(&self, mut consume: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let (mut block, mut used) = ([0; BLOCK_SIZE], 0);
        for v in self.color.iter().flatten().chain(&self.surface).chain(&self.wet) {
            block[used..used + 4].copy_from_slice(&v.to_le_bytes());
            used += 4;
            if used == BLOCK_SIZE { consume(&block)?; used = 0; }
        }
        if used != 0 { consume(&block[..used])?; }
        Ok(())
    }

    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(&self.metadata())?;
        w.write_all(&self.integrity)?;
        self.payload(|b| w.write_all(b))
    }

    pub fn read(reader: &mut impl Read) -> io::Result<Self> {
        let mut hdr = [0; HEADER_LEN];
        reader.read_exact(&mut hdr)?;
        if &hdr[..8] != MAGIC || word(&hdr[8..12]) != VERSION { return Err(invalid("unsupported render snapshot version")); }
        if word(&hdr[12..16]) != RENDERER_VERSION || &hdr[16..32] != RENDERER_BYTES { return Err(invalid("unsupported render snapshot renderer")); }
        let frame = Frame {
            full_w: word(&hdr[32..36]) as usize, full_h: word(&hdr[36..40]) as usize,
            x0: word(&hdr[40..44]) as usize, y0: word(&hdr[44..48]) as usize,
            w: word(&hdr[48..52]) as usize, h: word(&hdr[52..56]) as usize,
            scale: f32::from_bits(word(&hdr[56..60])),
        };
        let keep = (word(&hdr[60..64]) as usize, word(&hdr[64..68]) as usize, word(&hdr[68..72]) as usize, word(&hdr[72..76]) as usize);
        let (engine, um_px) = (word(&hdr[76..80]), f32::from_bits(word(&hdr[80..84])));
        let n = validate_metadata(frame, keep, engine, um_px)?;
        let (mut color, mut surface, mut wet) = (reserved(n)?, reserved(n)?, reserved(n)?);
        let (mut integrity, mut cid) = (Sha256::new(), Sha256::new());
        integrity.update(&hdr[..METADATA_LEN]);
        cid.update(hdr);
        let (mut block, mut pos, mut rgb) = ([0; BLOCK_SIZE], 0, [0.0; 3]);
        while pos < n * 5 {
            let len = ((n * 5 - pos) * 4).min(BLOCK_SIZE);
            reader.read_exact(&mut block[..len])?;
            integrity.update(&block[..len]);
            cid.update(&block[..len]);
            for bytes in block[..len].chunks_exact(4) {
                let v = f32::from_bits(word(bytes));
                if !v.is_finite() { return Err(invalid("non-finite snapshot optical value")); }
                if pos < n * 3 {
                    rgb[pos % 3] = v;
                    if pos % 3 == 2 { color.push(rgb); }
                } else if pos < n * 4 {
                    surface.push(v);
                } else {
                    if v < 0.0 { return Err(invalid("negative snapshot wet volume")); }
                    wet.push(v);
                }
                pos += 1;
            }
        }
        let actual: [u8; 32] = integrity.finalize().into();
        if actual != hdr[METADATA_LEN..] { return Err(invalid("render snapshot integrity mismatch")); }
        let mut extra = [0];
        loop {
            match reader.read(&mut extra) {
                Ok(0) => break,
                Ok(_) => return Err(invalid("trailing render snapshot data")),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(Self {
            frame, keep, engine, um_px,
            revision: hdr[84..116].try_into().unwrap(), runtime: hdr[116..148].try_into().unwrap(),
            integrity: actual, content_id: cid.finalize().into(), color, surface, wet,
        })
    }

    pub fn revision(&self) -> [u8; 32] { self.revision }
    pub fn runtime(&self) -> [u8; 32] { self.runtime }
    pub fn content_id(&self) -> [u8; 32] { self.content_id }
    pub fn frame(&self) -> Frame { self.frame }
    pub fn keep(&self) -> (usize, usize, usize, usize) { self.keep }
    pub fn color(&self) -> &[Rgb] { &self.color }
    pub fn dimensions(&self) -> (usize, usize) { (self.frame.w, self.frame.h) }
    pub fn into_prepared_optics(self) -> crate::PreparedOptics {
        crate::PreparedOptics::new(self.frame, self.um_px, self.color, &self.surface, self.wet)
    }
    pub fn lit(&self, azimuth: f32, elevation: f32, strength: f32) -> Vec<Rgb> {
        crate::prepared_optics::PreparedLighting::new(&self.surface, self.frame.w, self.frame.h, self.um_px)
            .lit(&self.color, &self.wet, azimuth, elevation, strength)
    }
}
