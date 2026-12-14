# Third-party crates of earendel-chat

Added 2026-12-03 for Earendel's own chat backend (`host/crates/chat`,
docs/0.5.0/chat-protocol.md). Fetched once at build time from crates.io, pinned with `=` in
`host/crates/chat/Cargo.toml` and by checksum in `host/Cargo.lock`; nothing is downloaded at run
time. Every license is compatible with AGPL-3.0. License texts of the direct dependencies are in
`scripts/licenses/` (`sqlite-vec-MIT.txt`, `ts-rs-MIT.txt`).

- **sqlite-vec** 0.1.6 (MIT OR Apache-2.0, Alex Garcia): vector search inside the chat's SQLite
  database for documents search. Its C source (`sqlite-vec.c`) is compiled into the host and
  registered with the bundled SQLite of `rusqlite` (already in the lock).
- **ts-rs** 12.0.1 and ts-rs-macros 12.0.1 (MIT, Moritz Bischof): generate
  `contract/chat/v1/index.ts` from the Rust types. Only with the crate's `ts` feature, which the
  contract generator and the crate's tests turn on; the shipped `earendel-host` is built without it.
- termcolor 1.4.1 (Unlicense OR MIT): a dependency of ts-rs-macros' build, not in the shipped host.

New crates in the lock file with this change:

| Crate | Version | License | sha256 (Cargo.lock) |
|---|---|---|---|
| sqlite-vec | 0.1.6 | MIT OR Apache-2.0 | `4ec77b84fb8dd5f0f8def127226db83b5d1152c5bf367f09af03998b76ba554a` |
| ts-rs | 12.0.1 | MIT | `756050066659291d47a554a9f558125db17428b073c5ffce1daf5dcb0f7231d8` |
| ts-rs-macros | 12.0.1 | MIT | `38d90eea51bc7988ef9e674bf80a85ba6804739e535e9cab48e4bb34a8b652aa` |
| termcolor | 1.4.1 | Unlicense OR MIT | `06794f8f6c5c898b3275aebefa6b8a1cb24cd2c6c79397ab15774837a0bc5755` |
