# Source from the repository root before entering a Cargo workspace.
earendel_release_paths() {
  local target="$1" encoded c_path_flags mapping escaped
  # Cargo's encoded form preserves paths with spaces. Later, more-specific mappings take priority.
  encoded="${CARGO_ENCODED_RUSTFLAGS:-}"
  if [ -z "$encoded" ] && [ -n "${RUSTFLAGS:-}" ]; then
    encoded="$(printf '%s' "$RUSTFLAGS" | tr -s '[:space:]' '\037')"
  fi
  c_path_flags=""
  for mapping in "$HOME=/home/build" "${CARGO_HOME:-$HOME/.cargo}=/cargo" \
      "${RUSTUP_HOME:-$HOME/.rustup}=/rustup" "$(rustc --print sysroot)=/rust" \
      "$(pwd -P)=/sources/earendel" "$target=/build"; do
    encoded="${encoded:+$encoded$'\x1f'}--remap-path-prefix=$mapping"
    printf -v escaped '%q' "-ffile-prefix-map=$mapping"
    c_path_flags="${c_path_flags:+$c_path_flags }$escaped"
  done
  export CARGO_ENCODED_RUSTFLAGS="$encoded" CC_SHELL_ESCAPED_FLAGS=1
  export CFLAGS="${CFLAGS:+$CFLAGS }$c_path_flags" CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }$c_path_flags"
}
