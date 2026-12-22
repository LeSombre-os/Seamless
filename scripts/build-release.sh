#!/usr/bin/env bash
# Construit une archive de release locale (Linux/macOS), sans signature.
# Refuse un working tree sale sauf avec --allow-dirty.
set -euo pipefail

allow_dirty=0
skip_tests=0
output_dir="target/dist"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --allow-dirty) allow_dirty=1 ;;
    --skip-tests) skip_tests=1 ;;
    --output)
      shift
      [ "$#" -gt 0 ] || { echo "argument manquant pour --output" >&2; exit 2; }
      output_dir="$1"
      ;;
    -h|--help)
      echo "Usage: scripts/build-release.sh [--allow-dirty] [--skip-tests] [--output DIR]"
      exit 0
      ;;
    *)
      echo "option inconnue : $1" >&2
      exit 2
      ;;
  esac
  shift
done

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if [ "$allow_dirty" -eq 0 ]; then
  if [ -n "$(git status --porcelain)" ]; then
    echo "Working tree sale : committer ou utiliser --allow-dirty." >&2
    exit 1
  fi
fi

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | sed -n '1p')"
if [ -z "$version" ]; then
  echo "Version introuvable dans Cargo.toml" >&2
  exit 1
fi

if [ "$skip_tests" -eq 0 ]; then
  cargo fmt --all -- --check
  cargo clippy --locked --all-targets --features audio,ui -- -D warnings
  cargo test --locked --all-targets
fi

cargo build --locked --release

case "$(uname -s)" in
  Darwin) os="macos" ;;
  Linux) os="linux" ;;
  MINGW*|MSYS*|CYGWIN*) os="windows" ;;
  *) os="unknown" ;;
esac
case "$(uname -m)" in
  arm64|aarch64) arch="arm64" ;;
  x86_64|amd64) arch="x64" ;;
  *) arch="$(uname -m)" ;;
esac

binary="target/release/seamless"
if [ "$os" = "windows" ]; then
  binary="target/release/seamless.exe"
fi
if [ ! -x "$binary" ]; then
  echo "Binaire absent : $binary (la feature ui est requise)" >&2
  exit 1
fi

stage="target/package/seamless-$version-$os-$arch"
rm -rf "$stage"
mkdir -p "$stage" "$output_dir"
cp "$binary" README.md LICENSE "$stage/"

archive="$output_dir/seamless-$version-$os-$arch.tar.gz"
tar -czf "$archive" -C "$stage" .

echo "Archive : $archive"
if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "$archive"
elif command -v shasum >/dev/null 2>&1; then
  shasum -a 256 "$archive"
fi
