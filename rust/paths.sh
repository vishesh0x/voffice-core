#!/usr/bin/env bash
# A library that ships must not show the folders (and with them the user name) of the computer that built it.
#   paths.sh flags        the rustc flags that write short names in place of these folders, for CARGO_ENCODED_RUSTFLAGS
#   paths.sh check FILE…  fails when a file holds such a folder
# A fault still names its crate and file: /cargo/registry/src/…/rsa-0.10.0/src/private_key.rs, core/src/sheet.rs.
# (Cargo's own trim-paths does the same from Rust 1.101 on; this works with the older Rust that rust-toolchain.toml has.)
set -euo pipefail
rust="$(cd "$(dirname "$0")" && pwd -P)"
code="$(dirname "$rust")"
home="${HOME%/}"
cargo="${CARGO_HOME:-$home/.cargo}"; cargo="${cargo%/}"
rustup="${RUSTUP_HOME:-$home/.rustup}"; rustup="${rustup%/}"

case "${1:-}" in
  flags)
    s=$'\x1f'
    out="${CARGO_ENCODED_RUSTFLAGS:-}"
    # Flags that the person set stay: here one argument between two spaces, as cargo reads RUSTFLAGS.
    if [ -z "$out" ] && [ -n "${RUSTFLAGS:-}" ]; then
      read -r -a own <<< "$RUSTFLAGS"
      for f in "${own[@]}"; do out="$out${out:+$s}$f"; done
    fi
    # rustc takes the last one that fits, so the widest folder comes first.
    add() { [ -z "$1" ] || out="$out${out:+$s}--remap-path-prefix=$1=$2"; }
    add "$home" /build
    add "$code" /voffice-core
    add "$rustup" /rustup
    add "$cargo" /cargo
    # A home folder can be a link, and cargo then gives the name behind it.
    for d in "$home=/build" "$rustup=/rustup" "$cargo=/cargo"; do
      real="$(cd "${d%=*}" 2>/dev/null && pwd -P || true)"
      if [ -n "$real" ] && [ "$real" != "/" ] && [ "$real" != "${d%=*}" ]; then add "$real" "${d##*=}"; fi
    done
    printf '%s\n' "$out"
    ;;
  check)
    shift
    bad=0
    for f in "$@"; do
      [ -f "$f" ] || { echo "native core: no file $f" >&2; exit 1; }
      args=(-e "/.cargo/registry/" -e "$code/" -e "$cargo/")
      [ -z "$home" ] || args+=(-e "$home/")
      n="$(LC_ALL=C grep -a -c -F "${args[@]}" "$f" || true)"
      if [ "${n:-0}" -ne 0 ]; then
        echo "native core: $f shows folders of this computer, for example:" >&2
        LC_ALL=C tr -c '[:print:]' '\n' < "$f" | LC_ALL=C grep -F "${args[@]}" | cut -c1-200 | sed -n 1,3p >&2 || true
        bad=1
      fi
    done
    exit $bad
    ;;
  *) echo "usage: paths.sh flags | check FILE…" >&2; exit 2 ;;
esac
