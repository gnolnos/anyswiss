#!/usr/bin/env bash
# Asks an installed copy who it is, without a window: packaging/hello.sh /usr/bin/casak 0.6.0
set -euo pipefail
said=$(printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' | "$1" --mcp)
echo "$said"
grep -q '"name":"casak"' <<<"$said"
grep -q "\"version\":\"$2\"" <<<"$said"
