// AI 摘要頁：選範圍 → 提問 → 看草稿 → 修改 → 確認。數值、引用、限制都照核心回的資料顯示。
const DIFFICULTY_LABELS = { Basic: "初階", Advanced: "進階" };
const FORMAT_LABELS = { Trials: "題數制", Timed: "計時制" };
const STATUS_LABELS = { Pending: "待審核", Approved: "已確認" };
const DRAFT_REQUESTS = ["ReviewDraft", "ListDrafts", "GetDraft"];
const LLM_HINT = "（AI 服務有問題，遊戲與歷史查詢照常可用）";
const METER_FULL_SEC = 90;

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = text;
  return node;
}

const fmtTime = (ms) => new Date(ms).toLocaleString("zh-TW", { hour12: false });

// 最新內容：最後一筆有修改的審核，沒有就是原稿。
function latestText(draft) {
  const edited = draft.reviews.filter((r) => r.edited_text !== null);
  return edited.length ? edited[edited.length - 1].edited_text : draft.text;
}

export function initAi(app) {
  const $ = (id) => document.querySelector(`#${id}`);
  const userSel = $("ai-user");
  const sessionsList = $("ai-sessions");
  const sessionsEmpty = $("ai-sessions-empty");
  const fromInput = $("ai-from");
  const toInput = $("ai-to");
  const question = $("ai-question");
  const generateBtn = $("ai-generate");
  const pendingEl = $("ai-pending");
  const meter = $("ai-meter");
  const errorEl = $("ai-error");
  const draftsList = $("ai-drafts");
  const draftsEmpty = $("ai-drafts-empty");
  const resultEl = $("ai-result");
  const textArea = $("ai-text");
  const approveBtn = $("ai-approve");
  const saveBtn = $("ai-save");

  let pendingRequest = null;
  let pendingTimer = null;
  let awaitingGranted = false;
  let awaitingSessions = false;
  let awaitingDetail = false;
  let current = null;

  function showError(text) {
    errorEl.textContent = text;
    errorEl.hidden = !text;
  }

  function setPending(requestId) {
    pendingRequest = requestId;
    pendingEl.hidden = !requestId;
    generateBtn.disabled = Boolean(requestId);
    clearInterval(pendingTimer);
    if (!requestId) return;
    const started = performance.now();
    meter.style.width = "0%";
    pendingTimer = setInterval(() => {
      const pct = Math.min(95, ((performance.now() - started) / 1000 / METER_FULL_SEC) * 100);
      meter.style.width = `${pct.toFixed(0)}%`;
    }, 500);
  }

  function send(cmd) {
    return app.sendCommand(cmd).catch((error) => showError(String(error)));
  }

  function refreshGranted() {
    userSel.replaceChildren();
    sessionsList.replaceChildren();
    sessionsEmpty.hidden = false;
    renderDrafts([]);
    if (!app.state.staffId) {
      sessionsEmpty.textContent = "請先在右上角選目前登入者。";
      return;
    }
    awaitingGranted = true;
    send({ type: "ListGrantedUsers", staff_id: app.state.staffId });
  }

  function loadUser() {
    const userId = userSel.value;
    sessionsList.replaceChildren();
    if (!userId) return;
    sessionsEmpty.textContent = "讀取中…";
    awaitingSessions = true;
    send({ type: "QuerySessions", user_id: userId, from_ms: null, to_ms: null, difficulty: null, format: null });
    send({ type: "ListDrafts", user_id: userId });
  }

  function renderSessions(items) {
    sessionsList.replaceChildren();
    sessionsEmpty.hidden = items.length > 0;
    sessionsEmpty.textContent = "這位使用者還沒有場次。";
    for (const r of items) {
      const li = el("li");
      const label = el("label");
      const box = document.createElement("input");
      box.type = "checkbox";
      box.value = r.session_id;
      const len = r.format === "Trials" ? `${r.trials} 題` : `${Math.round(r.duration_ms / 1000)} 秒`;
      label.append(box, `${fmtTime(r.started_at_ms)}・${DIFFICULTY_LABELS[r.difficulty]}・${FORMAT_LABELS[r.format]} ${len}・命中 ${r.hits}`);
      li.append(label, el("span", "small", r.session_id));
      sessionsList.appendChild(li);
    }
  }

  function dayMs(value, endOfDay) {
    if (!value) return null;
    const d = new Date(`${value}T00:00:00`);
    if (endOfDay) d.setDate(d.getDate() + 1);
    return d.getTime() - (endOfDay ? 1 : 0);
  }

  function generate() {
    showError("");
    const userId = userSel.value;
    if (!app.state.staffId || !userId) return showError("請先選目前登入者與使用者代號。");
    if (!question.value.trim()) return showError("請輸入問題。");
    const ids = [...sessionsList.querySelectorAll("input:checked")].map((b) => b.value);
    const requestId = `ai-${Date.now()}`;
    setPending(requestId);
    app.sendCommand({
      type: "GenerateDraft",
      request_id: requestId,
      staff_id: app.state.staffId,
      user_id: userId,
      session_ids: ids.length ? ids : null,
      from_ms: ids.length ? null : dayMs(fromInput.value, false),
      to_ms: ids.length ? null : dayMs(toInput.value, true),
      question: question.value.trim(),
    }).catch((error) => {
      setPending(null);
      showError(String(error));
    });
  }

  function openSession(sessionId) {
    awaitingDetail = true;
    send({ type: "GetSession", session_id: sessionId });
  }

  function sessionLink(sessionId) {
    const btn = el("button", "action", sessionId);
    btn.type = "button";
    btn.addEventListener("click", () => openSession(sessionId));
    return btn;
  }

  function renderDraft(draft) {
    current = draft;
    resultEl.hidden = false;
    $("ai-used").replaceChildren(...draft.used_sessions.map(sessionLink));
    $("ai-meta").textContent = `${fmtTime(draft.created_at_ms)}・${draft.question}・模型 ${draft.model ?? "—"}`;
    textArea.value = latestText(draft);

    const body = $("ai-facts");
    body.replaceChildren();
    for (const f of draft.facts) {
      const tr = document.createElement("tr");
      const value = el("td", "", f.value === null ? "缺少資料" : String(Number(f.value.toFixed(1))));
      if (f.value === null) value.setAttribute("data-low", "");
      const src = document.createElement("td");
      src.appendChild(sessionLink(f.session_id));
      tr.append(el("td", "", f.name), value, el("td", "", f.unit), src, el("td", "", String(f.questions)));
      body.appendChild(tr);
    }

    const limits = $("ai-limits");
    limits.replaceChildren(...draft.limits.map((t) => el("li", "error", t)));
    if (draft.unverified_numbers.length) {
      limits.appendChild(el("li", "error", `原稿裡這些數字在引用找不到，請核對：${draft.unverified_numbers.join("、")}`));
    }
    if (!limits.children.length) limits.appendChild(el("li", "small", "沒有資料限制。"));

    const approved = draft.status === "Approved";
    textArea.readOnly = approved;
    approveBtn.disabled = approved;
    saveBtn.disabled = approved;
    const last = draft.reviews[draft.reviews.length - 1];
    $("ai-status").textContent = `審核狀態：${STATUS_LABELS[draft.status]}${last ? `・最後審核 ${fmtTime(last.at_ms)}（${last.staff_id}）` : ""}`;
    $("ai-reviews").replaceChildren(...draft.reviews.map((r) => {
      const what = r.approved ? "確認" : "修改";
      const li = el("li", "small", `${fmtTime(r.at_ms)}・${r.staff_id}・${what}${r.edited_text === null ? "（照原稿）" : ""}`);
      if (r.edited_text !== null) li.appendChild(el("span", "small", r.edited_text));
      return li;
    }));
    const edited = draft.reviews.some((r) => r.edited_text !== null);
    $("ai-original-box").hidden = !edited;
    $("ai-original").textContent = draft.text;
  }

  function renderDrafts(items) {
    draftsList.replaceChildren();
    draftsEmpty.hidden = items.length > 0;
    for (const d of items) {
      const li = el("li");
      const btn = el("button", "plain", `${fmtTime(d.created_at_ms)}・${STATUS_LABELS[d.status]}・${d.question}`);
      btn.type = "button";
      btn.addEventListener("click", () => renderDraft(d));
      li.appendChild(btn);
      draftsList.appendChild(li);
    }
  }

  function review(approve) {
    if (!current) return;
    showError("");
    const text = textArea.value;
    if (!text.trim()) return showError("草稿內容不可為空。");
    const edited = text === current.text ? null : text;
    send({ type: "ReviewDraft", draft_id: current.draft_id, staff_id: app.state.staffId, edited_text: edited, approve });
  }

  userSel.addEventListener("change", loadUser);
  generateBtn.addEventListener("click", generate);
  approveBtn.addEventListener("click", () => review(true));
  saveBtn.addEventListener("click", () => review(false));

  app.onStaffChange(() => {
    resultEl.hidden = true;
    current = null;
    showError("");
    refreshGranted();
  });

  app.onCoreEvent((ev) => {
    if (ev.type === "Users" && awaitingGranted) {
      awaitingGranted = false;
      userSel.replaceChildren(new Option("請選擇", ""), ...ev.user_ids.map((id) => new Option(id, id)));
      sessionsEmpty.textContent = ev.user_ids.length ? "請先選使用者。" : "目前登入者沒有可查詢的使用者。";
    } else if (ev.type === "Sessions" && awaitingSessions) {
      awaitingSessions = false;
      renderSessions(ev.items);
    } else if (ev.type === "Draft") {
      if (ev.request_id !== null && ev.request_id !== pendingRequest) return;
      if (ev.request_id !== null) setPending(null);
      renderDraft(ev.draft);
      if (ev.draft.user_id === userSel.value) send({ type: "ListDrafts", user_id: ev.draft.user_id });
    } else if (ev.type === "DraftError" && ev.request_id === pendingRequest) {
      setPending(null);
      showError(ev.error.includes("LLM") ? `${ev.error}${LLM_HINT}` : ev.error);
    } else if (ev.type === "Drafts") {
      renderDrafts(ev.items);
    } else if (ev.type === "SessionDetail" && awaitingDetail) {
      awaitingDetail = false;
      app.state.lastSessionResult = ev.result;
      app.state.trialResults = ev.trials;
      app.goTo("result");
    } else if (ev.type === "QueryError") {
      if (ev.request === "ListGrantedUsers") awaitingGranted = false;
      else if (ev.request === "QuerySessions") awaitingSessions = false;
      else if (ev.request === "GetSession") awaitingDetail = false;
      else if (!DRAFT_REQUESTS.includes(ev.request)) return;
      if (app.state.page === "ai") showError(ev.error);
    }
  });

  app.onPageChange((page) => {
    if (page === "ai" && !userSel.options.length) refreshGranted();
  });
}
