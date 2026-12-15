// 多個頁面共用：關節點繪製與封包完整率。
const CONF_THRESHOLD = 0.5;
export const POSE_LABELS = {
  Valid: "下肢關節可追蹤",
  UpperBody: "半身追蹤中（肩、髖）",
  NoPerson: "未偵測到人",
  LowConfidence: "姿態辨識不穩定",
};
const SKELETON = [
  [0, 1], [0, 2], [1, 3], [2, 4], [5, 6],
  [5, 7], [7, 9], [6, 8], [8, 10], [5, 11], [6, 12],
  [11, 12], [11, 13], [13, 15], [12, 14], [14, 16],
];
const LEFT_JOINTS = new Set([11, 13, 15]);
const RIGHT_JOINTS = new Set([12, 14, 16]);

// 顏色從頁面上實際元素讀，不在 JS 寫死。
export function readPoseColors(leftEl, rightEl, otherEl) {
  return {
    left: getComputedStyle(leftEl).backgroundColor,
    right: getComputedStyle(rightEl).backgroundColor,
    other: getComputedStyle(otherEl).backgroundColor,
    outline: getComputedStyle(otherEl).getPropertyValue("--button-text").trim(),
  };
}

export function drawPose(canvas, pose, colors) {
  canvas.parentElement.classList.toggle("camera-mirrored", localStorage.getItem("bilateral.camera_mirror") !== "0");
  const ctx = canvas.getContext("2d");
  if (!pose || !pose.keypoints) {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    return;
  }
  if (canvas.width !== pose.width || canvas.height !== pose.height) {
    canvas.width = pose.width;
    canvas.height = pose.height;
  }
  ctx.clearRect(0, 0, canvas.width, canvas.height);

  // 畫在影像座標系，CSS 縮放時線寬與點大小一起縮放。
  const scale = pose.width / 640;
  const upperBody = pose.quality === "UpperBody";
  for (const [a, b] of SKELETON) {
    if (upperBody && (a >= 13 || b >= 13)) continue;
    const start = pose.keypoints[a];
    const end = pose.keypoints[b];
    if (!start || !end) continue;
    ctx.beginPath();
    ctx.setLineDash(start[2] < CONF_THRESHOLD || end[2] < CONF_THRESHOLD ? [8 * scale, 6 * scale] : []);
    ctx.strokeStyle = colors.other;
    ctx.lineWidth = 3 * scale;
    ctx.moveTo(start[0], start[1]);
    ctx.lineTo(end[0], end[1]);
    ctx.stroke();
  }
  ctx.setLineDash([]);

  const pointCount = upperBody ? 13 : pose.keypoints.length;
  for (let i = 0; i < pointCount; i += 1) {
    const [x, y, conf] = pose.keypoints[i];
    const color = LEFT_JOINTS.has(i)
      ? colors.left
      : RIGHT_JOINTS.has(i)
        ? colors.right
        : colors.other;
    const radius = (LEFT_JOINTS.has(i) || RIGHT_JOINTS.has(i) ? 12 : 9) * scale;
    ctx.beginPath();
    ctx.arc(x, y, radius, 0, Math.PI * 2);
    if (conf >= CONF_THRESHOLD) {
      ctx.fillStyle = color;
      ctx.fill();
      ctx.strokeStyle = colors.outline;
      ctx.lineWidth = 2.2 * scale;
      ctx.stroke();
    } else {
      ctx.strokeStyle = color;
      ctx.lineWidth = 2.2 * scale;
      ctx.stroke();
    }
  }
}

export function enableCameraEnlarge(stage) {
  const figure = stage.closest("figure");
  const open = document.createElement("button");
  open.type = "button";
  open.className = "action camera-enlarge";
  open.textContent = "放大畫面";
  open.disabled = true;

  const dialog = document.createElement("dialog");
  dialog.className = "camera-enlarged";
  dialog.setAttribute("aria-label", "攝影機預覽");
  const header = document.createElement("div");
  header.className = "row spread";
  const title = document.createElement("strong");
  title.textContent = "攝影機預覽";
  const close = document.createElement("button");
  close.type = "button";
  close.className = "action";
  close.textContent = "關閉";
  header.append(title, close);
  dialog.append(header);

  figure.querySelector("figcaption").after(open);
  stage.after(dialog);
  open.addEventListener("click", () => {
    dialog.append(stage);
    dialog.showModal();
  });
  close.addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", () => {
    dialog.before(stage);
    open.focus();
  });
  return open;
}

export function packetIntegrity(stats) {
  const denom = stats ? stats.frames + stats.missing_frames : 0;
  return denom > 0 ? `${((stats.frames / denom) * 100).toFixed(1)}%` : "—";
}

// 只轉換顯示文字，保存內容與審核編輯框沿用原文。
export function markdownToPlainText(text) {
  return text.split(/\r?\n/).filter((line) =>
    !/^\s*-{3,}\s*$/.test(line) && !/^\s*\|\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/.test(line)
  ).map((line) => {
    line = line.replace(/^\s*#+\s*/, "").replace(/^\s*\*\s+/, "")
      .replace(/`([^`]+)`/g, "$1").replace(/\*\*([^*]+)\*\*/g, "$1")
      .replace(/(?<![\w*])\*([^*]+)\*(?![\w*])/g, "$1");
    return /^\s*\|/.test(line) ? line.replace(/^\s*\||\|\s*$/g, "").replace(/\|/g, "　").trim() : line;
  }).join("\n");
}
