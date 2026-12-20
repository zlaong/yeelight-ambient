(() => {
  "use strict";

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

  const native = window.__TAURI__ || null;
  const isTauri = !!(native && native.core && typeof native.core.invoke === "function");
  const invoke = isTauri ? native.core.invoke : null;
  const listen = isTauri && native.event && typeof native.event.listen === "function" ? native.event.listen : null;

  function defaultStripBoundaries() {
    return [0, 12.5, 25, 37.5, 50, 62.5, 75, 87.5, 100];
  }

  function normalizeBoundaries(values) {
    const fallback = defaultStripBoundaries();
    if (!Array.isArray(values) || values.length !== 9) return fallback;
    const rounded = [];
    for (const value of values) {
      const n = Number(value);
      if (!Number.isFinite(n) || n < -0.001 || n > 120.001) return fallback;
      const r = Math.round(clamp(n, 0, 120) * 10) / 10;
      if (rounded.length && r - rounded[rounded.length - 1] < 0.099) return fallback;
      rounded.push(r);
    }
    return rounded;
  }

  function boundaryGaps(bounds) {
    const intervals = [];
    for (let i = 0; i < 8; i += 1) {
      const start = bounds[i];
      const span = bounds[i + 1] - start;
      if (span <= 0.05) continue;
      if (span >= 100) return [];
      const startMod = ((start % 100) + 100) % 100;
      const endMod = startMod + span;
      if (endMod <= 100) intervals.push([startMod, endMod]);
      else {
        intervals.push([startMod, 100]);
        intervals.push([0, endMod - 100]);
      }
    }
    intervals.sort((a, b) => a[0] - b[0]);
    const merged = [];
    for (const interval of intervals) {
      const last = merged[merged.length - 1];
      if (last && interval[0] <= last[1] + 0.001) last[1] = Math.max(last[1], interval[1]);
      else merged.push([...interval]);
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

  function summarizeBoundaries(bounds) {
    const start = num(bounds[0], 0);
    const end = num(bounds[8], 100);
    let text = `${start.toFixed(1)}% → ${end.toFixed(1)}% · 8 段`;
    const gaps = boundaryGaps(bounds);
    if (gaps.length) {
      text += ` · 未覆盖 ${gaps
        .map(([gapStart, gapEnd]) => `${gapStart.toFixed(1)}%–${gapEnd.toFixed(1)}%`)
        .join("、")}`;
    } else if (end > 100) {
      text += ` · 绕回 ${(end - 100).toFixed(1)}%`;
    }
    return text;
  }

  const defaults = {
    autostart: false,
    start_minimized: false,
    auto_game_mode: false,
    restore_on_stop: true,
    idle_low_fps: true,
    language: "简体中文",
    display_id: null,
    mode: "screen",
    strip_mapping: "segments",
    strip_enabled: true,
    strip_boundaries: defaultStripBoundaries(),
    lamp_mapping: "solid",
    lamp_enabled: true,
    brightness: 80,
    saturation: 120,
    smooth: 45,
    threshold: 8,
  };

  const app = {
    isTauri,
    devices: [],
    displays: [],
    deviceStates: {},
    settings: { ...defaults },
    config: null,
    sync: { running: false, fps: 0, error: null },
    preview: null,
    activeScene: null,
    scanning: false,
    busyStarting: false,
    configPushTimer: 0,
  };

  app.config = configFromSettings(defaults);

  /* ---------- 基础工具 ---------- */

  function clamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
  }

  function num(value, fallback) {
    const n = Number(value);
    return Number.isFinite(n) ? n : fallback;
  }

  function configFromSettings(settings) {
    return {
      display_id: settings.display_id == null ? null : Number(settings.display_id),
      mode: settings.mode === "game" ? "game" : "screen",
      strip_mapping: settings.strip_mapping === "solid" ? "solid" : "segments",
      strip_enabled: settings.strip_enabled !== false,
      strip_boundaries: normalizeBoundaries(settings.strip_boundaries),
      lamp_mapping: settings.lamp_mapping === "zones" ? "zones" : "solid",
      lamp_enabled: settings.lamp_enabled !== false,
      brightness: clamp(num(settings.brightness, 80), 10, 100),
      saturation: clamp(num(settings.saturation, 120), 80, 160),
      smooth: clamp(num(settings.smooth, 45), 0, 100),
      threshold: clamp(num(settings.threshold, 8), 0, 30),
    };
  }

  function syncConfigFromState() {
    return { ...app.config };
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

  function frontendLog(message) {
    if (!isTauri) return;
    invoke("frontend_log", { message }).catch(() => {});
  }

  function escapeHtml(text) {
    return String(text).replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch]));
  }

  function hexToRgba(hex, alpha) {
    const clean = String(hex || "").replace("#", "");
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return `rgba(139, 124, 255, ${alpha})`;
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
  }

  /* ---------- 轻提示 ---------- */

  const toast = $("#toast");
  let toastTimer = 0;

  function showToast(message, options = {}) {
    toast.textContent = message;
    toast.classList.toggle("is-error", !!options.error);
    toast.classList.add("is-visible");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove("is-visible"), options.error ? 4200 : 2400);
  }

  /* ---------- 页面切换 ---------- */

  const pages = {
    sync: { title: "屏幕同步", subtitle: "让两盏灯跟着屏幕画面变化，画面只在本机处理。" },
    scenes: { title: "场景预设", subtitle: "一键切换适合当前氛围的灯光方案。" },
    devices: { title: "设备", subtitle: "查看局域网里的 Yeelight 设备并单独控制。" },
    settings: { title: "设置", subtitle: "启动方式、按键和行为偏好。" },
  };

  $$(".nav-item").forEach((button) => {
    button.addEventListener("click", () => {
      const view = button.dataset.view;
      $$(".nav-item").forEach((item) => {
        const active = item === button;
        item.classList.toggle("is-active", active);
        if (active) item.setAttribute("aria-current", "page");
        else item.removeAttribute("aria-current");
      });
      $$(".view").forEach((panel) => {
        const active = panel.dataset.viewPanel === view;
        panel.hidden = !active;
        panel.classList.toggle("is-active", active);
      });
      const page = pages[view];
      if (page) {
        $("#pageTitle").textContent = page.title;
        $("#pageSubtitle").textContent = page.subtitle;
      }
      if (view === "devices" && isTauri) refreshDeviceStates();
    });
  });

  /* ---------- 滑块基础 ---------- */

  function paintRange(input) {
    const min = num(input.min, 0);
    const max = num(input.max, 100);
    const value = num(input.value, min);
    const percent = max === min ? 0 : ((value - min) / (max - min)) * 100;
    input.style.setProperty("--fill", `${percent}%`);
  }

  function updateOutput(input) {
    const output = $(`output[data-output-for="${input.id}"]`);
    if (output) output.textContent = input.value + (input.dataset.suffix || "");
  }

  function setRangeValue(id, value) {
    const input = $(`#${id}`);
    if (!input) return;
    const min = num(input.min, 0);
    const max = num(input.max, 100);
    input.value = String(clamp(num(value, min), min, max));
    paintRange(input);
    updateOutput(input);
  }

  /* ---------- 设备状态判断 ---------- */

  function getDevice(kind) {
    return app.devices.find((device) => device.kind === kind) || null;
  }

  function isDeviceOnline(kind) {
    const device = getDevice(kind);
    if (!device) return false;
    const state = app.deviceStates[kind];
    return state ? !!state.online : device.online !== false;
  }

  function onlineKinds() {
    return ["strip", "lamp"].filter((kind) => isDeviceOnline(kind));
  }

  /* ---------- 同步状态渲染 ---------- */

  function deviceLocked(kind) {
    if (!app.sync.running) return false;
    return kind === "strip" ? app.config.strip_enabled !== false : app.config.lamp_enabled !== false;
  }

  function updateDeviceControls() {
    const stripLocked = deviceLocked("strip");
    const lampLocked = deviceLocked("lamp");
    const stripOnline = isDeviceOnline("strip");
    const lampOnline = isDeviceOnline("lamp");

    const stripEnabled = $("#syncStripEnabled");
    if (stripEnabled) stripEnabled.disabled = app.sync.running;
    const lampEnabled = $("#syncLampEnabled");
    if (lampEnabled) lampEnabled.disabled = app.sync.running;

    const stripPower = $("#stripPower");
    const stripBright = $("#stripBright");
    stripPower.disabled = stripLocked || !stripOnline;
    stripBright.disabled = stripLocked || !stripOnline || !stripPower.checked;

    const lampBacklight = $("#lampBacklight");
    const lampBright = $("#lampBright");
    lampBacklight.disabled = lampLocked || !lampOnline;
    lampBright.disabled = lampLocked || !lampOnline || !lampBacklight.checked;

    const lampMainPower = $("#lampMainPower");
    lampMainPower.disabled = lampLocked || !lampOnline;

    const quickMain = $("#mainLightSwitch");
    quickMain.disabled = lampLocked || !lampOnline;

    syncLampTempState();

    const stripCard = stripPower.closest(".device-card");
    const lampCard = lampMainPower.closest(".device-card");
    stripCard.classList.toggle("is-offline", !stripOnline);
    lampCard.classList.toggle("is-offline", !lampOnline);
  }

  function renderSyncState() {
    const running = app.sync.running;
    document.body.dataset.sync = running ? "on" : "off";

    const toggle = $("#syncToggle");
    toggle.disabled = app.busyStarting;
    toggle.setAttribute("aria-pressed", String(running));
    $("#syncToggleLabel").textContent = app.busyStarting ? "正在启动…" : running ? "停止同步" : "开始同步";

    const headerStatus = $("#headerStatus");
    headerStatus.classList.toggle("is-syncing", running);
    const onlineCount = onlineKinds().length;
    $("#headerStatusText").textContent = running
      ? app.sync.fps > 0
        ? `正在同步 · ${app.sync.fps.toFixed(1)} fps`
        : "正在同步"
      : onlineCount > 0
        ? `${onlineCount} 盏灯在线`
        : "等待设备";

    const statusText = $("#statusText");
    if (running) {
      statusText.textContent =
        app.sync.fps > 0
          ? `正在同步 · ${app.sync.fps.toFixed(1)} fps · 画面只在本机处理`
          : "正在同步 · 正在准备屏幕采集";
    } else if (onlineCount > 0) {
      statusText.textContent = `已连接 ${onlineCount} 盏灯 · 等待开始同步`;
    } else {
      statusText.textContent = app.scanning ? "正在扫描局域网设备…" : "未发现可用设备 · 到设备页重新扫描";
    }

    $("#screenCaption").textContent = running ? "正在同步屏幕颜色" : "屏幕画面示意";

    const badge = $("#fpsBadge");
    if (running && app.sync.fps > 0) badge.textContent = `${app.sync.fps.toFixed(1)} fps`;
    else badge.textContent = app.config.mode === "game" ? "高响应模式" : "目标 10 fps";

    updateDeviceControls();
  }

  function handleSyncStatus(status) {
    const wasRunning = app.sync.running;
    const previousError = app.sync.error;
    app.sync = {
      running: !!(status && status.running),
      fps: num(status && status.fps, 0),
      error: status && status.error ? String(status.error) : null,
    };
    if (wasRunning !== app.sync.running || previousError !== app.sync.error) {
      frontendLog(`sync status running=${app.sync.running} fps=${app.sync.fps} error=${app.sync.error || ""}`);
    }
    if (app.sync.running) clearAppliedScene();
    renderSyncState();
    if (wasRunning && !app.sync.running) refreshDeviceStates();
  }

  /* ---------- 设备元信息与界面 ---------- */

  function setPill(element, online, exists) {
    if (!element) return;
    element.classList.toggle("is-offline", !online);
    const text = $(".online-text", element);
    if (text) text.textContent = !exists ? "未发现" : online ? "在线" : "离线";
  }

  function renderDevicesMeta() {
    const strip = getDevice("strip");
    const lamp = getDevice("lamp");

    const updateSide = (kind, dotId, stateId) => {
      const online = isDeviceOnline(kind);
      const dot = $(`#${dotId}`);
      dot.classList.toggle("online", online);
      const device = getDevice(kind);
      $(`#${stateId}`).textContent = app.scanning
        ? "扫描中…"
        : app.isTauri
          ? device
            ? online
              ? "在线"
              : "离线"
            : "未发现"
          : "在线";
    };
    updateSide("strip", "sideStripDot", "sideStripState");
    updateSide("lamp", "sideLampDot", "sideLampState");

    const stripOnline = isDeviceOnline("strip");
    const lampOnline = isDeviceOnline("lamp");

    $("#mapStripMeta").textContent = strip
      ? `${strip.model} · ${strip.ip}`
      : app.scanning
        ? "正在扫描…"
        : "未发现设备";
    $("#mapLampMeta").textContent = lamp
      ? `${lamp.model} · ${lamp.ip}`
      : app.scanning
        ? "正在扫描…"
        : "未发现设备";
    $("#mapStripDot").classList.toggle("online", stripOnline);
    $("#mapLampDot").classList.toggle("online", lampOnline);

    $("#stripSub").textContent = strip ? `${strip.model} · 固件 ${strip.firmware}` : "未发现设备";
    $("#stripIp").textContent = strip ? strip.ip : "—";
    setPill($("#stripOnline"), stripOnline, !!strip);

    $("#lampSub").textContent = lamp ? `${lamp.model} · 固件 ${lamp.firmware}` : "未发现设备";
    $("#lampIp").textContent = lamp ? lamp.ip : "—";
    setPill($("#lampOnline"), lampOnline, !!lamp);

    const segOption = $('#stripMapping option[value="segments"]');
    const segmentCount = (strip && strip.segment_count) || 8;
    if (segOption) segOption.textContent = `按屏幕边缘分段（${segmentCount} 段）`;

    updateDeviceControls();
  }

  function setColorChip(element, hex) {
    if (!element) return;
    const value = /^#[0-9a-fA-F]{6}$/.test(hex || "") ? hex.toUpperCase() : "#000000";
    const swatch = $("i", element);
    const text = $(".color-text", element);
    if (swatch) swatch.style.background = value;
    if (text) text.textContent = value;
  }

  function syncLampTempState() {
    const lampOnline = isDeviceOnline("lamp");
    const mainPower = $("#lampMainPower");
    const enabled = lampOnline && !deviceLocked("lamp") && mainPower && mainPower.checked;
    const field = $("#lampTempField");
    const range = $("#lampTemp");
    if (field) field.classList.toggle("is-disabled-field", !enabled);
    if (range) range.disabled = !enabled;
  }

  function applyDeviceStates() {
    const stripState = app.deviceStates.strip;
    if (stripState) {
      $("#stripPower").checked = !!stripState.power;
      setRangeValue("stripBright", stripState.brightness || 1);
      setColorChip($("#stripColor"), stripState.rgb);
    }

    const lampState = app.deviceStates.lamp;
    if (lampState) {
      $("#lampBacklight").checked = !!lampState.backlight_power;
      setRangeValue("lampBright", lampState.backlight_brightness || 1);
      setColorChip($("#lampColor"), lampState.rgb);
      $("#lampMainPower").checked = !!lampState.main_power;
      setRangeValue("lampTemp", lampState.main_ct || 4000);
      const quickMain = $("#mainLightSwitch");
      if (quickMain) quickMain.checked = !!lampState.main_power;
    }
    updateDeviceControls();
  }

  async function refreshDeviceStates() {
    if (!isTauri) return;
    try {
      const states = (await invoke("get_device_states")) || [];
      app.deviceStates = {};
      for (const state of states) {
        app.deviceStates[state.kind] = state;
        const device = getDevice(state.kind);
        if (device) device.online = !!state.online;
      }
      renderDevicesMeta();
      applyDeviceStates();
    } catch (_) {
      /* 状态刷新失败不打断界面，下一次操作会再次刷新 */
    }
  }

  function renderModeUi() {
    $$(".mode-tile[data-mode]").forEach((tile) => {
      const active = tile.dataset.mode === app.config.mode;
      tile.classList.toggle("is-active", active);
      tile.setAttribute("aria-checked", String(active));
    });
    if (!app.sync.running || app.sync.fps <= 0) {
      $("#fpsBadge").textContent = app.config.mode === "game" ? "高响应模式" : "目标 10 fps";
    }
  }

  function renderMappingUi() {
    const strip = getDevice("strip");
    const segmentCount = (strip && strip.segment_count) || 8;
    $("#stripMapping").value = app.config.strip_mapping;
    $("#lampMapping").value = app.config.lamp_mapping;

    const solid = app.config.strip_mapping === "solid";
    const stripEnabled = app.config.strip_enabled !== false;
    const lampEnabled = app.config.lamp_enabled !== false;
    const stripCheck = $("#syncStripEnabled");
    if (stripCheck) stripCheck.checked = stripEnabled;
    const lampCheck = $("#syncLampEnabled");
    if (lampCheck) lampCheck.checked = lampEnabled;
    $("#mapStripDevice")?.classList.toggle("is-excluded", !stripEnabled);
    $("#mapLampDevice")?.classList.toggle("is-excluded", !lampEnabled);

    $("#stripPreview").classList.toggle("is-solid", solid);
    const stripSuffix = stripEnabled ? "" : " · 未参与同步";
    $("#stripMetaLabel").textContent =
      (solid ? "幻彩灯带 · 整条单色" : "幻彩灯带 · 按屏幕边缘分段") + stripSuffix;
    $("#stripSegCount").textContent = solid ? "整条单色" : `${segmentCount} 段`;
    $("#monitorRig").dataset.lamp = app.config.lamp_mapping === "zones" ? "zones" : "solid";

    const boundaries = normalizeBoundaries(app.config.strip_boundaries);
    const summary = summarizeBoundaries(boundaries);
    const summaryEl = $("#stripCalSummary");
    if (summaryEl) {
      summaryEl.textContent = summary;
      summaryEl.title = summary;
    }
    const calibrationRow = $("#stripCalibrationRow");
    if (calibrationRow) calibrationRow.hidden = solid;
  }

  function applyAdjustUi() {
    setRangeValue("brightness", app.config.brightness);
    setRangeValue("saturation", app.config.saturation);
    setRangeValue("smooth", app.config.smooth);
    setRangeValue("threshold", app.config.threshold);
    document.documentElement.style.setProperty("--preview-brightness", String(app.config.brightness / 100));
    document.documentElement.style.setProperty("--preview-saturation", String(app.config.saturation / 100));
  }

  function applySettingsToUi() {
    renderModeUi();
    renderMappingUi();
    applyAdjustUi();
    $$(".setting-row input[data-setting]").forEach((input) => {
      const key = input.dataset.setting;
      input.checked = !!app.settings[key];
    });
    const langSelect = $("#langSelect");
    if (langSelect) {
      const options = [...langSelect.options].map((option) => option.value);
      const wanted = app.settings.language || "简体中文";
      if (options.includes(wanted)) langSelect.value = wanted;
    }
  }

  function applySettingsFromBackend(settings) {
    app.settings = { ...defaults, ...(settings || {}) };
    app.config = configFromSettings(app.settings);
    applySettingsToUi();
  }

  /* ---------- 预览渲染 ---------- */

  function adjustPreviewColor(hex, brightnessScale = 1) {
    const clean = String(hex || "").replace("#", "");
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return "#8b7cff";
    const r0 = parseInt(clean.slice(0, 2), 16);
    const g0 = parseInt(clean.slice(2, 4), 16);
    const b0 = parseInt(clean.slice(4, 6), 16);
    const gray = 0.299 * r0 + 0.587 * g0 + 0.114 * b0;
    const saturation = app.config.saturation / 100;
    const scale = (app.config.brightness / 100) * brightnessScale;
    const convert = (value) => clamp(Math.round((gray + (value - gray) * saturation) * scale), 0, 255);
    return (
      "#" +
      [convert(r0), convert(g0), convert(b0)]
        .map((value) => value.toString(16).padStart(2, "0"))
        .join("")
    );
  }

  function renderPreview(payload) {
    if (!payload) return;
    // 窗口在后台（比如正在全屏打游戏）时只更新灯，不重绘预览，避免 WebView 抢占资源。
    if (isTauri && !document.hasFocus()) return;
    app.preview = payload;

    const stripWrap = $("#stripPreview");
    const colors = Array.isArray(payload.strip) ? payload.strip : [];
    const solid = app.config.strip_mapping === "solid" || colors.length <= 1;
    stripWrap.classList.toggle("is-solid", solid);
    let spans = $$("span", stripWrap);
    if (solid) {
      stripWrap.style.setProperty("--solid-color", adjustPreviewColor(colors[0] || "#8b7cff"));
    } else {
      while (spans.length < colors.length) {
        const span = document.createElement("span");
        stripWrap.appendChild(span);
        spans.push(span);
      }
      while (spans.length > colors.length) {
        spans.pop().remove();
      }
      colors.forEach((color, index) =>
        spans[index].style.setProperty("--c", adjustPreviewColor(color))
      );
    }

    const rig = $("#monitorRig");
    const lamp = Array.isArray(payload.lamp) ? payload.lamp : [];
    const isZones = payload.lamp_mode === "zones" || lamp.length > 1;
    if (isZones) {
      rig.style.setProperty("--lamp-left", lamp[0] || "#ff7a8a");
      rig.style.setProperty("--lamp-right", lamp[1] || "#5ed0ff");
      rig.style.setProperty("--lamp-glow", hexToRgba(lamp[0] || "#8b7cff", 0.4));
    } else {
      const color = lamp[0] || "#8b7cff";
      rig.style.setProperty("--lamp-color", color);
      rig.style.setProperty("--lamp-left", color);
      rig.style.setProperty("--lamp-right", color);
      rig.style.setProperty("--lamp-glow", hexToRgba(color, 0.5));
    }
  }

  /* ---------- 同步配置推送与设置持久化 ---------- */

  async function persistSetting(key, value) {
    if (!isTauri) return true;
    try {
      const updated = await invoke("update_setting", { key, value });
      if (updated) app.settings = updated;
      return true;
    } catch (error) {
      showToast(`保存设置失败：${errText(error)}`, { error: true });
      return false;
    }
  }

  function scheduleSyncConfigPush() {
    if (!isTauri || !app.sync.running) return;
    clearTimeout(app.configPushTimer);
    app.configPushTimer = setTimeout(async () => {
      if (!app.sync.running) return;
      try {
        await invoke("update_sync_config", { config: syncConfigFromState() });
      } catch (_) {
        /* 下一次修改会再试 */
      }
    }, 100);
  }

  async function pushConfigNow() {
    if (!isTauri || !app.sync.running) return;
    try {
      await invoke("update_sync_config", { config: syncConfigFromState() });
    } catch (error) {
      showToast(`更新同步参数失败：${errText(error)}`, { error: true });
    }
  }

  /* ---------- 同步开关 ---------- */

  async function toggleSync() {
    if (app.busyStarting) return;
    if (!isTauri) {
      app.sync.running = !app.sync.running;
      app.sync.fps = 0;
      renderSyncState();
      showToast(
        app.sync.running
          ? "已开始同步（原型演示：尚未连接真实灯具）"
          : "已停止同步，退出时会恢复原灯光（原型演示）"
      );
      return;
    }

    if (app.sync.running) {
      try {
        await invoke("stop_sync");
      } catch (error) {
        showToast(`停止同步失败：${errText(error)}`, { error: true });
      }
      try {
        handleSyncStatus(await invoke("get_runtime_status"));
      } catch (_) {}
      return;
    }

    app.busyStarting = true;
    renderSyncState();
    try {
      await invoke("start_sync", { config: syncConfigFromState() });
      handleSyncStatus(await invoke("get_runtime_status"));
    } catch (error) {
      showToast(`开始同步失败：${errText(error)}`, { error: true });
    } finally {
      app.busyStarting = false;
      renderSyncState();
    }
  }

  $("#syncToggle").addEventListener("click", toggleSync);

  /* ---------- 显示器 ---------- */

  async function loadDisplays() {
    const select = $("#displaySelect");
    try {
      app.displays = (await invoke("get_displays")) || [];
    } catch (error) {
      app.displays = [];
      showToast(`读取显示器失败：${errText(error)}`, { error: true });
    }
    if (!app.displays.length) {
      select.innerHTML = '<option value="">默认显示器</option>';
      app.config.display_id = null;
      return;
    }
    const preferred = app.settings.display_id == null ? null : Number(app.settings.display_id);
    const primary = app.displays.find((d) => d.is_primary) || app.displays[0];
    const chosen =
      preferred != null && app.displays.some((d) => Number(d.id) === preferred) ? preferred : primary.id;
    select.innerHTML = app.displays
      .map((d) => `<option value="${d.id}">${escapeHtml(d.name)} · ${d.width} × ${d.height}</option>`)
      .join("");
    select.value = String(chosen);
    app.config.display_id = chosen;
    if (app.settings.display_id == null) {
      app.settings.display_id = chosen;
      persistSetting("display_id", chosen);
    }
  }

  $("#displaySelect").addEventListener("change", async (event) => {
    if (!isTauri) {
      showToast(`已切换为 ${event.target.value}（原型演示）`);
      return;
    }
    const value = Number(event.target.value);
    app.config.display_id = Number.isFinite(value) ? value : null;
    if (app.sync.running) pushConfigNow();
    persistSetting("display_id", app.config.display_id);
  });

  /* ---------- 同步模式 ---------- */

  const modeTiles = $$(".mode-tile[data-mode]");
  modeTiles.forEach((tile) => {
    tile.addEventListener("click", async () => {
      const mode = tile.dataset.mode;
      if (!mode) return;
      app.config.mode = mode === "game" ? "game" : "screen";
      app.settings.mode = app.config.mode;
      renderModeUi();
      if (!isTauri) {
        showToast(
          app.config.mode === "game"
            ? "已切换为「游戏增强」（原型演示）"
            : "已切换为「屏幕氛围」（原型演示）"
        );
        return;
      }
      if (app.sync.running) pushConfigNow();
      persistSetting("mode", app.config.mode);
    });
  });

  /* ---------- 观感调节（同步参数） ---------- */

  const configSliderIds = ["brightness", "saturation", "smooth", "threshold"];
  configSliderIds.forEach((id) => {
    const input = $(`#${id}`);
    if (!input) return;
    input.addEventListener("input", () => {
      const value = Number(input.value);
      app.config[id] = value;
      app.settings[id] = value;
      paintRange(input);
      updateOutput(input);
      if (id === "brightness") document.documentElement.style.setProperty("--preview-brightness", String(value / 100));
      if (id === "saturation") document.documentElement.style.setProperty("--preview-saturation", String(value / 100));
      scheduleSyncConfigPush();
    });
    input.addEventListener("change", () => {
      const value = Number(input.value);
      app.config[id] = value;
      app.settings[id] = value;
      if (isTauri) persistSetting(id, value);
    });
  });

  /* ---------- 灯光映射 ---------- */

  $("#stripMapping").addEventListener("change", (event) => {
    app.config.strip_mapping = event.target.value === "solid" ? "solid" : "segments";
    app.settings.strip_mapping = app.config.strip_mapping;
    renderMappingUi();
    if (!isTauri) {
      showToast(
        app.config.strip_mapping === "solid"
          ? "灯带映射已改为整条单色（原型演示）"
          : "灯带映射已改为按屏幕边缘分段（原型演示）"
      );
      return;
    }
    if (app.sync.running) pushConfigNow();
    persistSetting("strip_mapping", app.config.strip_mapping);
  });

  $("#lampMapping").addEventListener("change", (event) => {
    app.config.lamp_mapping = event.target.value === "zones" ? "zones" : "solid";
    app.settings.lamp_mapping = app.config.lamp_mapping;
    renderMappingUi();
    if (!isTauri) {
      showToast(
        app.config.lamp_mapping === "zones"
          ? "挂灯背光已改为左右两区（原型演示）"
          : "挂灯背光已改为整条单色（原型演示）"
      );
      return;
    }
    if (app.sync.running) pushConfigNow();
    persistSetting("lamp_mapping", app.config.lamp_mapping);
  });

  function handleSyncEnabledChange(kind, input) {
    const key = kind === "strip" ? "strip_enabled" : "lamp_enabled";
    const otherKey = kind === "strip" ? "lamp_enabled" : "strip_enabled";
    const enabled = input.checked;
    if (!enabled && app.config[otherKey] === false) {
      input.checked = true;
      showToast("至少保留一盏灯参与同步");
      return;
    }
    app.config[key] = enabled;
    app.settings[key] = enabled;
    renderMappingUi();
    if (!isTauri) {
      showToast(enabled ? "已允许参与同步（原型演示）" : "同步时将跳过这盏灯（原型演示）");
      return;
    }
    if (app.sync.running) pushConfigNow();
    persistSetting(key, enabled);
  }

  $("#syncStripEnabled").addEventListener("change", (event) => {
    handleSyncEnabledChange("strip", event.target);
  });
  $("#syncLampEnabled").addEventListener("change", (event) => {
    handleSyncEnabledChange("lamp", event.target);
  });

  $("#openCalibration").addEventListener("click", async () => {
    if (!isTauri) {
      const opened = window.open("calibration.html", "_blank");
      if (!opened) showToast("浏览器拦截了新窗口，请手动打开 calibration.html");
      return;
    }
    try {
      await invoke("open_calibration");
    } catch (error) {
      showToast(`打开校准窗口失败：${errText(error)}`, { error: true });
    }
  });

  /* ---------- 挂灯主灯快捷开关（映射卡片） ---------- */

  async function setLampMainPower(on, source) {
    if (!isTauri) {
      showToast(on ? "已打开挂灯主灯（原型演示）" : "已关闭挂灯主灯（原型演示）");
      syncLampTempState();
      return;
    }
    try {
      await invoke("set_lamp_main_power", { on });
      showToast(on ? "挂灯主灯已打开" : "挂灯主灯已关闭");
      await refreshDeviceStates();
    } catch (error) {
      if (source) source.checked = !on;
      showToast(`控制挂灯主灯失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  }

  $("#mainLightSwitch").addEventListener("change", (event) => {
    setLampMainPower(event.target.checked, event.target);
  });

  /* ---------- 场景预设 ---------- */

  function clearAppliedScene() {
    app.activeScene = null;
    $$(".scene-card").forEach((card) => {
      card.classList.remove("is-applied");
      const button = $(".scene-apply", card);
      if (button) button.textContent = "应用预设";
    });
  }

  function markSceneApplied(sceneId) {
    app.activeScene = sceneId;
    $$(".scene-card").forEach((card) => {
      const applied = card.dataset.scene === sceneId;
      card.classList.toggle("is-applied", applied);
      const button = $(".scene-apply", card);
      if (button) button.textContent = applied ? "已应用" : "应用预设";
    });
  }

  $$(".scene-apply").forEach((button) => {
    button.addEventListener("click", async () => {
      const card = button.closest(".scene-card");
      const sceneId = card.dataset.scene;
      const sceneName = button.dataset.sceneName || sceneId;
      if (!isTauri) {
        markSceneApplied(sceneId);
        showToast(`已应用「${sceneName}」预设（原型演示）`);
        return;
      }
      try {
        await invoke("apply_scene", { sceneId });
        markSceneApplied(sceneId);
        showToast(`已应用「${sceneName}」预设`);
        try {
          handleSyncStatus(await invoke("get_runtime_status"));
        } catch (_) {}
        await refreshDeviceStates();
      } catch (error) {
        showToast(`应用场景失败：${errText(error)}`, { error: true });
      }
    });
  });

  $("#newScene").addEventListener("click", () => {
    showToast("自定义场景将在后续版本开放");
  });

  /* ---------- 设备页 ---------- */

  const rescanBtn = $("#rescanBtn");
  rescanBtn.addEventListener("click", async () => {
    if (!isTauri) {
      rescanBtn.classList.add("is-spinning");
      rescanBtn.disabled = true;
      setTimeout(() => {
        rescanBtn.classList.remove("is-spinning");
        rescanBtn.disabled = false;
        showToast("扫描完成，发现 2 盏灯（原型演示）");
      }, 850);
      return;
    }
    if (rescanBtn.disabled) return;
    rescanBtn.classList.add("is-spinning");
    rescanBtn.disabled = true;
    try {
      await discoverDevices({ announce: true });
    } finally {
      rescanBtn.classList.remove("is-spinning");
      rescanBtn.disabled = false;
    }
  });

  const stripPower = $("#stripPower");
  stripPower.addEventListener("change", async () => {
    const on = stripPower.checked;
    if (!isTauri) {
      updateDeviceControls();
      showToast(on ? "幻彩灯带已打开（原型演示）" : "幻彩灯带已关闭（原型演示）");
      return;
    }
    try {
      await invoke("set_strip_power", { on });
      showToast(on ? "幻彩灯带已打开" : "幻彩灯带已关闭");
      await refreshDeviceStates();
    } catch (error) {
      stripPower.checked = !on;
      showToast(`控制灯带失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  });

  const stripBright = $("#stripBright");
  stripBright.addEventListener("input", () => {
    paintRange(stripBright);
    updateOutput(stripBright);
  });
  stripBright.addEventListener("change", async () => {
    const value = Number(stripBright.value);
    if (!isTauri) return;
    try {
      await invoke("set_strip_brightness", { value });
    } catch (error) {
      showToast(`调节灯带亮度失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  });

  const lampBacklight = $("#lampBacklight");
  lampBacklight.addEventListener("change", async () => {
    const on = lampBacklight.checked;
    if (!isTauri) {
      updateDeviceControls();
      showToast(on ? "挂灯背光已打开（原型演示）" : "挂灯背光已关闭（原型演示）");
      return;
    }
    try {
      await invoke("set_lamp_backlight_power", { on });
      showToast(on ? "挂灯背光已打开" : "挂灯背光已关闭");
      await refreshDeviceStates();
    } catch (error) {
      lampBacklight.checked = !on;
      showToast(`控制挂灯背光失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  });

  const lampBright = $("#lampBright");
  lampBright.addEventListener("input", () => {
    paintRange(lampBright);
    updateOutput(lampBright);
  });
  lampBright.addEventListener("change", async () => {
    const value = Number(lampBright.value);
    if (!isTauri) return;
    try {
      await invoke("set_lamp_backlight_brightness", { value });
    } catch (error) {
      showToast(`调节背光亮度失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  });

  const lampMainPower = $("#lampMainPower");
  lampMainPower.addEventListener("change", async () => {
    const on = lampMainPower.checked;
    if (!isTauri) {
      syncLampTempState();
      showToast(on ? "挂灯主灯已打开（原型演示）" : "挂灯主灯已关闭（原型演示）");
      return;
    }
    try {
      await invoke("set_lamp_main_power", { on });
      showToast(on ? "挂灯主灯已打开" : "挂灯主灯已关闭");
      await refreshDeviceStates();
    } catch (error) {
      lampMainPower.checked = !on;
      syncLampTempState();
      showToast(`控制挂灯主灯失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  });

  const lampTemp = $("#lampTemp");
  lampTemp.addEventListener("input", () => {
    paintRange(lampTemp);
    updateOutput(lampTemp);
  });
  lampTemp.addEventListener("change", async () => {
    const kelvin = Number(lampTemp.value);
    if (!isTauri) return;
    try {
      await invoke("set_lamp_main_temp", { kelvin });
    } catch (error) {
      showToast(`调节主灯色温失败：${errText(error)}`, { error: true });
      await refreshDeviceStates();
    }
  });

  /* ---------- 设置页 ---------- */

  $$(".setting-row input[data-setting]").forEach((input) => {
    input.addEventListener("change", async () => {
      const key = input.dataset.setting;
      const value = input.checked;
      if (!isTauri) {
        const label = input.closest(".setting-row")?.querySelector("strong")?.textContent || "设置";
        showToast(`「${label}」已${value ? "开启" : "关闭"}（原型演示）`);
        return;
      }
      try {
        const updated = await invoke("update_setting", { key, value });
        if (updated) app.settings = updated;
      } catch (error) {
        input.checked = !value;
        showToast(errText(error), { error: true });
      }
    });
  });

  $("#langSelect").addEventListener("change", async (event) => {
    const language = event.target.value;
    if (!isTauri) {
      showToast(`界面语言已切换为 ${language}（原型演示）`);
      return;
    }
    await persistSetting("language", language);
    showToast(`界面语言已设为 ${language}`);
  });

  /* ---------- 设备发现与初始化 ---------- */

  function setScanning(scanning) {
    app.scanning = scanning;
    renderDevicesMeta();
    renderSyncState();
  }

  async function discoverDevices(options = {}) {
    if (!isTauri) {
      if (options.announce) showToast("扫描完成，发现 2 盏灯（原型演示）");
      return;
    }
    setScanning(true);
    try {
      const devices = (await invoke("discover_devices")) || [];
      app.devices = devices.map((device) => ({ ...device, online: true }));
      app.deviceStates = {};
      app.scanning = false;
      frontendLog(
        `discovered ${app.devices.length} device(s): ${app.devices
          .map((device) => `${device.kind}:${device.model}@${device.ip}`)
          .join(", ")}`
      );
      renderDevicesMeta();
      await refreshDeviceStates();
      renderDevicesMeta();
      if (options.announce) {
        showToast(
          app.devices.length > 0
            ? `扫描完成，发现 ${app.devices.length} 盏灯`
            : "扫描完成，但没有发现可控的 Yeelight 设备"
        );
      }
    } catch (error) {
      app.scanning = false;
      renderDevicesMeta();
      showToast(`扫描设备失败：${errText(error)}`, { error: true });
    } finally {
      renderSyncState();
    }
  }

  async function initTauri() {
    try {
      listen("sync-status", (event) => handleSyncStatus(event.payload));
      listen("sync-preview", (event) => renderPreview(event.payload));
      listen("sync-toast", (event) => showToast(String(event.payload || ""), { error: true }));
      listen("tray-toggle-sync", () => toggleSync());
      listen("settings-updated", (event) => {
        applySettingsFromBackend(event.payload);
        showToast("灯带分段映射已保存");
      });

      const settings = await invoke("get_settings");
      applySettingsFromBackend(settings);
      frontendLog("frontend ready");
      try {
        handleSyncStatus(await invoke("get_runtime_status"));
      } catch (_) {}
      await loadDisplays();
      await discoverDevices();
    } catch (error) {
      showToast(`初始化失败：${errText(error)}`, { error: true });
    }
  }

  function initDemo() {
    app.devices = [
      {
        id: "demo-strip",
        kind: "strip",
        model: "strip8",
        display_name: "幻彩灯带",
        ip: "192.168.50.138",
        firmware: "21",
        online: true,
        segment_count: 8,
      },
      {
        id: "demo-lamp",
        kind: "lamp",
        model: "lamp15",
        display_name: "屏幕挂灯 Pro",
        ip: "192.168.50.35",
        firmware: "38",
        online: true,
        segment_count: 2,
      },
    ];
    app.settings = {
      ...defaults,
      strip_enabled: true,
      lamp_enabled: true,
      strip_boundaries: defaultStripBoundaries(),
    };
    app.config = configFromSettings(app.settings);
    applySettingsToUi();
    renderDevicesMeta();
    $("#versionLabel").textContent = "v0.1.0 · HTML 原型";
    $("#aboutVersion").textContent = "v0.1.0 · HTML 原型";
    renderSyncState();
  }

  /* ---------- 启动 ---------- */

  $$('input[type="range"]').forEach((input) => paintRange(input));
  if (isTauri) {
    renderSyncState();
    initTauri();
  } else {
    initDemo();
  }
})();
