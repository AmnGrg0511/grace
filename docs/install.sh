#!/bin/sh
# Grace installer — canonical copy lives at scripts/install.sh.
# Keep in sync; this copy is served at the shorter URL:
#   https://amngrg0511.github.io/grace/install.sh

set -eu

REPO="AmnGrg0511/grace"
DIR="${HOME}/.local/bin"
GOLD='\033[38;5;214m'
RED='\033[0;31m'
DIM='\033[2m'
OFF='\033[0m'

info()    { printf "${DIM}[grace]${OFF} %s\n" "$1"; }
warn()    { printf "${GOLD}[grace]${OFF} %s\n" "$1"; }
success() { printf "${GOLD}[grace]${OFF} %s\n" "$1"; }
error()   { printf "${RED}[grace] error:${OFF} %s\n" "$1" >&2; }
die()     { error "$1"; exit 1; }

# Detect platform
case "$(uname -s)" in
    Linux*)  os="linux" ;;
    Darwin*) os="darwin" ;;
    *) die "unsupported OS: $(uname -s)" ;;
esac
case "$(uname -m)" in
    x86_64)        arch="x86_64" ;;
    aarch64|arm64) arch="aarch64" ;;
    *) die "unsupported arch: $(uname -m)" ;;
esac
# musl on Linux for portability (no GLIBC dependency). The darwin release
# assets have no -unknown/-gnu suffix: the triple is $arch-apple-darwin.
if [ "$os" = "linux" ]; then
    target="${arch}-unknown-linux-musl"
else
    target="${arch}-apple-darwin"
fi

# Latest release tag from the GitHub API (fetched first so a failed
# connection is reported by name; no pipefail needed under plain sh)
info "resolving the latest release..."
api=$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest") \
    || die "could not reach the GitHub API"
version=$(printf '%s' "$api" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)
[ -n "$version" ] || die "could not determine the latest release"

# Download and install
info "installing grace ${version} for ${target}"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/grace.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
url="https://github.com/${REPO}/releases/download/${version}/grace-${target}.tar.gz"
curl -fsSL "$url" -o "${tmp}/grace.tar.gz" || die "download failed: ${url}"
tar -xzf "${tmp}/grace.tar.gz" -C "$tmp"

mkdir -p "$DIR"
mv "${tmp}/grace" "${DIR}/grace"
chmod +x "${DIR}/grace"

# PATH hint (report only — this script never edits your dotfiles)
case ":${PATH}:" in
    *":${DIR}:"*) ;;
    *)
        warn "${DIR} is not in PATH — add it once, e.g.:"
        info "echo 'export PATH=\"${DIR}:\$PATH\"' >> ~/.bashrc && source ~/.bashrc"
        ;;
esac

success "grace ${version} installed — run 'grace' to start"
info "shell completions: grace --completions bash|zsh|fish"
