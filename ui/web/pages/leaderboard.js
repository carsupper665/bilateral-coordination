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
  const diffButtons = document.querySelectorAll("[data-lb-difficulty]");
  const formatButtons = document.querySelectorAll("[data-lb-format]");
  const answerInput = document.querySelector("#lb-answer");
  const errorEl = document.querySelector("#lb-error");
  const podiumEl = document.querySelector("#lb-podium");
  const listEl = document.querySelector("#lb-list");
  const emptyEl = document.querySelector("#lb-empty");
  document.querySelector("#lb-back").addEventListener("click", () => app.goTo("result"));

  let settings = {
    difficulty: "Basic",
    format: "Trials",
    trials: DEFAULT_TRIALS,
    duration_ms: null,
    answer_ms: DEFAULT_ANSWER_MS.Basic,
  };

  function syncControls() {
    for (const btn of diffButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.lbDifficulty === settings.difficulty));
    }
    for (const btn of formatButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.lbFormat === settings.format));
    }
    answerInput.value = String(Number((settings.answer_ms / 1000).toFixed(1)));
  }

  function query() {
    errorEl.hidden = true;
    syncControls();
    app.sendCommand({ type: "GetLeaderboard", ...settings }).catch((error) => {
      errorEl.textContent = String(error);
      errorEl.hidden = false;
    });
  }

  function render(items) {
    podiumEl.textContent = "";
    listEl.textContent = "";
    emptyEl.hidden = items.length > 0;
    podiumEl.hidden = items.length === 0;
    items.slice(0, PODIUM_PLACES.length).forEach((entry, index) => {
      const place = el("div", `podium-place ${PODIUM_PLACES[index].cls}`);
      place.append(
        el("span", "symbol", PODIUM_PLACES[index].symbol),
        el("strong", "", `第 ${entry.rank} 名`),
        el("span", "", entry.user_id),
        el("span", "small", `命中 ${entry.result.hits}・首次選對 ${entry.result.first_try}`),
      );
      podiumEl.appendChild(place);
    });
    for (const entry of items.slice(PODIUM_PLACES.length)) {
      const li = el("li");
      li.append(
        el("span", "", `第 ${entry.rank} 名`),
        el("strong", "", entry.user_id),
        el("span", "", `命中 ${entry.result.hits}`),
        el("span", "", `首次選對 ${entry.result.first_try}`),
      );
      listEl.appendChild(li);
    }
  }

  for (const btn of diffButtons) {
    btn.addEventListener("click", () => {
      settings = {
        ...settings,
        difficulty: btn.dataset.lbDifficulty,
        answer_ms: DEFAULT_ANSWER_MS[btn.dataset.lbDifficulty],
      };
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
      settings = app.state.leaderboardSettings;
      app.state.leaderboardSettings = null;
    }
    query();
  });
}
