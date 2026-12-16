const DEFAULT_ANSWER_MS = { Basic: 6000, Advanced: 4000 };
const DEFAULT_TRIALS = 10;
const DEFAULT_DURATION_MS = 30000;
const MIN_ANSWER_SEC = 1;
const MAX_ANSWER_SEC = 15;
const PODIUM_PLACES = [
  { cls: "star", symbol: "★" },
  { cls: "moon", symbol: "☾" },
  { cls: "leaf", symbol: "❀" },
];

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = text;
  return node;
}

export function initLeaderboard(app) {
  const titleEl = document.querySelector("#lb-title");
  const rulesEl = document.querySelector("#lb-rules");
  const guardianSettings = document.querySelector("#lb-guardian-settings");
  const diffButtons = document.querySelectorAll("[data-lb-difficulty]");
  const formatButtons = document.querySelectorAll("[data-lb-format]");
  const answerInput = document.querySelector("#lb-answer");
  const errorEl = document.querySelector("#lb-error");
  const podiumEl = document.querySelector("#lb-podium");
  const listEl = document.querySelector("#lb-list");
  const emptyEl = document.querySelector("#lb-empty");
  document.querySelector("#lb-back").addEventListener("click", () => app.goTo("result"));

  let difficulty = "Basic";
  let settings = {
    format: "Trials",
    trials: DEFAULT_TRIALS,
    duration_ms: null,
    answer_ms: DEFAULT_ANSWER_MS.Basic,
  };

  function isInfinite() {
    return difficulty === "Infinite";
  }

  function syncControls() {
    guardianSettings.hidden = isInfinite();
    titleEl.textContent = isInfinite() ? "無限模式排行榜" : "排行榜";
    rulesEl.textContent = isInfinite()
      ? "每位代號取最佳一局，比較分數，再比最高連擊。兩項相同時並列。"
      : "每位代號只列相同設定下最好的一場完整場次；提前結束的場次不列入。";
    emptyEl.textContent = isInfinite() ? "還沒有無限模式成績" : "還沒有完整場次";
    for (const btn of diffButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.lbDifficulty === difficulty));
    }
    for (const btn of formatButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.lbFormat === settings.format));
    }
    answerInput.value = String(Number((settings.answer_ms / 1000).toFixed(1)));
  }

  function querySettings() {
    return isInfinite()
      ? { difficulty, format: "Endless", trials: null, duration_ms: null, answer_ms: 0 }
      : { difficulty, ...settings };
  }

  function isCurrent(request) {
    return app.state.page === "leaderboard" && request &&
      Object.entries(querySettings()).every(([key, value]) => request[key] === value);
  }

  function query() {
    errorEl.hidden = true;
    podiumEl.hidden = true;
    listEl.replaceChildren();
    emptyEl.hidden = true;
    syncControls();
    const request = { type: "GetLeaderboard", ...querySettings() };
    app.sendCommand(request).catch((error) => {
      if (!isCurrent(request)) return;
      errorEl.textContent = String(error);
      errorEl.hidden = false;
    });
  }

  function labels(result) {
    return isInfinite()
      ? ["分數 " + result.score, "最高連擊 " + result.best_streak]
      : ["命中 " + result.hits, "首次選對 " + result.first_try];
  }

  function render(items) {
    podiumEl.textContent = "";
    listEl.textContent = "";
    emptyEl.hidden = items.length > 0;
    podiumEl.hidden = items.length === 0;
    items.slice(0, PODIUM_PLACES.length).forEach((entry, index) => {
      const style = PODIUM_PLACES[entry.rank - 1] ?? PODIUM_PLACES[index];
      const place = el("div", "podium-place " + style.cls);
      place.append(
        el("span", "symbol", style.symbol),
        el("strong", "", `第 ${entry.rank} 名`),
        el("span", "", entry.user_id),
        el("span", "small", labels(entry.result).join("・")),
      );
      podiumEl.appendChild(place);
    });
    for (const entry of items.slice(PODIUM_PLACES.length)) {
      const li = el("li");
      li.append(
        el("span", "", `第 ${entry.rank} 名`),
        el("strong", "", entry.user_id),
        ...labels(entry.result).map((label) => el("span", "", label)),
      );
      listEl.appendChild(li);
    }
  }

  for (const btn of diffButtons) {
    btn.addEventListener("click", () => {
      difficulty = btn.dataset.lbDifficulty;
      if (!isInfinite()) settings.answer_ms = DEFAULT_ANSWER_MS[difficulty];
      query();
    });
  }
  for (const btn of formatButtons) {
    btn.addEventListener("click", () => {
      const timed = btn.dataset.lbFormat === "Timed";
      settings = {
        ...settings,
        format: btn.dataset.lbFormat,
        trials: timed ? null : DEFAULT_TRIALS,
        duration_ms: timed ? DEFAULT_DURATION_MS : null,
      };
      query();
    });
  }
  answerInput.addEventListener("change", () => {
    const sec = Number(answerInput.value);
    if (Number.isInteger(sec) && sec >= MIN_ANSWER_SEC && sec <= MAX_ANSWER_SEC) {
      settings = { ...settings, answer_ms: sec * 1000 };
      query();
    } else {
      errorEl.textContent = `作答秒數請輸入 ${MIN_ANSWER_SEC}～${MAX_ANSWER_SEC} 的整數秒。`;
      errorEl.hidden = false;
    }
  });

  app.onCoreEvent((ev) => {
    if (!isCurrent(ev.query)) return;
    if (ev.type === "Leaderboard") {
      render(ev.items);
    } else if (ev.type === "QueryError" && ev.request === "GetLeaderboard") {
      errorEl.textContent = ev.error;
      errorEl.hidden = false;
    }
  });
  app.onPageChange((page) => {
    if (page !== "leaderboard") return;
    if (app.state.leaderboardSettings) {
      const { difficulty: selected, ...options } = app.state.leaderboardSettings;
      difficulty = selected;
      if (!isInfinite()) settings = options;
      app.state.leaderboardSettings = null;
    }
    query();
  });
}
