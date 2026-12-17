import { drawPose, enableCameraEnlarge, packetIntegrity, POSE_LABELS, readPoseColors } from "../shared.js";

const LINK_LABELS = {
  NeverConnected: "未連線",
  Connected: "已連線",
  Stale: "資料逾時",
  Disconnected: "中斷",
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
  const enlargeCamera = enableCameraEnlarge(camStage);
  const camIdle = document.querySelector("#dev-cam-idle");
  const camImg = document.querySelector("#dev-cam-photo");
  const canvas = document.querySelector("#dev-pose-canvas");
  const tareBtn = document.querySelector("#dev-tare-btn");
  const goCalBtn = document.querySelector("#dev-go-cal");
  const startBtn = document.querySelector("#dev-start-game");
  const tareMsg = document.querySelector("#dev-tare-msg");
  let colors = { left: "", right: "", other: "" };
  let tareBaseVersion = null;
  let awaitingStart = false;
  document.querySelector("#dev-open-settings").addEventListener("click", () => app.goTo("settings"));
  const listen = window.__TAURI__?.event?.listen;
  if (listen) listen("serial-status", ({ payload: s }) => {
    document.querySelector("#dev-serial-status").textContent =
      s.mode === "off" ? "按壓板來源：模擬（TCP）" : `按壓板來源：實機 ${s.port ?? "自動偵測"}（${s.error ?? ({ connected: "已連線", searching: "搜尋中", retrying: "重試中" }[s.state] ?? "—")}）`;
  }).catch((e) => { document.querySelector("#dev-serial-status").textContent = String(e); });

  function refreshPalette() {
    colors = readPoseColors(balanceLeft, balanceRight, startBtn);
    redrawPose();
  }

  function redrawPose() {
    drawPose(canvas, app.state.lastPose, colors);
  }

  function updateStartButton() {
    startBtn.disabled = app.state.linkState !== "Connected";
    startBtn.textContent = app.state.config.difficulty === "Infinite" ? "進入無限模式" : "開始光球守護";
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

    const pressed = app.state.config.difficulty === "Infinite" ? app.state.rhythmPressed : app.state.pressed;
    const leftOn = connected && pressed.Left;
    const rightOn = connected && pressed.Right;
    lampLeft.classList.toggle("sun", leftOn);
    lampRight.classList.toggle("sun", rightOn);
    lampLeftState.textContent = leftOn ? "按壓中" : "放開";
    lampRightState.textContent = rightOn ? "按壓中" : "放開";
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
      camCaption.classList.remove("error");
    } else {
      camCaption.textContent = "攝影機狀態：等待畫面";
      camCaption.classList.remove("error");
    }
    document.querySelector("#dev-framing-hint").hidden = app.state.lastPose?.quality !== "LowConfidence";
    updateStartButton();
  }

  tareBtn.addEventListener("click", async () => {
    tareBaseVersion = app.state.calibrationStatus?.current?.version ?? 0;
    tareBtn.disabled = true;
    tareMsg.textContent = "歸零收樣中，請保持按壓板空載…";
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
    if (app.state.config.difficulty === "Infinite") {
      app.goTo("rhythm");
      return;
    }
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
    enlargeCamera.disabled = false;
    camIdle.hidden = true;
  });

  app.onCoreEvent((ev) => {
    if (ev.type === "Sensor" || ev.type === "Link" || ev.type === "Trigger" || ev.type === "RhythmTrigger") {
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
