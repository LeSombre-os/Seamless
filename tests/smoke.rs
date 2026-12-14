#[test]
fn version_matches_crate_metadata() {
    assert_eq!(seamless::VERSION, env!("CARGO_PKG_VERSION"));
}
