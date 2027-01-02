#!/usr/bin/env bash
# Moves the llama.cpp submodule to another release and regenerates everything derived from it.
#
# Usage: plugins/llm/scripts/bump.sh <bTAG>     for example: bump.sh b13887
#
# Touches only the llama.cpp submodule, sys/src/lib.rs, sys/src/bindings.rs and
# sys/src/HEADER_SHA256. Commits nothing. Portable to macOS bash 3.2 and Linux.

set -euo pipefail

llm="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
sys="$llm/sys"
upstream="$sys/llama.cpp"

die() {
  echo "bump: $*" >&2
  exit 1
}

tag="${1:-}"
[[ "$tag" =~ ^b[0-9]+$ ]] || die "usage: bump.sh <bTAG>, for example bump.sh b13887"
# Without this check, git would run in the surrounding repository.
[ -e "$upstream/.git" ] ||
  die "the submodule is missing; run: git submodule update --init --checkout --depth 1 plugins/llm/sys/llama.cpp"
[ -z "$(git -C "$upstream" status --porcelain)" ] || die "the submodule has local changes"

git -C "$upstream" fetch --depth 1 origin "refs/tags/$tag:refs/tags/$tag"
git -C "$upstream" -c advice.detachedHead=false checkout "refs/tags/$tag"
commit="$(git -C "$upstream" rev-parse HEAD)"

lib="$sys/src/lib.rs"
out="$(mktemp "$lib.XXXXXX")"
trap 'rm -f "$out"' EXIT
sed -e "s/^\(pub const LLAMA_CPP_TAG: &str = \"\).*\(\";\)\$/\1$tag\2/" \
  -e "s/^\(pub const LLAMA_CPP_COMMIT: &str = \"\).*\(\";\)\$/\1$commit\2/" "$lib" >"$out"
grep -q "LLAMA_CPP_TAG: &str = \"$tag\"" "$out" && grep -q "LLAMA_CPP_COMMIT: &str = \"$commit\"" "$out" ||
  die "could not rewrite the pin in $lib"
chmod 644 "$out"
mv -f "$out" "$lib"

"$llm/scripts/gen-bindings.sh"

cat <<EOF

llama.cpp is now at $tag ($commit). Update the pin in sys/README.md, then run the gates from
plugins/llm:

  cargo test -p frust-llm-sys
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check
  cargo ndk -t arm64-v8a build -p frust-llm-sys --release
  cargo check -p frust-llm-sys --target aarch64-apple-ios --target aarch64-apple-ios-sim   # on a Mac

Commit the submodule, sys/src/lib.rs, sys/src/bindings.rs, sys/src/HEADER_SHA256 and
sys/README.md together.
EOF
