# UI 與核心介面

使用 Tauri 的 `invoke("send_command", { cmd })` 送出下列命令，並用 `listen("core-event", ({ payload }) => …)` 讀取事件。先註冊監聽，再送 `Ping` 取得當前狀態。`send_command` 回傳成功表示命令已入列。

## 命令

- 開啟畫面或需要刷新狀態時送 `{"type":"Ping"}`，核心依序送出 DeviceStatus、CalibrationStatus、Link。
- 確認踏板空載後送 `{"type":"Tare"}`，一次取得四路零點。
- 歸零後把已知重量的砝碼放在單一荷重元正上方，再送 `{"type":"Calibrate","channel":"FL","weight_kg":5.0}`。依序對 FL、FR、RL、RR 各做一次，每次等到這次操作結束再移動砝碼。結束的判斷：CalibrationStatus 的 `current.version` 比送出前大（成功），或 `error` 不是 null（失敗）。收樣期間送 Ping 也會收到 CalibrationStatus，此時版本不變、`error` 為 null，不代表已完成。收樣期間保持負載穩定。
- 開始一局「光球守護」送 `StartGame`：`difficulty` 為 `"Basic"` 或 `"Advanced"`，`format` 為 `"Trials"`（題數制，`trials` 2～50 且為偶數，預設 10，`duration_ms` 必須為 `null`）或 `"Timed"`（計時制，`duration_ms` 10000～300000，預設 30000，`trials` 必須為 `null`）；`answer_ms` 範圍 2000～15000，`null` 時初階預設 6000、進階預設 4000。開局參數或前置條件不符時回 `GameError`。範例：`{"type":"StartGame","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":null}`、`{"type":"StartGame","user_id":"K01","difficulty":"Advanced","format":"Timed","trials":null,"duration_ms":30000,"answer_ms":4000}`。
- 遊戲控制：手動暫停送 `{"type":"PauseGame"}`、確認續玩／繼續送 `{"type":"ResumeGame"}`（僅在 `resumable` 為 `true` 時接受）、提前結束送 `{"type":"EndGame"}`。不合時機送出時皆以 `GameError` 回應。

- 紀錄與查詢（資料存在本機 SQLite，使用者代號只能新增、不能改或刪；場次與逐題明細寫入後不修改）。使用者代號只准英數、底線、連字號，1 到 32 字，重複回 `QueryError`。查詢失敗一律回 `{"type":"QueryError","request":"<指令名>","error":"…"}`，不會回 `GameError`。
  - `ListUsers` 回 `Users`；`AddUser` 新增後回 `Users`（含新代號）。開局的 `user_id` 必須已存在，否則回 `GameError`。
  - `QuerySessions` 依代號查場次，`from_ms`、`to_ms`（開局時間，含頭含尾）、`difficulty`、`format` 可為 `null`，回 `Sessions`，依開始時間新到舊。
  - `GetSession` 回 `SessionDetail`（結算與逐題明細）；`CompareSessions` 回 `Comparable`，依「相同設定」分組，每組依開始時間舊到新。「相同設定」指難度、局長、題數、整局秒數、作答秒數五項都相同（`null` 與 `null` 視為相同），包含提前結束的場次，由 `status` 區分。
  - `GetPersonalBest` 回 `PersonalBest`：同一使用者、相同設定、已完成的場次中（不含這場本身）成績最好的一場，沒有時 `best` 為 `null`。`GetLeaderboard` 回 `Leaderboard`：每位使用者只列相同設定下最好的已完成場次。成績最好的排法：先比命中，再比首次選對；兩項都相同並列同名次（例如 1、1、3），並列時依開始時間舊到新；提前結束的場次不參加。
  - `GetGoalBadge`、`SetGoalBadge` 讀寫孩子選的下一個目標徽章（`"GardenRookie"`、`"SharpGuard"`、`"SideCaptain"` 或 `null`），每位使用者一個，可覆蓋，回 `GoalBadge`。
  - `ListStaff` 回 `Staff`（專業人員清單，供畫面選擇目前登入者）；`ListGrantedUsers` 依 `staff_id` 回 `Users`（該人員有權限查詢的使用者代號清單，找不到人員時回 `QueryError`）。
  - **摘要草稿**：`GenerateDraft` 請 AI 依任務紀錄整理繁體中文草稿，回 `Draft`（`request_id` 帶回原值）或 `DraftError`。`session_ids` 與日期區間（`from_ms`、`to_ms`）擇一，兩個都給回錯誤；`session_ids` 為 `null` 時依日期區間（都是 `null` 表示不限）。要等 AI，可能數十秒，核心在背景跑，不擋其他指令。只有對該 `user_id` 有授權的 `staff_id` 能產生（同 `ListGrantedUsers`）。草稿一律先是 `"Pending"`（待審核）。
  - `ReviewDraft` 審核草稿：`edited_text` 為 `null` 表示照原稿，`approve: true` 變 `"Approved"`（已確認）。每次審核新增一筆 `reviews`，原稿 `text` 永遠不變；已確認的草稿不能再審核。對該使用者沒授權回「無存取權」。回 `Draft`（`request_id` 為 `null`）。`ListDrafts` 依 `user_id` 回 `Drafts`（新到舊）；`GetDraft` 回 `Draft`。這三個失敗回 `QueryError`（例如「找不到這份草稿」「草稿已確認，不能再審核」「無存取權」）。
  - 草稿指令範例：`{"type":"GenerateDraft","request_id":"r1","staff_id":"T01","user_id":"K01","session_ids":["S_DEMO_1","S_DEMO_2"],"from_ms":null,"to_ms":null,"question":"請整理這兩次的命中題數"}`、`{"type":"GenerateDraft","request_id":"r2","staff_id":"T01","user_id":"K01","session_ids":null,"from_ms":1765000000000,"to_ms":null,"question":"整理這週的紀錄"}`、`{"type":"ReviewDraft","draft_id":"D1765400000000-000000001","staff_id":"T01","edited_text":null,"approve":true}`、`{"type":"ReviewDraft","draft_id":"D1765400000000-000000001","staff_id":"T01","edited_text":"修改後的文字","approve":false}`、`{"type":"ListDrafts","user_id":"K01","staff_id":"T01"}`、`{"type":"GetDraft","draft_id":"D1765400000000-000000001","staff_id":"T01"}`。
  - 指令範例：`{"type":"ListUsers"}`、`{"type":"AddUser","user_id":"K01"}`、`{"type":"QuerySessions","user_id":"K01","from_ms":1700000000000,"to_ms":null,"difficulty":"Basic","format":null}`、`{"type":"GetSession","session_id":"S1700000000000"}`、`{"type":"CompareSessions","user_id":"K01","difficulty":null,"format":"Trials"}`、`{"type":"GetPersonalBest","session_id":"S1700000000000"}`、`{"type":"GetLeaderboard","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000}`、`{"type":"GetGoalBadge","user_id":"K01"}`、`{"type":"SetGoalBadge","user_id":"K01","badge":"SharpGuard"}`、`{"type":"SetGoalBadge","user_id":"K01","badge":null}`、`{"type":"ListStaff"}`、`{"type":"ListGrantedUsers","staff_id":"T01"}`。

## 事件

- **DeviceStatus** 回應 Ping，列出核心收到的序列輸入塊數、相機幀數、姿態推論完成數、被新幀覆蓋丟棄的相機幀數，以及姿態模型載入或推論失敗的最後一個錯誤。範例 `{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":null,"pose_provider_error":null}`；未載入模型時例如 `{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":"未設定姿態模型","pose_provider":null,"pose_provider_error":null}`。
- **Pose** 每完成一幀姿態推論送一次。`frame_id` 從 1 依收到相機幀順序編號；`keypoints` 為 COCO 17 點的原圖像素座標與信心 `[x, y, confidence]`，`quality` 為 `"Valid"`（雙側肩、髖、膝、踝可追蹤）、`"UpperBody"`（下肢關節不足，但左右肩、髖都在畫面內且信心至少 0.5）、`"LowConfidence"`（關節點不足）或 `"NoPerson"`（未偵測到人，此時 `keypoints` 為 `null`）；`infer_ms` 為單幀推論耗時毫秒數。推論失敗時不送此事件，錯誤記於 DeviceStatus 的 `pose_error`。

```json
{"type":"Pose","frame_id":1,"capture_us":33000,"width":640,"height":480,"keypoints":[[320.0,100.0,0.9375],[328.0,92.0,0.875],[312.0,92.0,0.875],[340.0,96.0,0.75],[300.0,96.0,0.75],[360.0,150.0,0.9375],[280.0,150.0,0.9375],[380.0,220.0,0.875],[260.0,220.0,0.875],[390.0,280.0,0.875],[250.0,280.0,0.875],[345.0,290.0,0.9375],[295.0,290.0,0.9375],[350.0,380.0,0.875],[290.0,380.0,0.875],[355.0,460.0,0.875],[285.0,460.0,0.875]],"quality":"Valid","infer_ms":28}
```

```json
{"type":"Pose","frame_id":2,"capture_us":66000,"width":640,"height":480,"keypoints":null,"quality":"NoPerson","infer_ms":25}
```
- **CalibrationStatus** 在啟動、Ping、歸零或校正完成時送出。新版本範例 `{"type":"CalibrationStatus","current":{"version":1,"created_at_ms":1700000000000,"offset":[10.0,20.0,30.0,40.0],"scale":[null,null,null,null],"weight_kg":[null,null,null,null],"step":"tare"},"error":null}`。初始無版本時為 `{"type":"CalibrationStatus","current":null,"error":null}`。失敗時保留當前版本，例如 `{"type":"CalibrationStatus","current":null,"error":"請先歸零"}`。

- **Sensor** 每個解碼成功的封包送一次。包含原始封包、累計解碼統計、四路公斤值與左側承重比例 `left_share`（`(FL + RL) / (FL + RL + FR + RR)`）。四路順序同上。缺零點、缺係數或該路無效時，對應的 `kg` 為 `null`；任一路 `kg` 為 `null` 或四路總重 < 0.6 kg 時，`left_share` 為 `null`。

```json
{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[-8,7,-1,0],"valid_mask":5},"stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0},"kg":[null,null,null,null],"left_share":null}
```

```json
{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[18000,8000,24000,10000],"valid_mask":15},"stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0},"kg":[18.0,8.0,24.0,10.0],"left_share":0.7}
```

- **Link** 受力資料來源的連線狀態改變時送一次，收到 Ping 時也會送出目前狀態。`source` 為資料來源 `"Simulated"`（模擬，假板子）或 `"Device"`（實機），尚未收到任何來源通知時為 `null`。`state` 為 `"NeverConnected"`（從未連線）、`"Connected"`（已連線）、`"Stale"`（已連線但超過 500 ms 未收到四路都有效的封包）或 `"Disconnected"`（中斷）。範例：`{"type":"Link","state":"NeverConnected","source":null}`、`{"type":"Link","state":"Connected","source":"Simulated"}`、`{"type":"Link","state":"Connected","source":"Device"}`、`{"type":"Link","state":"Stale","source":"Simulated"}`、`{"type":"Link","state":"Disconnected","source":"Device"}`。
- **Trigger** 左右腳踩下或放開成立時送一次（只用四路都有效且已校正的封包判定；同一側兩筆可用資料相隔超過 150 ms 就重新計時；單側佔比 ≥ 0.65 持續 300 ms 踩下、≤ 0.55 持續 100 ms 放開；總重 < 0.6 kg、資料逾時或連線中斷時，已踩下的一側送出放開；這種放開的 `t_ms` 是該側最後收到那一包的板子時間）。`side` 為 `"Left"` 或 `"Right"`，`t_ms` 為成立該包該側前路的板子時間。範例：`{"type":"Trigger","side":"Left","pressed":true,"t_ms":1100}`、`{"type":"Trigger","side":"Right","pressed":false,"t_ms":1500}`。
- **camera-preview**（由 `ui` 直接以 Tauri 事件 `"camera-preview"` 送出，非 `"core-event"`）每秒最多送 15 張，payload 為單張相機 JPEG 的標準 Base64 字串（不含 `data:image/jpeg;base64,` 前綴，不帶 `frame_id`，只供畫面即時顯示、不保存）。網頁以 `listen("camera-preview", ({ payload }) => …)` 接收後轉成 `data:image/jpeg;base64,${payload}` 顯示。
- **serial-status**（由 `ui` 直接以 Tauri 事件 `"serial-status"` 送出，非 `"core-event"`）踏板序列埠的模式與狀態，有變就送一次；網頁送 `Ping` 或呼叫 `serial_set` 時也會補送目前狀態。`mode` 為 `"off"`／`"auto"`／`"port"`，`state` 為 `"off"`／`"searching"`／`"connected"`／`"retrying"`，`port`、`error` 沒有時為 `null`。範例：`{"mode":"auto","port":"COM5","state":"connected","error":null}`、`{"mode":"port","port":"COM5","state":"retrying","error":"COM5 開不了（找不到此序列埠）"}`。
- **序列埠指令**（Tauri 指令，非 `send_command`；序列埠屬 `ui` 不屬核心）：`invoke("serial_list")` 回埠名陣列，例如 `["COM3","COM5"]`；`invoke("serial_set", { mode })` 切換模式，`mode` 為 `{"kind":"off","name":null}`、`{"kind":"auto","name":null}` 或 `{"kind":"port","name":"COM5"}`。預設模式：有設 `SERIAL_PORT` 用該埠；否則 `DEBUG=1` 為 `off`（用 TCP 假板子）；否則 `auto`。模式不是 `off` 時，TCP 假板子的資料不轉送。自動偵測每秒掃描所有埠，以 115200 開啟、1.5 秒內收到 3 包有效封包就選定；連上、斷開送 `Input::Link`，`source` 為 `Device`。
- **GameError** 開局條件或遊戲控制命令不合時機時送出。範例：`{"type":"GameError","error":"按壓板未連線"}`。
- **GameState** 遊戲狀態改變時送出。`phase` 為 `"WaitCenter" | "Prompt" | "Feedback" | "Paused" | "AnomalyPaused" | "Finished"`；`pause_reason` 為 `null | "Manual" | "Disconnected" | "Stale"`；`resumable` 代表目前送 `ResumeGame` 是否會被接受。
  - 光球守護的 `streak` 每次命中加 1。同題第一次踩錯只送 `Shot`，保留連擊，放開換腳命中仍加 1。第二次踩錯在 `Shot` 後立即加送 `GameState`（仍為 `Prompt`，連擊為 0），不重出題、不重設倒數。之後命中從 1 開始。單題逾時也歸零。
  - 暫停後重出原題會重置該題作答紀錄，連擊沿用暫停時的值。`SessionResult.best_streak` 記錄本局實際出現過的最高連擊。`SharpGuard` 仍只看連續首次選對。
  - 無限模式由畫面依 `RhythmTrigger` 判定。太早踩不影響連擊。金色區第一次踩錯會停住場地與已玩時間，換腳接回仍加 1。再踩錯或整顆未接算漏接一次，連擊歸零。結算時透過 `FinishRhythmSession` 回傳 `best_streak`，集星進度只留在畫面。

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

- **SessionResult** 整局結束（正常完成 `"Completed"` 或提前結束 `"Aborted"`）時送一次。平均反應時間 `rt_left_ms`、`rt_right_ms` 只統計首次選對的題，無資料時為 `null`；`started_at_ms` 為開局的 Unix 毫秒時間，`source` 為開局當下的資料來源，`calibration_version` 為開局當下使用的校正版本；徽章目前有 `"SharpGuard"`（連續 3 題首次選對）與 `"SideCaptain"`（左右各命中至少 3 題）。

```json
{"type":"SessionResult","session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}
```

- **Users**、**Staff**、**Sessions**、**SessionDetail**、**Comparable**、**PersonalBest**、**Leaderboard**、**GoalBadge** 是上面各查詢指令的回應，`SessionResult` 欄位同上。遊戲結束時核心先寫入資料庫再送 `SessionResult`；這位使用者第一場完成的場次會在 `badges` 加 `"GardenRookie"`。
- **Draft** 一份摘要草稿（`GenerateDraft`、`ReviewDraft`、`GetDraft` 的回應）。`draft` 欄位：`draft_id`、`user_id`、`staff_id`（產生者）、`status`（`"Pending"` 待審核／`"Approved"` 已確認）、`question`、`used_sessions`（AI 實際讀到的場次）、`text`（AI 原稿，不改）、`facts`（後端算出的數值：`name`、`value`（缺值 `null`）、`unit`、`session_id`、`questions` 完成題數）、`limits`（資料不足、異常排除等限制）、`unverified_numbers`（原稿裡在 `facts` 查不到的數字，四捨五入到該數字的小數位數比對；場次 ID 裡的數字不算；固定寫法的場數（「共 3 場」「2 場有效」「1 場異常」等）用 `used_sessions` 的場次核對；會誤報日期、「第 3 題」這類，由審核者判斷）、`model`、`notice`（固定提醒，畫面要顯示）、`created_at_ms`、`reviews`（`staff_id`、`edited_text`、`approved`、`at_ms`，舊到新；最新的修改內容以最後一筆有 `edited_text` 的為準）。
- **Drafts** `ListDrafts` 的回應。**DraftError** `GenerateDraft` 失敗（無存取權、沒有有效資料、場次與日期區間只能擇一、LLM 未設定或出錯），不會產生草稿。

```json
{"type":"Draft","request_id":"r1","draft":{"draft_id":"D1765400000000-000000001","user_id":"K01","staff_id":"T01","status":"Pending","question":"請整理這兩次的命中題數","used_sessions":["S1"],"text":"S1 命中 4 題","facts":[{"name":"命中題數","value":4.0,"unit":"題","session_id":"S1","questions":6}],"limits":[],"unverified_numbers":[],"model":"claude-code-main","notice":"草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷","created_at_ms":1765400000000,"reviews":[],"forbidden_terms":[]}}
```

```json
{"type":"Draft","request_id":null,"draft":{"draft_id":"D1765400000000-000000001","user_id":"K01","staff_id":"T01","status":"Approved","question":"請整理這兩次的命中題數","used_sessions":["S1"],"text":"S1 命中 4 題","facts":[{"name":"命中題數","value":4.0,"unit":"題","session_id":"S1","questions":6}],"limits":[],"unverified_numbers":[],"model":"claude-code-main","notice":"草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷","created_at_ms":1765400000000,"reviews":[{"staff_id":"T01","edited_text":null,"approved":true,"at_ms":1765400100000}],"forbidden_terms":[]}}
```

```json
{"type":"Drafts","items":[]}
```

```json
{"type":"DraftError","request_id":"r1","error":"無存取權"}
```

```json
{"type":"DraftError","request_id":"r1","error":"LLM 服務尚未設定"}
```

- **QueryError** 查詢或寫入失敗時送出，`request` 為指令名；遊戲結束寫入失敗時為 `"SaveSession"`，此時 `SessionResult` 照常送出（不含 `"GardenRookie"`），只是沒有存下來。


```json
{"type":"Users","user_ids":["K01","K02"]}
```

```json
{"type":"Staff","items":[{"staff_id":"T01","name":"林治療師"},{"staff_id":"T02","name":"陳老師"}]}
```

```json
{"type":"Sessions","items":[{"session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}]}
```

```json
{"type":"Sessions","items":[]}
```

```json
{"type":"SessionDetail","result":{"session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3},"trials":[{"session_id":"S1700000000000","trial_index":1,"target":"Left","left_dist":2,"right_dist":6,"hit":true,"first_try":true,"wrong_shots":0,"first_side":"Left","prompt_at_ms":0,"first_at_ms":420,"reaction_ms":420}]}
```

```json
{"type":"Comparable","groups":[{"difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"items":[{"session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}]}]}
```

```json
{"type":"PersonalBest","session_id":"S1700000000000","best":{"session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}}
```

```json
{"type":"PersonalBest","session_id":"S1700000000000","best":null}
```

```json
{"type":"Leaderboard","items":[{"rank":1,"user_id":"K01","result":{"session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}}]}
```

```json
{"type":"GoalBadge","user_id":"K01","badge":"SharpGuard"}
```

```json
{"type":"GoalBadge","user_id":"K01","badge":null}
```

```json
{"type":"QueryError","request":"SaveSession","error":"無法儲存場次"}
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

## T19 設定與實際推論引擎

DeviceStatus 的 `pose_provider` 是成功載入後的 `tch`（GPU）或 `CPU`（ort），尚未載入時為 `null`；`pose_provider_error` 為 GPU 載入或執行失敗後改用 CPU 的原因，正常時為 `null`。自動與指定 GPU 都會退回 CPU；CPU 模式不嘗試 GPU。`pose_error` 保留模型或推論錯誤。每幀耗時取最近一次 Pose 的 `infer_ms`，未收到時顯示「—」。設定及專業檢視每秒 Ping 更新狀態。

T19 舊版 JSON 契約範例（保留既有相容性測試；T21 不再使用 TensorRT）：
```json
{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"TensorRT","pose_provider_error":null}
{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"CPU","pose_provider_error":"TensorRT 載入失敗：找不到 DLL"}
```

設定屬於 Tauri 外殼，沿用序列埠管理 invoke 的方式，不經核心指令通道：
- `invoke("settings_get")` 回 `{saved,effective,overrides,debug}`。saved 為下次啟動設定，effective 為本次啟動設定，overrides 是環境變數覆蓋欄位名稱；即時踏板狀態仍從 `serial-status` 取得。
- `invoke("settings_save", {values})` 回 `null`；values 為字串 map，可含 `SERIAL_MODE`（auto／port／off）、`SERIAL_PORT`、`TCP_ADDRESS`、`CAMERA_INDEX`、`CAMERA_FILE`（空值代表實體鏡頭）、`LLM_BASE_URL`、`LLM_MODEL`、`POSE_PROVIDER`（auto／tch／cpu）、`DLL_PATHS`（每行一路徑）。未知欄位不存；金鑰不在白名單。
- 儲存後踏板模式即時套用，受啟動時環境變數覆蓋約束。TCP 監聽器啟動即建立，實機模式丟棄 TCP 資料；切至模擬後可沿用連線。位址、鏡頭、LLM 與推論引擎／DLL 路徑重開生效。
- `SERIAL_PORT` 環境變數指定實機埠；DEBUG=1/true 沿用既有測試腳本語意，選模擬輸入（有 SERIAL_PORT 時優先實機）；可用 SERIAL_MODE 明確覆蓋。其他同名環境變數逐欄覆蓋 settings.json。DLL 路徑先加入程序 PATH 再載入核心。
- 鏡像即時寫入既有 `bilateral.camera_mirror` localStorage，保持 T20 格式（0 關閉，1 開啟）。DEBUG 唯讀；API key 維持 .env／環境，不讀回畫面、不寫入設定檔。

settings_get View 序列化契約測試用完整字串（此例只放推論設定，正常回應含上述所有欄位）：
```json
{"saved":{"POSE_PROVIDER":"auto"},"effective":{"POSE_PROVIDER":"cpu"},"overrides":["POSE_PROVIDER"],"debug":true}
```

T21 使用 `POSE_TORCH_MODEL` 覆蓋 TorchScript 模型路徑；預設為 ONNX 同目錄的 `yolo11n-pose.torchscript`。Windows 使用官方來源 commit `4ce37281a5c41ee1ba3e94e1bc515dec20ac08a6` 的 tch 0.21.0 / libtorch 2.8（0.21.0 未發布到 crates.io）、CUDA:0、FP32；WSL/Linux 不編譯 tch，沿用 ort CPU。舊 `tensorrt` 設定讀入時遷移為 `tch`。額外 DLL 路徑可填入 libtorch 的 lib 目錄，但 libtorch 的直接連結 DLL 也必須在啟動 App 前就能由 PATH 找到（Windows loader 會在設定頁生效前載入）。

新 GPU 狀態範例：
```json
{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"tch","pose_provider_error":null}
{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"CPU","pose_provider_error":"GPU（tch）載入失敗：CUDA 無法使用"}
```


### T23 關閉流程

外殼攔截 CloseRequested／ExitRequested 後送 `{"type":"RequestShutdown"}`。核心依當下場次回覆 `{"type":"ShutdownRequested","active":true}` 或 `{"type":"ShutdownRequested","active":false}`；含暫停與異常暫停均視為進行中。進行中須確認「遊戲進行中，關閉會中止本局並存成中止紀錄」，收到進行中回覆後，畫面先送 `{"type":"PauseGame"}`（已暫停或異常暫停時沿用現況），再開啟 App 內的關閉確認 dialog。按「繼續遊戲」或 Esc 取消，不送關閉指令；目前 `resumable` 為 `true` 時送 `{"type":"ResumeGame"}`，沿用同一題重新開始；異常未排除則保留暫停。按「中止並關閉」才送 Shutdown。

確認後送 `{"type":"Shutdown"}`，中止原因為 `AppClosed`；先等待資料庫寫入，再送 `{"type":"ShutdownReady"}`。外殼依序停止鏡頭、關閉序列埠、停止 TCP，再送內部指令 `{"type":"StopCore"}` 停止推論與核心。確認後最多等待 3 秒，逾時強制結束（退出碼 1）；寫入失敗沿用 SaveSession 的 QueryError。

結算完整範例：
```json
{"type":"SessionResult","session_id":"S23","user_id":"K01","difficulty":"Basic","format":"Trials","trials":2,"duration_ms":null,"answer_ms":6000,"status":"Aborted","abort_reason":"AppClosed","questions":0,"hits":0,"first_try":0,"misses":0,"left_hits":0,"right_hits":0,"best_streak":0,"rt_left_ms":null,"rt_left_n":0,"rt_right_ms":null,"rt_right_n":0,"badges":[],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":null}
```

### T26 聊天、審核與授權

AskAgent 在背景執行相同四工具迴圈；查詢範圍為本次孩子的全部場次。history 只接受 user／assistant，最多保留最後 10 則，排在系統提示之後、當前問題之前。聊天不存入資料庫。工具不可讀取其他孩子，即使登入者也有該孩子授權。

```json
{"type":"AskAgent","request_id":"c1","staff_id":"T01","user_id":"K01","history":[{"role":"user","text":"前一題"},{"role":"assistant","text":"前一答"}],"question":"最近表現如何"}
{"type":"AgentAnswer","request_id":"c1","text":"任務紀錄","used_sessions":["S1"],"tools":["get_metrics","check_quality"]}
{"type":"AgentError","request_id":"c1","message":"無存取權"}
{"type":"RejectDraft","draft_id":"D1","staff_id":"T01","reason":"請核對引用"}
```

AgentAnswer.tools 依本次實際呼叫順序保留工具名稱（含重複）。AgentError.message 為繁體中文。聊天與草稿皆要求純文字；草稿額外要求任務表現／可比變化／來源場次／待確認事項四段。

Draft.draft 與 Drafts.items 每份原稿額外回傳 forbidden_terms 字串陣列；排除固定 NOTICE 後，依 FORBIDDEN_TERMS 清單順序列出找到的詞。這是原稿檢查結果。ReviewDraft 在 approve:true 時，用 edited_text（null 則用原稿）重算數值與禁止用語；失敗回 QueryError 且不寫入審核。approve:false 可保存待修正文字。錯誤文字為「有數值對不上場次資料，不能確認：…」或「含禁止用語，不能確認：…」。

RejectDraft 原因不可空；成功回 request_id:null 的 Draft，status 為 Rejected。退回原因存於最後一筆 reviews.edited_text，approved:false；此筆代表退回原因而非替換原稿，畫面須排除此筆以顯示全文。退回狀態由新增 draft_rejections 表保存。Approved／Rejected 都不能再審核或退回。

ListDrafts 與 GetDraft 必須帶 staff_id；以孩子授權檢查，越權回 QueryError「無存取權」。歷史正式摘要只呈現 Approved，全文取核准那筆 edited_text，null 則取原稿。

退回草稿的完整 Draft 事件範例：

```json
{"type":"Draft","request_id":null,"draft":{"draft_id":"D1765400000000-000000001","user_id":"K01","staff_id":"T01","status":"Rejected","question":"請整理這兩次的命中題數","used_sessions":["S1"],"text":"S1 命中 4 題","facts":[{"name":"命中題數","value":4.0,"unit":"題","session_id":"S1","questions":6}],"limits":[],"unverified_numbers":[],"model":"claude-code-main","notice":"草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷","created_at_ms":1765400000000,"reviews":[{"staff_id":"T01","edited_text":"請重新核對引用場次","approved":false,"at_ms":1765400100000}],"forbidden_terms":[]}}
```

## 場次量測紀錄

遊戲以踏板連線與校正作為開局條件。鏡頭未偵測到人或關節點不足時，繼續計時與接收踏板。踏板中斷或資料逾時仍會暫停。

`{"type":"GetSessionRecording","session_id":"S1700000000000"}` 回傳 `SessionRecording`，帶 `session_id` 與 `csv`。舊場次或沒有收到量測值的場次，`csv` 為 `null`。場次結束時，量測資料與場次和答題紀錄一起寫入。

每 100 ms 至多記一筆，包含開局後毫秒、封包序號，有效通道的原始值和公斤值、左側承重比例、姿態狀態與可用關節點。關節座標以原圖像素計，低信心、畫面外或半身未評估的下肢關節留白。沒有新姿態時，標記 `unavailable`，不保存影像。
