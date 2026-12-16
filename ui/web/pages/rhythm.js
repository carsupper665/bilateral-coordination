
const FALL_MS = 3_000;
const PREPARE_MS = 620;
const EARLY_MS = 320;
const LATE_MS = 450;
const HIT_LINE = 78;
const MISS_LIMIT = 5;
const PATTERN = ["Left", "Right", "Right", "Left", "Right", "Left", "Left", "Right"];

export class RhythmRound {
  constructor(mirror = false) {
    this.mirror = mirror;
    this.notes = [];
    this.nextAt = FALL_MS;
    this.index = 0;
    this.hits = 0;
    this.sideHits = { Left: 0, Right: 0 };
    this.misses = 0;
    this.streak = 0;
    this.bestStreak = 0;
  }

  get finished() {
    return this.misses >= MISS_LIMIT;
  }

  advance(now) {
    let missed = false;
    while (!this.finished && this.notes.length && now > this.notes[0].at + LATE_MS) {
      this.notes.shift();
      this.misses += 1;
      this.streak = 0;
      missed = true;
    }
    // Only keep the notes that are on screen, even in long runs.
    if (!this.finished && this.nextAt + LATE_MS < now) this.nextAt = now + FALL_MS;
    while (!this.finished && this.nextAt - FALL_MS <= now) {
      const side = PATTERN[this.index % PATTERN.length];
      this.notes.push({
        at: this.nextAt,
        side: this.mirror ? (side === "Left" ? "Right" : "Left") : side,
      });
      this.nextAt += Math.max(950, 1500 - 75 * Math.floor(this.index / 8));
      this.index += 1;
    }
    return missed;
  }

  press(side, now) {
    this.advance(now);
    if (this.finished) return "finished";
    const eligible = (note) => now >= note.at - EARLY_MS && now <= note.at + LATE_MS;
    const index = this.notes.findIndex((note) => note.side === side && eligible(note));
    if (index < 0) {
      this.streak = 0;
      return this.notes.some(eligible) ? "wrong-side" : "out-of-window";
    }
    this.notes.splice(index, 1);
    this.hits += 1;
    this.sideHits[side] += 1;
    this.streak += 1;
    this.bestStreak = Math.max(this.bestStreak, this.streak);
    return "hit";
  }
}

function formatElapsed(ms) {
  const seconds = Math.floor(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

export function initRhythm(app, setMusicPlaying) {
  const el = (id) => document.querySelector(`#rhythm-${id}`);
  const startBtn = el("start");
  const pauseBtn = el("pause");
  const resumeBtn = el("resume");
  const endBtn = el("end");
  const retryBtn = el("retry");
  const feedback = el("feedback");
  const panels = ["time", "score", "hits", "misses", "streak"].map(el);
  const lanes = { Left: el("left"), Right: el("right") };
  const nodes = new Map();

  let round = null;
  let phase = "idle";
  let elapsed = 0;
  let resumedAt = 0;
  let frame = 0;
  let mirror = false;
  let noteMessage = "";
  let tone = "";
  let wantsRhythmInput = false;
  let inputError = "";
  let sessionId = null;
  let summary = null;
  let closeSave = null;
  let closePaused = false;

  function isActive() {
    return phase === "starting" || sessionId !== null;
  }

  function readiness() {
    if (!sessionId && !app.state.config.userId.trim()) return "請先回首頁選擇使用者代號。";
    if (app.state.gameActive) return "請先結束光球守護，再開始無限模式。";
    if (app.state.linkState !== "Connected") return "請先到設備檢查連上按壓板。";
    const calibration = app.state.calibrationStatus?.current;
    if (!calibration?.offset?.every(Number.isFinite) || !calibration?.scale?.every(Number.isFinite)) {
      return "請先完成四路荷重元校正。";
    }
    if (!app.state.rhythmInputReady) return inputError || "正在切換無限模式的按壓板判定…";
    if (!app.state.lastSensor?.kg?.every(Number.isFinite)) return "等待四路受力讀值…";
    const share = app.state.lastSensor.left_share;
    const isLoadingOneSide = Number.isFinite(share) && (share >= 0.65 || share <= 0.35);
    if (isLoadingOneSide || app.state.rhythmPressed.Left || app.state.rhythmPressed.Right) return "請先放開兩側按壓板。";
    return "";
  }

  function renderControls() {
    const blocker = readiness();
    startBtn.hidden = isActive();
    startBtn.disabled = Boolean(blocker);
    startBtn.textContent = phase === "finished" ? "再玩一局" : "開始無限模式";
    pauseBtn.hidden = phase !== "running";
    resumeBtn.hidden = phase !== "paused";
    resumeBtn.disabled = Boolean(blocker);
    endBtn.hidden = phase !== "running" && phase !== "paused";
    retryBtn.hidden = phase !== "save-error";
    const showFeedback = ["running", "finished", "starting", "saving", "save-error"].includes(phase);
    const message = showFeedback ? noteMessage : blocker || noteMessage || "準備好就開始。";
    if (feedback.textContent !== message) feedback.textContent = message;
    feedback.dataset.tone = phase === "running" ? tone : "";
  }

  function render(now) {
    const notes = ["finished", "saving", "save-error"].includes(phase) ? [] : round?.notes ?? [];
    for (const [note, node] of nodes) {
      if (notes.includes(note)) continue;
      node.remove();
      nodes.delete(note);
    }
    for (const note of notes) {
      let node = nodes.get(note);
      if (!node) {
        node = document.createElement("span");
        node.className = "rhythm-ball";
        node.setAttribute("aria-hidden", "true");
        nodes.set(note, node);
        lanes[note.side].append(node);
      }
      const until = note.at - now;
      node.style.top = `${(1 - until / FALL_MS) * HIT_LINE}%`;
      node.classList.toggle("is-ready", until <= PREPARE_MS);
    }
    const values = [
      formatElapsed(now),
      (round?.hits ?? 0) * 100,
      round?.hits ?? 0,
      `${round?.misses ?? 0} / ${MISS_LIMIT}`,
      round?.streak ?? 0,
    ];
    for (const [i, value] of values.entries()) {
      const text = String(value);
      if (panels[i].textContent !== text) panels[i].textContent = text;
    }
    for (const side of ["Left", "Right"]) {
      lanes[side].classList.toggle("is-pressed", app.state.rhythmPressed[side]);
    }
  }

  function runningTime(now = performance.now()) {
    return Math.max(elapsed, elapsed + now - resumedAt);
  }

  function finish(now, closed = false) {
    cancelAnimationFrame(frame);
    frame = 0;
    elapsed = now;
    setMusicPlaying(false);
    summary = {
      elapsed_ms: Math.min(Math.floor(elapsed), 0xffffffff),
      left_hits: round.sideHits.Left,
      right_hits: round.sideHits.Right,
      misses: round.misses,
      best_streak: round.bestStreak,
      closed,
    };
    save();
  }

  function save() {
    phase = "saving";
    noteMessage = "正在儲存本局成績與按壓量測資料…";
    render(elapsed);
    renderControls();
    app.sendCommand({ type: "FinishRhythmSession", session_id: sessionId, summary }).catch(handleError);
  }

  function handleError(error) {
    if (phase === "starting") {
      phase = "idle";
      noteMessage = "無法開始：" + error;
    } else if (phase === "saving") {
      phase = "save-error";
      noteMessage = "儲存失敗：" + error;
    }
    renderControls();
    closeSave?.reject(error);
    closeSave = null;
  }

  function tick(now) {
    frame = 0;
    if (phase !== "running") return;
    const current = runningTime(now);
    const missed = round.advance(current);
    if (round.finished) {
      finish(current);
      return;
    }
    if (missed) {
      noteMessage = "漏接，準備下一顆。";
      tone = "miss";
      renderControls();
    }
    render(current);
    frame = requestAnimationFrame(tick);
  }

  function pause(reason) {
    if (phase !== "running") return;
    elapsed = runningTime();
    cancelAnimationFrame(frame);
    frame = 0;
    phase = "paused";
    setMusicPlaying(false);
    noteMessage = reason;
    render(elapsed);
    renderControls();
  }

  function resume() {
    if (readiness()) return;
    phase = "running";
    resumedAt = performance.now();
    noteMessage = "看下一顆光球。";
    tone = "";
    setMusicPlaying(true);
    renderControls();
    frame = requestAnimationFrame(tick);
  }

  startBtn.addEventListener("click", () => {
    if (isActive() || readiness()) return;
    phase = "starting";
    noteMessage = "正在建立本局紀錄…";
    renderControls();
    app.sendCommand({ type: "StartRhythmSession", user_id: app.state.config.userId.trim() }).catch(handleError);
  });

  pauseBtn.addEventListener("click", () => pause("已暫停，按繼續接下一顆。"));
  resumeBtn.addEventListener("click", () => { if (phase === "paused") resume(); });
  endBtn.addEventListener("click", () => {
    if (phase === "running") finish(runningTime());
    else if (phase === "paused") finish(elapsed);
  });
  retryBtn.addEventListener("click", () => { if (phase === "save-error") save(); });
  el("equipment").addEventListener("click", () => app.goTo("device"));
  app.onPageChange((page) => {
    const enabled = page === "rhythm" || (page === "device" && app.state.config.difficulty === "Infinite");
    if (enabled !== wantsRhythmInput) {
      wantsRhythmInput = enabled;
      inputError = "";
      app.sendCommand({ type: "SetRhythmInput", enabled }).catch(() => {
        inputError = "無法切換按壓板模式，請回設備檢查後再進入。";
        renderControls();
      });
    }
    if (page !== "rhythm") {
      pause("已暫停，回到這裡可以繼續。");
      return;
    }
    renderControls();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) pause("已暫停，按繼續接下一顆。");
  });

  app.onCoreEvent((event) => {
    if (event.type === "RhythmSessionStarted" && phase === "starting") {
      sessionId = event.session_id;
      round = new RhythmRound(mirror);
      mirror = !mirror;
      elapsed = 0;
      round.advance(0);
      phase = "paused";
      noteMessage = "按繼續開始遊戲。";
      if (closeSave) finish(0, true);
      else if (app.state.page === "rhythm" && !closePaused) resume();
      render(0);
      renderControls();
      return;
    }
    if (event.type === "RhythmSessionFinished" && event.result.session_id === sessionId) {
      const wasClosing = closeSave !== null;
      closeSave?.resolve();
      closeSave = null;
      sessionId = null;
      summary = null;
      phase = "finished";
      noteMessage = "本局已儲存。";
      app.state.lastSessionResult = event.result;
      app.state.trialResults = [];
      render(elapsed);
      renderControls();
      if (!wasClosing && app.state.page === "rhythm") app.goTo("result");
      return;
    }
    if (event.type === "RhythmSessionError") {
      handleError(event.error);
      return;
    }
    if (app.state.page !== "rhythm") return;
    if ((event.type === "Link" && event.state !== "Connected") ||
        (event.type === "GameState" && app.state.gameActive)) {
      pause("練習已暫停。");
    }
    if (phase === "running" && event.type === "RhythmTrigger" && event.pressed) {
      const current = runningTime();
      const hit = round.press(event.side, current);
      if (hit === "finished") {
        finish(current);
        return;
      }
      tone = hit === "hit" ? "hit" : "miss";
      noteMessage = {
        hit: round.streak > 1 ? `接住了！連擊 ${round.streak}` : "接住了！",
        "wrong-side": "光球在另一側。",
        "out-of-window": "等光球進到金色區再用手按住。",
      }[hit];
      render(current);
      renderControls();
    } else if (phase !== "running" &&
               ["Link", "Sensor", "CalibrationStatus", "RhythmInput", "RhythmTrigger", "GameState"].includes(event.type)) {
      renderControls();
    }
  });
  renderControls();
  return {
    isActive,
    pauseForClose() {
      closePaused = true;
      const wasRunning = phase === "running" || phase === "starting";
      pause("已暫停，取消關閉即可繼續。");
      return wasRunning;
    },
    resumeAfterClose(wasRunning) {
      closePaused = false;
      if (wasRunning && app.state.page === "rhythm" && phase === "paused") resume();
    },
    finishForClose() {
      if (!isActive()) return Promise.resolve();
      return new Promise((resolve, reject) => {
        closeSave = { resolve, reject };
        if (phase === "paused") finish(elapsed, true);
        else if (phase === "save-error") save();
      });
    },
  };
}
