//! Puts `assets/icon.ico` into the Windows exe, where Explorer, the installer's shortcut and the
//! window (`main.rs`) take it from. Writes the linker's resource file itself, so there is no
//! resource compiler to install and type checks from Linux still work. `rune-update` has such a
//! writer too, but it also wants an application manifest file, which this repo does not have.

use std::path::PathBuf;

/// `rune::set_app_icon_resource` in `main.rs` names the same id.
const ICON_ID: u16 = 1;
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/icon.ico");
    // Only Microsoft's linker takes a .res file.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = std::fs::read("assets/icon.ico").expect("assets/icon.ico");
    let res = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("icon.res");
    std::fs::write(&res, resources(&ico)).unwrap();
    println!("cargo::rustc-link-arg-bins={}", res.display());
}

/// The .ico as a .res file: one resource for each image, and the group that lists them.
fn resources(ico: &[u8]) -> Vec<u8> {
    // A 32-bit .res file starts with an empty resource.
    let mut res = resource(0, 0, &[]);
    // The same header and entries as the .ico, but an entry ends in its image's id, not its offset.
    let mut group = ico[..6].to_vec();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    for (id, entry) in (1..=count).zip(ico[6..].chunks_exact(16)) {
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let (len, offset) = (number(8), number(12));
        res.extend(resource(RT_ICON, id, &ico[offset..offset + len]));
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    res.extend(resource(RT_GROUP_ICON, ICON_ID, &group));
    res
}

fn resource(kind: u16, id: u16, data: &[u8]) -> Vec<u8> {
    const HEADER: u32 = 32;
    let mut out = Vec::new();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(HEADER.to_le_bytes());
    // 0xFFFF: the type and the name are numbers, not text.
    for half in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(half.to_le_bytes());
    }
    // Data version, flags and language, version, characteristics: none.
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}
