# LLM 中繼伺服器（`llm_server`）

Windows 使用者請看 [AI 摘要安裝與啟動方式](../README.md#4-ai-摘要選用)。

本目錄為兒童雙側協調踩踏系統專用的私有 LLM 中繼伺服器（Go），在既有 `/v1/generate` 與 CLI Harness（Claude Code／Codex）之上提供 OpenAI 相容入口 `POST /v1/chat/completions`。

App 核心的 `llm` 模組只呼叫標準 OpenAI 格式（`/v1/chat/completions`），其中 `model` 欄位對應本伺服器上的 provider ID（例如 `claude-code-main`）。

---

## 1. 編譯 Linux 執行檔

若在 WSL 內使用 Windows 安裝的 Go 交叉編譯 Linux 執行檔：

```bash
cd /mnt/c/Users/car/Desktop/proj/WSL/IoAt/bilateral-coordination/llm_server
cmd.exe /c "set GOOS=linux&& set GOARCH=amd64&& set CGO_ENABLED=0&& go build -o bin/llm-server ./cmd/llm-provider-server"
```

（若環境已有原生 Linux Go，亦可直接執行 `CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -o bin/llm-server ./cmd/llm-provider-server`。）

編譯產物輸出至 `llm_server/bin/llm-server`（已列於 `.gitignore`，不進 git）。

---

## 2. 在 WSL 啟動伺服器

### 2.1 建立 `llm_server/.env`

在 `llm_server/.env` 建立本機設定檔（`.env` 已列於根目錄 `.gitignore`，**請勿將真實 token 或金鑰提交至版控**）。

可用以下指令先在終端機產生隨機值：

```bash
openssl rand -hex 24      # 產生 admin token 與 runtime token（兩者必須不同）
openssl rand -base64 32   # 產生 32-byte 標準 Base64 master key
```

`llm_server/.env` 範例：

```dotenv
# 必填：管理端與呼叫端 Bearer token（兩者不可相同）
LLM_SERVER_ADMIN_TOKEN=<請填入自訂管理端 token>
LLM_SERVER_RUNTIME_TOKEN=<請填入自訂呼叫端 token>

# 必填：恰好 32 bytes 的標準 Base64 編碼主金鑰
LLM_SERVER_MASTER_KEY=<請填入 openssl rand -base64 32 產生的金鑰>

# 選填：監聽位址、SQLite 資料庫路徑與逾時（Claude Code CLI 建議 120s 以上）
LLM_SERVER_ADDR=127.0.0.1:8090
LLM_SERVER_DB_PATH=llm-provider.db
LLM_SERVER_PROVIDER_TIMEOUT=120s

# 使用 Claude Code CLI 本機登入時設定（版本需為 2.1.332 (Claude Code)）
LLM_SERVER_CLAUDE_EXECUTABLE=/home/<你的帳號>/.local/bin/claude
LLM_SERVER_CLAUDE_AUTH_FILE=/home/<你的帳號>/.claude/.credentials.json
```

> 提示：可用 `command -v claude` 查詢 WSL 內 `claude` 執行檔實際路徑。

### 2.2 啟動與健康檢查

```bash
bash /mnt/c/Users/car/Desktop/proj/WSL/IoAt/bilateral-coordination/llm_server/run-wsl.sh
```

另開終端機確認服務就緒：

```bash
curl http://127.0.0.1:8090/healthz
```

---

## 3. 建立 `claude_code` Provider

伺服器啟動後，使用 `LLM_SERVER_ADMIN_TOKEN` 檢查 CLI Harness 狀態並建立 provider（SQLite 資料庫會持久化設定，重啟後不需重複建立）：

### 3.1 確認 CLI 執行檔與本機登入狀態

```bash
curl http://127.0.0.1:8090/v1/harnesses \
  -H "Authorization: Bearer <LLM_SERVER_ADMIN_TOKEN>"
```

確認 `claude_code` 項目的 `executable_configured` 與 `local_login_configured` 皆為 `true`。

### 3.2 建立 `claude-code-main` Provider（本機登入模式）

`claude_code` 類型的 `base_url` 必須為空字串 `""`：

```bash
curl -X POST http://127.0.0.1:8090/v1/providers \
  -H "Authorization: Bearer <LLM_SERVER_ADMIN_TOKEN>" \
  -H "Content-Type: application/json" \
  -d '{
    "id": "claude-code-main",
    "name": "Claude Code Main",
    "type": "claude_code",
    "base_url": "",
    "default_model": "claude-sonnet-4-6",
    "config": {"auth_mode": "local_login"},
    "enabled": true
  }'
```

### 3.3 驗證 OpenAI 相容入口（`/v1/chat/completions`）

呼叫時帶 `LLM_SERVER_RUNTIME_TOKEN`，`model` 填剛建立的 provider ID（`claude-code-main`）：

```bash
curl -X POST http://127.0.0.1:8090/v1/chat/completions \
  -H "Authorization: Bearer <LLM_SERVER_RUNTIME_TOKEN>" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "claude-code-main",
    "messages": [
      {"role": "user", "content": "請用一句繁體中文打招呼"}
    ]
  }'
```

注意：此入口僅提供非串流回應，傳入 `"stream": true` 會回傳 HTTP `400`。

---

## 4. App 的 `.env` 設定方式

在專案根目錄（`/mnt/c/Users/car/Desktop/proj/WSL/IoAt/bilateral-coordination/.env`，同樣不進 git）填入以下三個欄位，即可讓 App 連線至本中繼伺服器：

```dotenv
LLM_BASE_URL=http://127.0.0.1:8090
LLM_MODEL=claude-code-main
LLM_API_KEY=<填入與 llm_server/.env 相同的 LLM_SERVER_RUNTIME_TOKEN>
```

欄位對照說明：
- `LLM_BASE_URL`：中繼伺服器根位址（App 會自動請求 `{LLM_BASE_URL}/v1/chat/completions`，WSL2 預設與 Windows 共用 `127.0.0.1:8090`）。
- `LLM_MODEL`：中繼伺服器上的 provider ID（例如 `claude-code-main`）。
- `LLM_API_KEY`：中繼伺服器的 `LLM_SERVER_RUNTIME_TOKEN`（透過 `Authorization: Bearer` 傳送）。
