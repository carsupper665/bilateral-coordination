import { markdownToPlainText } from "../shared.js";

const DIFFICULTY_LABELS = { Basic: "初階", Advanced: "進階", Infinite: "無限模式" };
const FORMAT_LABELS = { Trials: "題數制", Timed: "計時制", Endless: "無限" };
const SOURCE_LABELS = { Simulated: "模擬", Device: "實機" };
const QUERY_REQUESTS = ["QuerySessions", "GetSession", "CompareSessions", "ListUsers"];
const CHART_W = 560;
const CHART_H = 220;
const PAD = { left: 46, right: 14, top: 14, bottom: 26 };
const GRID_LINES = 4;
const DASH = [6, 4];
// 命中、首次選對越高越好；反應時間越低越好（比上一場進步的數字標 .gain）。
const METRICS = [
  { key: "hits", title: "命中題數", unit: "題", better: 1 },
  { key: "first_try", title: "首次選對題數", unit: "題", better: 1 },
  { key: "rt_left_ms", title: "左側平均反應", unit: "ms", better: -1 },
  { key: "rt_right_ms", title: "右側平均反應", unit: "ms", better: -1 },
];

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = text;
  return node;
}

function settingsText(res) {
  if (res.format === "Endless") return "遊玩 " + Number((res.duration_ms / 1000).toFixed(1)) + " 秒";
  const answer = Number((res.answer_ms / 1000).toFixed(1));
  const length = res.format === "Trials" ? `${res.trials} 題` : `${Math.round(res.duration_ms / 1000)} 秒`;
  return `${length}・作答 ${answer} 秒`;
}

// 日期欄位（當地時間）轉成毫秒；迄日算到當天最後一毫秒。
function dateToMs(value, endOfDay) {
  if (!value) return null;
  const [y, m, d] = value.split("-").map(Number);
  return endOfDay ? new Date(y, m - 1, d, 23, 59, 59, 999).getTime() : new Date(y, m - 1, d).getTime();
}

export function initHistory(app) {
  const userSel = document.querySelector("#his-user");
  const fromInput = document.querySelector("#his-from");
  const toInput = document.querySelector("#his-to");
  const diffSel = document.querySelector("#his-difficulty");
  const formatSel = document.querySelector("#his-format");
  const queryBtn = document.querySelector("#his-query");
  const errorEl = document.querySelector("#his-error");
  const table = document.querySelector("#his-table");
  const body = document.querySelector("#his-body");
  const emptyEl = document.querySelector("#his-empty");
  const comparisonEl = document.querySelector("#his-comparison");

  const summaries = document.querySelector("#his-summaries");
  let awaitingDetail = false;
  let pendingUser = "";
  let lastGroups = null;

  function showError(text) {
    errorEl.textContent = text;
    errorEl.hidden = !text;
  }

  function fillUsers(ids) {
    const keep = userSel.value || app.state.historyUser || app.state.config.userId;
    userSel.textContent = "";
    for (const id of ids) {
      const opt = document.createElement("option");
      opt.value = id;
      opt.textContent = id;
      userSel.appendChild(opt);
    }
    if (ids.includes(keep)) userSel.value = keep;
    applyPendingUser();
    loadSummaries();
  }

  // 從結果頁按「看歷史」進來：選好那位使用者並直接查詢。
  function applyPendingUser() {
    if (!pendingUser || ![...userSel.options].some((opt) => opt.value === pendingUser)) return;
    userSel.value = pendingUser;
    pendingUser = "";
    runQuery();
  }

  function runQuery() {
    showError("");
    // 先清掉上一次的結果，條件錯誤時才不會留著舊表格。
    body.textContent = "";
    table.hidden = true;
    emptyEl.hidden = true;
    comparisonEl.hidden = true;
    const from = dateToMs(fromInput.value, false);
    const to = dateToMs(toInput.value, true);
    if (!userSel.value) return showError("請先選擇使用者代號。");
    if (from !== null && to !== null && from > to) return showError("起日不能晚於迄日。");
    loadSummaries();
    app.sendCommand({
      type: "QuerySessions",
      user_id: userSel.value,
      from_ms: from,
      to_ms: to,
      difficulty: diffSel.value || null,
      format: formatSel.value || null,
    }).catch((error) => showError(String(error)));
    if (diffSel.value && formatSel.value && diffSel.value !== "Infinite" && formatSel.value !== "Endless") {
      app.sendCommand({
        type: "CompareSessions",
        user_id: userSel.value,
        difficulty: diffSel.value,
        format: formatSel.value,
      }).catch((error) => showError(String(error)));
    }
  }

  function loadSummaries() {
    summaries.replaceChildren();
    if (!userSel.value || !app.state.staffId) return;
    app.sendCommand({ type: "ListDrafts", user_id: userSel.value, staff_id: app.state.staffId })
      .catch((error) => showError(String(error)));
  }

  userSel.addEventListener("change", loadSummaries);
  app.onStaffChange(() => { summaries.replaceChildren(); if (app.state.page === "history") loadSummaries(); });

  // 線條顏色與文字顏色都從頁面元素讀，不在 JS 寫死。
  function readColors() {
    const probe = el("div", "balance-bar");
    probe.hidden = true;
    probe.append(el("span"), el("span"));
    comparisonEl.appendChild(probe);
    const box = getComputedStyle(comparisonEl);
    const lines = [queryBtn, probe.firstChild, probe.lastChild].map((e) => getComputedStyle(e).backgroundColor);
    probe.remove();
    return { lines, text: box.color, grid: box.borderTopColor, font: box.fontFamily };
  }

  function drawChart(canvas, groups, metric, colors) {
    const ctx = canvas.getContext("2d");
    canvas.width = CHART_W;
    canvas.height = CHART_H;
    ctx.font = `12px ${colors.font}`;
    const items = groups.flatMap((g) => g.items);
    const yMax = Math.max(...items.map((r) => r[metric.key] ?? 0), 1);
    const tMin = Math.min(...items.map((r) => r.started_at_ms));
    const tSpan = Math.max(...items.map((r) => r.started_at_ms)) - tMin;
    const plotW = CHART_W - PAD.left - PAD.right;
    const plotH = CHART_H - PAD.top - PAD.bottom;
    const x = (t) => PAD.left + (tSpan === 0 ? plotW / 2 : ((t - tMin) / tSpan) * plotW);
    const y = (v) => PAD.top + plotH - (v / yMax) * plotH;
    ctx.strokeStyle = colors.grid;
    ctx.fillStyle = colors.text;
    ctx.lineWidth = 1;
    for (let i = 0; i <= GRID_LINES; i += 1) {
      const v = (yMax * i) / GRID_LINES;
      ctx.beginPath();
      ctx.moveTo(PAD.left, y(v));
      ctx.lineTo(CHART_W - PAD.right, y(v));
      ctx.stroke();
      ctx.fillText(String(Math.round(v * 10) / 10), 4, y(v) + 4);
    }
    const day = (t) => new Date(t).toLocaleDateString("zh-TW", { month: "numeric", day: "numeric" });
    ctx.fillText(day(tMin), PAD.left, CHART_H - 6);
    if (tSpan > 0) ctx.fillText(day(tMin + tSpan), CHART_W - PAD.right - 30, CHART_H - 6);
    groups.forEach((g, index) => {
      ctx.strokeStyle = ctx.fillStyle = colors.lines[index % colors.lines.length];
      ctx.lineWidth = 2.4;
      ctx.setLineDash(index >= colors.lines.length ? DASH : []);
      ctx.beginPath();
      let drawing = false;
      for (const r of g.items) {
        const v = r[metric.key];
        if (v !== null) ctx[drawing ? "lineTo" : "moveTo"](x(r.started_at_ms), y(v));
        drawing = v !== null;
      }
      ctx.stroke();
      ctx.setLineDash([]);
      for (const r of g.items.filter((item) => item[metric.key] !== null)) {
        ctx.beginPath();
        ctx.arc(x(r.started_at_ms), y(r[metric.key]), 3.5, 0, Math.PI * 2);
        ctx.fill();
      }
    });
  }

  function groupTitle(g) {
    const length = g.format === "Trials" ? `${g.trials} 題` : `${Math.round(g.duration_ms / 1000)} 秒`;
    return `${DIFFICULTY_LABELS[g.difficulty]}・${length}・作答 ${Number((g.answer_ms / 1000).toFixed(1))} 秒`;
  }

  function renderComparison(groups) {
    lastGroups = groups;
    comparisonEl.textContent = "";
    comparisonEl.hidden = false;
    comparisonEl.append(el("h3", "", "表現變化"));
    if (groups.length === 0) return comparisonEl.append(el("p", "small", "沒有可比較的場次"));
    const colors = readColors();
    const legend = el("div", "row");
    groups.forEach((g, index) => {
      const swatch = el("strong", "", index >= colors.lines.length ? "┄┄ " : "━━ ");
      swatch.style.color = colors.lines[index % colors.lines.length];
      const item = el("span", "small");
      item.append(swatch, `${groupTitle(g)}（${g.items.length} 場）`);
      legend.appendChild(item);
    });
    const charts = el("div", "pairs");
    for (const metric of METRICS) {
      const canvas = el("canvas");
      canvas.setAttribute("role", "img");
      canvas.setAttribute("aria-label", metric.title);
      const wrap = el("div", "stack");
      wrap.append(el("span", "small", `${metric.title}（${metric.unit}）`), canvas);
      charts.appendChild(wrap);
      drawChart(canvas, groups, metric, colors);
    }
    comparisonEl.append(legend, charts, ...groups.map(groupTable));
  }

  // 各場數字；比上一場進步的標 .gain。
  function groupTable(g) {
    const table = el("table", "pose-table");
    const head = el("tr");
    head.append(...["日期時間", ...METRICS.map((m) => m.title)].map((text) => el("th", "", text)));
    table.appendChild(head);
    g.items.forEach((r, i) => {
      const tr = el("tr");
      tr.appendChild(el("td", "", new Date(r.started_at_ms).toLocaleString("zh-TW", { hour12: false })));
      for (const m of METRICS) {
        const value = r[m.key];
        const prev = i > 0 ? g.items[i - 1][m.key] : null;
        const better = value !== null && prev !== null && (value - prev) * m.better > 0;
        const td = el("td");
        td.appendChild(el("span", better ? "gain" : "", value === null ? "—" : String(Math.round(value))));
        tr.appendChild(td);
      }
      table.appendChild(tr);
    });
    const wrap = el("div", "stack");
    wrap.append(el("strong", "", groupTitle(g)), table);
    return wrap;
  }

  function renderSessions(items) {
    body.textContent = "";
    table.hidden = items.length === 0;
    emptyEl.hidden = items.length > 0;
    emptyEl.textContent = "沒有紀錄";
    for (const r of items) {
      const tr = document.createElement("tr");
      tr.dataset.session = r.session_id;
      tr.tabIndex = 0;
      const cells = [
        new Date(r.started_at_ms).toLocaleString("zh-TW", { hour12: false }),
        DIFFICULTY_LABELS[r.difficulty] ?? r.difficulty,
        FORMAT_LABELS[r.format] ?? r.format,
        String(r.score ?? r.hits),
        String(r.best_streak),
        r.format === "Endless" ? "—" : String(r.first_try),
        String(r.misses),
        r.status === "Completed" ? "完成" : "中止",
        SOURCE_LABELS[r.source] ?? r.source,
        settingsText(r),
      ];
      cells.forEach((text, col) => {
        const td = document.createElement("td");
        td.textContent = text;
        if (col === 7 && r.status !== "Completed") td.setAttribute("data-low", "");
        tr.appendChild(td);
      });
      const open = () => {
        awaitingDetail = true;
        app.sendCommand({ type: "GetSession", session_id: r.session_id }).catch((error) => {
          awaitingDetail = false;
          showError(String(error));
        });
      };
      tr.addEventListener("click", open);
      tr.addEventListener("keydown", (e) => {
        if (e.key === "Enter") open();
      });
      body.appendChild(tr);
    }
  }

  queryBtn.addEventListener("click", runQuery);
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
    if (lastGroups && !comparisonEl.hidden) renderComparison(lastGroups);
  });
  app.onCoreEvent((ev) => {
    if (ev.type === "Users") {
      fillUsers(ev.user_ids);
    } else if (ev.type === "Drafts" && ev.query?.user_id === userSel.value) {
      summaries.replaceChildren(el("h3", "", "已確認摘要"));
      for (const draft of ev.items.filter((d) => d.status === "Approved")) {
        const approved = draft.reviews.findLast((r) => r.approved);
        const box = el("div", "box stack");
        box.append(el("p", "small", new Date(draft.created_at_ms).toLocaleString("zh-TW")),
          el("p", "small", `引用場次：${draft.used_sessions.join("、")}`),
          el("p", "ai-plain", markdownToPlainText(approved?.edited_text ?? draft.text)));
        summaries.append(box);
      }
    } else if (ev.type === "Sessions") {
      renderSessions(ev.items);
    } else if (ev.type === "Comparable" && diffSel.value !== "Infinite" && formatSel.value !== "Endless") {
      renderComparison(ev.groups);
    } else if (ev.type === "SessionDetail" && awaitingDetail) {
      awaitingDetail = false;
      app.state.lastSessionResult = ev.result;
      app.state.trialResults = ev.trials;
      app.goTo("result");
    } else if (ev.type === "QueryError" && QUERY_REQUESTS.includes(ev.request)) {
      awaitingDetail = false;
      showError(ev.error);
    }
  });
  app.onPageChange((page) => {
    if (page !== "history") return;
    app.sendCommand({ type: "ListUsers" }).catch(() => {});
    pendingUser = app.state.historyUser;
    app.state.historyUser = "";
    if (pendingUser && app.state.lastSessionResult?.format === "Endless") {
      diffSel.value = "Infinite";
      formatSel.value = "Endless";
      fromInput.value = "";
      toInput.value = "";
    }
    applyPendingUser();
    loadSummaries();
  });
}
