#!/usr/bin/env bash
# Pack the Claude Desktop extension (an MCP Bundle, .mcpb) around a built `nestegg` binary.
#   packaging/mcpb/pack.sh <version> <platform: darwin|win32> <binary> <out.mcpb>
# The binary is the CLI (`nestegg mcp` is the server); on Windows it's nestegg.exe, which
# Claude Desktop finds from the manifest's extension-less command.
set -euo pipefail
version=$1 platform=$2 binary=$3 out=$4
here=$(cd "$(dirname "$0")" && pwd)
dir=$(mktemp -d)
mkdir "$dir/server"
cp "$here/icon.png" "$dir/"
if [[ "$platform" == win32 ]]; then
  cp "$binary" "$dir/server/nestegg.exe"
else
  cp "$binary" "$dir/server/nestegg"
  chmod +x "$dir/server/nestegg"
fi
# This build's version, and only the platform the binary runs on.
sed -e "s/\"version\": \"0.0.0\"/\"version\": \"${version#v}\"/" \
  -e "s/\"platforms\": \[\"darwin\", \"win32\"\]/\"platforms\": [\"$platform\"]/" \
  "$here/manifest.json" > "$dir/manifest.json"
npx --yes @anthropic-ai/mcpb@2.1.2 validate "$dir/manifest.json"
npx --yes @anthropic-ai/mcpb@2.1.2 pack "$dir" "$out"
rm -rf "$dir"
