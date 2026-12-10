# UI 與核心介面

使用 Tauri 的 `invoke("send_command", { cmd })` 送出下列命令，並用 `listen("core-event", ({ payload }) => …)` 讀取事件。先註冊監聽，再送 `Ping` 取得當前狀態。`send_command` 回傳成功表示命令已入列。

## 命令

- 開啟畫面或需要刷新狀態時送 `{"type":"Ping"}`，核心依序送出 DeviceStatus、CalibrationStatus、Link。
- 確認踏板空載後送 `{"type":"Tare"}`，一次取得四路零點。
- 歸零後把已知重量的砝碼放在單一荷重元正上方，再送 `{"type":"Calibrate","channel":"FL","weight_kg":5.0}`。依序對 FL、FR、RL、RR 各做一次，每次等到這次操作結束再移動砝碼。結束的判斷：CalibrationStatus 的 `current.version` 比送出前大（成功），或 `error` 不是 null（失敗）。收樣期間送 Ping 也會收到 CalibrationStatus，此時版本不變、`error` 為 null，不代表已完成。收樣期間保持負載穩定。
- 開始一局「光球守護」送 `StartGame`：`difficulty` 為 `"Basic"` 或 `"Advanced"`，`format` 為 `"Trials"`（題數制，`trials` 2～50 且為偶數，預設 10，`duration_ms` 必須為 `null`）或 `"Timed"`（計時制，`duration_ms` 10000～300000，預設 30000，`trials` 必須為 `null`）；`answer_ms` 範圍 1000～15000，`null` 時初階預設 6000、進階預設 4000。開局參數或前置條件不符時回 `GameError`。範例：`{"type":"StartGame","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":null}`、`{"type":"StartGame","user_id":"K01","difficulty":"Advanced","format":"Timed","trials":null,"duration_ms":30000,"answer_ms":4000}`。
- 遊戲控制：手動暫停送 `{"type":"PauseGame"}`、確認續玩／繼續送 `{"type":"ResumeGame"}`（僅在 `resumable` 為 `true` 時接受）、提前結束送 `{"type":"EndGame"}`。不合時機送出時皆以 `GameError` 回應。

## 事件

- **DeviceStatus** 回應 Ping，列出核心收到的序列輸入塊數、相機幀數、姿態推論完成數、被新幀覆蓋丟棄的相機幀數，以及姿態模型載入或推論失敗的最後一個錯誤。範例 `{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null}`；未載入模型時例如 `{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":"未設定姿態模型"}`。
- **Pose** 每完成一幀姿態推論送一次。`frame_id` 從 1 依收到相機幀順序編號；`keypoints` 為 COCO 17 點的原圖像素座標與信心 `[x, y, confidence]`，`quality` 為 `"Valid"`、`"LowConfidence"`（左右髖、膝、踝索引 11～16 任一點信心 < 0.5）或 `"NoPerson"`（未偵測到人，此時 `keypoints` 為 `null`）；`infer_ms` 為單幀推論耗時毫秒數。推論失敗時不送此事件，錯誤記於 DeviceStatus 的 `pose_error`。

```json
{"type":"Pose","frame_id":1,"capture_us":33000,"width":640,"height":480,"keypoints":[[320.0,100.0,0.9375],[328.0,92.0,0.875],[312.0,92.0,0.875],[340.0,96.0,0.75],[300.0,96.0,0.75],[360.0,150.0,0.9375],[280.0,150.0,0.9375],[380.0,220.0,0.875],[260.0,220.0,0.875],[390.0,280.0,0.875],[250.0,280.0,0.875],[345.0,290.0,0.9375],[295.0,290.0,0.9375],[350.0,380.0,0.875],[290.0,380.0,0.875],[355.0,460.0,0.875],[285.0,460.0,0.875]],"quality":"Valid","infer_ms":28}
```

```json
{"type":"Pose","frame_id":2,"capture_us":66000,"width":640,"height":480,"keypoints":null,"quality":"NoPerson","infer_ms":25}
```
- **CalibrationStatus** 在啟動、Ping、歸零或校正完成時送出。新版本範例 `{"type":"CalibrationStatus","current":{"version":1,"created_at_ms":1700000000000,"offset":[10.0,20.0,30.0,40.0],"scale":[null,null,null,null],"weight_kg":[null,null,null,null],"step":"tare"},"error":null}`。初始無版本時為 `{"type":"CalibrationStatus","current":null,"error":null}`。失敗時保留當前版本，例如 `{"type":"CalibrationStatus","current":null,"error":"請先歸零"}`。

- **Sensor** 每個解碼成功的封包送一次。包含原始封包、累計解碼統計、四路公斤值與左側承重比例 `left_share`（`(FL + RL) / (FL + RL + FR + RR)`）。四路順序同上。缺零點、缺係數或該路無效時，對應的 `kg` 為 `null`；任一路 `kg` 為 `null` 或四路總重 < 5 kg 時，`left_share` 為 `null`。

```json
{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[-8,7,-1,0],"valid_mask":5},"stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0},"kg":[null,null,null,null],"left_share":null}
```

```json
{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[18000,8000,24000,10000],"valid_mask":15},"stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0},"kg":[18.0,8.0,24.0,10.0],"left_share":0.7}
```

- **Link** 受力資料來源的連線狀態改變時送一次，收到 Ping 時也會送出目前狀態。`state` 為 `"NeverConnected"`（從未連線）、`"Connected"`（已連線）、`"Stale"`（已連線但超過 500 ms 未收到四路都有效的封包）或 `"Disconnected"`（中斷）。範例：`{"type":"Link","state":"NeverConnected"}`、`{"type":"Link","state":"Connected"}`、`{"type":"Link","state":"Stale"}`、`{"type":"Link","state":"Disconnected"}`。
- **Trigger** 左右腳踩下或放開成立時送一次（只用四路都有效且已校正的封包判定；同一側兩筆可用資料相隔超過 60 ms 就重新計時；單側佔比 ≥ 0.65 持續 100 ms 踩下、≤ 0.55 持續 100 ms 放開；總重 < 5 kg、資料逾時或連線中斷時，已踩下的一側送出放開；這種放開的 `t_ms` 是該側最後收到那一包的板子時間）。`side` 為 `"Left"` 或 `"Right"`，`t_ms` 為成立該包該側前路的板子時間。範例：`{"type":"Trigger","side":"Left","pressed":true,"t_ms":1100}`、`{"type":"Trigger","side":"Right","pressed":false,"t_ms":1500}`。
- **camera-preview**（由 `ui` 直接以 Tauri 事件 `"camera-preview"` 送出，非 `"core-event"`）每秒最多送 15 張，payload 為單張相機 JPEG 的標準 Base64 字串（不含 `data:image/jpeg;base64,` 前綴，不帶 `frame_id`，只供畫面即時顯示、不保存）。網頁以 `listen("camera-preview", ({ payload }) => …)` 接收後轉成 `data:image/jpeg;base64,${payload}` 顯示。
- **GameError** 開局條件或遊戲控制命令不合時機時送出。範例：`{"type":"GameError","error":"踏板未連線"}`。
- **GameState** 遊戲狀態改變時送出。`phase` 為 `"WaitCenter" | "Prompt" | "Feedback" | "Paused" | "AnomalyPaused" | "Finished"`；`pause_reason` 為 `null | "Manual" | "Disconnected" | "Stale" | "PoseLost"`；`resumable` 代表目前送 `ResumeGame` 是否會被接受。

```json
{"type":"GameState","session_id":"S1700000000000","phase":"Prompt","trial_index":1,"trials":10,"score":0,"streak":0,"remaining_ms":null,"pause_reason":null,"resumable":false}
```

```json
{"type":"GameState","session_id":"S1700000000000","phase":"AnomalyPaused","trial_index":2,"trials":null,"score":1,"streak":1,"remaining_ms":24500,"pause_reason":"Disconnected","resumable":false}
```

- **Prompt** 出題時送出（含暫停後重新開始同一題）。`left_dist`、`right_dist` 為 1～8 格（1 緊貼防線），較近的一側為 `target`。

```json
{"type":"Prompt","session_id":"S1700000000000","trial_index":1,"target":"Left","left_dist":2,"right_dist":6,"highlight":true,"answer_ms":6000}
```

- **Shot** 作答期間每次有效踩下送一次，`hit` 表示是否命中目標側。範例：`{"type":"Shot","session_id":"S1700000000000","trial_index":1,"side":"Left","hit":true}`。
- **TrialResult** 單題結束（命中或漏擊）時送一次。整題未踩時 `first_side`、`first_at_ms`、`reaction_ms` 為 `null`。

```json
{"type":"TrialResult","session_id":"S1700000000000","trial_index":1,"target":"Left","left_dist":2,"right_dist":6,"hit":true,"first_try":true,"wrong_shots":0,"first_side":"Left","prompt_at_ms":0,"first_at_ms":420,"reaction_ms":420}
```

- **SessionResult** 整局結束（正常完成 `"Completed"` 或提前結束 `"Aborted"`）時送一次。平均反應時間 `rt_left_ms`、`rt_right_ms` 只統計首次選對的題，無資料時為 `null`；徽章目前有 `"SharpGuard"`（連續 3 題首次選對）與 `"SideCaptain"`（左右各命中至少 3 題）。

```json
{"type":"SessionResult","session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"]}
```

## 校正錯誤

- **校正進行中** 已有一筆收樣，原操作繼續。
- **請先歸零** 指定通道尚無零點。
- **砝碼重量必須是有限且大於 0 的數值** 輸入有效的公斤數。
- **FL 資料無效（或 FR、RL、RR）** 收樣期間指定通道出現無效封包。
- **資料不足** 樣本少於 10 筆，或 3 秒內未收滿板端 1 秒。
- **讀數不穩定** 收樣最大與最小讀值差超過 2000 counts。
- **讀數幾乎沒變，確認砝碼位置** 平均讀值與零點相差小於 1000 counts。
- **無法儲存校正：…** SQLite 寫入失敗，尾端附資料庫或系統錯誤。
