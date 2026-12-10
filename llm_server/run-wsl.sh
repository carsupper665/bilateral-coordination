#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"

if [[ ! -f .env ]]; then
    echo "錯誤：找不到 llm_server/.env，請先依 README.md 建立設定檔。" >&2
    exit 1
fi

if [[ ! -f bin/llm-server ]]; then
    echo "錯誤：找不到 llm_server/bin/llm-server，請先依 README.md 編譯 Linux 執行檔。" >&2
    exit 1
fi

chmod +x bin/llm-server 2>/dev/null || true

set -a
# 移除可能由 Windows 編輯器帶入的 CR (\r)，避免環境變數尾端含控制字元
source <(tr -d '\r' < .env)
set +a

exec ./bin/llm-server
