# 雙側協調踩踏系統

兒童雙側協調的踩踏練習 App（Windows）。用踏板量左右腳受力，用鏡頭看姿態。

這是篩檢與訓練輔助工具，不是醫療器材。

## 安裝

### 1. 需要的東西

- Windows 10／11（64 位元）
- [Microsoft Visual C++ 可轉散發套件（x64）](https://aka.ms/vs/17/release/vc_redist.x64.exe)
- 踏板（USB）與電腦鏡頭
- 想用 GPU 才需要：NVIDIA 顯示卡、Python、PyTorch 2.8.0（cu126）

### 2. 安裝 App

1. 到 [Releases](https://github.com/carsupper665/bilateral-coordination/releases/latest) 下載 `BilateralCoordination-*-windows-x64.zip`。
2. **完整解壓縮**，不要只拿出 EXE。`c10.dll` 和 `models` 資料夾要留在 EXE 旁邊，否則會打不開或無法辨識姿態。
3. 執行 `BilateralCoordination.exe`。

到這裡就能用了，姿態辨識會用 CPU（ONNX Runtime）。

### 3. 安裝 PyTorch，改用 GPU（選用）

GPU 的姿態辨識使用 **PyTorch**。GPU 檔案約 3 GB，所以沒有放進下載檔，要自己安裝。

1. 安裝 PyTorch。版本一定要是 **2.8.0、cu126**：

   ```powershell
   pip install torch==2.8.0 --index-url https://download.pytorch.org/whl/cu126
   ```

2. 查出 PyTorch 的 `lib` 資料夾在哪裡：

   ```powershell
   python -c "import os, torch; print(os.path.join(os.path.dirname(torch.__file__), 'lib'))"
   ```

3. 打開 App 的「設定」→「進階設定」→「額外 DLL 路徑」，把上一步印出的路徑加成新的一行，按「儲存設定」。
4. 重開 App，到「專業檢視」。看到「推論：GPU（tch）」就成功了。

### 4. AI 摘要（選用）

1. 準備 Claude 帳號。從 [Releases](https://github.com/carsupper665/bilateral-coordination/releases/latest) 下載 `BilateralCoordination-llm-server-<版本>-windows-x64.zip`，解壓縮到 `BilateralCoordination.exe` 旁邊。
2. 雙擊 `start-with-ai.cmd`。首次使用依提示安裝 Claude CLI（需要含 npm 的 Node.js），在 PowerShell 執行畫面提供的登入指令，登入後再雙擊啟動檔。
3. 以後都用這個啟動檔開啟 App，無須填設定頁。請保留啟動視窗，關閉 App 時伺服器會一起停止。

產生摘要時，成績與代號會送到 Anthropic。代號不要用真名，摘要要由大人確認。

自己架伺服器請看 [llm_server/README.md](llm_server/README.md)。使用其他 OpenAI 相容服務時，在「設定」填服務位址與模型，將金鑰放在環境變數 `LLM_API_KEY`，再重開 App。

## 常見問題

| 狀況 | 怎麼辦 |
|---|---|
| 打不開、說找不到 `c10.dll` | 重新完整解壓縮，`c10.dll` 要在 EXE 旁邊 |
| 打不開、說找不到 `VCRUNTIME140.dll` | 安裝上面的 Visual C++ 可轉散發套件 |
| 顯示「GPU 無法使用」 | 到設定頁看原因，確認 PyTorch 是 2.8.0 cu126、路徑結尾是 `torch\lib` |

## 從原始碼建置

需要 Rust 與 Visual Studio C++ 建置工具。在 PowerShell 執行。

**含 PyTorch GPU（預設）**，先照上面裝好 PyTorch：

```powershell
$env:LIBTORCH = python -c "import os, torch; print(os.path.dirname(torch.__file__))"
$env:Path = "$env:LIBTORCH\lib;$env:Path"
cargo build --release -p ui
```

**只用 CPU**，不需要 PyTorch：

```powershell
cargo build --release -p ui --no-default-features
```

完成後的程式在 `target\release\ui.exe`。
