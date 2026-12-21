//! Builds and signs what goes into the Pico's flash.

use anyhow::{Result, ensure};
use ed25519_dalek::{Signer, SigningKey};
use object::elf::{FileHeader32, PT_LOAD};
use object::read::elf::{FileHeader, ProgramHeader};
use sha2::{Digest, Sha512};
use std::path::PathBuf;

const FLASH: std::ops::Range<u32> = 0x1000_0000..0x1020_0000;
const SECTOR: usize = 4096;

pub struct Image {
    pub base: u32,
    pub bytes: Vec<u8>,
}

impl Image {
    pub fn from_elf(data: &[u8]) -> Result<Self> {
        let header = FileHeader32::<object::Endianness>::parse(data)?;
        let endian = header.endian()?;
        let mut parts = vec![];
        for segment in header.program_headers(endian, data)? {
            let bytes = segment.data(endian, data).map_err(|()| anyhow::anyhow!("truncated ELF"))?;
            if segment.p_type(endian) == PT_LOAD && !bytes.is_empty() {
                parts.push((segment.p_paddr(endian), bytes));
            }
        }
        parts.sort_by_key(|p| p.0);
        ensure!(!parts.is_empty(), "the ELF has nothing to load");
        let base = parts[0].0;
        let mut out = vec![];
        for (addr, bytes) in parts {
            ensure!(FLASH.contains(&addr), "segment at {addr:#x} is not in the Pico's flash");
            out.resize((addr - base) as usize, 0xFF);
            out.extend(bytes);
        }
        Ok(Self { base, bytes: out })
    }
}

/// A UF2 file, for copying onto the Pico's USB drive. Every sector touched is written whole.
pub fn uf2(images: &[Image]) -> Vec<u8> {
    let pages: Vec<(u32, Vec<u8>)> = images
        .iter()
        .flat_map(|image| {
            let mut bytes = image.bytes.clone();
            bytes.resize(bytes.len().next_multiple_of(SECTOR), 0xFF);
            let pages: Vec<_> =
                bytes.chunks(256).enumerate().map(|(i, p)| (image.base + i as u32 * 256, p.to_vec())).collect();
            pages
        })
        .collect();
    let mut out = vec![];
    for (i, (addr, page)) in pages.iter().enumerate() {
        const RP2040_FAMILY: u32 = 0xE48B_FF56;
        for word in [0x0A32_4655, 0x9E5D_5157, 0x2000, *addr, 256, i as u32, pages.len() as u32, RP2040_FAMILY] {
            out.extend(word.to_le_bytes());
        }
        out.extend(page);
        out.extend([0; 476 - 256]);
        out.extend(0x0AB1_6F30u32.to_le_bytes());
    }
    out
}

pub fn sign(key: &SigningKey, image: &[u8]) -> [u8; 64] {
    key.sign(&Sha512::digest(image)).to_bytes()
}

/// The key that proves an update came from this laptop. Created on first use, never leaves it.
pub fn signing_key() -> Result<SigningKey> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = PathBuf::from(std::env::var("HOME")?).join(".config/saab-link");
    let path = dir.join("signing.key");
    if let Ok(bytes) = std::fs::read(&path) {
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| anyhow::anyhow!("{} is damaged", path.display()))?;
        return Ok(SigningKey::from_bytes(&bytes));
    }
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let key = SigningKey::generate(&mut rand_core::OsRng);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    file.write_all(&key.to_bytes())?;
    Ok(key)
}
