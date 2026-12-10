// 多個頁面共用：關節點繪製與封包完整率。
const CONF_THRESHOLD = 0.5;
const LEFT_JOINTS = new Set([11, 13, 15]);
const RIGHT_JOINTS = new Set([12, 14, 16]);

// 顏色從頁面上實際元素讀，不在 JS 寫死。
export function readPoseColors(leftEl, rightEl, otherEl) {
  return {
    left: getComputedStyle(leftEl).backgroundColor,
    right: getComputedStyle(rightEl).backgroundColor,
    other: getComputedStyle(otherEl).backgroundColor,
  };
}

export function drawPose(canvas, pose, colors) {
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

  for (let i = 0; i < pose.keypoints.length; i += 1) {
    const [x, y, conf] = pose.keypoints[i];
    const color = LEFT_JOINTS.has(i)
      ? colors.left
      : RIGHT_JOINTS.has(i)
        ? colors.right
        : colors.other;
    const radius = LEFT_JOINTS.has(i) || RIGHT_JOINTS.has(i) ? 6 : 4.5;
    ctx.beginPath();
    ctx.arc(x, y, radius, 0, Math.PI * 2);
    if (conf >= CONF_THRESHOLD) {
      ctx.fillStyle = color;
      ctx.fill();
    } else {
      ctx.strokeStyle = color;
      ctx.lineWidth = 2.2;
      ctx.stroke();
    }
  }
}

export function packetIntegrity(stats) {
  const denom = stats ? stats.frames + stats.missing_frames : 0;
  return denom > 0 ? `${((stats.frames / denom) * 100).toFixed(1)}%` : "—";
}
