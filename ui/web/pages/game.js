import { initStage } from "./stage.js";

const ANOMALY_LABELS = {
  Disconnected: "按壓板斷線",
  Stale: "資料逾時",
};

export function initGame(app, audio) {
  const stage = initStage(app, "game", audio);
  const pauseBtn = document.querySelector("#game-pause-btn");
  const resumeBtn = document.querySelector("#game-resume-btn");
  const endBtn = document.querySelector("#game-end-btn");
  const progressEl = document.querySelector("#game-progress");
  const scoreEl = document.querySelector("#game-score");
  const answerBar = document.querySelector("#game-answer-bar");
  const lineText = document.querySelector("#game-line-text");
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

  let sessionId = null;
  let wrongShots = 0;
  let hitSide = null;
  let answerAnim = null;
  let timedClock = null;
  let lastAnomalyReason = "";
  let prePausePhase = "WaitCenter";
  let rafId = 0;
  let lastState = null;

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
    if (!rafId && app.state.page === "game" && !document.hidden) {
      rafId = requestAnimationFrame(tickTimers);
    }
  }

  function syncTimers() {
    if (app.state.page === "game" && !document.hidden) ensureRaf();
    else {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
  }
  app.onPageChange(syncTimers);
  document.addEventListener("visibilitychange", syncTimers);

  function placePrompt(ev) {
    wrongShots = 0;
    hitSide = null;
    stage.prompt(ev);
    answerBar.style.width = "100%";
    answerAnim = { startAt: performance.now(), durationMs: ev.answer_ms, running: true };
    feedbackBody.textContent = "哪隻小殭屍比較近？按住那一側 0.3 秒";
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
        stage.reset();
        lastAnomalyReason = "";
        prePausePhase = "WaitCenter";
      }
      controlErrorEl.hidden = true;
      if (ev.phase !== "Finished" && (newSession || !["game", "pro", "manual"].includes(app.state.page))) {
        app.goTo("game");
      }

      scoreEl.textContent = `得分 ${ev.score}`;
      stage.play(["WaitCenter", "Prompt", "Feedback"].includes(ev.phase));
      if (ev.phase === "Feedback" && hitSide) {
        feedbackBody.textContent = stage.win(hitSide, ev.streak, ev.score, wrongShots === 1);
        hitSide = null;
      } else {
        stage.score(ev.streak, ev.score);
      }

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
        stage.hideMobs();
        answerBar.style.width = "100%";
        lineText.textContent = "回到中間";
        feedbackBody.textContent = "先放開按壓板，再繼續";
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
        feedbackBody.textContent = prePausePhase === "Prompt"
          ? "按「繼續」後重新開始本題" : "按「繼續」後進入下一題";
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
      if (ev.hit) {
        if (answerAnim) answerAnim.running = false;
        // 等緊接著的 GameState 提供連擊與得分，再播放對應層次的回饋。
        hitSide = ev.side;
      } else {
        wrongShots += 1;
        if (wrongShots === 1) feedbackBody.textContent = stage.wrong(ev.side);
        else if (wrongShots === 2) feedbackBody.textContent = stage.rest(ev.side);
        else feedbackBody.textContent = `先放開，改按${ev.side === "Left" ? "右" : "左"}側再試一次`;
      }
    } else if (ev.type === "TrialResult") {
      if (ev.session_id === sessionId) app.state.trialResults.push(ev);
      if (answerAnim) answerAnim.running = false;
      if (!ev.hit) {
        answerBar.style.width = "0%";
        feedbackBody.textContent = "時間到，" + stage.rest();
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
