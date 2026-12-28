#!/usr/bin/env bash
# Скачивает официальный llama.cpp и кладёт в src-tauri/bin/llama, откуда он попадёт в пакет.
set -euo pipefail
dest="$(cd "$(dirname "$0")/.." && pwd)/src-tauri/bin/llama"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

auth=()
[ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
curl -fsSL "${auth[@]}" "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=15" -o "$work/releases.json"
# В самом новом выпуске нужного архива может не быть, поэтому смотрим несколько последних.
read -r tag url digest < <(jq -r '[.[] | .tag_name as $t | .assets[]
  | select(.name | test("^llama-.*-bin-ubuntu-x64\\.tar\\.gz$"))
  | "\($t) \(.browser_download_url) \(.digest)"][0]' "$work/releases.json")

curl -fsSL "$url" -o "$work/llama.tar.gz"
echo "${digest#sha256:}  $work/llama.tar.gz" | sha256sum -c -
mkdir "$work/files"
tar -xzf "$work/llama.tar.gz" -C "$work/files"
bin="$(dirname "$(find "$work/files" -name llama-completion | head -1)")"
mkdir -p "$dest"
# -L: символические ссылки на библиотеки превращаются в файлы.
cp -L "$bin/llama-server" "$bin/llama-completion" "$bin"/*.so* "$dest/"
curl -fsSL "https://raw.githubusercontent.com/ggml-org/llama.cpp/$tag/LICENSE" -o "$dest/LICENSE-llama.cpp"
"$dest/llama-completion" --version
"$dest/llama-server" --version
