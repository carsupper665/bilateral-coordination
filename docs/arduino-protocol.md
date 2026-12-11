# 踏板板子通訊格式（Arduino 端實作說明）

這份文件給寫板子韌體的人看：板子要送什麼、怎麼送，App 才收得到。

- 封包每個欄位的位移、長度、範例 bytes，以 [`sensor-packet.md`](sensor-packet.md) 為準。這裡講 Arduino 怎麼實作。
- 寫好後用 [`tools/README.md`](../tools/README.md) 第二節的步驟查證。

## 1. 連線設定

| 項目 | 值 |
|---|---|
| 介面 | USB 序列埠（USB CDC 或 USB 轉 TTL 都可以） |
| 鮑率 | **115200**，8N1（8 個資料位元、無同位、1 個停止位元） |
| 方向 | 只有板子 → PC。App 不會送任何東西給板子。 |
| 頻率 | 每秒 **80 包**（每 12.5ms 一包） |
| 內容 | 只能送封包。不要 `Serial.print` 除錯文字，會被當成雜訊，也會拖慢傳輸。 |

頻寬：80 包 × 40 bytes = 每秒 3200 bytes。115200 鮑率大約能送 11520 bytes/秒，夠用。

## 2. 感測器

- 四個荷重元（load cell），各接一顆 HX711。通道順序固定：

  | 通道 | 位置 |
  |---|---|
  | 0 | FL（左前） |
  | 1 | FR（右前） |
  | 2 | RL（左後） |
  | 3 | RR（右後） |

- **HX711 要設成 80 SPS**：把模組的 RATE 腳接 VCC（很多模組出廠預設接 GND，等於 10 SPS）。只有 10 SPS 時，每包會一直重複送舊值。
- 原始值直接送 HX711 的 24 位元讀值，**不要**在板子上歸零、換算公斤或濾波。歸零和校正都由 App 做（校正頁）。

## 3. 封包（40 bytes，little-endian）

| 位移 | 長度 | 欄位 | 板子要放什麼 |
|---:|---:|---|---|
| 0 | 2 | sync | `0xAA`、`0x55` |
| 2 | 1 | version | `1` |
| 3 | 2 | seq | 每送一包加 1 的 `uint16_t`，65535 之後回到 0 |
| 5 | 16 | t_ms[4] | 四個 `uint32_t`：每一路**最後一次讀到新值**時的 `millis()` |
| 21 | 16 | raw[4] | 四個 `int32_t`：HX711 的 24 位元讀值，符號延伸成 32 位元 |
| 37 | 1 | valid_mask | bit0～3 對應通道 0～3。該路有新鮮的值就填 1；bit4～7 填 0 |
| 38 | 2 | crc | CRC-16/CCITT-FALSE，算位移 2～37（共 36 bytes），低位元組在前 |

重點：

- **Little-endian**：多位元組的數值低位元組先送。AVR（Uno、Nano）和 ESP32 本身都是 little-endian，但建議照下面範例一個 byte 一個 byte 放，換板子也不會出錯。
- **符號延伸**：HX711 讀值是 24 位元補數。bit23 是 1 時代表負數，要把高 8 位補成 `0xFF`。例如 `0x800000` 要變成 `-8388608`，`0xFFFFFF` 要變成 `-1`。
- **valid_mask**：建議某一路超過 100ms 沒讀到新值（HX711 沒回應、線鬆了）就把那一位填 0。App 只用有效的通道。
- **CRC 不含 sync**：從 version 算到 valid_mask。檢查值：ASCII `"123456789"` 算出來是 `0x29B1`。

## 4. Arduino 範例程式

不用任何函式庫，直接讀 HX711（通道 A、增益 128）。每一路的 DOUT 腳各自獨立，SCK 可以共用，也可以分開；這裡用分開的腳比較好接線。腳位依你的接線修改。

```cpp
// 雙側協調踏板：4 路 HX711 → 每秒 80 包 → USB 序列埠
#include <Arduino.h>

const uint8_t DOUT_PIN[4] = {2, 4, 6, 8};   // FL, FR, RL, RR 的 DOUT
const uint8_t SCK_PIN[4]  = {3, 5, 7, 9};   // FL, FR, RL, RR 的 SCK
const uint32_t SEND_INTERVAL_US = 12500;    // 80 Hz
const uint32_t STALE_MS = 100;              // 超過這麼久沒新值就標成無效

int32_t  raw_value[4] = {0, 0, 0, 0};
uint32_t raw_time[4]  = {0, 0, 0, 0};
bool     has_value[4] = {false, false, false, false};
uint16_t seq = 0;
uint32_t next_send_us = 0;

uint16_t crc16_ccitt_false(const uint8_t *data, size_t len) {
  uint16_t crc = 0xFFFF;
  for (size_t i = 0; i < len; ++i) {
    crc ^= (uint16_t)data[i] << 8;
    for (uint8_t b = 0; b < 8; ++b) {
      crc = (crc & 0x8000) ? (uint16_t)((crc << 1) ^ 0x1021) : (uint16_t)(crc << 1);
    }
  }
  return crc;
}

// HX711 的 DOUT 變 LOW 表示有新值。讀 24 位元後再打 1 個脈衝，選通道 A、增益 128。
bool hx711_try_read(uint8_t ch, int32_t *out) {
  if (digitalRead(DOUT_PIN[ch]) == HIGH) return false;
  uint32_t v = 0;
  noInterrupts();
  for (uint8_t i = 0; i < 24; ++i) {
    digitalWrite(SCK_PIN[ch], HIGH);
    delayMicroseconds(1);
    v = (v << 1) | (digitalRead(DOUT_PIN[ch]) ? 1u : 0u);
    digitalWrite(SCK_PIN[ch], LOW);
    delayMicroseconds(1);
  }
  digitalWrite(SCK_PIN[ch], HIGH);   // 第 25 個脈衝
  delayMicroseconds(1);
  digitalWrite(SCK_PIN[ch], LOW);
  interrupts();
  if (v & 0x800000UL) v |= 0xFF000000UL;   // 24 位元補數 → 32 位元
  *out = (int32_t)v;
  return true;
}

void put_u16(uint8_t *p, uint16_t v) { p[0] = v & 0xFF; p[1] = v >> 8; }
void put_u32(uint8_t *p, uint32_t v) {
  p[0] = v & 0xFF; p[1] = (v >> 8) & 0xFF; p[2] = (v >> 16) & 0xFF; p[3] = (v >> 24) & 0xFF;
}

void send_frame() {
  uint8_t f[40];
  uint32_t now = millis();
  uint8_t mask = 0;
  f[0] = 0xAA;
  f[1] = 0x55;
  f[2] = 1;                                  // version
  put_u16(&f[3], seq++);
  for (uint8_t ch = 0; ch < 4; ++ch) {
    put_u32(&f[5 + ch * 4], raw_time[ch]);
    put_u32(&f[21 + ch * 4], (uint32_t)raw_value[ch]);
    if (has_value[ch] && now - raw_time[ch] <= STALE_MS) mask |= (1 << ch);
  }
  f[37] = mask;
  put_u16(&f[38], crc16_ccitt_false(&f[2], 36));
  Serial.write(f, sizeof(f));
}

void setup() {
  Serial.begin(115200);
  for (uint8_t ch = 0; ch < 4; ++ch) {
    pinMode(DOUT_PIN[ch], INPUT);
    pinMode(SCK_PIN[ch], OUTPUT);
    digitalWrite(SCK_PIN[ch], LOW);          // SCK 保持 LOW，HX711 才不會進入省電模式
  }
  next_send_us = micros();
}

void loop() {
  for (uint8_t ch = 0; ch < 4; ++ch) {
    int32_t v;
    if (hx711_try_read(ch, &v)) {
      raw_value[ch] = v;
      raw_time[ch] = millis();
      has_value[ch] = true;
    }
  }
  if ((int32_t)(micros() - next_send_us) >= 0) {
    next_send_us += SEND_INTERVAL_US;
    send_frame();
  }
}
```

注意事項：

- `loop()` 裡不能用 `delay()`，不然會漏讀 HX711，也送不滿每秒 80 包。
- SCK 保持 HIGH 超過 60µs，HX711 會進入省電模式。所以讀值時要關中斷（範例已經做了），避免脈衝被中斷拉長。
- ESP32 用 USB CDC 時，`Serial.begin` 的鮑率可能被忽略，但 PC 端照樣用 115200 打開即可。

## 5. 自我檢查清單

寫完先用 `python tools/board_probe.py monitor COMx` 跑 10 秒以上，確認：

- [ ] 每秒那行的 `valid/s` 四路都約 80，`rate` 接近 100%。
- [ ] `comm_errors`、`seq_resets`、`discarded_bytes` 都是 0，`missing_frames` 是 0 或極少。
- [ ] 踩左腳時 FL、RL 變大；踩右腳時 FR、RR 變大。
- [ ] 拔掉某一路 HX711，該路 valid 變 0，其他路照常。

如果 `comm_errors` 不是 0，先用 `--raw` 看 bytes，再對照 [`sensor-packet.md`](sensor-packet.md) 的範例封包。範例封包的 40 bytes 和 CRC `0xBADA`，可以拿來單獨測試你的 `send_frame()` 打包邏輯：把欄位填成範例的值，送出的 bytes 要一模一樣。
