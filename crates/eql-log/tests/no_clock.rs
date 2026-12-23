#[test]
fn time_and_hub_do_not_read_the_clock() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    for name in ["time.rs", "hub.rs", "tail.rs"] {
        let src = std::fs::read_to_string(dir.join(name)).expect(name);
        assert!(!src.contains("SystemTime"), "{name}");
        assert!(!src.contains("Instant"), "{name}");
    }
}
