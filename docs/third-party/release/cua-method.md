# Cua driver 0.73.7 for Earendel macOS arm64

## Inputs

* Repository https://github.com/trycua/cua at tag `cua-driver-rs-v0.73.7` resolved to `fb3fb6b9a05ac64c9a3775e226814aab2718a0c9`. Fetched manifests, lockfile, upstream notices and release workflow matched the repository tree blobs for that revision.
* The published release workflow `.github/workflows/cd-rust-cua-driver.yml` at line 819 selects `cua-driver`, `cursor-theme-cli` and `cua-driver-sdk` together for `aarch64-apple-darwin` with the lockfile. Their feature unification matters. A driver-only query would drop `zlib-rs` 0.6.6 despite the string in the delivered code.
* `libs/cua-driver/rust/Cargo.lock` SHA-256 `c50545542c3af2bc87c2205c46fdf2f2b2384068842613bcd216641ab5d5cd73`.
* The Earendel build cache archive `cua-driver-rs-0.73.7-darwin-arm64.tar.gz` SHA-256 `6606a4c3fc9915f704f72d930ec4282851ebf0478a9ae786371d180e96e3f417` matched the project pin. The installed RC8 driver has the same 18,011,088 bytes in ARM64 `__TEXT,__text` as the archive's driver, SHA-256 `de62169f1c718d9f8b9f767de78a2b9c994acafe7b932457f07465053885ac64`. This comparison excludes signatures and the non-code sections.
* Upstream `LICENSE.md`, the cursor-motion crate licence and the RC8 Cua MIT notice have identical SHA-256 `c0779290c1d4783169aa3dbfb55feb505e563ef8a004bbf55298ceffcfbda8d9`. Upstream `libs/cua-driver/rust/THIRD_PARTY_NOTICES.md` and the RC8 Cua third-party notice have identical SHA-256 `5860ee54b73d3d84f8af8a3c3fc996739755297d91e259314416378548ee8f6d`.

## Reproduction on a source checkout

In `libs/cua-driver/rust` at the pinned revision use the following metadata-only query.

```sh
cargo tree --locked --target aarch64-apple-darwin -p cua-driver -p cursor-theme-cli -p cua-driver-sdk -e normal --prefix depth --format '{p}'
```

Take just the first root, `0cua-driver`, through the line before the next depth-zero root, and deduplicate by name/version. Exclude the ten first-party workspace packages already covered by the Cua notices. This yields 324 registry packages. For this audit the query used the exact published manifests and lockfile, with empty source placeholders at paths from the Git tree so that Cargo could discover targets in the metadata copy. No Rust build or driver invocation was performed.

## Coverage

For all 324 packages the downloaded or cached registry archive matched the SHA-256 in the lockfile. Each package name, version and licence came from its own published manifest. Local notice files were taken byte-for-byte from those archives. Where an archive lacked a top-level notice, a licence was fetched from the repository at its recorded Cargo VCS revision. For 13 objc2-family packages the upstream licensing declaration links to the MIT terms. A reference copy of those standard terms from SPDX v3.27.0 is included separately. The inventory includes 234 unique SHA-256-addressed notice texts. The evidence TSV links packages to checksums, source paths and supplementary URLs.

All 125 distinct registry paths visible in the RC8 driver, matched by `registry/src/[^/]+/([A-Za-z0-9._+-]+)/`, are present. The graph deliberately includes normal dependency edges such as proc macros that may not contribute linked code. Binary paths provide a lower bound. This is a conservative source inventory for this target and selection, without a linker map, an audit of every vendored source header or a legal determination.
