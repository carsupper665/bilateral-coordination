import { inferenceText } from "./settings.js";
import { drawPose, enableCameraEnlarge, packetIntegrity, POSE_LABELS, readPoseColors } from "../shared.js";

const RATE_WINDOW_MS = 1000;
const REFRESH_MS = 500;
const CONF_THRESHOLD = 0.5;
const TABLE_STORAGE_KEY = "bilateral.show_pose_table";
const KG_IDS = ["fl", "fr", "rl", "rr"];
const LINK_LABELS = {
  NeverConnected: "尚未連線",
  Connected: "已連線",
  Stale: "資料逾時",
  Disconnected: "中斷",
};
const GAME_NOTES = { Paused: "遊戲已暫停", AnomalyPaused: "遊戲因異常暫停" };
// 肩、髖、膝、踝：COCO 索引，左在前、右在後。
const JOINT_ROWS = [
  ["左肩", 5], ["右肩", 6], ["左髖", 11], ["右髖", 12], ["左膝", 13], ["右膝", 14], ["左踝", 15], ["右踝", 16],
];

export function initPro(app) {
  const $ = (id) => document.querySelector(`#pro-${id}`);
  const kgEls = KG_IDS.map((id) => $(`kg-${id}`));
  const balanceText = $("balance-text");
  const balanceLeft = $("balance-left");
  const balanceRight = $("balance-right");
  const linkError = $("link-error");
  const gameNote = $("game-note");
  const backGame = $("back-game");
  const sensorRate = $("sensor-rate");
  const packetRate = $("packet-rate");
  const poseQuality = $("pose-quality");
  const poseRate = $("pose-rate");
  const sensorAge = $("sensor-age");
  const poseAge = $("pose-age");
  const camCaption = $("cam-caption");
  const inference = document.createElement("p");
  inference.className = "small";
  camCaption.after(inference);
  const camStage = $("cam-stage");
  const enlargeCamera = enableCameraEnlarge(camStage);
  const camIdle = $("cam-idle");
  const camImg = $("cam-photo");
  const canvas = $("pose-canvas");
  const poseBody = $("pose-body");
  const poseTable = poseBody.closest("table");
  const framingHint = $("framing-hint");
  const tableToggle = document.createElement("button");
  tableToggle.type = "button";
  tableToggle.className = "action";
  tableToggle.textContent = "顯示關節數值";
  poseTable.id = "pro-pose-table";
  tableToggle.setAttribute("aria-controls", poseTable.id);
  poseTable.before(tableToggle);
  poseTable.hidden = localStorage.getItem(TABLE_STORAGE_KEY) !== "1";
  tableToggle.setAttribute("aria-expanded", String(!poseTable.hidden));
  tableToggle.textContent = poseTable.hidden ? "顯示關節數值" : "隱藏關節數值";
  tableToggle.addEventListener("click", () => {
    poseTable.hidden = !poseTable.hidden;
    tableToggle.setAttribute("aria-expanded", String(!poseTable.hidden));
    tableToggle.textContent = poseTable.hidden ? "顯示關節數值" : "隱藏關節數值";
    localStorage.setItem(TABLE_STORAGE_KEY, poseTable.hidden ? "0" : "1");
    fitCamera();
  });

  function fitCamera() {
    if (app.state.page !== "pro" || window.innerWidth < 1000) return;
    const figure = camStage.closest("figure");
    if (!figure) return;
    const column = camStage.closest(".stack");
    const gap = parseFloat(getComputedStyle(column).gap);
    const bottomSpace = parseFloat(getComputedStyle(document.body).paddingBottom)
      + parseFloat(getComputedStyle(column.closest(".screen")).paddingBottom) + 2;
    const height = window.innerHeight - figure.getBoundingClientRect().top - bottomSpace
      - camCaption.offsetHeight - inference.offsetHeight - framingHint.offsetHeight - tableToggle.offsetHeight
      - (poseTable.hidden ? 0 : poseTable.offsetHeight + gap) - gap;
    camImg.style.setProperty("--pro-camera-height", `${Math.max(0, height)}px`);
  }
  window.addEventListener("resize", fitCamera);

  const sensorTimes = [];
  const poseTimes = [];
  let lastSensorAt = null;
  let lastPoseAt = null;
  let colors = { left: "", right: "", other: "" };
  let gamePhase = null;

  function refreshPalette() {
    colors = readPoseColors(balanceLeft, balanceRight, backGame);
    drawPose(canvas, app.state.lastPose, colors);
  }

  function perSecond(times, now) {
    while (times.length > 0 && now - times[0] > RATE_WINDOW_MS) times.shift();
    return times.length;
  }

  function age(at, now) {
    return at === null ? "—" : `${((now - at) / 1000).toFixed(1)} 秒前`;
  }

  function renderForce() {
    const sensor = app.state.lastSensor;
    const connected = app.state.linkState === "Connected";
    for (let i = 0; i < 4; i += 1) {
      const kg = connected && sensor ? sensor.kg[i] : null;
      kgEls[i].textContent = kg === null ? "—" : `${kg.toFixed(1)} kg`;
    }
    const share = connected && sensor ? sensor.left_share : null;
    if (share === null) {
      balanceText.textContent = "—";
      balanceLeft.style.width = "0%";
      balanceRight.style.width = "0%";
    } else {
      const leftPct = Math.max(0, Math.min(1, share)) * 100;
      balanceLeft.style.width = `${leftPct.toFixed(1)}%`;
      balanceRight.style.width = `${(100 - leftPct).toFixed(1)}%`;
      balanceText.textContent = `左 ${Math.round(leftPct)}% ／ 右 ${100 - Math.round(leftPct)}%`;
    }
    linkError.hidden = connected;
    linkError.textContent = `受力資料中斷：按壓板${LINK_LABELS[app.state.linkState] ?? app.state.linkState}`;
  }

  function renderPose() {
    const pose = app.state.lastPose;
    inference.textContent = inferenceText(app.state);
    const poseError = app.state.deviceStatus?.pose_error ?? null;
    camCaption.textContent = poseError
      ? "攝影機狀態：推論異常，原因見設定頁"
      : `攝影機狀態：${pose ? (POSE_LABELS[pose.quality] ?? pose.quality) : "等待畫面"}`;
    framingHint.hidden = pose?.quality !== "LowConfidence";
    poseQuality.textContent = pose ? (POSE_LABELS[pose.quality] ?? pose.quality) : "—";
    poseBody.textContent = "";
    for (const [name, index] of JOINT_ROWS) {
      const point = pose?.quality === "UpperBody" && index >= 13
        ? null
        : (pose?.keypoints?.[index] ?? null);
      const tr = document.createElement("tr");
      const visible = point && point[2] >= CONF_THRESHOLD;
      const cells = [name, visible ? Math.round(point[0]) : "—", visible ? Math.round(point[1]) : "—", point ? point[2].toFixed(2) : "—"];
      cells.forEach((text) => {
        const td = document.createElement("td");
        td.textContent = String(text);
        tr.appendChild(td);
      });
      poseBody.appendChild(tr);
    }
    drawPose(canvas, pose, colors);
    fitCamera();
  }

  function renderQuality() {
    const now = performance.now();
    sensorRate.textContent = `${perSecond(sensorTimes, now)} 筆/秒`;
    poseRate.textContent = `${perSecond(poseTimes, now)} 張/秒`;
    packetRate.textContent = packetIntegrity(app.state.lastSensor?.stats);
    sensorAge.textContent = age(lastSensorAt, now);
    poseAge.textContent = age(lastPoseAt, now);
  }

  function renderGame() {
    backGame.hidden = !app.state.gameActive;
    gameNote.hidden = !GAME_NOTES[gamePhase];
    gameNote.textContent = GAME_NOTES[gamePhase] ? `${GAME_NOTES[gamePhase]}，請回到遊戲頁處理。` : "";
  }

  backGame.addEventListener("click", () => app.goTo("game"));
  app.onCameraPreview((base64Jpeg) => {
    camImg.src = `data:image/jpeg;base64,${base64Jpeg}`;
    camStage.hidden = false;
    enlargeCamera.disabled = false;
    camIdle.hidden = true;
    fitCamera();
  });
  app.onCoreEvent((ev) => {
    const now = performance.now();
    if (ev.type === "Sensor") {
      sensorTimes.push(now);
      lastSensorAt = now;
    } else if (ev.type === "Pose") {
      poseTimes.push(now);
      lastPoseAt = now;
    } else if (ev.type === "GameState") {
      gamePhase = ev.phase;
    }
    if (app.state.page !== "pro") return;
    if (ev.type === "Sensor" || ev.type === "Link") renderForce();
    else if (ev.type === "Pose" || ev.type === "DeviceStatus") renderPose();
    else if (ev.type === "GameState") renderGame();
  });
  app.onPageChange((page) => {
    if (page !== "pro") return;
    refreshPalette();
    renderForce();
    renderPose();
    renderQuality();
    renderGame();
  });
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", refreshPalette);
  setInterval(() => {
    if (app.state.page === "pro") renderQuality();
  }, REFRESH_MS);
  refreshPalette();
  renderForce();
  renderPose();
}
