//! Writes `contract/chat/v1/index.ts` from the Rust types (contract §10):
//! `cargo run -p earendel-chat --features ts --bin chat-contract [-- <repository root>]`.

fn main() {
    let root = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
    let path = root.join(earendel_chat::contract::PATH);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("contract folder");
    std::fs::write(&path, earendel_chat::contract::typescript()).expect("contract written");
    println!("{}", path.display());
}
