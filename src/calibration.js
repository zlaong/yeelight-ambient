(() => {
  "use strict";

  const $ = (selector, root = document) => root.querySelector(selector);
  const native = window.__TAURI__ || null;
  const isTauri = !!(native && native.core && typeof native.core.invoke === "function");
  const invoke = isTauri ? native.core.invoke : null;
  const listen =
    isTauri && native.event && typeof native.event.listen === "function" ? native.event.listen : null;
  const SVG_NS = "http://www.w3.org/2000/svg";
  const RULER_MAX = 120;
  const MIN_END = 10;

  // 8 段校准色：亮一段、黑一段。奇数段用红/黄/绿/紫四个差距很大的纯色，偶数段熄灭当分隔。
  const SEGMENT_COLORS = [
    { hex: "#FF3B30", name: "红", text: "#FFFFFF", lit: true },
    { hex: "#000000", name: "熄灭", text: "#C7CEDD", lit: false },
    { hex: "#FFE600", name: "黄", text: "#1A1600", lit: true },
    { hex: "#000000", name: "熄灭", text: "#C7CEDD", lit: false },
    { hex: "#2EE65A", name: "绿", text: "#03210A", lit: true },
    { hex: "#000000", name: "熄灭", text: "#C7CEDD", lit: false },
    { hex: "#B14CFF", name: "紫", text: "#FFFFFF", lit: true },
    { hex: "#000000", name: "熄灭", text: "#C7CEDD", lit: false },
  ];

  const fmt = (value) => Number(value).toFixed(1);
  const round1 = (value) => Math.round(value * 10) / 10;
  const mod100 = (value) => ((value % 100) + 100) % 100;

  function evenBounds(end) {
    const values = [];
    for (let i = 0; i <= 8; i += 1) {
      values.push(i === 8 ? end : Math.round(((end * i) / 8) * 10) / 10);
    }
    return values;
  }

  function normalizeBoundaries(values) {
    if (!Array.isArray(values) || values.length !== 9) return evenBounds(100);
    const rounded = [];
    for (const value of values) {
      const n = Number(value);
      if (!Number.isFinite(n) || n < -0.001 || n > 120.001) return evenBounds(100);
      const r = round1(Math.min(120, Math.max(0, n)));
      if (rounded.length && r - rounded[rounded.length - 1] < 0.099) return evenBounds(100);
      rounded.push(r);
    }
    return rounded;
  }

  function boundsKey(bounds) {
    return bounds.map(round1).join(",");
  }

  function errText(error) {
    if (!error) return "未知错误";
    if (typeof error === "string") return error;
    if (error.message) return error.message;
    try {
      return JSON.stringify(error);
    } catch (_) {
      return String(error);
    }
  }

  function hexToRgb(hex) {
    const clean = hex.replace("#", "");
    return [
      parseInt(clean.slice(0, 2), 16),
      parseInt(clean.slice(2, 4), 16),
      parseInt(clean.slice(4, 6), 16),
    ];
  }

  function rgbCss(color) {
    return `rgb(${Math.round(color[0])} ${Math.round(color[1])} ${Math.round(color[2])})`;
  }

  // 灯带物理上均分 8 段，软件只需要决定“灯带终点”铺到屏幕周长的哪里；中间 7 段自动均分。
  // 浏览器原型用 0–95% 演示“末尾留空 5%”；真实应用先按默认 100% 占位，读取设置后立即替换。
  const initialEnd = isTauri ? 100 : 95;
  const state = {
    end: initialEnd,
    bounds: evenBounds(initialEnd),
    savedEnd: initialEnd,
    selectedSegment: 7,
    dragging: null,
  };

  const appState = {
    ready: !isTauri,
    dirty: false,
    finishing: false,
    previewFailed: false,
    previewStarted: false,
    lastSentKey: "",
    previewTimer: 0,
    brightness: 80,
    saturation: 120,
  };

  /* ---------- 周长坐标（0% 左上角，顺时针） ---------- */

  const view = { w: 0, h: 0, band: 0, breakpoints: [] };

  function computeBand() {
    const w = Math.max(1, window.innerWidth);
    const h = Math.max(1, window.innerHeight);
    const band = Math.max(46, Math.min(128, Math.min(w, h) * 0.11));
    view.w = w;
    view.h = h;
    view.band = band;
    document.documentElement.style.setProperty("--band", `${band}px`);
  }

  function topEdgePct() {
    return (view.w / (2 * (view.w + view.h))) * 100;
  }

  function setupBandGeometry() {
    computeBand();
    const { w, h, band } = view;
    const pTop = topEdgePct();
    const pRight = 50;
    const pBottom = pRight + pTop;

    $("#cornerTL").textContent = "左上 · 0% / 100%";
    $("#cornerTR").textContent = `右上 · ${fmt(pTop)}%`;
    $("#cornerBR").textContent = `右下 · ${fmt(pRight)}%`;
    $("#cornerBL").textContent = `左下 · ${fmt(pBottom)}%`;

    // 每条边在四角有 band 宽的 45° 斜接区；把这些拐点加入多边形断点，色块边缘才够利落。
    const topInset = Math.min(0.5, band / w) * pTop;
    const rightInset = Math.min(0.5, band / h) * (pRight - pTop);
    const bottomInset = Math.min(0.5, band / w) * (pBottom - pRight);
    const leftInset = Math.min(0.5, band / h) * (100 - pBottom);
    const points = [
      0,
      topInset,
      pTop - topInset,
      pTop,
      pTop + rightInset,
      pRight - rightInset,
      pRight,
      pRight + bottomInset,
      pBottom - bottomInset,
      pBottom,
      pBottom + leftInset,
      100 - leftInset,
      100,
    ];
    view.breakpoints = [...new Set(points.map((value) => Math.max(0, Math.min(100, value))))].sort(
      (a, b) => a - b
    );
  }

  // 沿外圈按周长百分比取点，再向内缩进 depth；靠近四角时自动收窄成 45° 斜接。
  function bandPoint(pct, depth) {
    const { w, h } = view;
    const total = 2 * (w + h);
    const d = (mod100(pct) / 100) * total;
    if (d <= w) {
      const t = Math.min(d, w);
      return { x: t, y: Math.min(depth, t, w - t) };
    }
    if (d <= w + h) {
      const t = Math.min(d - w, h);
      return { x: w - Math.min(depth, t, h - t), y: t };
    }
    if (d <= 2 * w + h) {
      const t = Math.min(d - w - h, w);
      return { x: w - t, y: h - Math.min(depth, t, w - t) };
    }
    const t = Math.min(d - 2 * w - h, h);
    return { x: Math.min(depth, t, h - t), y: h - t };
  }

  // 分界刻度：从外圈垂直向内画，四角沿 45° 斜接收口。
  function bandTickPoint(pct, depth) {
    const { w, h, band } = view;
    const total = 2 * (w + h);
    const d = (mod100(pct) / 100) * total;
    const dep = Math.min(depth, band);
    const eps = 0.001;

    if (d <= w + eps) {
      const t = Math.min(d, w);
      const corner = Math.min(t, w - t);
      if (corner <= eps) return t <= eps ? { x: dep, y: dep } : { x: w - dep, y: dep };
      return { x: t, y: Math.min(dep, corner) };
    }
    if (d <= w + h + eps) {
      const t = Math.min(d - w, h);
      const corner = Math.min(t, h - t);
      if (corner <= eps) return t <= eps ? { x: w - dep, y: dep } : { x: w - dep, y: h - dep };
      return { x: w - Math.min(dep, corner), y: t };
    }
    if (d <= 2 * w + h + eps) {
      const t = Math.min(d - w - h, w);
      const corner = Math.min(t, w - t);
      if (corner <= eps) return t <= eps ? { x: w - dep, y: h - dep } : { x: dep, y: h - dep };
      return { x: w - t, y: h - Math.min(dep, corner) };
    }
    const t = Math.min(d - 2 * w - h, h);
    const corner = Math.min(t, h - t);
    if (corner <= eps) return { x: dep, y: h - dep };
    return { x: Math.min(dep, corner), y: h - t };
  }

  // 用于未覆盖文字和段落编号圆点：确保图标始终落在彩带内部。
  function perimeterPoint(pct, inset) {
    const { w, h } = view;
    const total = 2 * (w + h);
    const d = (mod100(pct) / 100) * total;
    const innerW = Math.max(1, w - 2 * inset);
    const innerH = Math.max(1, h - 2 * inset);
    if (d <= w) {
      return { x: inset + (d / w) * innerW, y: inset };
    }
    if (d <= w + h) {
      return { x: w - inset, y: inset + ((d - w) / h) * innerH };
    }
    if (d <= 2 * w + h) {
      return { x: w - inset - ((d - w - h) / w) * innerW, y: h - inset };
    }
    return { x: inset, y: h - inset - ((d - 2 * w - h) / h) * innerH };
  }

  function svgEl(tag, attrs) {
    const element = document.createElementNS(SVG_NS, tag);
    Object.entries(attrs).forEach(([key, value]) => element.setAttribute(key, String(value)));
    return element;
  }

  /* ---------- 纯色色块路径 ---------- */

  function piecePoints(startPct, endPct) {
    const points = [startPct, endPct];
    for (const point of view.breakpoints) {
      if (point > startPct + 0.001 && point < endPct - 0.001) points.push(point);
    }
    points.sort((a, b) => a - b);
    return points.filter((value, index) => index === 0 || Math.abs(value - points[index - 1]) > 0.001);
  }

  function piecePath(startPct, endPct) {
    const points = piecePoints(startPct, endPct);
    const outer = points.map((pct) => bandPoint(pct, 0));
    const inner = points.map((pct) => bandPoint(pct, view.band));
    const parts = [];
    outer.forEach((point, index) => {
      parts.push(`${index === 0 ? "M" : "L"}${point.x.toFixed(1)} ${point.y.toFixed(1)}`);
    });
    for (let i = inner.length - 1; i >= 0; i -= 1) {
      parts.push(`L${inner[i].x.toFixed(1)} ${inner[i].y.toFixed(1)}`);
    }
    parts.push("Z");
    return parts.join(" ");
  }

  // 转成 mod100 的若干段；终点超过 100% 时绕回左上角继续画。
  function bandPiecePaths(startPct, endPct) {
    const span = endPct - startPct;
    if (span <= 0.05) return [];
    if (span >= 100 - 0.05) return [piecePath(0, 100)];

    const pieces = [];
    let cursor = startPct;
    while (cursor < endPct - 0.001) {
      let pieceEnd = Math.min(endPct, cursor + 100);
      if (Math.floor(cursor / 100) !== Math.floor((pieceEnd - 0.0001) / 100)) {
        pieceEnd = (Math.floor(cursor / 100) + 1) * 100;
      }
      const a = mod100(cursor);
      const b = a + (pieceEnd - cursor);
      if (b <= 100 + 0.001) {
        pieces.push(piecePath(a, Math.min(100, b)));
      } else {
        pieces.push(piecePath(a, 100));
        pieces.push(piecePath(0, b - 100));
      }
      cursor = pieceEnd;
    }
    return pieces;
  }

  /* ---------- 覆盖/留空计算 ---------- */

  function computeGaps(bounds) {
    const intervals = [];
    for (let i = 0; i < bounds.length - 1; i += 1) {
      const start = bounds[i];
      const span = bounds[i + 1] - start;
      if (span <= 0.05) continue;
      if (span >= 100) return [];
      const startMod = mod100(start);
      const endMod = startMod + span;
      if (endMod <= 100) {
        intervals.push([startMod, endMod]);
      } else {
        intervals.push([startMod, 100]);
        intervals.push([0, endMod - 100]);
      }
    }
    intervals.sort((a, b) => a[0] - b[0]);
    const merged = [];
    for (const interval of intervals) {
      const last = merged[merged.length - 1];
      if (last && interval[0] <= last[1] + 0.001) {
        last[1] = Math.max(last[1], interval[1]);
      } else {
        merged.push([...interval]);
      }
    }
    const gaps = [];
    let cursor = 0;
    for (const [start, end] of merged) {
      if (start - cursor > 0.05) gaps.push([cursor, start]);
      cursor = Math.max(cursor, end);
    }
    if (100 - cursor > 0.05) gaps.push([cursor, 100]);
    return gaps;
  }

  /* ---------- 四周色带 ---------- */

  function renderBandOverlay() {
    const svg = $("#bandOverlay");
    const { w, h, band } = view;
    svg.setAttribute("viewBox", `0 0 ${w} ${h}`);
    svg.innerHTML = "";

    const defs = svgEl("defs", {});
    const pattern = svgEl("pattern", {
      id: "gapHatch",
      width: 12,
      height: 12,
      patternUnits: "userSpaceOnUse",
      patternTransform: "rotate(45)",
    });
    pattern.appendChild(svgEl("rect", { width: 12, height: 12, fill: "#090d14" }));
    pattern.appendChild(
      svgEl("line", {
        x1: 0,
        y1: 0,
        x2: 0,
        y2: 12,
        stroke: "rgba(255,255,255,0.16)",
        "stroke-width": 4,
      })
    );
    defs.appendChild(pattern);
    svg.appendChild(defs);

    const ring = bandPiecePaths(0, 100)[0];
    svg.appendChild(
      svgEl("path", {
        d: ring,
        fill: "url(#gapHatch)",
        stroke: "rgba(255,255,255,0.1)",
        "stroke-width": 1,
      })
    );

    // 奇数段固定亮色、偶数段熄灭；分界处直接切换，不画渐变。
    for (let i = 0; i < 8; i += 1) {
      const start = state.bounds[i];
      const end = state.bounds[i + 1];
      const selected = i === state.selectedSegment;
      const palette = SEGMENT_COLORS[i];
      bandPiecePaths(start, end).forEach((d) => {
        svg.appendChild(
          svgEl("path", {
            d,
            fill: palette.lit ? palette.hex : "#000000",
            stroke: selected
              ? "rgba(255,255,255,0.92)"
              : palette.lit
                ? "rgba(0,0,0,0.2)"
                : "rgba(255,255,255,0.24)",
            "stroke-width": selected ? 1.6 : palette.lit ? 0.8 : 1,
          })
        );
      });
    }

    const gaps = computeGaps(state.bounds);
    for (const [start, end] of gaps) {
      const mid = (start + end) / 2;
      const point = perimeterPoint(mid, band * 0.5);
      const label = svgEl("text", {
        x: point.x.toFixed(1),
        y: (point.y + 4).toFixed(1),
        "text-anchor": "middle",
        fill: "rgba(255,255,255,0.86)",
        stroke: "rgba(4,7,12,0.85)",
        "stroke-width": 4,
        "paint-order": "stroke",
        "font-size": "11",
        "font-weight": "600",
      });
      label.textContent = `未覆盖 ${fmt(end - start)}%`;
      svg.appendChild(label);
    }

    const tickOuter = Math.max(4, band * 0.08);
    const tickInner = band - tickOuter;
    state.bounds.forEach((value, index) => {
      const pct = mod100(value);
      const a = bandTickPoint(pct, tickOuter);
      const b = bandTickPoint(pct, tickInner);
      const isEnd = index === 8;
      svg.appendChild(
        svgEl("line", {
          x1: a.x.toFixed(1),
          y1: a.y.toFixed(1),
          x2: b.x.toFixed(1),
          y2: b.y.toFixed(1),
          stroke: isEnd ? "#ffffff" : "rgba(255,255,255,0.78)",
          "stroke-width": isEnd ? 3 : 2,
          "stroke-linecap": "round",
        })
      );
    });

    for (let i = 0; i < state.bounds.length - 1; i += 1) {
      const start = state.bounds[i];
      const end = state.bounds[i + 1];
      if (end - start <= 0.05) continue;
      const mid = (start + end) / 2;
      const point = perimeterPoint(mid, band * 0.5);
      const active = i === state.selectedSegment;
      svg.appendChild(
        svgEl("circle", {
          cx: point.x.toFixed(1),
          cy: point.y.toFixed(1),
          r: active ? 17 : 14,
          fill: "rgba(5,8,14,0.82)",
          stroke: active ? "#ffffff" : "rgba(255,255,255,0.62)",
          "stroke-width": active ? 2.5 : 1.2,
        })
      );
      const text = svgEl("text", {
        x: point.x.toFixed(1),
        y: (point.y + 4.5).toFixed(1),
        "text-anchor": "middle",
        fill: "#ffffff",
        "font-size": active ? "13.5" : "12.5",
        "font-weight": "700",
      });
      text.textContent = `${i + 1}`;
      svg.appendChild(text);
    }
  }

  /* ---------- 标尺、终点手柄、终点数值 ---------- */

  const handlesEl = $("#rulerHandles");
  const handleEls = [];
  const bubbles = [];
  let endInput = null;

  function createHandles() {
    for (let i = 0; i <= 8; i += 1) {
      if (i === 8) {
        const handle = document.createElement("button");
        handle.type = "button";
        handle.className = "handle handle-end";
        handle.dataset.boundary = "8";
        handle.setAttribute("role", "slider");
        handle.setAttribute("aria-label", "灯带终点");
        handle.setAttribute("aria-orientation", "horizontal");
        handle.setAttribute("aria-valuemin", String(MIN_END));
        handle.setAttribute("aria-valuemax", String(RULER_MAX));
        handle.addEventListener("pointerdown", (event) => startDrag(event));
        handle.addEventListener("keydown", handleKeydown);
        handlesEl.appendChild(handle);
        handleEls.push(handle);
      } else {
        const mark = document.createElement("span");
        mark.className = `handle is-locked${i === 0 ? " is-start" : ""}`;
        mark.dataset.boundary = String(i);
        mark.setAttribute("aria-hidden", "true");
        handlesEl.appendChild(mark);
        handleEls.push(mark);
      }
    }
    const bubble = document.createElement("div");
    bubble.className = "handle-value";
    handlesEl.appendChild(bubble);
    bubbles.push(bubble);
  }

  function createEndpointInput() {
    endInput = $("#endpointInput");
    const field = $("#endpointField");
    if (!endInput || !field) return;
    endInput.addEventListener("input", () => {
      const raw = endInput.value.trim();
      const value = Number(raw);
      if (
        raw === "" ||
        !Number.isFinite(value) ||
        value < MIN_END - 0.0001 ||
        value > RULER_MAX + 0.0001
      ) {
        field.classList.add("is-invalid");
        return;
      }
      field.classList.remove("is-invalid");
      setEnd(value);
    });
    endInput.addEventListener("focus", () => {
      endInput.select();
    });
    endInput.addEventListener("blur", () => {
      field.classList.remove("is-invalid");
      endInput.value = fmt(state.end);
    });
    endInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter") endInput.blur();
    });
  }

  function clampEnd(value) {
    return round1(Math.min(RULER_MAX, Math.max(MIN_END, value)));
  }

  function setEnd(value, markDirty = true) {
    const next = clampEnd(value);
    if (Math.abs(next - state.end) < 0.001) return;
    state.end = next;
    state.bounds = evenBounds(next);
    if (markDirty) appState.dirty = true;
    renderAll();
    schedulePreview();
  }

  function handleKeydown(event) {
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      const step = event.altKey ? 5 : event.shiftKey ? 0.1 : 0.5;
      const dir = event.key === "ArrowLeft" ? -1 : 1;
      setEnd(state.end + dir * step);
    } else if (event.key === "Home") {
      event.preventDefault();
      setEnd(100);
    } else if (event.key === "End") {
      event.preventDefault();
      setEnd(RULER_MAX);
    }
  }

  function startDrag(event) {
    if (event.button !== undefined && event.button !== 0) return;
    event.preventDefault();
    const track = $("#rulerTrack");
    const rect = track.getBoundingClientRect();
    state.dragging = { rect };
    document.body.classList.add("is-dragging");
    renderAll();

    const onMove = (moveEvent) => {
      if (!state.dragging) return;
      const raw = ((moveEvent.clientX - state.dragging.rect.left) / state.dragging.rect.width) * RULER_MAX;
      const step = moveEvent.altKey ? 5 : moveEvent.shiftKey ? 0.1 : 0.5;
      const snapped = Math.round(raw / step) * step;
      setEnd(snapped);
    };
    const onUp = () => {
      state.dragging = null;
      document.body.classList.remove("is-dragging");
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  }

  function renderEndpointControls() {
    if (endInput && document.activeElement !== endInput) endInput.value = fmt(state.end);
    const hint = $("#endpointHint");
    if (hint) {
      const span = state.end / 8;
      hint.textContent = `中间 7 段自动均分 · 每段 ${fmt(span)}% · 总覆盖 0.0% → ${fmt(state.end)}%`;
    }
  }

  function renderRuler() {
    const segmentsEl = $("#rulerSegments");
    segmentsEl.innerHTML = "";

    for (let i = 0; i < state.bounds.length - 1; i += 1) {
      const start = state.bounds[i];
      const end = state.bounds[i + 1];
      if (end - start <= 0.05) continue;
      if (end <= 0 || start >= RULER_MAX) continue;
      const visibleStart = Math.max(0, start);
      const visibleEnd = Math.min(RULER_MAX, end);
      if (visibleEnd - visibleStart <= 0.05) continue;
      const block = document.createElement("div");
      const span = end - start;
      const palette = SEGMENT_COLORS[i];
      block.className = `seg-block${i === state.selectedSegment ? " is-selected" : ""}${palette.lit ? "" : " is-off"}`;
      block.dataset.segment = String(i);
      block.style.left = `${(visibleStart / RULER_MAX) * 100}%`;
      block.style.width = `${((visibleEnd - visibleStart) / RULER_MAX) * 100}%`;
      block.style.background = palette.lit ? palette.hex : "#000000";
      block.title = `段 ${i + 1}（${palette.name}）：${fmt(start)}% → ${fmt(end)}%（跨度 ${fmt(span)}%）`;
      block.innerHTML = `<span>${i + 1}</span>`;
      block.addEventListener("click", () => {
        state.selectedSegment = i;
        renderAll();
      });
      segmentsEl.appendChild(block);
    }

    for (const [start, end] of computeGaps(state.bounds)) {
      const gap = document.createElement("div");
      gap.className = "seg-gap";
      gap.style.left = `${(Math.max(0, start) / RULER_MAX) * 100}%`;
      gap.style.width = `${((Math.min(100, end) - Math.max(0, start)) / RULER_MAX) * 100}%`;
      if (((end - start) / RULER_MAX) * 100 >= 5) gap.textContent = `未覆盖 ${fmt(end - start)}%`;
      segmentsEl.appendChild(gap);
    }

    const wrapZone = $("#rulerWrapZone");
    wrapZone.hidden = false;
    wrapZone.style.left = `${(100 / RULER_MAX) * 100}%`;
    wrapZone.style.width = `${((RULER_MAX - 100) / RULER_MAX) * 100}%`;
    wrapZone.textContent = "绕回区";

    $("#ruler100Line").style.left = `${(100 / RULER_MAX) * 100}%`;

    handleEls.forEach((handle, index) => {
      const leftPercent = (state.bounds[index] / RULER_MAX) * 100;
      handle.style.left = `${leftPercent}%`;
      if (index === 8) {
        handle.classList.toggle("is-active", !!state.dragging);
        handle.setAttribute("aria-valuenow", fmt(state.end));
        handle.setAttribute("aria-valuetext", `${fmt(state.end)}%`);
      }
    });

    const bubble = bubbles[0];
    bubble.style.left = `${(state.end / RULER_MAX) * 100}%`;
    bubble.textContent = `${fmt(state.end)}%`;

    const ticksEl = $("#rulerTicks");
    ticksEl.innerHTML = "";
    const tickValues = [0, 25, 50, 75, 100, RULER_MAX];
    tickValues.forEach((value, index) => {
      const tick = document.createElement("span");
      tick.className = "axis-tick";
      if (index === 0) tick.classList.add("is-edge");
      if (index === tickValues.length - 1) tick.classList.add("is-edge-end");
      if (value === 100) tick.classList.add("is-hundred");
      tick.style.left = `${(value / RULER_MAX) * 100}%`;
      tick.textContent = value === 100 ? "100% · 回到左上" : `${value}%`;
      ticksEl.appendChild(tick);
    });
  }

  /* ---------- 文字说明与固定色预览 ---------- */

  function renderInfo() {
    const start = state.bounds[0];
    const end = state.end;
    const gaps = computeGaps(state.bounds);
    let coverage = `灯带覆盖 ${fmt(start)}% → ${fmt(end)}%`;
    if (gaps.length > 0) {
      coverage += ` · 未覆盖 ${gaps
        .map(([gapStart, gapEnd]) => `${fmt(gapStart)}%–${fmt(gapEnd)}%`)
        .join("、")}`;
    } else if (end > 100) {
      coverage += ` · 绕回 ${fmt(end - 100)}%`;
    }
    $("#coverageInfo").textContent = coverage;

    const index = state.selectedSegment;
    const segStart = state.bounds[index];
    const segEnd = state.bounds[index + 1];
    const span = Math.max(0, segEnd - segStart);
    const palette = SEGMENT_COLORS[index];
    let selected = `当前选中：段 ${index + 1}（${palette.name} ${palette.hex}） · ${fmt(segStart)}% → ${fmt(segEnd)}%（跨度 ${fmt(span)}%）`;
    if (span > 0.05 && segEnd > 100) selected += " · 绕回";
    $("#selectedInfo").textContent = selected;

    renderEndpointControls();
  }

  function renderPreview() {
    const strip = $("#previewStrip");
    strip.innerHTML = "";
    const colors = [];
    for (let i = 0; i < 8; i += 1) {
      const palette = SEGMENT_COLORS[i];
      colors.push(hexToRgb(palette.hex));
      const swatch = document.createElement("i");
      swatch.classList.toggle("is-off", !palette.lit);
      swatch.style.background = palette.lit ? palette.hex : "#000000";
      swatch.style.color = palette.text;
      swatch.textContent = String(i + 1);
      swatch.title = `段 ${i + 1}：${palette.name} ${palette.hex}`;
      strip.appendChild(swatch);
    }
    let r = 0;
    let g = 0;
    let b = 0;
    colors.forEach((color) => {
      r += color[0];
      g += color[1];
      b += color[2];
    });
    const count = Math.max(1, colors.length);
    $("#lampSwatch").style.background = rgbCss([r / count, g / count, b / count]);
  }

  function renderAll() {
    renderRuler();
    renderBandOverlay();
    renderInfo();
    renderPreview();
  }

  /* ---------- 轻提示与操作 ---------- */

  const toast = $("#calToast");
  let toastTimer = 0;

  function showToast(message) {
    toast.textContent = message;
    toast.classList.add("is-visible");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove("is-visible"), 2200);
  }

  function applyLoadedEnd(value, { markDirty = false } = {}) {
    const end = clampEnd(value);
    state.end = end;
    state.bounds = evenBounds(end);
    state.savedEnd = end;
    if (markDirty) appState.dirty = true;
    renderAll();
  }

  function setLiveLabel(text, tone = "ok") {
    const live = $("#calLive");
    const label = $("#calLiveText");
    if (label) label.textContent = text;
    if (live) live.classList.toggle("is-warn", tone === "warn");
  }

  function adjustPreviewColor(hex) {
    const clean = String(hex || "").replace("#", "");
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return [139, 124, 255];
    const r0 = parseInt(clean.slice(0, 2), 16);
    const g0 = parseInt(clean.slice(2, 4), 16);
    const b0 = parseInt(clean.slice(4, 6), 16);
    const gray = 0.299 * r0 + 0.587 * g0 + 0.114 * b0;
    const saturation = appState.saturation / 100;
    const scale = appState.brightness / 100;
    const convert = (value) =>
      Math.min(255, Math.max(0, Math.round((gray + (value - gray) * saturation) * scale)));
    return [convert(r0), convert(g0), convert(b0)];
  }

  function updateLampSwatch(payload) {
    const strip = payload && Array.isArray(payload.strip) ? payload.strip : [];
    if (!strip.length) return;
    const colors = strip.map(adjustPreviewColor);
    const count = colors.length || 1;
    const sum = [0, 0, 0];
    colors.forEach((color) => {
      sum[0] += color[0];
      sum[1] += color[1];
      sum[2] += color[2];
    });
    $("#lampSwatch").style.background = rgbCss([sum[0] / count, sum[1] / count, sum[2] / count]);
  }

  function schedulePreview() {
    if (!isTauri || !appState.ready || appState.finishing) return;
    const key = boundsKey(state.bounds);
    if (key === appState.lastSentKey && !appState.previewTimer) return;
    if (appState.previewTimer) return;
    appState.previewTimer = setTimeout(flushPreview, 70);
  }

  async function flushPreview() {
    appState.previewTimer = 0;
    if (!isTauri || !appState.ready || appState.finishing) return;
    const bounds = state.bounds.map(round1);
    const key = boundsKey(bounds);
    if (key === appState.lastSentKey) return;
    appState.lastSentKey = key;
    try {
      await invoke("calibration_preview", { boundaries: bounds });
      if (appState.previewFailed) {
        appState.previewFailed = false;
        setLiveLabel("实时预览中", "ok");
      }
    } catch (_) {
      if (!appState.previewFailed) {
        appState.previewFailed = true;
        setLiveLabel("未连接实时预览 · 仅界面调整", "warn");
      }
    }
    if (!appState.finishing && boundsKey(state.bounds) !== key) schedulePreview();
  }

  async function finishCalibration(action) {
    if (!isTauri) return false;
    if (appState.finishing) return true;
    appState.finishing = true;
    clearTimeout(appState.previewTimer);
    appState.previewTimer = 0;
    try {
      const payload =
        action === "commit"
          ? { action, boundaries: state.bounds.map(round1) }
          : { action, boundaries: null };
      await invoke("calibration_finish", payload);
      return true;
    } catch (error) {
      appState.finishing = false;
      showToast(
        action === "commit"
          ? `保存分段失败：${errText(error)}`
          : `取消校准失败：${errText(error)}`
      );
      return false;
    }
  }

  async function initTauri() {
    try {
      if (listen) {
        await listen("sync-preview", (event) => updateLampSwatch(event.payload));
        await listen("sync-status", (event) => {
          const status = event.payload || {};
          if (status.error) {
            setLiveLabel("实时预览出错 · 仅界面调整", "warn");
            showToast(`实时预览失败：${status.error}`);
          } else if (status.running && appState.ready) {
            setLiveLabel("实时预览中", "ok");
          }
        });
      }

      // 先读设置：只取灯带终点，中间 7 段按均分显示，不等设备发现。
      try {
        const settings = await invoke("get_settings");
        if (settings && settings.strip_boundaries) {
          const loaded = normalizeBoundaries(settings.strip_boundaries);
          appState.brightness = Number(settings.brightness) || 80;
          appState.saturation = Number(settings.saturation) || 120;
          appState.dirty = false;
          applyLoadedEnd(loaded[8]);
        }
      } catch (_) {}

      const init = await invoke("calibration_begin");
      const saved = normalizeBoundaries(init && init.boundaries);
      if (!appState.dirty) applyLoadedEnd(saved[8]);
      else state.savedEnd = clampEnd(saved[8]);
      if (init && Number.isFinite(Number(init.brightness))) appState.brightness = Number(init.brightness);
      if (init && Number.isFinite(Number(init.saturation))) appState.saturation = Number(init.saturation);
      appState.ready = true;
      // 旧版本可能存过手动调的中间边界；这里主动推送一次当前均分结果，保证预览和界面一致。
      appState.lastSentKey = "";
      appState.previewStarted = !!(init && init.preview_started);
      if (init && init.preview_error) {
        appState.previewFailed = true;
        setLiveLabel("未连接实时预览 · 仅界面调整", "warn");
        showToast(`未开启实时预览：${init.preview_error}`);
      } else {
        setLiveLabel("实时预览中", "ok");
      }
      schedulePreview();
    } catch (error) {
      appState.ready = true;
      appState.previewFailed = true;
      setLiveLabel("实时预览未连接 · 仅界面调整", "warn");
      showToast(`连接校准预览失败：${errText(error)}`);
    }
  }

  $("#presetEven").addEventListener("click", () => {
    setEnd(100);
    showToast("已均分为 8 段（0%–100%）");
  });

  $("#preset95").addEventListener("click", () => {
    setEnd(95);
    showToast("已均分为 8 段（0%–95%，末尾留空 5%）");
  });

  $("#preset105").addEventListener("click", () => {
    setEnd(105);
    showToast("已均分为 8 段（0%–105%，多绕左上 5%）");
  });

  $("#btnDone").addEventListener("click", async () => {
    if (isTauri) {
      await finishCalibration("commit");
      return;
    }
    state.savedEnd = state.end;
    showToast(`已保存均分分段：0.0% → ${fmt(state.end)}%（原型演示）`);
  });

  $("#btnCancel").addEventListener("click", async () => {
    if (isTauri) {
      await finishCalibration("cancel");
      return;
    }
    setEnd(state.savedEnd, false);
    appState.dirty = false;
    showToast("已取消未保存的修改（原型演示）");
  });

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      $("#btnDone").click();
    }
  });

  window.addEventListener("resize", () => {
    setupBandGeometry();
    renderBandOverlay();
  });

  /* ---------- 启动 ---------- */

  setupBandGeometry();
  createEndpointInput();
  createHandles();
  renderAll();
  if (isTauri) initTauri();
})();
