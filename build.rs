//! Embeds the application icon (`assets/rustytouchpad.ico`) into the Windows executable, with no external tools or
//! crates: the `.ico` is packed into a COFF object holding one `.rsrc` section (the nine icon images and their icon
//! group), which the MSVC linker (`link.exe` or `rust-lld`) links into the PE resource directory. Explorer, the taskbar,
//! shortcuts and the Alt+Tab switcher then show RustyTouchpad's own icon instead of the generic executable icon.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/rustytouchpad.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    // (COFF machine type and the "RVA without image base" relocation of each architecture)
    let (machine, reloc) = match arch.as_str() {
        "x86_64" => (0x8664u16, 0x0003u16), // IMAGE_REL_AMD64_ADDR32NB
        "aarch64" => (0xAA64, 0x0002),      // IMAGE_REL_ARM64_ADDR32NB
        "x86" => (0x014C, 0x0007),          // IMAGE_REL_I386_DIR32NB
        _ => return,
    };
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = fs::read(manifest.join("assets/rustytouchpad.ico")).expect("read assets/rustytouchpad.ico");
    let images = parse_ico(&ico);
    assert!(!images.is_empty(), "assets/rustytouchpad.ico has no images");
    let rsrc = build_rsrc(&images);
    let obj = coff_object(machine, reloc, &rsrc.data, &rsrc.relocs);
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("rustytouchpad-icon.obj");
    fs::write(&out, obj).expect("write the icon object");
    println!("cargo:rustc-link-arg-bin=rustytouchpad={}", out.display());
}

struct IcoImage {
    width: u8,
    height: u8,
    colors: u8,
    planes: u16,
    bit_count: u16,
    data: Vec<u8>,
}

fn parse_ico(bytes: &[u8]) -> Vec<IcoImage> {
    if bytes.len() < 6 || u16::from_le_bytes([bytes[0], bytes[1]]) != 0 || u16::from_le_bytes([bytes[2], bytes[3]]) != 1 {
        return Vec::new();
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut images = Vec::with_capacity(count);
    for i in 0..count {
        let e = 6 + i * 16;
        if e + 16 > bytes.len() {
            break;
        }
        let size = u32::from_le_bytes([bytes[e + 8], bytes[e + 9], bytes[e + 10], bytes[e + 11]]) as usize;
        let off = u32::from_le_bytes([bytes[e + 12], bytes[e + 13], bytes[e + 14], bytes[e + 15]]) as usize;
        if size == 0 || off + size > bytes.len() {
            continue;
        }
        images.push(IcoImage {
            width: bytes[e],
            height: bytes[e + 1],
            colors: bytes[e + 2],
            planes: u16::from_le_bytes([bytes[e + 4], bytes[e + 5]]),
            bit_count: u16::from_le_bytes([bytes[e + 6], bytes[e + 7]]),
            data: bytes[off..off + size].to_vec(),
        });
    }
    images
}

struct Rsrc {
    data: Vec<u8>,
    /// Offsets (inside `data`) of every `IMAGE_RESOURCE_DATA_ENTRY.OffsetToData` field: those hold RVAs and need an
    /// ADDR32NB relocation against the section symbol.
    relocs: Vec<u32>,
}

fn write_dir(buf: &mut Vec<u8>, id_entries: u16) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
    buf.extend_from_slice(&id_entries.to_le_bytes());
}

fn write_entry(buf: &mut Vec<u8>, id: u32, offset: u32, is_dir: bool) {
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(&(if is_dir { 0x8000_0000 | offset } else { offset }).to_le_bytes());
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn build_rsrc(images: &[IcoImage]) -> Rsrc {
    let n = images.len();
    // GRPICONDIR: header, then one GRPICONDIRENTRY per image carrying its RT_ICON id (1-based) instead of a file offset.
    let mut group = Vec::with_capacity(6 + 14 * n);
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    group.extend_from_slice(&(n as u16).to_le_bytes());
    for (i, im) in images.iter().enumerate() {
        group.push(im.width);
        group.push(im.height);
        group.push(im.colors);
        group.push(0);
        group.extend_from_slice(&im.planes.to_le_bytes());
        group.extend_from_slice(&im.bit_count.to_le_bytes());
        group.extend_from_slice(&(im.data.len() as u32).to_le_bytes());
        group.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }

    // Three-level tree: type (3 = RT_ICON, 14 = RT_GROUP_ICON) -> id -> language 0x0409 -> IMAGE_RESOURCE_DATA_ENTRY.
    let type3 = 32usize;
    let type14 = type3 + 16 + 8 * n;
    let icon_langs = type14 + 24;
    let group_lang = icon_langs + 24 * n;
    let icon_entries = group_lang + 24;
    let group_entry = icon_entries + 16 * n;
    let blobs = group_entry + 16;

    let mut data = Vec::new();
    // root directory
    write_dir(&mut data, 2);
    write_entry(&mut data, 3, type3 as u32, true);
    write_entry(&mut data, 14, type14 as u32, true);
    assert_eq!(data.len(), type3);
    // RT_ICON directory and RT_GROUP_ICON directory
    write_dir(&mut data, n as u16);
    for i in 0..n {
        write_entry(&mut data, (i + 1) as u32, (icon_langs + 24 * i) as u32, true);
    }
    assert_eq!(data.len(), type14);
    write_dir(&mut data, 1);
    write_entry(&mut data, 1, group_lang as u32, true);
    assert_eq!(data.len(), icon_langs);
    // language directories
    for i in 0..n {
        write_dir(&mut data, 1);
        write_entry(&mut data, 0x0409, (icon_entries + 16 * i) as u32, false);
    }
    assert_eq!(data.len(), group_lang);
    write_dir(&mut data, 1);
    write_entry(&mut data, 0x0409, group_entry as u32, false);
    assert_eq!(data.len(), icon_entries);
    // data entries (the OffsetToData field starts each 16-byte entry)
    let mut relocs = Vec::with_capacity(n + 1);
    let mut blob_offsets = Vec::with_capacity(n);
    let mut cursor = blobs;
    for im in images {
        blob_offsets.push(cursor);
        cursor = (cursor + im.data.len() + 3) & !3;
    }
    let group_blob = cursor;
    for (i, im) in images.iter().enumerate() {
        relocs.push(data.len() as u32);
        data.extend_from_slice(&(blob_offsets[i] as u32).to_le_bytes()); // addend fixed up by the relocation
        data.extend_from_slice(&(im.data.len() as u32).to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes()); // CodePage
        data.extend_from_slice(&0u32.to_le_bytes()); // Reserved
    }
    assert_eq!(data.len(), group_entry);
    relocs.push(data.len() as u32);
    data.extend_from_slice(&(group_blob as u32).to_le_bytes());
    data.extend_from_slice(&(group.len() as u32).to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(data.len(), blobs);
    // raw icon images and the icon group
    for (i, im) in images.iter().enumerate() {
        assert_eq!(data.len(), blob_offsets[i]);
        data.extend_from_slice(&im.data);
        align4(&mut data);
    }
    assert_eq!(data.len(), group_blob);
    data.extend_from_slice(&group);
    align4(&mut data);

    Rsrc { data, relocs }
}

fn coff_object(machine: u16, reloc_type: u16, data: &[u8], relocs: &[u32]) -> Vec<u8> {
    let data_len = (data.len() + 3) & !3;
    let header_len = 20 + 40;
    let reloc_off = header_len + data_len;
    let sym_off = reloc_off + relocs.len() * 10;
    let sym_count = 2u32; // section symbol + its one aux section definition
    let str_off = sym_off + sym_count as usize * 18;
    let mut out = Vec::with_capacity(str_off + 4);
    // COFF file header
    out.extend_from_slice(&machine.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    out.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    out.extend_from_slice(&(sym_off as u32).to_le_bytes());
    out.extend_from_slice(&sym_count.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    out.extend_from_slice(&0u16.to_le_bytes()); // Characteristics
    // section header
    out.extend_from_slice(b".rsrc\0\0\0");
    out.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize (objects leave this zero)
    out.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    out.extend_from_slice(&(data_len as u32).to_le_bytes()); // SizeOfRawData
    out.extend_from_slice(&(header_len as u32).to_le_bytes()); // PointerToRawData
    out.extend_from_slice(&(reloc_off as u32).to_le_bytes()); // PointerToRelocations
    out.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    out.extend_from_slice(&(relocs.len() as u16).to_le_bytes()); // NumberOfRelocations
    out.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    out.extend_from_slice(&0x4030_0040u32.to_le_bytes()); // initialized data | read | align 4 bytes
    out.extend_from_slice(data);
    while out.len() < header_len + data_len {
        out.push(0);
    }
    // relocations: every data entry's RVA field = ".rsrc" section symbol + its offset inside the section
    for r in relocs {
        out.extend_from_slice(&r.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex: the .rsrc section symbol
        out.extend_from_slice(&reloc_type.to_le_bytes());
    }
    assert_eq!(out.len(), sym_off);
    // symbol 0: the .rsrc section, followed by its aux section definition
    out.extend_from_slice(b".rsrc\0\0\0");
    out.extend_from_slice(&0u32.to_le_bytes()); // Value
    out.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber
    out.extend_from_slice(&0u16.to_le_bytes()); // Type
    out.push(3); // StorageClass: IMAGE_SYM_CLASS_STATIC
    out.push(1); // NumberOfAuxSymbols
    out.extend_from_slice(&(data_len as u32).to_le_bytes()); // Length
    out.extend_from_slice(&(relocs.len() as u16).to_le_bytes()); // NumberOfRelocations
    out.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    out.extend_from_slice(&0u32.to_le_bytes()); // CheckSum
    out.extend_from_slice(&0i16.to_le_bytes()); // Number
    out.push(0); // Selection
    out.extend_from_slice(&[0u8; 3]); // padding to the 18-byte aux record
    // string table: a zero length prefix
    out.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(out.len(), str_off + 4);
    out
}
