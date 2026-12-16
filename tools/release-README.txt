雙側協調踩踏系統（Windows x64）

先完整解壓縮，再雙擊 BilateralCoordination.exe，保留旁邊的 models 資料夾。
需要安裝 Microsoft Visual C++ 2015-2022 Redistributable (x64)，並保留 EXE 旁的 c10.dll。
資料庫存於 Windows 使用者的應用程式資料目錄（Tauri app_data_dir）下 app.sqlite。

姿態辨識使用 YOLO11n-pose 模型：GPU 以 PyTorch（libtorch 2.8）執行，CPU 以 ONNX Runtime 執行。
未安裝 PyTorch 時使用 CPU。需要 GPU 時，必須安裝 PyTorch 2.8.0 cu126（與附帶的 c10.dll 同版）：
pip install torch==2.8.0 --index-url https://download.pytorch.org/whl/cu126
並在設定頁「DLL 路徑」填入安裝位置的 ...\site-packages\torch\lib，儲存後重開程式。
GPU 需相容的 NVIDIA 顯示卡與驅動程式；此壓縮檔只附 c10.dll，不含其餘 PyTorch DLL。

AI 功能需在設定頁填 LLM 網址與模型；金鑰請用環境變數 LLM_API_KEY 設定後重開程式。
