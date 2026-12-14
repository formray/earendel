//! The committed TypeScript contract is what the Rust types generate (contract §10).

#[test]
fn the_committed_typescript_matches_the_rust_types() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(earendel_chat::contract::PATH);
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == earendel_chat::contract::typescript(),
        "{} differs from the Rust types: run `cargo run -p earendel-chat --features ts --bin chat-contract`",
        path.display()
    );
    assert!(committed.contains(&format!(
        "export const PROTOCOL_VERSION = \"{}\";",
        earendel_chat::model::PROTOCOL
    )));
}
