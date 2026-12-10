import { drawPose, packetIntegrity, readPoseColors } from "../shared.js";

const POSE_FRESH_MS = 1000;
const SERIAL_STORAGE_KEY = "bilateral.serial_mode";
const LINK_LABELS = {
  NeverConnected: "未連線",
  Connected: "已連線",
  Stale: "資料逾時",
  Disconnected: "中斷",
};
const POSE_LABELS = {
  Valid: "偵測到人",
  NoPerson: "未偵測到",
  LowConfidence: "低信心",
};

export function initDevice(app) {
  const kgEls = [
    document.querySelector("#dev-kg-fl"),
    document.querySelector("#dev-kg-fr"),
    document.querySelector("#dev-kg-rl"),
    document.querySelector("#dev-kg-rr"),
  ];
  const balanceText = document.querySelector("#dev-balance-text");
  const balanceLeft = document.querySelector("#dev-balance-left");
  const balanceRight = document.querySelector("#dev-balance-right");
  const linkEl = document.querySelector("#dev-link-state");
  const integrityEl = document.querySelector("#dev-packet-rate");
  const lampLeft = document.querySelector("#dev-lamp-left");
  const lampRight = document.querySelector("#dev-lamp-right");
  const lampLeftState = document.querySelector("#dev-lamp-left-state");
  const lampRightState = document.querySelector("#dev-lamp-right-state");
  const camCaption = document.querySelector("#dev-cam-caption");
  const camStage = document.querySelector("#dev-cam-stage");
  const camIdle = document.querySelector("#dev-cam-idle");
  const camImg = document.querySelector("#dev-cam-photo");
  const canvas = document.querySelector("#dev-pose-canvas");
  const tareBtn = document.querySelector("#dev-tare-btn");
  const goCalBtn = document.querySelector("#dev-go-cal");
  const startBtn = document.querySelector("#dev-start-game");
  const tareMsg = document.querySelector("#dev-tare-msg");
  const serialSelect = document.querySelector("#dev-serial-select");
  const serialRefresh = document.querySelector("#dev-serial-refresh");
  const serialStatusEl = document.querySelector("#dev-serial-status");

  let colors = { left: "", right: "", other: "" };
  let tareBaseVersion = null;
  let awaitingStart = false;
  let serialPorts = [];
  let currentMode = { kind: "auto", name: null };

  function readSavedSerialMode() {
    try {
      const raw = JSON.parse(localStorage.getItem(SERIAL_STORAGE_KEY) ?? "null");
      if (raw?.kind === "off" || raw?.kind === "auto") return { kind: raw.kind, name: null };
      if (raw?.kind === "port" && typeof raw.name === "string" && raw.name.trim()) return { kind: "port", name: raw.name.trim() };
    } catch {}
    return null;
  }

  function renderSerialOptions() {
    const names = [...serialPorts];
    if (currentMode.kind === "port" && currentMode.name && !names.includes(currentMode.name)) names.push(currentMode.name);
    const items = [["auto", "自動偵測"], ["off", "關閉"], ...names.map((p) => [`port:${p}`, p])];
    serialSelect.replaceChildren(...items.map(([val, label]) => new Option(label, val)));
    serialSelect.value = currentMode.kind === "port" ? `port:${currentMode.name}` : currentMode.kind;
  }

  function setSerialMessage(text, isErr) {
    serialStatusEl.textContent = text;
    serialStatusEl.className = isErr ? "error" : "small";
  }

  function renderSerialStatus(s) {
    currentMode = { kind: s.mode, name: s.mode === "port" ? s.port : null };
    renderSerialOptions();
    if (s.state === "off") setSerialMessage("已關閉", false);
    else if (s.state === "searching") setSerialMessage(s.error ? `${s.error}，自動偵測中…` : "自動偵測中…", Boolean(s.error));
    else if (s.state === "connected") setSerialMessage(s.port ? `已連上 ${s.port}` : "已連線", false);
    else if (s.state === "retrying") setSerialMessage(`${s.error ?? `${s.port ?? "序列埠"} 開不了`}，1 秒後重試`, true);
  }

  async function callSerial(cmd, args) {
    const invoke = window.__TAURI__?.core?.invoke;
    if (!invoke) return undefined;
    try { return await invoke(cmd, args); } catch (e) { setSerialMessage(String(e), true); return undefined; }
  }

  async function refreshSerialPorts() {
    const list = await callSerial("serial_list");
    if (Array.isArray(list)) { serialPorts = list; renderSerialOptions(); }
  }

  serialSelect.addEventListener("change", async () => {
    const val = serialSelect.value;
    const mode = val.startsWith("port:") ? { kind: "port", name: val.slice(5) } : { kind: val, name: null };
    currentMode = mode;
    try { localStorage.setItem(SERIAL_STORAGE_KEY, JSON.stringify(mode)); } catch {}
    await callSerial("serial_set", { mode });
  });
  serialRefresh.addEventListener("click", refreshSerialPorts);
  (async () => {
    const listen = window.__TAURI__?.event?.listen;
    if (!listen) return;
    await listen("serial-status", ({ payload }) => { if (payload) renderSerialStatus(payload); });
    const saved = readSavedSerialMode();
    if (saved) { currentMode = saved; await callSerial("serial_set", { mode: saved }); }
    await refreshSerialPorts();
  })().catch((e) => setSerialMessage(String(e), true));

  function refreshPalette() {
    colors = readPoseColors(balanceLeft, balanceRight, startBtn);
    redrawPose();
  }

  function redrawPose() {
    drawPose(canvas, app.state.lastPose, colors);
  }

  function updateStartButton() {
    const poseOk =
      app.state.lastPose?.quality === "Valid" &&
      performance.now() - app.state.lastPoseAtMs <= POSE_FRESH_MS;
    startBtn.disabled = !(app.state.linkState === "Connected" && poseOk);
  }

  function renderSensorAndLink() {
    const connected = app.state.linkState === "Connected";
    linkEl.textContent = LINK_LABELS[app.state.linkState] ?? app.state.linkState;
    linkEl.classList.toggle(
      "error",
      app.state.linkState === "Disconnected" || app.state.linkState === "Stale",
    );

    const sensor = app.state.lastSensor;
    if (!connected || !sensor) {
      for (const el of kgEls) el.textContent = "—";
      balanceText.textContent = "—";
      balanceLeft.style.width = "0%";
      balanceRight.style.width = "0%";
    } else {
      for (let i = 0; i < 4; i += 1) {
        const val = sensor.kg[i];
        kgEls[i].textContent = val === null ? "未校正" : `${val.toFixed(1)} kg`;
      }
      if (sensor.left_share === null) {
        balanceText.textContent = "—";
        balanceLeft.style.width = "0%";
        balanceRight.style.width = "0%";
      } else {
        const leftPct = Math.max(0, Math.min(1, sensor.left_share)) * 100;
        const rightPct = 100 - leftPct;
        balanceLeft.style.width = `${leftPct.toFixed(1)}%`;
        balanceRight.style.width = `${rightPct.toFixed(1)}%`;
        balanceText.textContent = `左 ${Math.round(leftPct)}% ／ 右 ${100 - Math.round(leftPct)}%`;
      }
    }

    integrityEl.textContent = packetIntegrity(sensor?.stats);

    const leftOn = connected && app.state.pressed.Left;
    const rightOn = connected && app.state.pressed.Right;
    lampLeft.classList.toggle("sun", leftOn);
    lampRight.classList.toggle("sun", rightOn);
    lampLeftState.textContent = leftOn ? "踩下" : "放開";
    lampRightState.textContent = rightOn ? "踩下" : "放開";
    updateStartButton();
  }

  function renderCameraCaption() {
    const poseError = app.state.deviceStatus?.pose_error ?? null;
    if (poseError) {
      camCaption.textContent = `攝影機狀態：${poseError}`;
      camCaption.classList.add("error");
    } else if (app.state.lastPose) {
      const q = app.state.lastPose.quality;
      camCaption.textContent = `攝影機狀態：${POSE_LABELS[q] ?? q}`;
      camCaption.classList.toggle("error", q === "LowConfidence");
    } else {
      camCaption.textContent = "攝影機狀態：等待畫面";
      camCaption.classList.remove("error");
    }
    updateStartButton();
  }

  tareBtn.addEventListener("click", async () => {
    tareBaseVersion = app.state.calibrationStatus?.current?.version ?? 0;
    tareBtn.disabled = true;
    tareMsg.textContent = "歸零收樣中，請保持踏板空載…";
    tareMsg.className = "small";
    try {
      await app.sendCommand({ type: "Tare" });
    } catch (error) {
      tareBaseVersion = null;
      tareBtn.disabled = false;
      tareMsg.textContent = String(error);
      tareMsg.className = "error";
    }
  });

  goCalBtn.addEventListener("click", () => app.goTo("calibration"));
  startBtn.addEventListener("click", async () => {
    if (startBtn.disabled) return;
    try {
      const cmd = app.buildStartCommand();
      awaitingStart = true;
      tareMsg.textContent = "";
      tareMsg.className = "small";
      await app.sendCommand(cmd);
    } catch (error) {
      awaitingStart = false;
      tareMsg.textContent = error instanceof Error ? error.message : String(error);
      tareMsg.className = "error";
    }
  });

  app.onCameraPreview((base64Jpeg) => {
    camImg.src = `data:image/jpeg;base64,${base64Jpeg}`;
    camStage.hidden = false;
    camIdle.hidden = true;
  });

  app.onCoreEvent((ev) => {
    if (ev.type === "Sensor" || ev.type === "Link" || ev.type === "Trigger") {
      renderSensorAndLink();
    } else if (ev.type === "Pose" || ev.type === "DeviceStatus") {
      renderCameraCaption();
      if (ev.type === "Pose") redrawPose();
    } else if (ev.type === "CalibrationStatus" && tareBaseVersion !== null) {
      const nextVer = ev.current?.version ?? 0;
      if (ev.error !== null) {
        tareBaseVersion = null;
        tareBtn.disabled = false;
        tareMsg.textContent = ev.error;
        tareMsg.className = "error";
      } else if (nextVer > tareBaseVersion) {
        tareBaseVersion = null;
        tareBtn.disabled = false;
        tareMsg.textContent = `歸零完成（版本 v${nextVer}）`;
        tareMsg.className = "small";
      }
    } else if (ev.type === "GameError" && (awaitingStart || app.state.page === "device")) {
      awaitingStart = false;
      tareMsg.textContent = ev.error;
      tareMsg.className = "error";
    } else if (ev.type === "GameState" && ev.phase !== "Finished") {
      awaitingStart = false;
    }
  });

  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", refreshPalette);
  app.onPageChange((page) => {
    if (page === "device") {
      refreshPalette();
      renderSensorAndLink();
      renderCameraCaption();
    }
  });
  setInterval(updateStartButton, 250);
  refreshPalette();
  renderSensorAndLink();
  renderCameraCaption();
}
