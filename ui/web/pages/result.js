const BADGE_DEFS = [
  {
    id: "GardenRookie",
    name: "花園新手",
    icon: "assets/star.svg",
    rule: "完成第一場練習",
  },
  {
    id: "SharpGuard",
    name: "神準守護員",
    icon: "assets/badge-sharp.svg",
    rule: "連續 3 題首次選對",
  },
  {
    id: "SideCaptain",
    name: "左右小隊長",
    icon: "assets/badge-captain.svg",
    rule: "左右各命中至少 3 題",
  },
];

const SIDE_LABELS = { Left: "左側", Right: "右側" };
const SOURCE_LABELS = { Simulated: "模擬", Device: "實機" };
const ABORT_LABELS = { Manual: "手動結束", AppClosed: "關閉程式" };

export function initResult(app) {
  const guardianOnly = document.querySelectorAll("[data-guardian-only]");
  const rhythmOnly = document.querySelectorAll("[data-rhythm-only]");
  const scoreLabelEl = document.querySelector("#res-score-label");
  const missesLabelEl = document.querySelector("#res-misses-label");
  const rhythmHitsEl = document.querySelector("#res-rhythm-hits");
  const statusEl = document.querySelector("#res-status-text");
  const settingsEl = document.querySelector("#res-settings-text");
  const hitsEl = document.querySelector("#res-hits");
  const firstTryEl = document.querySelector("#res-first-try");
  const missesEl = document.querySelector("#res-misses");
  const leftHitsEl = document.querySelector("#res-left-hits");
  const rightHitsEl = document.querySelector("#res-right-hits");
  const bestStreakEl = document.querySelector("#res-best-streak");
  const rtLeftEl = document.querySelector("#res-rt-left");
  const rtRightEl = document.querySelector("#res-rt-right");
  const badgeHintEl = document.querySelector("#res-badge-hint");
  const badgesWrap = document.querySelector("#res-badges");
  const trialsBody = document.querySelector("#res-trials-body");
  const errorEl = document.querySelector("#res-error");
  const playAgainBtn = document.querySelector("#res-play-again");
  const goHomeBtn = document.querySelector("#res-go-home");
  const goHistoryBtn = document.querySelector("#res-go-history");
  const saveRecordingBtn = document.querySelector("#res-save-recording");
  const goLeaderboardBtn = document.querySelector("#res-go-leaderboard");
  const bestEl = document.querySelector("#res-best-text");
  const goalHintEl = document.querySelector("#res-goal-hint");
  const goalWrap = document.querySelector("#res-goal-badges");
  let goalBadge = null;
  let recordingRequest = null;

  function renderGoalBadges() {
    goalWrap.textContent = "";
    for (const b of BADGE_DEFS) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "action tile";
      btn.setAttribute("aria-pressed", String(b.id === goalBadge));
      btn.append(b.name);
      const rule = document.createElement("span");
      rule.textContent = b.id === goalBadge ? `目前的目標・${b.rule}` : b.rule;
      btn.appendChild(rule);
      btn.addEventListener("click", () => {
        const userId = app.state.lastSessionResult?.user_id;
        if (userId) {
          app.sendCommand({ type: "SetGoalBadge", user_id: userId, badge: b.id }).catch(() => {});
        }
      });
      goalWrap.appendChild(btn);
    }
  }

  function loadExtras(res) {
    goalBadge = null;
    goalHintEl.textContent = "";
    renderGoalBadges();
    app.sendCommand({ type: "GetGoalBadge", user_id: res.user_id }).catch(() => {});
    if (res.status === "Completed") {
      bestEl.textContent = "查詢中…";
      app.sendCommand({ type: "GetPersonalBest", session_id: res.session_id }).catch(() => {});
    } else {
      bestEl.textContent = "提前結束的場次不比較。";
    }
  }

  function formatRt(ms, n) {
    if (ms === null || ms === undefined) return "—";
    return `${Math.round(ms)} ms（${n} 題）`;
  }

  function renderResult() {
    const res = app.state.lastSessionResult;
    errorEl.hidden = true;
    if (!res) return;

    const infinite = res.format === "Endless";
    for (const el of guardianOnly) el.hidden = infinite;
    for (const el of rhythmOnly) el.hidden = !infinite;
    scoreLabelEl.textContent = infinite ? "本局分數" : "本局得分（命中）";
    missesLabelEl.textContent = infinite ? "漏接光球" : "漏擊題數";
    rhythmHitsEl.textContent = String(res.hits);
    if (infinite) {
      statusEl.textContent = res.status === "Completed"
        ? "漏接 5 顆，遊戲結束"
        : "提前結束";
    } else if (res.status === "Completed") {
      statusEl.textContent = `場次狀態：正常完成（共完成 ${res.questions} 題）`;
    } else {
      const reason = res.abort_reason ? (ABORT_LABELS[res.abort_reason] ?? res.abort_reason) : "—";
      statusEl.textContent = `場次狀態：提前結束｜中止原因：${reason}（已完成 ${res.questions} 題）`;
    }

    const diffText = res.difficulty === "Basic" ? "初階" : "進階";
    const fmtText =
      res.format === "Trials"
        ? `題數制（${res.trials} 題）`
        : `計時制（${Math.round((res.duration_ms ?? 0) / 1000)} 秒）`;
    const ansSec = Number((res.answer_ms / 1000).toFixed(1));
    settingsEl.textContent = `難度：${diffText}｜局長：${fmtText}｜作答秒數：${ansSec} 秒｜資料來源：${SOURCE_LABELS[res.source] ?? "—"}｜校正版本：${res.calibration_version === null ? "—" : `v${res.calibration_version}`}`;

    if (infinite) {
      const seconds = Number((res.duration_ms / 1000).toFixed(1));
      settingsEl.textContent = ["無限模式", seconds + " 秒", SOURCE_LABELS[res.source], "校正 v" + res.calibration_version].join(" ｜ ");
    }

    hitsEl.textContent = String(res.score ?? res.hits);
    firstTryEl.textContent = String(res.first_try);
    missesEl.textContent = String(res.misses);
    leftHitsEl.textContent = String(res.left_hits);
    rightHitsEl.textContent = String(res.right_hits);
    bestStreakEl.textContent = String(res.best_streak);
    rtLeftEl.textContent = formatRt(res.rt_left_ms, res.rt_left_n);
    rtRightEl.textContent = formatRt(res.rt_right_ms, res.rt_right_n);

    if (infinite) return;

    const earned = new Set(res.badges ?? []);
    if (earned.size === 0) {
      const nextChallenge = BADGE_DEFS.find((b) => b.id !== "GardenRookie");
      badgeHintEl.textContent = `下一局可挑戰「${nextChallenge.name}」（${nextChallenge.rule}）`;
    } else {
      badgeHintEl.textContent = `本局獲得 ${earned.size} 枚徽章`;
    }

    badgesWrap.textContent = "";
    for (const b of BADGE_DEFS) {
      const got = earned.has(b.id);
      const box = document.createElement("div");
      box.className = got ? "box sun row" : "box row";
      const img = document.createElement("img");
      img.src = b.icon;
      img.className = "badge-icon";
      img.alt = b.name;
      const textWrap = document.createElement("div");
      const title = document.createElement("strong");
      title.textContent = got ? `${b.name}（已獲得）` : b.name;
      const desc = document.createElement("p");
      desc.className = "small";
      desc.textContent = got ? b.rule : `挑戰條件：${b.rule}`;
      textWrap.append(title, desc);
      box.append(img, textWrap);
      badgesWrap.appendChild(box);
    }

    loadExtras(res);

    trialsBody.textContent = "";
    const trials = app.state.trialResults;
    if (trials.length === 0) {
      const tr = document.createElement("tr");
      const td = document.createElement("td");
      td.colSpan = 8;
      td.className = "small";
      td.textContent = "本局無已完成題目。";
      tr.appendChild(td);
      trialsBody.appendChild(tr);
    } else {
      for (const t of trials) {
        const tr = document.createElement("tr");
        const cells = [
          { text: String(t.trial_index), low: false },
          { text: SIDE_LABELS[t.target] ?? t.target, low: false },
          { text: `左 ${t.left_dist}／右 ${t.right_dist}`, low: false },
          { text: t.first_side ? (SIDE_LABELS[t.first_side] ?? t.first_side) : "—", low: false },
          { text: t.first_try ? "是" : "否", low: !t.first_try },
          { text: t.hit ? "命中" : "漏擊", low: !t.hit },
          { text: String(t.wrong_shots), low: false },
          { text: t.reaction_ms !== null ? `${t.reaction_ms} ms` : "—", low: false },
        ];
        for (const c of cells) {
          const td = document.createElement("td");
          td.textContent = c.text;
          if (c.low) td.setAttribute("data-low", "");
          tr.appendChild(td);
        }
        trialsBody.appendChild(tr);
      }
    }
  }

  playAgainBtn.addEventListener("click", async () => {
    errorEl.hidden = true;
    const res = app.state.lastSessionResult;
    if (res?.format === "Endless") {
      app.state.config.userId = res.user_id;
      app.state.config.difficulty = "Infinite";
      app.renderStatusBar();
      app.goTo("rhythm");
      return;
    }
    try {
      await app.sendCommand(app.buildStartCommand());
    } catch (error) {
      errorEl.textContent = error instanceof Error ? error.message : String(error);
      errorEl.hidden = false;
    }
  });

  saveRecordingBtn.addEventListener("click", async () => {
    const sessionId = app.state.lastSessionResult?.session_id;
    if (!sessionId || recordingRequest !== null) return;
    errorEl.hidden = true;
    saveRecordingBtn.disabled = true;
    recordingRequest = sessionId;
    try {
      await app.sendCommand({ type: "GetSessionRecording", session_id: sessionId });
    } catch (error) {
      recordingRequest = null;
      saveRecordingBtn.disabled = false;
      errorEl.textContent = String(error);
      errorEl.hidden = false;
    }
  });

  goHomeBtn.addEventListener("click", () => app.goTo("home"));
  goLeaderboardBtn.addEventListener("click", () => {
    const res = app.state.lastSessionResult;
    if (!res) return;
    const { difficulty, format, trials, duration_ms, answer_ms } = res;
    app.state.leaderboardSettings = { difficulty, format, trials, duration_ms, answer_ms };
    app.goTo("leaderboard");
  });
  goHistoryBtn.addEventListener("click", () => {
    app.state.historyUser = app.state.lastSessionResult?.user_id ?? "";
    app.goTo("history");
  });

  app.onPageChange((page) => {
    if (page === "result") renderResult();
  });

  app.onCoreEvent((ev) => {
    const res = app.state.lastSessionResult;
    if (ev.type === "PersonalBest" && res && ev.session_id === res.session_id) {
      bestEl.textContent = ev.best
        ? `上次最佳命中 ${ev.best.hits} 題、首次選對 ${ev.best.first_try} 題；這次命中 ${res.hits} 題、首次選對 ${res.first_try} 題。`
        : "這是第一筆紀錄。";
    } else if (ev.type === "GoalBadge" && res && ev.user_id === res.user_id) {
      goalBadge = ev.badge;
      goalHintEl.textContent = ev.badge ? "" : "還沒有選目標，點一個徽章當下一個目標。";
      renderGoalBadges();
    } else if (ev.type === "QueryError" && ["GetPersonalBest", "GetGoalBadge", "SetGoalBadge"].includes(ev.request)) {
      if (ev.request === "GetPersonalBest") bestEl.textContent = `無法取得比較資料：${ev.error}`;
      else goalHintEl.textContent = ev.error;
    }
    if (ev.type === "SessionRecording" && ev.session_id === recordingRequest) {
      recordingRequest = null;
      saveRecordingBtn.disabled = false;
      if (app.state.page !== "result" || res?.session_id !== ev.session_id) return;
      if (!ev.csv) {
        errorEl.textContent = "這場沒有可匯出的量測資料。";
        errorEl.hidden = false;
        return;
      }
      const url = URL.createObjectURL(new Blob(["\uFEFF", ev.csv], { type: "text/csv;charset=utf-8" }));
      const link = document.createElement("a");
      link.href = url;
      link.download = `按壓板量測-${ev.session_id}.csv`;
      document.body.appendChild(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(url), 5000);
    } else if (ev.type === "QueryError" && ev.request === "GetSessionRecording" && recordingRequest !== null) {
      recordingRequest = null;
      saveRecordingBtn.disabled = false;
      if (app.state.page === "result") {
        errorEl.textContent = `無法讀取量測資料：${ev.error}`;
        errorEl.hidden = false;
      }
    }
    if (ev.type === "GameError" && app.state.page === "result") {
      errorEl.textContent = ev.error;
      errorEl.hidden = false;
    }
  });
}
