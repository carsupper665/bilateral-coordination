const BADGE_DEFS = [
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
const ABORT_LABELS = { Manual: "手動結束" };

export function initResult(app) {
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

  function formatRt(ms, n) {
    if (ms === null || ms === undefined) return "—";
    return `${Math.round(ms)} ms（${n} 題）`;
  }

  function renderResult() {
    const res = app.state.lastSessionResult;
    errorEl.hidden = true;
    if (!res) return;

    if (res.status === "Completed") {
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
    settingsEl.textContent = `難度：${diffText}｜局長：${fmtText}｜作答秒數：${ansSec} 秒｜資料來源：—｜校正版本：—`;

    hitsEl.textContent = String(res.hits);
    firstTryEl.textContent = String(res.first_try);
    missesEl.textContent = String(res.misses);
    leftHitsEl.textContent = String(res.left_hits);
    rightHitsEl.textContent = String(res.right_hits);
    bestStreakEl.textContent = String(res.best_streak);
    rtLeftEl.textContent = formatRt(res.rt_left_ms, res.rt_left_n);
    rtRightEl.textContent = formatRt(res.rt_right_ms, res.rt_right_n);

    const earned = new Set(res.badges ?? []);
    if (earned.size === 0) {
      const nextChallenge = BADGE_DEFS[0];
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
    try {
      await app.sendCommand(app.buildStartCommand());
    } catch (error) {
      errorEl.textContent = error instanceof Error ? error.message : String(error);
      errorEl.hidden = false;
    }
  });

  goHomeBtn.addEventListener("click", () => app.goTo("home"));

  app.onPageChange((page) => {
    if (page === "result") renderResult();
  });

  app.onCoreEvent((ev) => {
    if (ev.type === "GameError" && app.state.page === "result") {
      errorEl.textContent = ev.error;
      errorEl.hidden = false;
    }
  });
}
