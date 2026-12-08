#!/usr/bin/env bash
# Pack the Claude plugin around a built `nestegg` binary. People upload the zip in the Claude
# desktop app (Settings > Plugins > Upload a plugin); Claude then runs `nestegg mcp` on their
# computer for chats, Cowork and Claude Code.
#   packaging/claude-plugin/pack.sh <version> <binary> <out.zip>
# A binary named *.exe makes a Windows plugin; anything else is run as `nestegg`.
set -euo pipefail
version=$1 binary=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
out=$(cd "$(dirname "$out")" && pwd)/$(basename "$out")
dir=$(mktemp -d)
root="$dir/nestegg"
mkdir -p "$root/.claude-plugin" "$root/server"
cp -R "$here/skills" "$root/"
exe=nestegg
[[ "$binary" == *.exe ]] && exe=nestegg.exe
cp "$binary" "$root/server/$exe"
chmod +x "$root/server/$exe"
sed "s/\"version\": \"0.0.0\"/\"version\": \"${version#v}\"/" "$here/plugin.json" > "$root/.claude-plugin/plugin.json"
cat > "$root/.mcp.json" <<JSON
{
  "mcpServers": {
    "nestegg": {
      "command": "\${CLAUDE_PLUGIN_ROOT}/server/$exe",
      "args": ["mcp"]
    }
  }
}
JSON
rm -f "$out"
(cd "$dir" && zip -qr "$out" nestegg)
rm -rf "$dir"
unzip -l "$out"
