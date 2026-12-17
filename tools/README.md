# tools：踏板板子的模擬與檢查工具

`board_probe.py` 有兩種用法：

- `send`：假裝自己是踏板板子，把受力封包送給 App。
- `monitor`：監看真的板子，檢查它送出來的封包格式對不對。

封包格式見 [`docs/sensor-packet.md`](../docs/sensor-packet.md)，板子端（Arduino）的寫法見 [`docs/arduino-protocol.md`](../docs/arduino-protocol.md)。

## 需要的東西

- Python 3.10 以上。
- `send` 會用到 tkinter，Windows 版 Python 內建。
- `monitor` 接序列埠時要先裝 pyserial：

```powershell
pip install pyserial
```

## 一、沒有板子時：用模擬板子玩 App

App 的 TCP 輸入固定聽 `127.0.0.1:9000`（設定頁可以改），模擬板子會連過去送資料。

1. 開 App，到「設定」頁，把「按壓板來源」改成 **模擬：TCP 假板子**，按儲存（馬上生效）。
2. 開模擬板子：

   ```powershell
   python tools/board_probe.py send
   ```

3. 會跳出一個小視窗。滑鼠點一下讓它取得焦點，然後：
   - 按住 **F**：踩左腳。放開：離開踏板。
   - 按住 **J**：踩右腳。
4. App 狀態列會顯示「按壓板：已連線」「資料來源：模擬」。設備檢查頁可以看到四個角的重量和左右比例。

說明：

- 受力是慢慢升上去的（約 0.1 秒升到滿），跟真的踩下去一樣。四個角各有不同的歸零偏移量，可以拿來練習「歸零」和「校正」。
- 每秒送 80 包，跟真的板子一樣。
- 「按壓板來源」設成實機（自動偵測或指定埠）時，App 會**忽略**模擬板子的資料，避免兩邊打架。

### 其他選項

| 指令 | 用途 |
|---|---|
| `send --drop-every 10` | 每 10 包故意丟 1 包，測 App 掉包時的封包完整率和提示。 |
| `send --file 錄好的.bin` | 把錄好的資料原樣重播給 App（每秒 80 包），不用開視窗。 |
| `send --host 127.0.0.1 --port 9000` | 改連別的位址（要跟設定頁的 TCP 位址一樣）。 |

連不上時（App 沒開、或位址不對）會每秒重試一次，App 開起來就會自動接上。

## 二、有板子時：查證板子送出來的格式

**先讓出序列埠**：一個序列埠同時只能被一個程式打開。查證前，請把 App 的「按壓板來源」改成「模擬」，或直接關掉 App。

### 步驟 1：找到埠號

Windows「裝置管理員 →連接埠 (COM 和 LPT)」，插拔板子看哪個 COM 出現又消失。也可以在 App 設定頁按「重新整理序列埠」看清單。

### 步驟 2：看原始 bytes

```powershell
python tools/board_probe.py monitor COM5 --raw
```

每行印出收到的原始 bytes（16 進位），按 Ctrl+C 停止。逐項檢查：

- 每 40 bytes 會出現一次 `AA 55`。
- `AA 55` 後面那個 byte 是 `01`（版本）。
- 接下來兩個 bytes 是序號，低位在前，每包加 1。例如 `34 12`，下一包是 `35 12`。
- 如果完全沒有輸出：檢查鮑率（預設 115200，可以加 `--baud 115200`）、接線、板子有沒有在送資料。
- 如果看到可以讀的文字（例如 `Hello`、`HX711 ready`）：板子把除錯訊息印到同一個序列埠了，要拿掉。資料線上只能有封包。

### 步驟 3：讓程式拆封包、算統計

```powershell
python tools/board_probe.py monitor COM5
```

每秒印一行，按 Ctrl+C 結束時再印一行總結，例如：

```text
raw=[8123 -4987 12011 3002] valid/s=[80/80/80/80] comm_errors=0 missing_frames=0 seq_resets=0 rate=100.0%
SUMMARY frames=4000 comm_errors=0 missing_frames=0 seq_resets=0 discarded_bytes=0 rate=100.0%
```

| 欄位 | 正常值 | 不正常代表什麼 |
|---|---|---|
| `raw=[...]` | 四個角（FL FR RL RR）最新的原始值 | 某一路一直不變：那顆 HX711 沒在更新。 |
| `valid/s=[...]` | 每一路每秒約 80 | 太少：送得太慢，或 HX711 沒設成 80 SPS；是 0：那一路被標成無效。 |
| `frames` | 收到的有效封包總數，跑 10 秒約 800 | 太少：送得太慢。 |
| `rate` | 封包完整率，接近 100% | 偏低：有掉包或壞包，看下面幾欄找原因。 |
| `comm_errors` | 0 | CRC 錯或版本錯：CRC 算的範圍不對（要涵蓋位移 2～37）、欄位順序或大小端錯。 |
| `missing_frames` | 0 或很少 | 序號跳號：板子漏送，或序號沒有每包加 1。 |
| `seq_resets` | 0 | 序號往回跳：板子重開機，或序號變數被重設。 |
| `discarded_bytes` | 0 | 有雜訊或除錯文字混在資料線上。 |

再踩踩看：

- 踩左腳時，FL、RL 的原始值要變大，FR、RR 不太動。踩右腳反過來。
- 如果左右相反或前後相反，是接線或通道順序錯了。順序固定是 FL、FR、RL、RR。

### 步驟 4：錄下來慢慢看（選用）

```powershell
python tools/board_probe.py monitor COM5 --record board.bin
python tools/board_probe.py monitor --file board.bin
```

第一行邊看邊錄，第二行讀錄好的檔案重算統計。錄好的檔案也可以用 `send --file board.bin` 重播給 App，沒有板子也能重現問題。

### 步驟 5：用 App 實測

1. 「按壓板來源」改回 **實機：自動偵測**，或選「實機：指定埠」並選你的 COM。
2. App 每秒掃一次所有序列埠，用 115200 打開，1.5 秒內收到 3 包有效封包就認定是踏板。
3. 狀態列顯示「按壓板：已連線」「資料來源：實機」就成功了。設備檢查頁的「封包完整率」應該接近 100%。

## 三、跑工具本身的測試

```powershell
python -m unittest tools/test_board_probe.py -v
```

`python tools/board_probe.py monitor --file tools/testdata/sample.bin` 可以試跑監看功能。這個範例檔**故意**放了壞包、跳號和雜訊（給測試用），所以統計不是 0 是正常的。

測試涵蓋：CRC 檢查值、文件範例封包的打包與拆包、`testdata/sample.bin` 一次讀完與逐 byte 讀的結果一致、受力波形、每 10 包丟 1 包的統計、送到本機 TCP、`monitor --file`。

## 檔案

| 檔案 | 說明 |
|---|---|
| `board_probe.py` | 模擬與監看工具 |
| `test_board_probe.py` | 工具的單元測試 |
| `testdata/sample.bin` | 錄好的範例封包串流 |
| `testdata/pose/` | 姿態模型測試用的圖片與影片（跟踏板無關） |
