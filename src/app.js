(() => {
  "use strict";

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
  const body = document.body;

  /* ---------- 轻提示 ---------- */

  const toast = $("#toast");
  let toastTimer = 0;

  function showToast(message) {
    toast.textContent = message;
    toast.classList.add("is-visible");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove("is-visible"), 2400);
  }

  /* ---------- 顶部标题与页面切换 ---------- */

  const pages = {
    sync: {
      title: "屏幕同步",
      subtitle: "让两盏灯跟着屏幕画面变化，画面只在本机处理。",
    },
    scenes: {
      title: "场景预设",
      subtitle: "一键切换适合当前氛围的灯光方案。",
    },
    devices: {
      title: "设备",
      subtitle: "查看局域网里的 Yeelight 设备并单独控制。",
    },
    settings: {
      title: "设置",
      subtitle: "启动方式、按键和行为偏好。",
    },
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
    });
  });

  /* ---------- 开始 / 停止同步 ---------- */

  const syncToggle = $("#syncToggle");
  const headerStatus = $("#headerStatus");
  const headerStatusText = $("#headerStatusText");
  const statusText = $("#statusText");
  const screenCaption = $("#screenCaption");
  let syncing = false;

  syncToggle.addEventListener("click", () => {
    syncing = !syncing;
    body.dataset.sync = syncing ? "on" : "off";
    syncToggle.setAttribute("aria-pressed", String(syncing));
    $("#syncToggleLabel").textContent = syncing ? "停止同步" : "开始同步";
    headerStatus.classList.toggle("is-syncing", syncing);
    headerStatusText.textContent = syncing ? "正在同步" : "2 盏灯在线";
    statusText.textContent = syncing
      ? "正在同步 · 按屏幕颜色驱动两盏灯"
      : "已连接 2 盏灯 · 等待开始同步";
    screenCaption.textContent = syncing ? "正在同步屏幕颜色" : "屏幕画面示意";
    showToast(
      syncing
        ? "已开始同步（原型演示：尚未连接真实灯具）"
        : "已停止同步，退出时会恢复原灯光（原型演示）"
    );
  });

  /* ---------- 滑块 ---------- */

  function paintRange(input) {
    const min = Number(input.min || 0);
    const max = Number(input.max || 100);
    const value = Number(input.value);
    const percent = max === min ? 0 : ((value - min) / (max - min)) * 100;
    input.style.setProperty("--fill", `${percent}%`);
  }

  $$('input[type="range"]').forEach((input) => {
    paintRange(input);
    input.addEventListener("input", () => {
      paintRange(input);
      const output = $(`output[data-output-for="${input.id}"]`);
      if (output) output.textContent = input.value + (input.dataset.suffix || "");
      if (input.id === "brightness") {
        document.documentElement.style.setProperty(
          "--preview-brightness",
          String(Number(input.value) / 100)
        );
      }
      if (input.id === "saturation") {
        document.documentElement.style.setProperty(
          "--preview-saturation",
          String(Number(input.value) / 100)
        );
      }
    });
  });

  /* ---------- 显示器选择 ---------- */

  $("#displaySelect").addEventListener("change", (event) => {
    showToast(`已切换为 ${event.target.value}（原型演示）`);
  });

  /* ---------- 同步模式 ---------- */

  const modeTiles = $$(".mode-tile[data-mode]");
  modeTiles.forEach((tile) => {
    tile.addEventListener("click", () => {
      modeTiles.forEach((item) => {
        const active = item === tile;
        item.classList.toggle("is-active", active);
        item.setAttribute("aria-checked", String(active));
      });
      const isGame = tile.dataset.mode === "game";
      $("#fpsBadge").textContent = isGame ? "高响应模式" : "目标 30 fps";
      showToast(
        isGame
          ? "已切换为「游戏增强」（原型演示）"
          : "已切换为「屏幕氛围」（原型演示）"
      );
    });
  });

  /* ---------- 灯光映射 ---------- */

  const stripMapping = $("#stripMapping");
  stripMapping.addEventListener("change", () => {
    const solid = stripMapping.value === "solid";
    $("#stripPreview").classList.toggle("is-solid", solid);
    $("#stripMetaLabel").textContent = solid
      ? "幻彩灯带 · 整条单色"
      : "幻彩灯带 · 按屏幕边缘分段";
    $("#stripSegCount").textContent = solid ? "整条单色" : "6 段";
    showToast(
      solid
        ? "灯带映射已改为整条单色（原型演示）"
        : "灯带映射已改为按屏幕边缘分段（原型演示）"
    );
  });

  const lampMapping = $("#lampMapping");
  lampMapping.addEventListener("change", () => {
    const zones = lampMapping.value === "zones";
    $("#monitorRig").dataset.lamp = zones ? "zones" : "solid";
    showToast(
      zones
        ? "挂灯背光已改为左中右三区（原型演示）"
        : "挂灯背光已改为整条单色（原型演示）"
    );
  });

  $("#mainLightSwitch").addEventListener("change", (event) => {
    showToast(event.target.checked ? "已打开挂灯主灯（原型演示）" : "已关闭挂灯主灯（原型演示）");
  });

  /* ---------- 场景预设 ---------- */

  const sceneApplyButtons = $$(".scene-apply");
  sceneApplyButtons.forEach((button) => {
    button.addEventListener("click", () => {
      const card = button.closest(".scene-card");
      $$(".scene-card").forEach((item) => {
        item.classList.remove("is-applied");
        const applyButton = $(".scene-apply", item);
        if (applyButton) applyButton.textContent = "应用预设";
      });
      card.classList.add("is-applied");
      button.textContent = "已应用";
      showToast(`已应用「${button.dataset.sceneName}」预设（原型演示）`);
    });
  });

  $("#newScene").addEventListener("click", () => {
    showToast("自定义场景将在后续版本开放（原型演示）");
  });

  /* ---------- 设备页 ---------- */

  const rescanBtn = $("#rescanBtn");
  rescanBtn.addEventListener("click", () => {
    rescanBtn.classList.add("is-spinning");
    rescanBtn.disabled = true;
    setTimeout(() => {
      rescanBtn.classList.remove("is-spinning");
      rescanBtn.disabled = false;
      showToast("扫描完成，发现 2 盏灯（原型演示）");
    }, 850);
  });

  const stripPower = $("#stripPower");
  const stripBright = $("#stripBright");
  stripPower.addEventListener("change", () => {
    stripBright.disabled = !stripPower.checked;
    showToast(stripPower.checked ? "幻彩灯带已打开（原型演示）" : "幻彩灯带已关闭（原型演示）");
  });

  const lampBacklight = $("#lampBacklight");
  const lampBright = $("#lampBright");
  lampBacklight.addEventListener("change", () => {
    lampBright.disabled = !lampBacklight.checked;
    showToast(
      lampBacklight.checked ? "挂灯背光已打开（原型演示）" : "挂灯背光已关闭（原型演示）"
    );
  });

  const lampMainPower = $("#lampMainPower");
  const lampTempField = $("#lampTempField");
  const lampTemp = $("#lampTemp");

  function syncLampTempState() {
    const enabled = lampMainPower.checked;
    lampTempField.classList.toggle("is-disabled-field", !enabled);
    lampTemp.disabled = !enabled;
  }
  syncLampTempState();

  lampMainPower.addEventListener("change", () => {
    syncLampTempState();
    showToast(lampMainPower.checked ? "挂灯主灯已打开（原型演示）" : "挂灯主灯已关闭（原型演示）");
  });

  /* ---------- 设置页 ---------- */

  $$('.setting-row input[type="checkbox"]').forEach((input) => {
    input.addEventListener("change", () => {
      const label = input.closest(".setting-row")?.querySelector("strong")?.textContent || "设置";
      showToast(`「${label}」已${input.checked ? "开启" : "关闭"}（原型演示）`);
    });
  });

  $("#langSelect").addEventListener("change", (event) => {
    showToast(`界面语言已切换为 ${event.target.value}（原型演示）`);
  });
})();
