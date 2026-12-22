#!/bin/sh
# Installs Keepsake on a Linux server, or continues a setup that was interrupted:
#   curl -fsSL https://foxy17.github.io/keepsake/install.sh | sh
# It downloads the latest server files from GitHub, checks them and starts `keepsake setup`.
# Set KEEPSAKE_DIR to use another folder than ~/keepsake.
set -eu
umask 077

fail() { echo "Error: $*" >&2; exit 1; }

# Everything is in a function, so a download that breaks off runs nothing.
main() {
  releases=${KEEPSAKE_RELEASES:-https://github.com/foxy17/keepsake/releases}
  dir=${KEEPSAKE_DIR:-$HOME/keepsake}
  [ "$(uname -s)" = Linux ] || fail 'This installs Keepsake on a Linux server. On Windows, use the EXE from the releases page.'
  for tool in bash curl tar sha256sum flock; do
    command -v "$tool" >/dev/null || fail "Install $tool first."
  done

  if [ ! -f "$dir/keepsake" ]; then
    latest=$(curl -fsSIL -o /dev/null -w '%{url_effective}' "$releases/latest") || fail 'Cannot reach GitHub.'
    version=${latest##*/v}
    case $version in '' | *[!0-9.]*) fail 'GitHub did not name a latest version.' ;; esac
    echo "Downloading Keepsake $version"
    name=keepsake-v$version-server.tar.gz
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    curl -fsSL --retry 3 -o "$tmp/$name" "$releases/download/v$version/$name"
    curl -fsSL --retry 3 -o "$tmp/SHA256SUMS.txt" "$releases/download/v$version/SHA256SUMS.txt"
    (cd "$tmp" && grep -F " $name" SHA256SUMS.txt | sha256sum -c --quiet -) || fail 'The download is damaged. Try again.'
    mkdir "$tmp/files"
    tar -xzf "$tmp/$name" --no-same-owner -C "$tmp/files"
    [ -f "$tmp/files/keepsake" ] || fail "Keepsake $version does not have this installer yet. See https://foxy17.github.io/keepsake/guide/docker-and-vps/"
    mv "$tmp/files/keepsake" "$tmp/keepsake"
    mkdir -p "$dir"
    # An installation made by hand keeps its files. `keepsake update` brings them up to date.
    # .installing tells it apart from an interrupted copy of our own.
    if [ ! -f "$dir/.installing" ] && { [ -f "$dir/.env" ] || [ -f "$dir/docker-compose.yml" ]; }; then
      grep -qs '^KEEPSAKE_VERSION=' "$dir/.env" ||
        fail "There is already a Keepsake in $dir. Nothing changed. Add the version you run now to $dir/.env, such as KEEPSAKE_VERSION=0.4.7 (App settings shows it), then try again."
    else
      touch "$dir/.installing"
      cp -R "$tmp/files/." "$dir/"
    fi
    # Last, because this file marks the download as complete.
    cp "$tmp/keepsake" "$dir/keepsake.new"
    chmod 755 "$dir/keepsake.new"
    mv "$dir/keepsake.new" "$dir/keepsake"
    rm -f "$dir/.installing"
    rm -rf "$tmp"
    trap - EXIT
  fi

  # The script itself arrives on stdin, so questions are read from the terminal.
  if [ -t 0 ] || ! (: </dev/tty) 2>/dev/null; then
    exec "$dir/keepsake" setup "$@"
  fi
  exec "$dir/keepsake" setup "$@" </dev/tty
}

main "$@"
