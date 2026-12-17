import { markdownToPlainText } from "../shared.js";

// AI 摘要頁：選範圍 → 提問 → 看草稿 → 修改 → 確認。數值、引用、限制都照核心回的資料顯示。
const DIFFICULTY_LABELS = { Basic: "初階", Advanced: "進階", Infinite: "無限模式" };
const FORMAT_LABELS = { Trials: "題數制", Timed: "計時制" };
const STATUS_LABELS = { Pending: "待審核", Approved: "已確認", Rejected: "已退回" };
const DRAFT_REQUESTS = ["ReviewDraft", "RejectDraft", "ListDrafts", "GetDraft"];
const LLM_HINT = "（AI 服務有問題，遊戲與歷史查詢照常可用）";
const TOOL_LABELS = { query_sessions: "查場次", get_metrics: "拿數值", check_quality: "查資料品質", compare_history: "跟歷史比" };
const CHAT_MAX_TURNS = 10;
const METER_FULL_SEC = 90;

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = text;
  return node;
}

const fmtTime = (ms) => new Date(ms).toLocaleString("zh-TW", { hour12: false });

// 最新審核的文字；null 明確表示照原稿，退回原因不當成全文。
function latestText(draft) {
  const reviews = draft.status === "Rejected" ? draft.reviews.slice(0, -1) : draft.reviews;
  return reviews.at(-1)?.edited_text ?? draft.text;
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

  const chatList = $("ai-chat-list");
  const chatInput = $("ai-chat-input");
  const chatSend = $("ai-chat-send");
  const rejectBtn = $("ai-reject");
  let chatHistory = [];
  let chatUserMessage = null;
  let chatRequest = null;
  let requestSequence = 0;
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
    return app.sendCommand(cmd, cmd.type === "ListGrantedUsers" ? handleEvent : null).catch((error) => showError(String(error)));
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
    if (app.state.page === "ai") {
      awaitingGranted = true;
      send({ type: "ListGrantedUsers", staff_id: app.state.staffId });
    }
  }

  function loadUser() {
    const userId = userSel.value;
    resetSelection();
    sessionsList.replaceChildren();
    if (!userId) return;
    sessionsEmpty.textContent = "讀取中…";
    awaitingSessions = true;
    send({ type: "QuerySessions", user_id: userId, from_ms: null, to_ms: null, difficulty: null, format: null });
    send({ type: "ListDrafts", user_id: userId, staff_id: app.state.staffId });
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
      const len = r.format === "Trials" ? (r.trials + " 題") : (Math.round(r.duration_ms / 1000) + " 秒");
      const mode = DIFFICULTY_LABELS[r.difficulty] ?? r.difficulty;
      const details = r.format === "Endless"
        ? [len, "接住 " + r.hits + " 顆", "分數 " + (r.score ?? "—")]
        : [(FORMAT_LABELS[r.format] ?? r.format) + " " + len, "命中 " + r.hits];
      label.append(box, [fmtTime(r.started_at_ms), mode, ...details].join("・"));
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
    const requestId = `ai-${Date.now()}-${++requestSequence}`;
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
      if (pendingRequest !== requestId) return;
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
    const endlessSessions = new Set(
      draft.facts.filter((fact) => fact.name === "接住光球").map((fact) => fact.session_id)
    );
    for (const f of draft.facts) {
      const tr = document.createElement("tr");
      const value = el("td", "", f.value === null ? "缺少資料" : String(Number(f.value.toFixed(1))));
      if (f.value === null) value.setAttribute("data-low", "");
      const src = document.createElement("td");
      src.appendChild(sessionLink(f.session_id));
      const countUnit = endlessSessions.has(f.session_id) ? " 顆" : " 題";
      tr.append(el("td", "", f.name), value, el("td", "", f.unit), src, el("td", "", f.questions + countUnit));
      body.appendChild(tr);
    }

    const limits = $("ai-limits");
    limits.replaceChildren(...draft.limits.map((t) => el("li", "error", t)));
    if (draft.unverified_numbers.length) {
      limits.appendChild(el("li", "error", `原稿裡這些數字在引用找不到，請核對：${draft.unverified_numbers.join("、")}`));
    }
    if (!limits.children.length) limits.appendChild(el("li", "small", "沒有資料限制。"));

    for (const term of draft.forbidden_terms) limits.appendChild(el("li", "error", `原稿含禁止用語：${term}`));
    const approved = draft.status !== "Pending";
    textArea.readOnly = approved;
    const blocked = draft.unverified_numbers.length || draft.forbidden_terms.length;
    approveBtn.disabled = approved;
    $("ai-approve-reason").textContent = blocked ? "請改正後再確認，核心會再檢查最終文字。" : "";
    rejectBtn.disabled = approved;
    saveBtn.disabled = approved;
    const last = draft.reviews[draft.reviews.length - 1];
    $("ai-status").textContent = `審核狀態：${STATUS_LABELS[draft.status]}${last ? `・最後審核 ${fmtTime(last.at_ms)}（${last.staff_id}）` : ""}`;
    $("ai-reviews").replaceChildren(...draft.reviews.map((r) => {
      const what = draft.status === "Rejected" && r === draft.reviews.at(-1) ? "退回原因" : r.approved ? "確認" : "修改";
      const li = el("li", "small", `${fmtTime(r.at_ms)}・${r.staff_id}・${what}${r.edited_text === null ? "（照原稿）" : ""}`);
      if (r.edited_text !== null) li.appendChild(el("span", "small", r.edited_text));
      return li;
    }));
    const edited = draft.reviews.some((r) => r.edited_text !== null);
    $("ai-original-box").hidden = !edited;
    $("ai-original").textContent = markdownToPlainText(draft.text);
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
    $("ai-approve-reason").textContent = "";
    const text = textArea.value;
    if (!text.trim()) return showError("草稿內容不可為空。");
    const edited = text === current.text ? null : text;
    app.sendCommand({ type: "ReviewDraft", draft_id: current.draft_id, staff_id: app.state.staffId, edited_text: edited, approve })
      .catch((error) => { $("ai-approve-reason").textContent = String(error); });
  }

  function resetSelection() {
    setPending(null);
    chatRequest = null;
    chatHistory = [];
    chatList.replaceChildren();
    chatInput.value = "";
    chatSend.disabled = false;
    $("ai-chat-pending").hidden = true;
    resultEl.hidden = true;
    current = null;
    $("ai-reject-reason").value = "";
    awaitingSessions = awaitingDetail = false;
    renderDrafts([]);
  }

  function chatMessage(role, text, error = false) {
    const li = el("li", "box stack");
    li.append(el("strong", "small", role === "user" ? "你" : "AI"), el("p", error ? "error" : "ai-plain", role === "assistant" && !error ? markdownToPlainText(text) : text));
    chatList.append(li);
    li.scrollIntoView({ block: "nearest" });
    return li;
  }

  function failChat(message) {
    chatHistory.pop();
    chatUserMessage?.append(el("span", "error", "沒有送出成功"));
    finishChat();
    chatMessage("assistant", message, true);
  }

  function finishChat() {
    chatRequest = null;
    chatSend.disabled = false;
    $("ai-chat-pending").hidden = true;
  }

  function askAgent() {
    const text = chatInput.value.trim();
    if (chatRequest || !text) return;
    if (!app.state.staffId || !userSel.value) return showError("請先選目前登入者與使用者代號。");
    const id = `chat-${Date.now()}-${++requestSequence}`;
    chatRequest = id;
    chatSend.disabled = true;
    $("ai-chat-pending").hidden = false;
    chatUserMessage = chatMessage("user", text);
    const history = chatHistory.slice(-CHAT_MAX_TURNS);
    chatHistory.push({ role: "user", text });
    chatInput.value = "";
    app.sendCommand({ type: "AskAgent", request_id: id, staff_id: app.state.staffId, user_id: userSel.value, history, question: text })
      .catch((error) => { if (chatRequest === id) { failChat(String(error)); } });
  }

  chatSend.addEventListener("click", askAgent);
  chatInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) { event.preventDefault(); askAgent(); }
  });
  rejectBtn.addEventListener("click", () => {
    const reason = $("ai-reject-reason").value.trim();
    if (!reason) return showError("請填寫退回原因。");
    if (current) send({ type: "RejectDraft", draft_id: current.draft_id, staff_id: app.state.staffId, reason });
  });
  userSel.addEventListener("change", loadUser);
  generateBtn.addEventListener("click", generate);
  approveBtn.addEventListener("click", () => review(true));
  saveBtn.addEventListener("click", () => review(false));

  app.onStaffChange(() => {
    resetSelection();
    awaitingGranted = false;
    showError("");
    refreshGranted();
  });

  function handleEvent(ev) {
    if (ev.type === "AgentAnswer" || ev.type === "AgentError") {
      if (ev.request_id !== chatRequest) return;
      if (ev.type === "AgentError") failChat(ev.message);
      else {
        finishChat();
        chatHistory.push({ role: "assistant", text: ev.text });
        const li = chatMessage("assistant", ev.text);
        li.append(el("span", "small", `查了：${ev.tools.map((name) => TOOL_LABELS[name] ?? name).join("、") || "無"}`));
        const sources = el("div", "row small", "引用場次：");
        sources.append(...ev.used_sessions.map(sessionLink));
        li.append(sources);
      }
      return;
    }
    if (ev.type === "Users" && awaitingGranted && ev.query?.type === "ListGrantedUsers") {
      awaitingGranted = false;
      userSel.replaceChildren(new Option("請選擇", ""), ...ev.user_ids.map((id) => new Option(id, id)));
      sessionsEmpty.textContent = ev.user_ids.length ? "請先選使用者。" : "目前登入者沒有可查詢的使用者。";
    } else if (ev.type === "Sessions" && awaitingSessions) {
      if (ev.query?.user_id !== userSel.value) return;
      awaitingSessions = false;
      renderSessions(ev.items);
    } else if (ev.type === "Draft") {
      if (ev.draft.user_id !== userSel.value) return;
      if (ev.request_id !== null && ev.request_id !== pendingRequest) return;
      if (ev.request_id !== null) setPending(null);
      renderDraft(ev.draft);
      if (ev.draft.user_id === userSel.value) send({ type: "ListDrafts", user_id: ev.draft.user_id, staff_id: app.state.staffId });
    } else if (ev.type === "DraftError" && ev.request_id === pendingRequest) {
      setPending(null);
      showError(ev.error.includes("LLM") ? `${ev.error}${LLM_HINT}` : ev.error);
    } else if (ev.type === "Drafts") {
      if (ev.query?.user_id !== userSel.value) return;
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
      if (app.state.page === "ai") {
        if (ev.request === "ReviewDraft") $("ai-approve-reason").textContent = ev.error;
        else showError(ev.error);
      }
    }
  }
  app.onCoreEvent(handleEvent);

  app.onPageChange((page) => {
    if (page === "ai" && !userSel.options.length) refreshGranted();
  });
}
