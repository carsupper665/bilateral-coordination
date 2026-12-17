import { definitions, sky, comboArt, lane, at, laneX, shot, orb } from "./stage-art.js";

const SIDES = ["Left", "Right"];
const PRESS_SHARE = 0.65;
const STAR_HITS = 3;
const STAR_FLIGHT_MS = 690;
const BREAK_MS = 720;
const HIT_FLASH_MS = 900;
const RHYTHM_FLASH_MS = 380;
const SVG_NS = "http://www.w3.org/2000/svg";

export function initStage(app, mode, audio) {
  const rhythm = mode === "rhythm";
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const root = document.querySelector(`[data-screen="${mode}"]`);
  const frame = root.querySelector(".stage-frame");
  if (!document.querySelector(".stage-defs")) root.parentElement.insertAdjacentHTML("afterbegin", definitions);
  root.querySelector(".stage-sky").innerHTML = sky();
  frame.insertAdjacentHTML("beforeend", `
    <div class="bank" title="每按對三次，收集一顆星星">
      <svg aria-hidden="true"><use href="#mascot"/></svg>星星 <b>0</b>
    </div>
    <svg class="stage-combo" viewBox="0 0 362 136" role="img">${comboArt()}</svg>
    <svg class="stage-board" viewBox="0 0 1440 810" aria-hidden="true">
      ${lane(0, rhythm)}${lane(1, rhythm)}${rhythm ? "" : shot}
    </svg>
    ${SIDES.map((side, i) => `
      <div class="pad ${i ? "right" : ""}">
        <div class="face">
          <svg style="transform:scaleX(${i ? -1 : 1})" aria-hidden="true"><use href="#foot"/></svg>
          <strong>${i ? "右" : "左"}</strong><div class="fill"></div>
        </div>
      </div>`).join("")}
    <svg class="stage-fx" viewBox="0 0 1440 810" aria-hidden="true"></svg>`);
  new ResizeObserver(([entry]) => {
    const { width, height } = entry.contentRect;
    frame.style.setProperty("--scale", Math.min(width / 1440, height / 810));
  }).observe(root);

  const parts = new Map([...frame.querySelectorAll("[data-part]")].map(el => [el.dataset.part, el]));
  const part = key => parts.get(key);
  const pads = frame.querySelectorAll(".pad");
  const lanes = frame.querySelectorAll(".track");
  const combo = frame.querySelector(".stage-combo");
  const count = combo.querySelector(".count");
  if (rhythm) count.id = "rhythm-streak";
  const bank = frame.querySelector(".bank");
  const fx = frame.querySelector(".stage-fx");
  const message = frame.querySelector(".stage-message");
  const motions = new Set();
  const positions = [];
  let playing = false;
  let hits = 0;
  let flashTimer;
  let starTimer;

  const visible = () => app.state.page === mode && !document.hidden;
  const animate = () => playing && visible() && !reduced.matches;

  function motion(el, frames, options, finish) {
    const animation = el.animate(frames, options);
    motions.add(animation);
    animation.onfinish = () => {
      if (!motions.delete(animation)) return;
      finish?.();
    };
  }

  function clearEffects() {
    for (const animation of motions) animation.cancel();
    motions.clear();
    fx.replaceChildren();
    clearTimeout(flashTimer);
    clearTimeout(starTimer);
    if (combo.classList.contains("rest")) feedback();
    for (const pad of pads) pad.classList.remove("good");
    stars();
  }

  function sync() {
    const live = visible() && playing;
    root.classList.toggle("paused", !live);
    if (!live) {
      clearEffects();
      for (const el of [...pads, ...lanes]) el.classList.remove("down", "confirmed");
    }
  }
  app.onPageChange(sync);
  reduced.addEventListener("change", clearEffects);
  document.addEventListener("visibilitychange", sync);
  app.onCoreEvent(ev => {
    if (!playing || !visible()) return;
    // 白線只反映重心移動，命中與放開仍以核心的按壓板事件為準。
    if (ev.type === "Sensor") {
      const share = ev.left_share;
      for (const [i, pad] of pads.entries()) {
        const down = Number.isFinite(share) && (i ? 1 - share : share) >= PRESS_SHARE;
        if (down && !pad.classList.contains("down")) audio.sound("step", i);
        pad.classList.toggle("down", down);
        lanes[i].classList.toggle("down", down);
      }
    } else if (ev.type === (rhythm ? "RhythmTrigger" : "Trigger")) {
      pads[SIDES.indexOf(ev.side)].classList.toggle("confirmed", ev.pressed);
    }
  });

  function stars(full = false) {
    bank.querySelector("b").textContent = Math.floor(hits / STAR_HITS);
    for (let i = 0; i < STAR_HITS; i++) {
      part("lit" + i).setAttribute("opacity", full || i < hits % STAR_HITS ? 1 : 0);
    }
  }

  function score(streak, total) {
    hits = total;
    combo.dataset.tier = Math.min(3, Math.floor(streak / 3));
    combo.setAttribute("aria-label", "連擊 " + streak);
    count.textContent = streak;
    if (streak >= 10) {
      count.setAttribute("textLength", streak >= 100 ? 77 : 71);
      count.setAttribute("lengthAdjust", "spacingAndGlyphs");
    } else count.removeAttribute("textLength");
    stars();
  }

  function feedback(wrongSide = null, broken = false) {
    clearTimeout(flashTimer);
    for (const pad of pads) pad.classList.remove("good");
    combo.classList.toggle("saved", !!wrongSide && !broken);
    combo.classList.toggle("rest", broken);
    message.dataset.mood = wrongSide || broken ? "oops" : "";
    for (const [i, side] of SIDES.entries()) {
      const wrong = side === wrongSide;
      lanes[i].classList.toggle("incorrect", wrong);
      pads[i].classList.toggle("incorrect", wrong);
      const arrow = part("bounce" + i);
      arrow.style.display = wrong && !broken ? "" : "none";
      arrow.setAttribute("transform", at(i ? 827 : 613, 514, .83));
    }
  }

  function prompt(ev) {
    clearEffects();
    feedback();
    for (const [i, dist] of [ev.left_dist, ev.right_dist].entries()) {
      // 目標光圈的中心以 35 個設計像素為一格，距離 1 最靠近防線。
      const size = 1.18 - (dist - 1) * .067;
      const y = 581 - (dist - 1) * 35 - size * 60;
      positions[i] = { y, size };
      const mob = part("mob" + i);
      mob.style.display = "";
      mob.setAttribute("transform", at(laneX(i, y), y, size));
      part("guide" + i).style.display = ev.highlight && ev.target === SIDES[i] ? "" : "none";
      const label = part("distance" + i);
      label.style.display = ev.highlight ? "" : "none";
      label.querySelector("text").textContent = ev.highlight ? dist : "";
    }
  }

  function hideMobs() {
    feedback();
    for (const i of [0, 1]) part("mob" + i).style.display = "none";
  }

  function pop(el, amount = 1.16) {
    if (!animate()) return;
    motion(el, [
      { transform: "scale(1)" }, { transform: `scale(${amount})`, offset: .36 },
      { transform: "scale(.97)", offset: .8 }, { transform: "scale(1)" },
    ], { duration: 390, easing: "ease-out" });
  }

  function particle(markup, frames, options) {
    const node = document.createElementNS(SVG_NS, "g");
    node.innerHTML = markup;
    fx.append(node);
    motion(node, frames, options, () => node.remove());
  }

  function burst(x, y, n = 14) {
    if (!animate()) return;
    const colors = ["#ffdf5c", "#fffced", "#9bfff9", "#ffaccd"];
    for (let j = 0; j < n; j++) {
      const angle = (j + Math.random() * .43) * Math.PI * 2 / n;
      const radius = 60 + Math.random() * 98;
      const scale = j % 3 ? .7 + Math.random() * .8 : .26;
      const frames = [0, .5, 1].map(t => {
        const px = x + Math.cos(angle) * radius * t;
        const py = y + Math.sin(angle) * radius * t + 74 * t * t - 53 * t;
        return {
          opacity: t === 1 ? 0 : 1,
          transform: `translate(${px}px,${py}px) rotate(${t * 127}deg) scale(${1 - t * .69})`,
        };
      });
      particle(`<use href="#${j % 3 ? "spark" : "star"}" fill="currentColor"
        color="${colors[j % 4]}" transform="scale(${scale})"/>`, frames,
        { duration: 500 + Math.random() * 310, easing: "ease-out" });
    }
  }

  function flourish(i, n, y, rescue) {
    if (!animate()) return;
    const x = laneX(i, y);
    const big = n % STAR_HITS === 0;
    const colors = ["#ffdf48", "#98ffef", "#ff9fb8", "#ffd77c", "#dfb6ff"];
    for (let j = 0; j < (big ? 5 : 3); j++) {
      const sign = j % 2 ? 1 : -1;
      const markup = j === 0
        ? `<g transform="scale(${big ? 1.15 : .75})"><use href="#buddy"/></g>`
        : `<path stroke="#27215e" stroke-width="2" fill="${colors[j]}"
          d="M-7 6V-15Q-7-18-4-18L13-23Q16-24 16-21V5C16 14 1 17 1 9Q1 3 10 3V-12L-1-9V10C-1 19-17 20-17 13Q-17 7-7 6Z"/>`;
      const dx = j === 0 ? 0 : sign * (j > 2 ? 126 : 77);
      const dy = j === 0 ? 0 : j > 2 ? 25 : -32;
      const pose = (t, scale, rot) =>
        `translate(${x + dx * t}px,${y - 12 - (65 - dy) * t}px) scale(${scale}) rotate(${rot}deg)`;
      particle(markup, [
        { transform: pose(0, .04, 0), opacity: 0 },
        { transform: pose(.75, 1.12, sign * 11), opacity: 1, offset: .32 },
        { transform: pose(1, 1, sign * 6), opacity: 1, offset: .71 },
        { transform: pose(1.5, .6, -sign * 15), opacity: 0 },
      ], { duration: big ? 880 : 690, delay: rhythm ? 0 : 180, easing: "ease-out", fill: "backwards" });
    }
    if (rescue || big) burst(x, y - 48, 22);
  }

  function collect() {
    if (!animate()) return;
    const star = document.createElementNS(SVG_NS, "g");
    star.innerHTML = '<use href="#buddy"/>';
    fx.append(star);
    motion(star, [
      { transform: "translate(720px,205px) scale(.4)" },
      { transform: "translate(775px,136px) scale(.84) rotate(15deg)", offset: .47 },
      { transform: "translate(946px,165px) scale(.38) rotate(360deg)" },
    ], { duration: STAR_FLIGHT_MS, easing: "ease-in-out" }, () => {
      star.remove();
      pop(bank);
      burst(953, 166, 9);
    });
  }

  function sendBack(i, y) {
    const mob = part("mob" + i);
    part("guide" + i).style.display = "none";
    mob.style.display = "none";
    if (!animate()) return;
    const ball = part("shot").cloneNode(true);
    ball.style.display = "";
    fx.append(ball);
    const pose = (height, scale) => `translate(${laneX(i, height)}px,${height}px) scale(${scale})`;
    motion(ball, [{ transform: pose(610, 1) }, { transform: pose(y, 1) }],
      { duration: 150 }, () => { ball.remove(); burst(laneX(i, y), y); });
    const copy = mob.cloneNode(true);
    copy.style.display = "";
    copy.querySelector('[data-part^="distance"]').remove();
    fx.append(copy);
    motion(copy, [{ transform: pose(y, positions[i].size) },
      { transform: pose(258, .06), opacity: .1 }],
      { delay: 140, duration: 470, easing: "ease-out", fill: "backwards" }, () => copy.remove());
  }

  function win(side, streak, total, rescue, ballY) {
    const i = SIDES.indexOf(side);
    const y = rhythm ? ballY : positions[i].y;
    feedback();
    score(streak, total);
    if (!rhythm) sendBack(i, y);
    if (!visible()) return rescue ? "接回來了！" : "送回去了！";
    if (rescue) audio.sound("back", i);
    const delay = rescue ? .14 : 0;
    audio.sound("hit", i, streak, delay);
    message.dataset.mood = "win";
    pads[i].classList.add("good");
    flashTimer = setTimeout(() => pads[i].classList.remove("good"), rhythm ? RHYTHM_FLASH_MS : HIT_FLASH_MS);
    pop(part("comboText"));
    flourish(i, streak, y, rescue);
    if (rhythm) burst(laneX(i, y), y);
    const collected = total % STAR_HITS === 0;
    clearTimeout(starTimer);
    if (collected) {
      stars(true);
      starTimer = setTimeout(stars, STAR_FLIGHT_MS);
      audio.sound("collect", i, streak, delay);
      collect();
    }
    const line = rescue ? "接回來了！" : rhythm ? "接住了！" : "送回去了！";
    return line + (collected ? "　收集到一顆星星！" : streak > 1 ? `　連擊 ${streak}` : "　好棒！");
  }

  function wrong(side) {
    feedback(side);
    audio.sound("oops", SIDES.indexOf(side));
    return `先放開，再按${side === "Left" ? "右" : "左"}側，還能接回來！`;
  }

  function rest(side = null) {
    feedback(side, true);
    audio.sound("rest");
    if (hits) pop(bank, 1.08);
    if (visible()) flashTimer = setTimeout(() => feedback(), BREAK_MS);
    return hits ? "集星進度還在，再試一次！" : "休息一拍，再一起來！";
  }

  function noteNode(side) {
    const node = document.createElementNS(SVG_NS, "g");
    node.classList.add("note");
    node.innerHTML = orb;
    part("notes" + SIDES.indexOf(side)).append(node);
    return node;
  }

  function moveNote(node, side, y, ready, beat) {
    const i = SIDES.indexOf(side);
    const x = laneX(i, y);
    node.setAttribute("transform", at(x, y, Math.min(1, .56 + (y - 258) * .44 / 239)));
    node.classList.toggle("falling", y > 317);
    node.classList.toggle("in-zone", ready);
    if (!beat) return;
    audio.sound(ready ? "ready" : "beat", i, beat);
    if (animate()) {
      const ring = part("ripple" + i);
      ring.setAttribute("transform", at(x, y, .55 + beat * .09));
      motion(ring, [{ opacity: .86 }, { opacity: 0 }], { duration: 355 });
    }
  }

  score(0, 0);
  return {
    prompt, hideMobs, score, win, wrong, rest, noteNode, moveNote,
    reset() { clearEffects(); feedback(); score(0, 0); },
    play(value) { playing = value; sync(); },
  };
}
