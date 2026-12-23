#[test]
fn fight_parse_and_scan_do_not_read_the_clock() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    for name in ["fight.rs", "parse.rs", "scan.rs"] {
        let src = std::fs::read_to_string(dir.join(name)).expect(name);
        assert!(!src.contains("SystemTime"), "{name}");
        assert!(!src.contains("Instant"), "{name}");
    }
}
