# 受力封包格式

板子透過 USB 序列埠將受力封包送到 PC，建議鮑率為 115200。每包固定 40 bytes，多位元組數值一律使用 little-endian。欄位位移從 0 起算。

| 位移 | 長度（bytes） | 欄位 | 說明 |
|---|---:|---|---|
| 0 | 2 | `sync` | 固定為 `0xAA 0x55`。 |
| 2 | 1 | `version` | 目前為 `1`。 |
| 3 | 2 | `seq` | `u16`，每送一包加 1，從 65535 回繞到 0。 |
| 5 | 16 | `t_ms[4]` | 四個 `u32`，依序為 FL、FR、RL、RR。每路保存各自的取樣時間，單位為板子開機後的毫秒。 |
| 21 | 16 | `raw[4]` | 四個 `i32`，依序為 FL、FR、RL、RR。將 HX711 的 24 位元讀值符號延伸為 32 位元。 |
| 37 | 1 | `valid_mask` | bit 0～3 依序對應 FL、FR、RL、RR，1 表示有效。bit 4～7 為保留位元，送方填 0，收方忽略。 |
| 38 | 2 | `crc` | CRC-16/CCITT-FALSE，涵蓋位移 2～37（含兩端，共 36 bytes）。 |

## C 的 CRC 參考函式

多項式為 `0x1021`，初值為 `0xFFFF`，輸入和輸出均不反轉，`xorout` 為 `0x0000`。傳入封包位移 2 的指標和長度 36，將回傳值的低位元組放在位移 38，高位元組放在位移 39。檢查值為 ASCII `"123456789"`（9 bytes）→ `0x29B1`。

```c
#include <stddef.h>
#include <stdint.h>

uint16_t crc16_ccitt_false(const uint8_t *data, size_t len)
{
    uint16_t crc = 0xFFFFu;

    for (size_t i = 0; i < len; ++i) {
        crc ^= (uint16_t)((uint32_t)data[i] << 8);
        for (unsigned bit = 0; bit < 8; ++bit) {
            uint32_t shifted = (uint32_t)crc << 1;
            if (crc & 0x8000u) {
                shifted ^= 0x1021u;
            }
            crc = (uint16_t)shifted;
        }
    }
    return crc;
}
```

## 範例封包

| 欄位 | 值 |
|---|---|
| `sync` | `0xAA 0x55` |
| `version` | `1` |
| `seq` | `0x1234`（4660） |
| `t_ms`（FL、FR、RL、RR） | `[1000, 1001, 1002, 1003]` |
| `raw`（FL、FR、RL、RR） | `[-8388608, 8388607, -1, 0]` |
| `valid_mask` | `0x05`（FL、RL 有效） |
| `crc` | `0xBADA` |

完整 40 bytes，依傳送順序排列。

```text
AA 55 01 34 12 E8 03 00
00 E9 03 00 00 EA 03 00
00 EB 03 00 00 00 00 80
FF FF FF 7F 00 FF FF FF
FF 00 00 00 00 05 DA BA
```

## PC 接收端行為

接收端以 `AA 55` 對齊，累積滿 40 bytes 後檢查 CRC 與 `version`。CRC 錯誤或版本不是 `1` 都算通訊錯誤，從該候選封包開頭的下一個 byte 起繼續找 sync。被丟棄的封包會在下一個有效封包時依 `seq` 算進掉包數。

收到第一個有效封包時，記下 `seq` 作為起點。之後以 16 位元回繞運算計算 `diff = seq - 上一個 seq - 1`。若 `diff < 32768`，累加 `diff` 為掉包數，否則記為一次序號重設。65535 接 0 會算出 `diff = 0`。

資料來源重新連上時，丟掉上一條連線沒收完的位元組，下一個有效封包重新當作 `seq` 起點；累計的統計不歸零。
