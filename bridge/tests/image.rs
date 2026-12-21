use saab_link::image::*;

/// A minimal 32-bit ARM ELF with the given (load address, bytes) segments.
fn elf(segments: &[(u32, &[u8])]) -> Vec<u8> {
    let mut out = vec![0x7F, b'E', b'L', b'F', 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let half = |v: u16, o: &mut Vec<u8>| o.extend(v.to_le_bytes());
    let word = |v: u32, o: &mut Vec<u8>| o.extend(v.to_le_bytes());
    half(2, &mut out);
    half(40, &mut out);
    for v in [1, 0, 52, 0, 0] {
        word(v, &mut out)
    }
    for v in [52, 32, segments.len() as u16, 40, 0, 0] {
        half(v, &mut out)
    }
    let mut at = 52 + 32 * segments.len() as u32;
    for (addr, data) in segments {
        // virtual address differs from the load address, as it does for .data
        for v in [1, at, 0x2000_0000, *addr, data.len() as u32, data.len() as u32, 5, 4] {
            word(v, &mut out)
        }
        at += data.len() as u32;
    }
    for (_, data) in segments {
        out.extend(*data)
    }
    out
}

#[test]
fn flattens_segments_by_load_address_and_fills_gaps_as_erased_flash() {
    let img = Image::from_elf(&elf(&[(0x1000_7000, &[1, 2]), (0x1000_7004, &[3])])).unwrap();
    assert_eq!((img.base, img.bytes.as_slice()), (0x1000_7000, &[1, 2, 0xFF, 0xFF, 3][..]));
}

#[test]
fn rejects_things_that_are_not_firmware() {
    assert!(Image::from_elf(b"hello").is_err());
    assert!(Image::from_elf(&elf(&[(0x2000_0000, &[1])])).is_err());
}

#[test]
fn uf2_covers_whole_sectors_with_numbered_blocks() {
    let a = Image { base: 0x1000_0000, bytes: vec![1; 300] };
    let b = Image { base: 0x1000_7000, bytes: vec![2; 4097] };
    let out = uf2(&[a, b]);
    assert_eq!(out.len() % 512, 0);
    let word = |block: &[u8], i: usize| u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
    let blocks: Vec<_> = out.chunks(512).collect();
    assert_eq!(blocks.len(), (4096 + 8192) / 256);
    for (i, b) in blocks.iter().enumerate() {
        assert_eq!([word(b, 0), word(b, 1), word(b, 2)], [0x0A32_4655, 0x9E5D_5157, 0x2000]);
        assert_eq!([word(b, 4), word(b, 5), word(b, 6), word(b, 7)], [256, i as u32, blocks.len() as u32, 0xE48B_FF56]);
        assert_eq!(word(b, 127), 0x0AB1_6F30);
    }
    assert_eq!(word(blocks[16], 3), 0x1000_7000);
    assert_eq!((blocks[1][32 + 43], blocks[1][32 + 44]), (1, 0xFF));
}

#[test]
fn signature_verifies_against_the_digest_the_pico_computes() {
    use ed25519_dalek::{Signature, SigningKey};
    use sha2::{Digest, Sha512};
    let key = SigningKey::from_bytes(&[7; 32]);
    let sig = sign(&key, b"firmware");
    let digest = Sha512::digest(b"firmware");
    assert!(key.verifying_key().verify_strict(&digest, &Signature::from_bytes(&sig)).is_ok());
    assert!(key.verifying_key().verify_strict(&Sha512::digest(b"tampered"), &Signature::from_bytes(&sig)).is_err());
}
