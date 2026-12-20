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
  const BOUNDARY_LABELS = ["起点", "分界1", "分界2", "分界3", "分界4", "分界5", "分界6", "分界7", "终点"];
  const HANDLE_LABELS = ["灯带起点", "分界 1", "分界 2", "分界 3", "分界 4", "分界 5", "分界 6", "分界 7", "灯带终点"];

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

  // 浏览器原型用 0–95% 演示“末尾留空 5%”；真实应用先按默认 0–100% 占位，读取设置后立即替换。
  const initialBounds = isTauri ? evenBounds(100) : evenBounds(95);
  const state = {
    bounds: [...initialBounds],
    saved: [...initialBounds],
    activeBoundary: 8,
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
      svg.appendChild(
        svgEl("line", {
          x1: a.x.toFixed(1),
          y1: a.y.toFixed(1),
          x2: b.x.toFixed(1),
          y2: b.y.toFixed(1),
          stroke: index === state.activeBoundary ? "#ffffff" : "rgba(255,255,255,0.86)",
          "stroke-width": index === state.activeBoundary ? 3 : 2,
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

  /* ---------- 标尺、手柄、数值框 ---------- */

  const handlesEl = $("#rulerHandles");
  const handleEls = [];
  const bubbles = [];
  const inputEls = [];

  function createHandles() {
    for (let i = 0; i <= 8; i += 1) {
      const handle = document.createElement("button");
      handle.type = "button";
      handle.className = "handle";
      handle.dataset.boundary = String(i);
      handle.setAttribute("role", "slider");
      handle.setAttribute("aria-label", HANDLE_LABELS[i]);
      handle.setAttribute("aria-orientation", "horizontal");
      handle.setAttribute("aria-valuemin", "0");
      handle.setAttribute("aria-valuemax", String(RULER_MAX));
      handle.addEventListener("pointerdown", (event) => startDrag(event, i));
      handle.addEventListener("focus", () => {
        state.activeBoundary = i;
        state.selectedSegment = Math.min(i, 7);
        renderAll();
      });
      handle.addEventListener("keydown", (event) => handleKeydown(event, i));
      handlesEl.appendChild(handle);
      handleEls.push(handle);
    }
    const bubble = document.createElement("div");
    bubble.className = "handle-value";
    bubble.hidden = true;
    handlesEl.appendChild(bubble);
    bubbles.push(bubble);
  }

  function createInputs() {
    const grid = $("#boundaryGrid");
    for (let i = 0; i <= 8; i += 1) {
      const field = document.createElement("label");
      field.className = "bd-field";
      field.dataset.boundary = String(i);
      field.innerHTML = `<span class="bd-label">${BOUNDARY_LABELS[i]}</span><span class="bd-input-wrap"><input type="number" inputmode="decimal" step="0.5" min="0" max="${RULER_MAX}" value="0.0" aria-label="${HANDLE_LABELS[i]}（百分比）"><span class="bd-unit">%</span></span>`;
      const input = field.querySelector("input");
      inputEls.push(input);
      field.addEventListener("click", () => {
        state.activeBoundary = i;
        state.selectedSegment = Math.min(i, 7);
        renderAll();
      });
      input.addEventListener("focus", () => {
        state.activeBoundary = i;
        state.selectedSegment = Math.min(i, 7);
        renderAll();
        input.select();
      });
      input.addEventListener("input", () => {
        const raw = input.value.trim();
        const value = Number(raw);
        const min = i === 0 ? 0 : state.bounds[i - 1] + 0.1;
        const max = i === 8 ? RULER_MAX : state.bounds[i + 1] - 0.1;
        if (raw === "" || !Number.isFinite(value) || value < min - 0.0001 || value > max + 0.0001) {
          field.classList.add("is-invalid");
          return;
        }
        field.classList.remove("is-invalid");
        state.bounds[i] = round1(value);
        appState.dirty = true;
        renderAll();
        schedulePreview();
      });
      input.addEventListener("blur", () => {
        field.classList.remove("is-invalid");
        input.value = fmt(state.bounds[i]);
      });
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter") input.blur();
      });
      grid.appendChild(field);
    }
  }

  function clampBoundary(index, value) {
    const min = index === 0 ? 0 : state.bounds[index - 1] + 0.1;
    const max = index === 8 ? RULER_MAX : state.bounds[index + 1] - 0.1;
    return round1(Math.min(max, Math.max(min, value)));
  }

  function setBoundary(index, value) {
    const next = clampBoundary(index, value);
    if (Math.abs(next - state.bounds[index]) > 0.001) {
      state.bounds[index] = next;
      appState.dirty = true;
      schedulePreview();
    }
  }

  function handleKeydown(event, index) {
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      const step = event.altKey ? 5 : event.shiftKey ? 0.1 : 0.5;
      const dir = event.key === "ArrowLeft" ? -1 : 1;
      state.activeBoundary = index;
      state.selectedSegment = Math.min(index, 7);
      setBoundary(index, state.bounds[index] + dir * step);
      renderAll();
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      const next = Math.min(8, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)));
      handleEls[next].focus();
    }
  }

  function startDrag(event, index) {
    if (event.button !== undefined && event.button !== 0) return;
    event.preventDefault();
    const track = $("#rulerTrack");
    const rect = track.getBoundingClientRect();
    state.activeBoundary = index;
    state.selectedSegment = Math.min(index, 7);
    state.dragging = { index, rect };
    document.body.classList.add("is-dragging");
    renderAll();

    const onMove = (moveEvent) => {
      if (!state.dragging) return;
      const raw = ((moveEvent.clientX - state.dragging.rect.left) / state.dragging.rect.width) * RULER_MAX;
      const step = moveEvent.altKey ? 5 : moveEvent.shiftKey ? 0.1 : 0.5;
      const snapped = Math.round(raw / step) * step;
      setBoundary(index, snapped);
      renderAll();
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

  function renderInputs() {
    inputEls.forEach((input, index) => {
      const field = input.closest(".bd-field");
      if (document.activeElement !== input) input.value = fmt(state.bounds[index]);
      field.classList.toggle("is-active", index === state.activeBoundary);
      field.classList.toggle(
        "is-edge-of-selected",
        index === state.selectedSegment || index === state.selectedSegment + 1
      );
    });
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
        state.activeBoundary = i;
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
      handle.classList.toggle("is-active", index === state.activeBoundary);
      handle.setAttribute("aria-valuenow", fmt(state.bounds[index]));
      handle.setAttribute("aria-valuetext", `${fmt(state.bounds[index])}%`);
    });

    const bubble = bubbles[0];
    bubble.hidden = false;
    bubble.style.left = `${(state.bounds[state.activeBoundary] / RULER_MAX) * 100}%`;
    bubble.textContent = `${fmt(state.bounds[state.activeBoundary])}%`;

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
    const end = state.bounds[8];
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
    if (span <= 0.05) selected += " · 未启用";
    $("#selectedInfo").textContent = selected;

    renderInputs();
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

  function setBounds(nextBounds, activeBoundary = 8, selectedSegment = 7) {
    state.bounds = nextBounds.map((value) => round1(Math.min(RULER_MAX, Math.max(0, value))));
    state.activeBoundary = activeBoundary;
    state.selectedSegment = selectedSegment;
    appState.dirty = true;
    renderAll();
    schedulePreview();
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

      // 先读设置，校准窗口一出现就显示当前分段，不等设备发现。
      try {
        const settings = await invoke("get_settings");
        if (settings && settings.strip_boundaries) {
          const loaded = normalizeBoundaries(settings.strip_boundaries);
          state.bounds = [...loaded];
          state.saved = [...loaded];
          appState.brightness = Number(settings.brightness) || 80;
          appState.saturation = Number(settings.saturation) || 120;
          appState.dirty = false;
          renderAll();
        }
      } catch (_) {}

      const init = await invoke("calibration_begin");
      const saved = normalizeBoundaries(init && init.boundaries);
      state.saved = [...saved];
      if (!appState.dirty) {
        state.bounds = [...saved];
        renderAll();
      }
      if (init && Number.isFinite(Number(init.brightness))) appState.brightness = Number(init.brightness);
      if (init && Number.isFinite(Number(init.saturation))) appState.saturation = Number(init.saturation);
      appState.ready = true;
      appState.lastSentKey = boundsKey(state.bounds);
      appState.previewStarted = !!(init && init.preview_started);
      if (init && init.preview_error) {
        appState.previewFailed = true;
        setLiveLabel("未连接实时预览 · 仅界面调整", "warn");
        showToast(`未开启实时预览：${init.preview_error}`);
      } else {
        setLiveLabel("实时预览中", "ok");
      }
      if (appState.dirty) schedulePreview();
    } catch (error) {
      appState.ready = true;
      appState.previewFailed = true;
      setLiveLabel("实时预览未连接 · 仅界面调整", "warn");
      showToast(`连接校准预览失败：${errText(error)}`);
    }
  }

  $("#presetEven").addEventListener("click", () => {
    setBounds(evenBounds(100), 8, 7);
    showToast("已均分为 8 段（0%–100%）");
  });

  $("#preset95").addEventListener("click", () => {
    setBounds(evenBounds(95), 8, 7);
    showToast("已均分为 8 段（0%–95%，末尾留空 5%）");
  });

  $("#presetReset").addEventListener("click", () => {
    setBounds(evenBounds(100), 8, 7);
    showToast("已恢复默认分段（0%–100%）");
  });

  $("#presetReverse").addEventListener("click", () => {
    const start = state.bounds[0];
    const end = state.bounds[8];
    const mirrored = state.bounds
      .slice()
      .reverse()
      .map((value) => round1(start + end - value));
    const changed = mirrored.some((value, index) => Math.abs(value - state.bounds[index]) > 0.05);
    setBounds(mirrored, state.activeBoundary, state.selectedSegment);
    showToast(
      changed
        ? "已反转灯带顺序：段 1 ↔ 段 8 对应屏幕区域互换"
        : "当前各段位置对称，反转后位置不变；先把某段拖成不等分再试"
    );
  });

  $("#btnDone").addEventListener("click", async () => {
    if (isTauri) {
      await finishCalibration("commit");
      return;
    }
    state.saved = [...state.bounds];
    showToast(`已保存分段：${fmt(state.bounds[0])}% → ${fmt(state.bounds[8])}%（原型演示）`);
  });

  $("#btnCancel").addEventListener("click", async () => {
    if (isTauri) {
      await finishCalibration("cancel");
      return;
    }
    const saved = [...state.saved];
    setBounds(saved, 8, 7);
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
  createInputs();
  createHandles();
  renderAll();
  if (isTauri) initTauri();
})();
