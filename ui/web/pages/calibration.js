const CHANNELS = ["FL", "FR", "RL", "RR"];
const CHANNEL_NAMES = { FL: "FL（左前）", FR: "FR（右前）", RL: "RL（左後）", RR: "RR（右後）" };
const SAMPLE_ESTIMATE_MS = 1100;

export function initCalibration(app) {
  const weightInput = document.querySelector("#cal-weight");
  const tareBtn = document.querySelector("#cal-tare-btn");
  const chBtns = CHANNELS.map((ch) => document.querySelector(`[data-cal-ch="${ch}"]`));
  const chBadges = CHANNELS.map((ch) => document.querySelector(`#cal-state-${ch}`));
  const meterBar = document.querySelector("#cal-meter-bar");
  const msgEl = document.querySelector("#cal-msg");
  const metaEl = document.querySelector("#cal-meta");
  const tbody = document.querySelector("#cal-table-body");
  document.querySelector("#cal-back-device").addEventListener("click", () => app.goTo("device"));

  let pending = null;
  let rafId = 0;

  function setBusy(busy) {
    tareBtn.disabled = busy;
    weightInput.disabled = busy;
    for (const btn of chBtns) btn.disabled = busy;
  }

  function stopMeter(finalPct) {
    if (rafId) cancelAnimationFrame(rafId);
    rafId = 0;
    meterBar.style.width = `${finalPct}%`;
  }

  function startSampling(label, cmd) {
    if (pending) return;
    const baseVersion = app.state.calibrationStatus?.current?.version ?? 0;
    const startedAt = performance.now();
    pending = { baseVersion, label };
    setBusy(true);
    msgEl.textContent = `${label}收樣中（約 1 秒），請保持負載穩定…`;
    msgEl.className = "small";

    const tick = () => {
      if (!pending) return;
      const ratio = Math.min(0.95, (performance.now() - startedAt) / SAMPLE_ESTIMATE_MS);
      meterBar.style.width = `${(ratio * 100).toFixed(1)}%`;
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);

    app.sendCommand(cmd).catch((error) => {
      pending = null;
      setBusy(false);
      stopMeter(0);
      msgEl.textContent = String(error);
      msgEl.className = "error";
    });
  }

  function renderTable() {
    const cur = app.state.calibrationStatus?.current ?? null;
    if (!cur) {
      metaEl.textContent = "目前尚無校正版本，請先執行空載歸零。";
    } else {
      const timeStr = new Date(cur.created_at_ms).toLocaleString("zh-TW");
      metaEl.textContent = `目前版本：v${cur.version}｜建立時間：${timeStr}｜最近步驟：${cur.step}`;
    }

    tbody.textContent = "";
    for (let i = 0; i < CHANNELS.length; i += 1) {
      const ch = CHANNELS[i];
      const offset = cur?.offset?.[i] ?? null;
      const scale = cur?.scale?.[i] ?? null;
      const weight = cur?.weight_kg?.[i] ?? null;
      const calibrated = offset !== null && scale !== null;

      chBadges[i].textContent = calibrated ? "已校正" : "未校正";

      const tr = document.createElement("tr");
      const cells = [
        { text: CHANNEL_NAMES[ch], low: false },
        { text: calibrated ? "已校正" : "未校正", low: !calibrated },
        { text: offset !== null ? offset.toFixed(1) : "—", low: offset === null },
        { text: scale !== null ? scale.toExponential(4) : "—", low: scale === null },
        { text: weight !== null ? `${weight.toFixed(2)} kg` : "—", low: false },
      ];
      for (const c of cells) {
        const td = document.createElement("td");
        td.textContent = c.text;
        if (c.low) td.setAttribute("data-low", "");
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
  }

  tareBtn.addEventListener("click", () => {
    startSampling("空載歸零", { type: "Tare" });
  });

  for (const btn of chBtns) {
    btn.addEventListener("click", () => {
      const ch = btn.dataset.calCh;
      const weight = Number(weightInput.value);
      startSampling(`${ch} 通道校正`, { type: "Calibrate", channel: ch, weight_kg: weight });
    });
  }

  app.onCoreEvent((ev) => {
    if (ev.type !== "CalibrationStatus") return;
    renderTable();
    if (!pending) return;
    const nextVer = ev.current?.version ?? 0;
    if (ev.error !== null) {
      pending = null;
      setBusy(false);
      stopMeter(0);
      msgEl.textContent = ev.error;
      msgEl.className = "error";
    } else if (nextVer > pending.baseVersion) {
      const doneLabel = pending.label;
      pending = null;
      setBusy(false);
      stopMeter(100);
      msgEl.textContent = `${doneLabel}完成（版本 v${nextVer}）。`;
      msgEl.className = "small";
    }
  });

  renderTable();
}
