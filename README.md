# 雙側協調踩踏系統

兒童雙側協調的踩踏練習 App（Windows）。用踏板量左右腳受力，用鏡頭看姿態，搭配「光球守護」與「無限模式」兩種遊戲。

這是篩檢與訓練輔助工具，不是醫療器材。

## 下載

到 [Releases](https://github.com/carsupper665/bilateral-coordination/releases) 下載 zip，完整解壓縮後執行 `BilateralCoordination.exe`。

## 使用技術

| 部分 | 技術 |
|---|---|
| 姿態辨識模型 | YOLO11n-pose（Ultralytics） |
| 姿態辨識（GPU） | **PyTorch**（libtorch 2.8，Rust 經 [tch-rs](https://github.com/LaurentMazare/tch-rs) 呼叫 TorchScript 模型） |
| 姿態辨識（CPU） | ONNX Runtime |
| 桌面 App | Rust、Tauri |
| 資料儲存 | SQLite（只存在本機） |

## 用 PyTorch 跑 GPU

下載檔不含 PyTorch 的 GPU 檔（約 3 GB），沒裝也能用 CPU 執行。要用 GPU 時需要 NVIDIA 顯示卡，並安裝：

```
pip install torch==2.8.0 --index-url https://download.pytorch.org/whl/cu126
```

再到 App 的「設定 → 進階設定 → 額外 DLL 路徑」填入 `...\site-packages\torch\lib`，儲存後重開。「專業檢視」顯示「推論：PyTorch（GPU）」就是成功。
