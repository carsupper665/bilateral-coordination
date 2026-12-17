import { initStage } from "./stage.js";

const FALL_MS = 3_000;
const EARLY_MS = 320;
const LATE_MS = 450;
const ENTRY_Y = 497;
const EXIT_Y = 589;
const START_Y = 258;
const MIN_INTERVAL_MS = 950;
const INITIAL_INTERVAL_MS = 1500;
const SPEEDUP_MS = 75;
const COACH = "光球進入金色區，按住同側 0.3 秒，接住後放開";
const MISS_LIMIT = 5;
const PATTERN = ["Left", "Right", "Right", "Left", "Right", "Left", "Left", "Right"];

export class RhythmRound {
  constructor(mirror = false) {
    this.mirror = mirror;
    this.notes = [];
    this.waiting = null;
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

  miss() {
    this.notes.shift();
    this.misses += 1;
    this.streak = 0;
  }

  // now 為場地時間，等待改按另一側時不推進，也不新增光球。
  advance(now) {
    if (this.waiting) return false;
    let missed = false;
    while (!this.finished && this.notes.length && now > this.notes[0].at + LATE_MS) {
      this.miss();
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
      this.nextAt += Math.max(MIN_INTERVAL_MS, INITIAL_INTERVAL_MS - SPEEDUP_MS * Math.floor(this.index / PATTERN.length));
      this.index += 1;
    }
    return missed;
  }

  press(side, now) {
    this.advance(now);
    if (this.finished) return "finished";
    // 最短間隔 950 ms 大於判定區 770 ms，同時最多一顆可接。
    const note = this.notes[0];
    if (!note || now < note.at - EARLY_MS) return "out-of-window";
    if (side !== note.side) {
      if (!this.waiting) {
        this.waiting = note;
        return "wrong-side";
      }
      this.waiting = null;
      this.miss();
      return "wrong-again";
    }
    this.waiting = null;
    this.notes.shift();
    this.hits += 1;
    this.sideHits[side] += 1;
    this.streak += 1;
    this.bestStreak = Math.max(this.bestStreak, this.streak);
    return "hit";
  }
}

function noteY(until) {
  if (until > EARLY_MS) {
    return ENTRY_Y - (ENTRY_Y - START_Y) * (until - EARLY_MS) / (FALL_MS - EARLY_MS);
  }
  return ENTRY_Y + (EXIT_Y - ENTRY_Y) * (EARLY_MS - until) / (EARLY_MS + LATE_MS);
}

function formatElapsed(ms) {
  const seconds = Math.floor(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

export function initRhythm(app, audio) {
  const stage = initStage(app, "rhythm", audio);
  const el = (id) => document.querySelector(`#rhythm-${id}`);
  const startBtn = el("start");
  const pauseBtn = el("pause");
  const resumeBtn = el("resume");
  const endBtn = el("end");
  const retryBtn = el("retry");
  const feedback = el("feedback");
  const panels = ["time", "score", "hits", "misses"].map(el);
  const nodes = new Map();

  let round = null;
  let phase = "idle";
  let elapsed = 0;
  let resumedAt = 0;
  let frame = 0;
  let mirror = false;
  let noteMessage = "";
  let waitingMessage = "";
  let wantsRhythmInput = false;
  let inputError = "";
  let sessionId = null;
  let summary = null;
  let finalSound = null;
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
    if (!app.state.lastSensor?.kg?.every(Number.isFinite)) return "等待四路按壓板讀值…";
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
    const message = showFeedback ? noteMessage : blocker || noteMessage || COACH;
    if (feedback.textContent !== message) feedback.textContent = message;
  }

  function render(now) {
    const showNotes = app.state.page === "rhythm" && !document.hidden && ["running", "paused"].includes(phase);
    const notes = showNotes ? round.notes : [];
    for (const [note, { node }] of nodes) {
      if (notes.includes(note)) continue;
      node.remove();
      nodes.delete(note);
    }
    for (const note of notes) {
      if (!nodes.has(note)) nodes.set(note, { node: stage.noteNode(note.side), beat: 0 });
      const view = nodes.get(note);
      const until = note.at - now;
      const ready = until <= EARLY_MS;
      // 只有最前方的球發出預備音，以免後面的球蓋過換側提示。
      const beat = Math.min(4, Math.floor(4 * (FALL_MS - until) / (FALL_MS - EARLY_MS)));
      const cue = phase === "running" && note === notes[0] && beat > view.beat;
      stage.moveNote(view.node, note.side, noteY(until), ready, cue ? beat : 0);
      view.beat = beat;
    }
    const values = [
      formatElapsed(now),
      (round?.hits ?? 0) * 100,
      round?.hits ?? 0,
      `${round?.misses ?? 0} / ${MISS_LIMIT}`,
    ];
    for (const [i, value] of values.entries()) {
      const text = String(value);
      if (panels[i].textContent !== text) panels[i].textContent = text;
    }
  }

  function runningTime(now = performance.now()) {
    if (round.waiting) return elapsed;
    return Math.max(elapsed, elapsed + now - resumedAt);
  }

  function setPlaying(value, finalMiss = false) {
    stage.play(value);
    return audio.setRhythmPlaying(value, finalMiss);
  }

  function finish(now, closed = false) {
    cancelAnimationFrame(frame);
    frame = 0;
    elapsed = now;
    finalSound = setPlaying(false, round.finished);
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
    noteMessage = "正在儲存本局成績與按壓板資料…";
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
    if (round.advance(current)) {
      stage.score(round.streak, round.hits);
      noteMessage = "漏接了，" + stage.rest();
      if (round.finished) return finish(current);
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
    setPlaying(false);
    noteMessage = reason;
    render(elapsed);
    renderControls();
  }

  function resume() {
    if (readiness()) return;
    phase = "running";
    resumedAt = performance.now();
    noteMessage = round.waiting ? waitingMessage : COACH;
    setPlaying(true);
    renderControls();
    if (!round.waiting) frame = requestAnimationFrame(tick);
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
    }
    if (phase === "paused") render(elapsed);
    if (page === "rhythm") renderControls();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) pause("已暫停，按繼續接下一顆。");
    if (phase === "paused") render(elapsed);
  });

  app.onCoreEvent((event) => {
    if (event.type === "RhythmSessionStarted" && phase === "starting") {
      sessionId = event.session_id;
      stage.reset();
      round = new RhythmRound(mirror);
      mirror = !mirror;
      elapsed = 0;
      round.advance(0);
      phase = "paused";
      noteMessage = "按繼續開始遊戲。";
      if (closeSave) finish(0, true);
      else if (app.state.page === "rhythm" && !document.hidden && !closePaused) resume();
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
      if (!wasClosing && app.state.page === "rhythm") {
        // 儲存照常送出，只有自動跳頁要等最後一音播完。
        const finishedRound = round;
        const showResult = () => {
          if (app.state.page === "rhythm" && phase === "finished" && round === finishedRound) app.goTo("result");
        };
        if (finalSound) finalSound.then(showResult);
        else showResult();
      }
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
      const now = performance.now();
      const current = runningTime(now);
      const waiting = round.waiting;
      const previousMisses = round.misses;
      const hitAt = round.notes.find(note => current <= note.at + LATE_MS)?.at;
      const result = round.press(event.side, current);
      if (waiting || round.waiting) {
        // 進入或離開等待都以同一個場地時間為基準，暫停與關閉也讀這個值。
        elapsed = current;
        resumedAt = now;
        cancelAnimationFrame(frame);
        frame = !round.waiting && !round.finished ? requestAnimationFrame(tick) : 0;
      }
      if (result === "hit") {
        const y = noteY(hitAt - current);
        noteMessage = stage.win(event.side, round.streak, round.hits, !!waiting, y);
      } else if (result === "wrong-side") {
        stage.score(round.streak, round.hits);
        waitingMessage = stage.wrong(event.side);
        noteMessage = waitingMessage;
      } else if (round.misses > previousMisses) {
        stage.score(round.streak, round.hits);
        noteMessage = "漏接了，" + stage.rest(result === "wrong-again" ? event.side : null);
        if (round.finished) return finish(current);
      } else {
        audio.sound("early", event.side === "Left" ? 0 : 1);
        noteMessage = "先放開，等光球進到金色區再按住。";
      }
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
