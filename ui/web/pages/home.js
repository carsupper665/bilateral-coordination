const MIN_ANSWER_SEC = 2;
const MAX_ANSWER_SEC = 15;
const DEFAULT_ADVANCED_SEC = 4;
const BADGE_NAMES = { GardenRookie: "花園新手", SharpGuard: "神準守護員", SideCaptain: "左右小隊長" };

export function initHome(app) {
  const userInput = document.querySelector("#home-user-id");
  const userList = document.createElement("ul");
  userList.className = "list";
  const userEmpty = document.createElement("p");
  userEmpty.className = "small";
  userEmpty.textContent = "還沒有代號，請先在下面新增一個。";
  const goalEl = document.createElement("p");
  goalEl.className = "small";
  const addBtn = document.createElement("button");
  addBtn.type = "button";
  addBtn.className = "action";
  addBtn.textContent = "新增";
  const userError = document.createElement("p");
  userError.className = "error";
  userError.hidden = true;
  const addLabel = document.createElement("label");
  addLabel.className = "field-label";
  addLabel.htmlFor = userInput.id;
  addLabel.append("新增代號（英文字母、數字、底線、連字號，1～32 字；請勿輸入真實姓名）", userInput);
  const addRow = document.createElement("div");
  addRow.className = "row";
  addRow.append(addLabel, addBtn);
  const heading = document.createElement("h3");
  heading.textContent = "選擇匿名使用者代號";
  const userSection = document.createElement("div");
  userSection.className = "stack";
  userSection.append(heading, userList, userEmpty, goalEl, addRow, userError);
  document.querySelector('label[for="home-user-id"]').replaceWith(userSection);

  const diffButtons = document.querySelectorAll("[data-difficulty]");
  const formatButtons = document.querySelectorAll("[data-format]");
  const formatOptions = document.querySelector("#home-format-options");
  const answerWrap = document.querySelector("#home-answer-wrap");
  const answerInput = document.querySelector("#home-answer-sec");
  const errorEl = document.querySelector("#home-error");
  const nextBtn = document.querySelector("#home-next");

  let users = [];
  let pendingSelect = "";

  function renderUsers() {
    userList.textContent = "";
    userEmpty.hidden = users.length > 0;
    for (const id of users) {
      const li = document.createElement("li");
      li.classList.toggle("sun", id === app.state.config.userId);
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "plain";
      btn.textContent = id;
      btn.setAttribute("aria-pressed", String(id === app.state.config.userId));
      btn.addEventListener("click", () => selectUser(id));
      li.appendChild(btn);
      userList.appendChild(li);
    }
  }

  function selectUser(id) {
    app.state.config.userId = id;
    goalEl.textContent = "";
    renderUsers();
    syncUi();
    app.sendCommand({ type: "GetGoalBadge", user_id: id }).catch(() => {});
  }

  function syncUi() {
    const { config } = app.state;
    for (const btn of diffButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.difficulty === config.difficulty));
    }
    for (const btn of formatButtons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.format === config.format));
    }
    const isAdvanced = config.difficulty === "Advanced";
    const isInfinite = config.difficulty === "Infinite";
    formatOptions.hidden = isInfinite;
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
      config.userId.trim() && config.difficulty && (isInfinite || (config.format && answerValid))
    );
    app.renderStatusBar();
  }

  addBtn.addEventListener("click", () => {
    const id = userInput.value.trim();
    userError.hidden = true;
    if (!id) {
      userError.textContent = "請先輸入要新增的代號。";
      userError.hidden = false;
      return;
    }
    pendingSelect = id;
    app.sendCommand({ type: "AddUser", user_id: id }).catch((error) => {
      pendingSelect = "";
      userError.textContent = String(error);
      userError.hidden = false;
    });
  });
  app.onCoreEvent((ev) => {
    if (ev.type === "Users") {
      users = ev.user_ids;
      renderUsers();
      if (pendingSelect && users.includes(pendingSelect)) {
        userInput.value = "";
        selectUser(pendingSelect);
      }
      pendingSelect = "";
    } else if (ev.type === "GoalBadge" && ev.user_id === app.state.config.userId) {
      goalEl.textContent = ev.badge
        ? `下一個目標徽章：${BADGE_NAMES[ev.badge] ?? ev.badge}`
        : "還沒有選下一個目標徽章（可在結果頁選擇）。";
    } else if (ev.type === "QueryError" && ["AddUser", "GetGoalBadge", "ListUsers"].includes(ev.request)) {
      pendingSelect = "";
      userError.textContent = ev.error;
      userError.hidden = false;
    }
  });
  app.onPageChange((page) => {
    if (page === "home") app.sendCommand({ type: "ListUsers" }).catch(() => {});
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
  renderUsers();
  syncUi();
}
