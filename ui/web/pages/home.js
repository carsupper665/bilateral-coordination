const MIN_ANSWER_SEC = 1;
const MAX_ANSWER_SEC = 15;
const DEFAULT_ADVANCED_SEC = 4;

export function initHome(app) {
  const userInput = document.querySelector("#home-user-id");
  const diffButtons = document.querySelectorAll("[data-difficulty]");
  const formatButtons = document.querySelectorAll("[data-format]");
  const answerWrap = document.querySelector("#home-answer-wrap");
  const answerInput = document.querySelector("#home-answer-sec");
  const errorEl = document.querySelector("#home-error");
  const nextBtn = document.querySelector("#home-next");

  function syncUi() {
    const { config } = app.state;
    for (const btn of diffButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.difficulty === config.difficulty));
    }
    for (const btn of formatButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.format === config.format));
    }
    const isAdvanced = config.difficulty === "Advanced";
    answerWrap.hidden = !isAdvanced;

    let answerValid = true;
    if (isAdvanced) {
      const raw = answerInput.value.trim();
      const num = raw ? Number(raw) : NaN;
      if (!Number.isInteger(num) || num < MIN_ANSWER_SEC || num > MAX_ANSWER_SEC) {
        answerValid = false;
        config.answerSec = null;
        errorEl.textContent = `作答秒數請輸入 ${MIN_ANSWER_SEC}～${MAX_ANSWER_SEC} 的整數秒。`;
        errorEl.hidden = false;
      } else {
        config.answerSec = num;
        errorEl.hidden = true;
      }
    } else {
      errorEl.hidden = true;
    }

    nextBtn.disabled = !(
      config.userId.trim().length > 0 &&
      config.difficulty &&
      config.format &&
      answerValid
    );
    app.renderStatusBar();
  }

  userInput.addEventListener("input", () => {
    app.state.config.userId = userInput.value;
    syncUi();
  });
  for (const btn of diffButtons) {
    btn.addEventListener("click", () => {
      app.state.config.difficulty = btn.dataset.difficulty;
      if (btn.dataset.difficulty === "Advanced" && !answerInput.value.trim()) {
        answerInput.value = String(DEFAULT_ADVANCED_SEC);
      }
      syncUi();
    });
  }
  for (const btn of formatButtons) {
    btn.addEventListener("click", () => {
      app.state.config.format = btn.dataset.format;
      syncUi();
    });
  }
  answerInput.addEventListener("input", syncUi);
  nextBtn.addEventListener("click", () => {
    if (!nextBtn.disabled) app.goTo("device");
  });
  syncUi();
}
