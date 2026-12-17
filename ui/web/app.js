import { POSE_LABELS } from "./shared.js";
import { initSettings } from "./pages/settings.js";
import { initHome } from "./pages/home.js";
import { initDevice } from "./pages/device.js";
import { initCalibration } from "./pages/calibration.js";
import { initGame } from "./pages/game.js";
import { initRhythm } from "./pages/rhythm.js";
import { initGameMusic } from "./pages/music.js";
import { initResult } from "./pages/result.js";
import { initPro } from "./pages/pro.js";
import { initHistory } from "./pages/history.js";
import { initLeaderboard } from "./pages/leaderboard.js";
import { initAi } from "./pages/ai.js";

const SHUTDOWN_PAUSE_TIMEOUT_MS = 2000;

const LINK_LABELS = {
  NeverConnected: "未連線",
  Connected: "已連線",
  Stale: "資料逾時",
  Disconnected: "中斷",
};
const SOURCE_LABELS = { Simulated: "模擬", Device: "實機" };

const state = {
  page: "home",
  config: { userId: "", difficulty: null, format: null, answerSec: 4 },
  linkState: "NeverConnected",
  source: null,
  deviceStatus: null,
  lastPose: null,
  calibrationStatus: null,
  lastSensor: null,
  pressed: { Left: false, Right: false },
  rhythmPressed: { Left: false, Right: false },
  rhythmInputReady: false,
  trialResults: [],
  lastSessionResult: null,
  gameActive: false,
  historyUser: "",
  leaderboardSettings: null,
  staffId: localStorage.getItem("bilateral.staff_id") ?? "",
};
const STAFF_STORAGE_KEY = "bilateral.staff_id";

// 核心查詢依送出順序處理；保留來源，分派無 request_id 的查詢回應。
const queryQueue = [];
const QUERY_EVENTS = { ListUsers: "Users", AddUser: "Users", ListGrantedUsers: "Users", QuerySessions: "Sessions", GetLeaderboard: "Leaderboard", ListDrafts: "Drafts", ReviewDraft: "Draft", RejectDraft: "Draft", GetDraft: "Draft" };
const coreListeners = [];
const previewListeners = [];
const pageListeners = [];
const staffListeners = [];
const staffSelect = document.querySelector("#status-staff");

// 目前登入者（不驗密碼，只決定 AI 摘要能查哪些使用者）。
function renderStaff(items) {
  const options = [new Option("登入者：—", ""), ...items.map((s) => new Option(`登入者：${s.name}`, s.staff_id))];
  staffSelect.replaceChildren(...options);
  if (!items.some((s) => s.staff_id === state.staffId)) setStaff(items[0]?.staff_id ?? "");
  staffSelect.value = state.staffId;
}

function setStaff(id) {
  state.staffId = id;
  try { localStorage.setItem(STAFF_STORAGE_KEY, id); } catch {}
  for (const fn of staffListeners) fn(id);
}
staffSelect.addEventListener("change", () => setStaff(staffSelect.value));

const statusUser = document.querySelector("#status-user");
const statusMode = document.querySelector("#status-mode");
const statusLink = document.querySelector("#status-link");
const statusCamera = document.querySelector("#status-camera");
const statusSource = document.querySelector("#status-source");

function renderStatusBar() {
  const uid = state.config.userId.trim();
  statusUser.hidden = !uid;
  statusUser.textContent = uid ? `代號：${uid}` : "";

  const { difficulty, format, answerSec } = state.config;
  if (difficulty === "Infinite") {
    statusMode.textContent = "模式：無限模式";
    statusMode.hidden = false;
  } else if (difficulty && format) {
    const diff = difficulty === "Basic" ? "初階" : "進階";
    const fmt = format === "Trials" ? "10 題" : "30 秒";
    const secText = answerSec === null ? "—" : `${answerSec} 秒`;
    statusMode.textContent =
      difficulty === "Advanced" ? `模式：${diff}・${fmt}（${secText}）` : `模式：${diff}・${fmt}`;
    statusMode.hidden = false;
  } else {
    statusMode.hidden = true;
  }

  statusLink.textContent = `按壓板：${LINK_LABELS[state.linkState] ?? state.linkState}`;
  statusLink.classList.toggle("error", state.linkState === "Disconnected" || state.linkState === "Stale");

  statusSource.textContent = `資料來源：${SOURCE_LABELS[state.source] ?? "—"}`;

  const poseError = state.deviceStatus?.pose_error ?? null;
  if (poseError) {
    statusCamera.textContent = `攝影機：${poseError}`;
    statusCamera.classList.add("error");
  } else if (state.lastPose) {
    statusCamera.textContent = `攝影機：${POSE_LABELS[state.lastPose.quality] ?? state.lastPose.quality}`;
    statusCamera.classList.remove("error");
  } else {
    statusCamera.textContent = "攝影機：等待畫面";
    statusCamera.classList.remove("error");
  }
}

function goTo(page) {
  state.page = page;
  for (const s of document.querySelectorAll(".screen[data-screen]")) {
    s.hidden = s.dataset.screen !== page;
  }
  for (const btn of document.querySelectorAll("nav button[data-nav]")) {
    if (btn.dataset.nav === page) btn.setAttribute("aria-current", "page");
    else btn.removeAttribute("aria-current");
  }
  for (const fn of pageListeners) fn(page);
}

async function sendCommand(cmd, receiver = null) {
  const invoke = window.__TAURI__?.core?.invoke;
  if (!invoke) throw new Error("Tauri 介面尚未就緒");
  const pending = { cmd, receiver, staffId: state.staffId };
  if (QUERY_EVENTS[cmd.type]) queryQueue.push(pending);
  try { return await invoke("send_command", { cmd }); }
  catch (error) {
    const index = queryQueue.indexOf(pending);
    if (index >= 0) queryQueue.splice(index, 1);
    throw error;
  }
}

function handleCoreEvent(payload) {
  if (!payload || typeof payload !== "object") return;
  if (payload.type === "Link") {
    state.linkState = payload.state;
    state.source = payload.source ?? null;
    if (payload.state !== "Connected") {
      state.pressed = { Left: false, Right: false };
      state.rhythmPressed = { Left: false, Right: false };
    }
  } else if (payload.type === "DeviceStatus") {
    state.deviceStatus = payload;
  } else if (payload.type === "Pose") {
    state.lastPose = payload;
  } else if (payload.type === "CalibrationStatus") {
    state.calibrationStatus = payload;
  } else if (payload.type === "Sensor") {
    state.lastSensor = payload;
  } else if (payload.type === "Staff") {
    renderStaff(payload.items);
  } else if (payload.type === "RhythmInput") {
    state.rhythmInputReady = payload.enabled;
    if (!payload.enabled) state.rhythmPressed = { Left: false, Right: false };
  } else if (payload.type === "RhythmTrigger" && (payload.side === "Left" || payload.side === "Right")) {
    state.rhythmPressed[payload.side] = Boolean(payload.pressed);
  } else if (payload.type === "Trigger" && (payload.side === "Left" || payload.side === "Right")) {
    state.pressed[payload.side] = Boolean(payload.pressed);
  }
  renderStatusBar();
  const index = queryQueue.findIndex(({ cmd }) => payload.type === "QueryError"
    ? cmd.type === payload.request
    : QUERY_EVENTS[cmd.type] === payload.type && (payload.type !== "Draft" || payload.request_id === null));
  if (index >= 0) {
    const request = queryQueue.splice(index, 1)[0];
    if (request.staffId !== state.staffId) return;
    payload = { ...payload, query: request.cmd };
    if (request.receiver) { request.receiver(payload); return; }
  }
  for (const fn of coreListeners) fn(payload);
}

function buildStartCommand() {
  const { userId, difficulty, format, answerSec } = state.config;
  if (difficulty === "Infinite") throw new Error("請從設備檢查開啟無限模式");
  if (!userId.trim() || !difficulty || !format) {
    throw new Error("請先回首頁填寫代號並選擇難度與局長");
  }
  if (difficulty === "Advanced" && answerSec === null) {
    throw new Error("作答秒數設定有誤，請回首頁修正");
  }
  return {
    type: "StartGame",
    user_id: userId.trim(),
    difficulty,
    format,
    trials: format === "Trials" ? 10 : null,
    duration_ms: format === "Timed" ? 30000 : null,
    answer_ms: difficulty === "Advanced" ? answerSec * 1000 : null,
  };
}

const app = {
  state,
  goTo,
  sendCommand,
  buildStartCommand,
  renderStatusBar,
  onCoreEvent: (fn) => coreListeners.push(fn),
  onCameraPreview: (fn) => previewListeners.push(fn),
  onPageChange: (fn) => pageListeners.push(fn),
  onStaffChange: (fn) => staffListeners.push(fn),
};

document.querySelector("#brand-home").addEventListener("click", () => goTo("home"));
for (const btn of document.querySelectorAll("nav button[data-nav]")) {
  btn.addEventListener("click", () => goTo(btn.dataset.nav));
}

initHome(app);
initDevice(app);
initSettings(app);
initCalibration(app);
const audio = initGameMusic(app);
initGame(app, audio);
app.rhythm = initRhythm(app, audio);
initResult(app);
initPro(app);
initHistory(app);
initLeaderboard(app);
initAi(app);
const manualReturn = document.querySelector("#manual-return");
function syncManual() {
  manualReturn.hidden = !(app.rhythm.isActive() || state.gameActive);
}
app.onPageChange((page) => { if (page === "manual") syncManual(); });
app.onCoreEvent((event) => {
  if (state.page === "manual" && ["GameState", "RhythmSessionStarted", "RhythmSessionFinished", "RhythmSessionError"].includes(event.type)) syncManual();
});
document.querySelector("#manual-home").addEventListener("click", () => goTo("home"));
manualReturn.addEventListener("click", () => {
  if (app.rhythm.isActive()) goTo("rhythm");
  else if (state.gameActive) goTo("game");
});
renderStatusBar();

const shutdownDialog = document.querySelector("#shutdown-dialog");
let shutdownGameState = null;
let shutdownPending = false;
let shutdownPauseReady = null;
let shutdownRhythm = false;
let rhythmWasRunning = false;

async function requestShutdown(active) {
  if (shutdownPending) return;
  shutdownPending = true;
  try {
    shutdownRhythm = app.rhythm.isActive();
    if (shutdownRhythm) {
      rhythmWasRunning = app.rhythm.pauseForClose();
      shutdownDialog.showModal();
      document.querySelector("#shutdown-cancel").focus();
      return;
    }
    if (!active) {
      await sendCommand({ type: "Shutdown" });
      return;
    }
    if (!["Paused", "AnomalyPaused"].includes(shutdownGameState?.phase)) {
      const paused = new Promise((resolve) => { shutdownPauseReady = resolve; });
      let timer;
      try {
        await Promise.race([
          sendCommand({ type: "PauseGame" }).then(() => paused),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(new Error("等待遊戲暫停逾時")), SHUTDOWN_PAUSE_TIMEOUT_MS);
          }),
        ]);
      } catch {
        shutdownPending = false;
      } finally {
        clearTimeout(timer);
        shutdownPauseReady = null;
      }
    }
    shutdownDialog.showModal();
    document.querySelector("#shutdown-cancel").focus();
  } catch (error) {
    shutdownPending = false;
    shutdownPauseReady = null;
    throw error;
  }
}

async function finishShutdown(confirm) {
  const buttons = [...shutdownDialog.querySelectorAll("button")];
  if (buttons.some((button) => button.disabled)) return;
  try {
    for (const button of buttons) button.disabled = true;
    if (confirm) {
      if (shutdownRhythm) await app.rhythm.finishForClose();
      await sendCommand({ type: "Shutdown" });
    } else if (shutdownRhythm) {
      app.rhythm.resumeAfterClose(rhythmWasRunning);
    } else if (shutdownGameState?.resumable) {
      await sendCommand({ type: "ResumeGame" });
    }
    shutdownDialog.close();
    if (!confirm) shutdownPending = false;
  } catch (error) {
    shutdownPending = false;
    shutdownPauseReady = null;
    window.alert(String(error));
  } finally {
    for (const button of buttons) button.disabled = false;
  }
}

document.querySelector("#shutdown-confirm").addEventListener("click", () => finishShutdown(true));
document.querySelector("#shutdown-cancel").addEventListener("click", () => finishShutdown(false));
shutdownDialog.addEventListener("cancel", (event) => {
  event.preventDefault();
  finishShutdown(false);
});

async function bootstrap() {
  const listen = window.__TAURI__?.event?.listen;
  if (!listen) return;
  await listen("core-event", ({ payload }) => {
    if (payload.type === "GameState") {
      shutdownGameState = payload;
      if (["Paused", "AnomalyPaused", "Finished"].includes(payload.phase)) {
        shutdownPauseReady?.();
        shutdownPauseReady = null;
      }
    }
    if (payload.type === "ShutdownRequested") {
      requestShutdown(payload.active).catch((error) => window.alert(String(error)));
      return;
    }
    handleCoreEvent(payload);
  });
  await listen("camera-preview", ({ payload }) => {
    for (const fn of previewListeners) fn(payload);
  });
  await sendCommand({ type: "Ping" });
  await sendCommand({ type: "ListUsers" });
  await sendCommand({ type: "ListStaff" });
}

bootstrap().catch((error) => {
  statusCamera.textContent = `核心連線失敗：${String(error)}`;
  statusCamera.classList.add("error");
});
