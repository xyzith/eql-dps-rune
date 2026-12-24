#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The icon build.rs put into the exe (its `ICON_ID`). A window does not take it by itself.
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    eql_dps::app().run();
}

#[cfg(test)]
mod tests {
    /// Rune asks Windows for sizes up to 128 px, which should not need the PNG decoder.
    #[test]
    fn icon_sizes_up_to_128_px_are_bitmaps() {
        let ico = include_bytes!("../assets/icon.ico");
        let images = ico[6..].chunks(16).take(ico[4].into()).map(|entry| {
            let offset = u32::from_le_bytes(entry[12..].try_into().unwrap()) as usize;
            // 0 stands for 256.
            (if entry[0] == 0 { 256 } else { entry[0].into() }, ico[offset..].starts_with(b"\x89PNG"))
        });
        let (small, large): (Vec<(u32, bool)>, Vec<_>) = images.partition(|(size, _)| *size <= 128);
        assert!(small.iter().all(|(_, png)| !png), "{small:?}");
        assert!([16, 32, 48, 128].iter().all(|size| small.iter().any(|(s, _)| s == size)), "{small:?}");
        assert_eq!(large, [(256, true)]);
    }
}
