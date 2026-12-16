const STATUS_REFRESH_MS = 1000;
const PROVIDER_LABELS = { tch: "PyTorch（GPU）", CPU: "ONNX Runtime（CPU）" };

export function inferenceText(state, full = false) {
  const s = state.deviceStatus;
  const provider = PROVIDER_LABELS[s?.pose_provider] ?? s?.pose_provider ?? "—";
  if (!full) {
    const note = s?.pose_provider_error ? "（GPU 無法使用，原因見設定頁）" : "";
    const error = s?.pose_error ? "・推論異常，原因見設定頁" : "";
    return `推論：${provider}${note}・每幀 ${state.lastPose?.infer_ms ?? "—"} ms${error}`;
  }
  return `推論：${provider}${s?.pose_provider_error ? `（${s.pose_provider_error}）` : ""}・每幀 ${state.lastPose?.infer_ms ?? "—"} ms${s?.pose_error ? `・${s.pose_error}` : ""}`;
}

export function initSettings(app) {
  const form = document.querySelector("#settings-form");
  const $ = (id) => document.querySelector(`#settings-${id}`);
  form.elements.POSE_PROVIDER.replaceChildren(
    new Option("自動", "auto"), new Option("GPU（PyTorch）", "tch"), new Option("CPU（ONNX Runtime）", "cpu"),
  );
  const invoke = (name, args) => {
    const fn = window.__TAURI__?.core?.invoke;
    if (!fn) return Promise.reject(new Error("Tauri 介面尚未就緒"));
    return fn(name, args);
  };
  const message = (text, error = false) => {
    $("message").textContent = text;
    $("message").className = error ? "error" : "small";
  };
  let selectedPort = "";
  function showPort() {
    form.elements.SERIAL_PORT.closest("label").hidden = form.elements.SERIAL_MODE.value !== "port";
    form.elements.SERIAL_PORT.required = form.elements.SERIAL_MODE.value === "port";
  }
  form.elements.SERIAL_MODE.addEventListener("change", showPort);
  form.elements.SERIAL_PORT.addEventListener("change", () => { selectedPort = form.elements.SERIAL_PORT.value; });
  async function refreshPorts() {
    const ports = await invoke("serial_list");
    $("ports").replaceChildren(new Option(ports.length ? "請選擇序列埠" : "未偵測到序列埠", ""), ...ports.map((p) => new Option(p, p)));
    form.elements.SERIAL_PORT.value = ports.includes(selectedPort) ? selectedPort : "";
  }
  async function load() {
    const view = await invoke("settings_get");
    for (const [key, value] of Object.entries(view.saved)) {
      if (form.elements.namedItem(key)) form.elements.namedItem(key).value = value;
    }
    selectedPort = view.saved.SERIAL_PORT;
    showPort();
    for (const field of form.querySelectorAll("[name]")) {
      const label = field.closest("label");
      if (!label) continue;
      let note = label.querySelector("[data-env-override]");
      if (!note) {
        note = document.createElement("span");
        note.className = "small";
        note.dataset.envOverride = "";
        note.textContent = "由環境變數設定";
        label.appendChild(note);
      }
      note.hidden = !view.overrides.includes(field.name);
      if (["LLM_BASE_URL", "LLM_MODEL"].includes(field.name)) {
        field.readOnly = !note.hidden;
        if (field.readOnly) field.value = view.effective[field.name] ?? "";
      }
    }
    $("camera-source").value = view.saved.CAMERA_FILE ? "file" : "camera";
    form.elements.CAMERA_FILE.disabled = $("camera-source").value !== "file";
    $("mirror").checked = localStorage.getItem("bilateral.camera_mirror") !== "0";
    $("debug").textContent = `開發模式 DEBUG：${view.debug ? "開啟" : "關閉"}（唯讀）`;
    const e = view.effective;
    $("input-effective").textContent = `啟動時生效：${e.SERIAL_MODE === "off" ? "模擬 TCP" : `實機 ${e.SERIAL_MODE === "port" ? e.SERIAL_PORT : "自動偵測"}`}・TCP ${e.TCP_ADDRESS}（位址重開後生效；即時狀態見下方）`;
    $("camera-effective").textContent = `目前生效：${e.CAMERA_FILE ? `模擬影片 ${e.CAMERA_FILE}` : `實體鏡頭 ${e.CAMERA_INDEX}`}（來源重開後生效）`;
    $("ai-effective").textContent = `目前生效：${e.LLM_BASE_URL || "未設定位址"}・${e.LLM_MODEL || "未設定模型"}（重開後生效）`;
    $("engine-effective").textContent = `目前生效：${e.POSE_PROVIDER}・DLL 路徑：${e.DLL_PATHS || "無額外路徑"}（重開後生效）`;
    $("inference").textContent = inferenceText(app.state, true);
  }
  $("camera-source").addEventListener("change", () => {
    form.elements.CAMERA_FILE.disabled = $("camera-source").value !== "file";
  });
  $("mirror").addEventListener("change", () => {
    localStorage.setItem("bilateral.camera_mirror", $("mirror").checked ? "1" : "0");
    for (const canvas of document.querySelectorAll("canvas")) {
      canvas.parentElement.classList.toggle("camera-mirrored", $("mirror").checked);
    }
  });
  $("refresh").addEventListener("click", () => refreshPorts().catch((e) => message(String(e), true)));
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const values = Object.fromEntries(new FormData(form));
    if (values.SERIAL_MODE !== "port") values.SERIAL_PORT = selectedPort;
    values.CAMERA_FILE = $("camera-source").value === "file" ? form.elements.CAMERA_FILE.value : "";
    if ($("camera-source").value === "file" && !values.CAMERA_FILE.trim()) { message("請填寫 MJPEG 影片路徑", true); return; }
    try {
      await invoke("settings_save", { values });
      message("已儲存。踏板選擇已套用；TCP 位址、鏡頭來源、AI 與進階設定需重開 App 才生效。");
      await load();
    } catch (e) { message(String(e), true); }
  });
  const listen = window.__TAURI__?.event?.listen;
  if (listen) listen("serial-status", ({ payload: s }) => {
    $("serial").textContent = s.mode === "off" ? "目前生效：模擬 TCP（即時）" : `目前生效：實機 ${s.port ?? "自動偵測"}・${s.error ?? ({ connected: "已連線", searching: "搜尋中", retrying: "重試中" }[s.state] ?? "—")}（即時）`;
  }).catch((e) => message(String(e), true));
  app.onCoreEvent((ev) => {
    if (ev.type === "DeviceStatus" || ev.type === "Pose") $("inference").textContent = inferenceText(app.state, true);
  });
  setInterval(() => {
    if (app.state.page === "pro" || app.state.page === "settings") app.sendCommand({ type: "Ping" }).catch((e) => message(String(e), true));
  }, STATUS_REFRESH_MS);
  app.onPageChange((page) => {
    if (page === "settings") {
      load().then(refreshPorts).then(() => app.sendCommand({ type: "Ping" })).catch((e) => message(String(e), true));
    }
  });
}
