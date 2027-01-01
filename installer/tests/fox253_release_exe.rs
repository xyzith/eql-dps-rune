//! FOX-253: the exe that `rebuild.ps1 -BuildOnly` makes runs without the VC++ runtime and does not
//! tell who built it. The first build takes about five minutes, later ones reuse cargo's output.

#[allow(dead_code)]
mod common;

use std::sync::OnceLock;

use common::{ps, release_exe};

fn exe() -> &'static [u8] {
    static EXE: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    // A failed build fails each test, without building again.
    EXE.get_or_init(release_exe).as_ref().unwrap_or_else(|e| panic!("{e}"))
}

fn u16_at(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// The DLLs in the import and delay-import tables of a 64-bit exe, in lower case.
fn imported_dlls(exe: &[u8]) -> Vec<String> {
    let pe = u32_at(exe, 0x3c);
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0", "not an exe");
    let optional = pe + 24;
    assert_eq!(u16_at(exe, optional), 0x20b, "not a 64-bit exe");
    let sections = optional + u16_at(exe, pe + 20);
    let file_offset = |address: usize| {
        (0..u16_at(exe, pe + 6))
            .map(|n| sections + n * 40)
            .find_map(|s| {
                let inside = address.checked_sub(u32_at(exe, s + 12))?;
                (inside < u32_at(exe, s + 16)).then(|| u32_at(exe, s + 20) + inside)
            })
            .expect("an address inside a section")
    };
    let mut dlls = Vec::new();
    // Directory number, size of an entry, where the entry has the address of the name.
    for (directory, entry_size, name_at) in [(1, 20, 12), (13, 32, 4)] {
        let table = u32_at(exe, optional + 112 + directory * 8);
        if table == 0 {
            continue;
        }
        let mut entry = file_offset(table);
        while u32_at(exe, entry + name_at) != 0 {
            let name = &exe[file_offset(u32_at(exe, entry + name_at))..];
            let end = name.iter().position(|byte| *byte == 0).unwrap();
            dlls.push(String::from_utf8_lossy(&name[..end]).to_lowercase());
            entry += entry_size;
        }
    }
    dlls
}

/// How often `needle` is in `hay`, whatever the case of its ASCII letters.
fn count(hay: &[u8], needle: &[u8]) -> usize {
    let first = needle[0].to_ascii_lowercase();
    (0..hay.len().saturating_sub(needle.len() - 1))
        .filter(|&at| hay[at].to_ascii_lowercase() == first && hay[at..at + needle.len()].eq_ignore_ascii_case(needle))
        .count()
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox253_release_exe.rs in a normal WSL terminal, outside the sandbox")]
fn the_exe_needs_no_vc_runtime_fox253_ac7() {
    let dlls = imported_dlls(exe());
    assert!(dlls.iter().any(|dll| dll == "kernel32.dll"), "the import table was read: {dlls:?}");
    let runtime: Vec<_> = dlls.iter().filter(|dll| dll.starts_with("vcruntime") || dll.starts_with("msvcp")).collect();
    assert!(runtime.is_empty(), "imported from the VC++ runtime: {runtime:?}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox253_release_exe.rs in a normal WSL terminal, outside the sandbox")]
fn the_exe_does_not_name_the_builders_folder_fox253_ac7() {
    let home = ps("[Console]::OutputEncoding = [Text.Encoding]::UTF8; $env:USERPROFILE");
    assert!(home.contains(r":\") && home.len() > 4, "the builder's folder: {home}");
    let exe = exe();
    let mut found = Vec::new();
    for (form, path) in [("\\", home.clone()), ("/", home.replace('\\', "/")), ("\\\\", home.replace('\\', r"\\"))] {
        let utf16: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for (encoding, needle) in [("UTF-8", path.as_bytes()), ("UTF-16", &utf16)] {
            let times = count(exe, needle);
            if times > 0 {
                found.push(format!("{times} times with {form} in {encoding}"));
            }
        }
    }
    assert!(found.is_empty(), "the builder's user folder is in the exe: {found:?}");
}
