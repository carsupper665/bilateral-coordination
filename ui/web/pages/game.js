const GRID_CELLS = 8;
const ANOMALY_LABELS = {
  Disconnected: "按壓板斷線",
  Stale: "資料逾時",
};

export function initGame(app) {
  const pauseBtn = document.querySelector("#game-pause-btn");
  const resumeBtn = document.querySelector("#game-resume-btn");
  const endBtn = document.querySelector("#game-end-btn");
  const progressEl = document.querySelector("#game-progress");
  const scoreEl = document.querySelector("#game-score");
  const answerBar = document.querySelector("#game-answer-bar");
  const laneLeft = document.querySelector("#game-lane-left");
  const laneRight = document.querySelector("#game-lane-right");
  const lineText = document.querySelector("#game-line-text");
  const feedbackEl = document.querySelector("#game-feedback");
  const mascotEl = document.querySelector("#game-mascot");
  const feedbackBody = document.querySelector("#game-feedback-body");
  const endDialog = document.querySelector("#game-end-dialog");
  const endCancelBtn = document.querySelector("#game-end-cancel");
  const endConfirmBtn = document.querySelector("#game-end-confirm");
  const anomalyDialog = document.querySelector("#game-anomaly-dialog");
  const anomalyReasonEl = document.querySelector("#game-anomaly-reason");
  const anomalyResumeBtn = document.querySelector("#game-anomaly-resume");
  const proBtn = document.querySelector("#game-pro-btn");
  const controlErrorEl = document.createElement("span");
  controlErrorEl.className = "error";
  controlErrorEl.hidden = true;
  pauseBtn.parentElement.prepend(controlErrorEl);

  const cellsLeft = [];
  const cellsRight = [];
  for (let i = 0; i < GRID_CELLS; i += 1) {
    const cl = document.createElement("div");
    cl.className = "cell";
    laneLeft.appendChild(cl);
    cellsLeft.push(cl);
    const cr = document.createElement("div");
    cr.className = "cell";
    laneRight.appendChild(cr);
    cellsRight.push(cr);
  }

  let sessionId = null;
  let creatures = { Left: null, Right: null };
  let answerAnim = null;
  let timedClock = null;
  let lastAnomalyReason = "";
  let prePausePhase = "WaitCenter";
  let rafId = 0;
  let lastState = null;

  function clearLanes() {
    for (const c of cellsLeft) c.textContent = "";
    for (const c of cellsRight) c.textContent = "";
    creatures = { Left: null, Right: null };
  }

  function setFeedback(kind, text, withStar = false) {
    feedbackEl.classList.remove("perfect", "regret");
    mascotEl.classList.remove("wrong");
    if (kind === "perfect") {
      feedbackEl.classList.add("perfect");
    } else if (kind === "regret") {
      feedbackEl.classList.add("regret");
      void mascotEl.offsetWidth;
      mascotEl.classList.add("wrong");
    }
    feedbackBody.textContent = "";
    if (kind === "perfect") {
      const cue = document.createElement("span");
      cue.className = "cue-perfect";
      cue.textContent = text;
      feedbackBody.appendChild(cue);
    } else {
      feedbackBody.textContent = text;
    }
    if (withStar) {
      const star = document.createElement("img");
      star.src = "assets/star.svg";
      star.className = "feedback-icon";
      star.alt = "星星";
      feedbackBody.appendChild(star);
    }
  }

  function tickTimers() {
    const now = performance.now();
    let keepRunning = false;
    if (answerAnim?.running) {
      const ratio = Math.max(0, 1 - (now - answerAnim.startAt) / answerAnim.durationMs);
      answerBar.style.width = `${(ratio * 100).toFixed(1)}%`;
      if (ratio > 0) keepRunning = true;
    }
    if (timedClock?.running) {
      const rem = Math.max(0, timedClock.baseMs - (now - timedClock.syncAt));
      progressEl.textContent = `剩餘 ${(rem / 1000).toFixed(1)} 秒`;
      if (rem > 0) keepRunning = true;
    }
    rafId = keepRunning ? requestAnimationFrame(tickTimers) : 0;
  }

  function ensureRaf() {
    if (!rafId) rafId = requestAnimationFrame(tickTimers);
  }

  function launchLightball(side) {
    const cells = side === "Left" ? cellsLeft : cellsRight;
    const ball = document.createElement("img");
    ball.src = "assets/lightball.svg";
    ball.className = "lightball";
    ball.alt = "";
    cells[GRID_CELLS - 1].appendChild(ball);
    setTimeout(() => ball.remove(), 320);
  }

  function placePrompt(ev) {
    clearLanes();
    const place = (cells, side, dist) => {
      const idx = Math.max(0, Math.min(GRID_CELLS - 1, GRID_CELLS - dist));
      const el = document.createElement("div");
      el.className = "creature";
      if (ev.highlight && ev.target === side) el.classList.add("nearest");
      if (ev.highlight) el.textContent = String(dist);
      cells[idx].appendChild(el);
      creatures[side] = el;
    };
    place(cellsLeft, "Left", ev.left_dist);
    place(cellsRight, "Right", ev.right_dist);

    answerBar.style.width = "100%";
    answerAnim = { startAt: performance.now(), durationMs: ev.answer_ms, running: true };
    setFeedback("neutral", "用手按住比較近的那一側，維持 0.3 秒。");
    ensureRaf();
  }

  anomalyDialog.addEventListener("cancel", (e) => e.preventDefault());

  proBtn.addEventListener("click", () => app.goTo("pro"));
  // 從專業檢視切回來：畫面一直跟著核心事件更新，只有異常暫停的對話框要重新顯示。
  app.onPageChange((page) => {
    if (page !== "game" || lastState?.phase !== "AnomalyPaused") return;
    if (anomalyDialog.open) anomalyDialog.close();
    anomalyDialog.showModal();
  });

  pauseBtn.addEventListener("click", () => {
    app.sendCommand({ type: "PauseGame" }).catch(() => {});
  });
  resumeBtn.addEventListener("click", () => {
    app.sendCommand({ type: "ResumeGame" }).catch(() => {});
  });
  endBtn.addEventListener("click", () => {
    if (!endDialog.open) endDialog.showModal();
  });
  endCancelBtn.addEventListener("click", () => endDialog.close());
  endConfirmBtn.addEventListener("click", () => {
    endDialog.close();
    app.sendCommand({ type: "EndGame" }).catch(() => {});
  });
  anomalyResumeBtn.addEventListener("click", () => {
    app.sendCommand({ type: "ResumeGame" }).catch(() => {});
  });
  // 異常一直沒恢復時，陪同者也要能結束；一樣走二次確認（疊在異常提示框上面）。
  document.querySelector("#game-anomaly-end").addEventListener("click", () => {
    if (!endDialog.open) endDialog.showModal();
  });

  app.onCoreEvent((ev) => {
    if (ev.type === "GameState") {
      lastState = ev;
      app.state.gameActive = ev.phase !== "Finished";
      const newSession = ev.session_id !== sessionId;
      if (newSession) {
        sessionId = ev.session_id;
        app.state.trialResults = [];
        clearLanes();
        lastAnomalyReason = "";
        prePausePhase = "WaitCenter";
      }
      controlErrorEl.hidden = true;
      if (ev.phase !== "Finished" && (newSession || !["game", "pro", "manual"].includes(app.state.page))) {
        app.goTo("game");
      }

      scoreEl.textContent = ev.streak >= 3 ? `得分 ${ev.score}（連對 ${ev.streak}）` : `得分 ${ev.score}`;
      scoreEl.classList.toggle("hot", ev.streak >= 3);

      if (ev.trials !== null) {
        timedClock = null;
        progressEl.textContent = `第 ${ev.trial_index}／${ev.trials} 題`;
      } else if (ev.remaining_ms !== null) {
        const running =
          ev.trial_index >= 1 &&
          (ev.phase === "Prompt" || ev.phase === "Feedback" || ev.phase === "WaitCenter");
        timedClock = { baseMs: ev.remaining_ms, syncAt: performance.now(), running };
        progressEl.textContent = `剩餘 ${(ev.remaining_ms / 1000).toFixed(1)} 秒`;
        if (running) ensureRaf();
      }

      if (ev.phase !== "Prompt" && answerAnim) {
        answerAnim.running = false;
      }

      if (ev.phase === "WaitCenter") {
        clearLanes();
        answerBar.style.width = "100%";
        lineText.textContent = "先放開";
        setFeedback("neutral", "先放開");
      } else {
        lineText.textContent = "防線";
      }

      pauseBtn.disabled = !(ev.phase === "WaitCenter" || ev.phase === "Prompt" || ev.phase === "Feedback");
      resumeBtn.disabled = !(ev.phase === "Paused" && ev.resumable);
      endBtn.disabled = ev.phase === "Finished";

      if (ev.phase === "WaitCenter" || ev.phase === "Prompt" || ev.phase === "Feedback") {
        prePausePhase = ev.phase;
      }
      if (ev.phase === "Paused") {
        setFeedback(
          "neutral",
          prePausePhase === "Prompt" ? "按「繼續」後重新開始本題" : "按「繼續」後進入下一題",
        );
      }

      if (ev.phase === "AnomalyPaused") {
        // 只在異常剛發生時關掉結束確認框；從異常框按「結束練習」開的不要關。
        if (endDialog.open && !anomalyDialog.open) endDialog.close();
        if (ev.pause_reason && ANOMALY_LABELS[ev.pause_reason]) {
          lastAnomalyReason = ANOMALY_LABELS[ev.pause_reason];
        }
        anomalyReasonEl.textContent = `異常原因：${lastAnomalyReason || "設備異常"}`;
        anomalyResumeBtn.hidden = !ev.resumable;
        if (!anomalyDialog.open) anomalyDialog.showModal();
      } else if (anomalyDialog.open) {
        anomalyDialog.close();
      }

      if (ev.phase === "Finished" && endDialog.open) {
        endDialog.close();
      }
    } else if (ev.type === "Prompt") {
      placePrompt(ev);
    } else if (ev.type === "Shot") {
      launchLightball(ev.side);
      if (ev.hit) {
        if (answerAnim) answerAnim.running = false;
        const targetEl = creatures[ev.side];
        const cells = ev.side === "Left" ? cellsLeft : cellsRight;
        if (targetEl) {
          targetEl.classList.add("hit");
          cells[0].appendChild(targetEl);
          setTimeout(() => targetEl.remove(), 420);
        }
        setFeedback("perfect", "方向正確！", true);
      } else {
        setFeedback("regret", "先放開，再試一次");
      }
    } else if (ev.type === "TrialResult") {
      if (ev.session_id === sessionId) app.state.trialResults.push(ev);
      if (answerAnim) answerAnim.running = false;
      if (!ev.hit) {
        answerBar.style.width = "0%";
        setFeedback("regret", "時間到");
      }
    } else if (ev.type === "SessionResult") {
      app.state.lastSessionResult = ev;
      app.goTo("result");
    } else if (ev.type === "GameError" && app.state.page === "game") {
      controlErrorEl.textContent = ev.error;
      controlErrorEl.hidden = false;
    }
  });
}
