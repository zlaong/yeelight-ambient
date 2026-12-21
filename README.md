<p align="center">
  <img src="docs/images/icon.png" width="112" height="112" alt="Yeelight Ambient 图标">
</p>

<h1 align="center">Yeelight Ambient</h1>

<p align="center">
  <strong>局域网屏幕氛围灯</strong> · 让 Yeelight 灯带和屏幕挂灯跟随画面变化
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zlaong/yeelight-ambient?style=flat-square" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20macOS-0078D4?style=flat-square" alt="Platform: Windows 10/11, macOS">
  <img src="https://img.shields.io/badge/Rust-stable-orange?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust stable">
  <img src="https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square" alt="Tauri 2">
  <img src="https://img.shields.io/badge/local%20LAN-only-2ea44f?style=flat-square" alt="Local LAN only">
  <img src="https://img.shields.io/github/stars/zlaong/yeelight-ambient?style=flat-square" alt="GitHub stars">
</p>

一个替代经常崩溃的 Yeelight Station 的本地桌面小工具：用 Rust + Tauri 2 + 原生 HTML/CSS/JS 实现，屏幕画面只在本机处理，只通过局域网直接控制 Yeelight 设备，不登录账号、不接云端。

我仅仅是因为Yeelight目前的软件不好用😭，而搓了它，它本身并不高明和复杂，都是为了适应我的使用，它有更好的效果、更低的资源占用，如果你也遇到相同的问题，希望这个项目可以给你一些启发。

> **开源说明**：本项目已完全开源，采用 [MIT License](LICENSE)。欢迎 Issue、PR 和 Fork；它不是 Yeelight 官方产品，与 Yeelight 没有隶属或合作关系。

## 界面截图

<table>
  <tr>
    <td width="50%"><img src="docs/images/screenshot-sync.png" alt="屏幕同步主界面：实时预览、同步模式、灯光映射与设备同步开关"></td>
    <td width="50%"><img src="docs/images/screenshot-calibration.png" alt="全屏灯带分段校准：终点设为 105%，中间 7 段自动均分"></td>
  </tr>
  <tr>
    <td align="center">屏幕同步、观感调节、灯光映射与按设备勾选是否参与同步</td>
    <td align="center">全屏灯带分段校准：亮一段黑一段，只调终点、中间自动均分</td>
  </tr>
</table>

## 功能亮点

- **跨平台**：Windows 10/11 + macOS，共用同一套 Rust 核心与 HTML 界面
- **本地直连**：SSDP 自动发现局域网 Yeelight，Windows 组播不可用时自动做 TCP 网段扫描兜底；不需要账号
- **轻量**：Tauri 2 复用系统 WebView；Windows 用 DXGI + GPU 着色器把 4K 桌面缩成 240×135 再取色，空闲时占用接近 0
- **可排除设备**：灯光映射卡片里每盏灯都能单独勾选是否参与同步，比如只同步灯带、让挂灯保持原样
- **精准校准**：灯带按屏幕周长百分比映射，0% 在左上角顺时针一周；全屏校准页只需拖终点，中间 7 段自动均分，支持留空和超过 100% 绕回
- **用完恢复**：暂停、停止或退出时恢复开始同步前的灯光状态

## 当前进度

| 功能 | 状态 |
|---|---|
| 自动发现灯带 / 屏幕挂灯（SSDP，只列出支持 RGB 的灯） | 已完成 |
| 设备页单独控制灯带电源/亮度、挂灯背光开关/亮度、主灯开关/色温 | 已完成（真实控制） |
| 屏幕同步：抓屏取色 → 灯带 8 段（按屏幕周长顺时针）+ 挂灯背光单色/左右两区 | 已完成（真实 Windows PC 验证通过） |
| 灯带精确分段校准：全屏 8 段交替亮/黑示意色，只调终点百分比、中间 7 段自动均分，支持留空与超过 100% 绕回 | 已完成 |
| 观感调节：亮度上限、饱和度、平滑、变化阈值，实时生效 | 已完成 |
| 同步模式：屏幕氛围（10 fps）/ 游戏增强（20 fps） | 已完成（实时切换抓屏帧率；优先保证不卡电脑和游戏） |
| 单设备勾选参与同步（排除灯带或挂灯） | 已完成（真实 Windows PC 验证通过） |
| 暂停 / 退出恢复灯光原状态 | 已完成 |
| 场景预设：放松 / 观影 / 游戏 / 夜间（静态灯光） | 已完成 |
| 多显示器选择、设置持久化、系统托盘、开机自启 | 已完成 |
| 全屏游戏自动切换 | 只保存设置，尚未实现窗口检测 |
| 音乐律动、自定义场景、全局快捷键 | 占位，见「未来计划」 |
| Windows 版本 | 已在本机 Windows 11 上本地构建并验证 exe；安装包工作流已备好，尚未验证 NSIS/MSI 打包 |

## 支持设备与实测结论

在以下两盏灯上完成了真实设备验证（2026-12-20）：

| 设备 | 型号 | 固件 | 备注 |
|---|---|---|---|
| 幻彩灯带 | `strip8` | 21 | `strip_lenth` 返回 8，支持 8 段独立控色 |
| 屏幕挂灯 Pro | `lamp15` | 38 | 主灯和 RGB 背光互相独立，背光支持两段 |

- 两盏灯都支持高速 UDP 会话（设备 `55444` 端口），同步时按设定帧率（屏幕氛围 10 fps、游戏增强 20 fps）连续下发，颜色变化小于阈值时跳过发包。
- Windows 抓屏优先走 **DXGI Desktop Duplication + GPU 着色器缩放**：桌面纹理直接在显卡上缩成 240×135 小图再读回，DXGI 不可用时回退 GDI（整屏缩成 160×90）；应用在后台（例如全屏游戏时）不重绘预览。
- 真实 Windows PC 上实测（4K、RTX 2080 SUPER、16 线程）：同步 10 fps 时 Rust 进程约占 **1.2% 单核**、WebView2 约 **3.1% 单核**（应用在前台且预览刷新时），整机约 **0.27%**；空闲时接近 0。详细对比见 [docs/research-capture.md](docs/research-capture.md)。
- 真实 Windows PC（Windows 11，连接 Wi-Fi）上发现 SSDP 组播收不到灯泡回包，因此增加了 **TCP 网段扫描兜底**：SSDP 无结果时并发扫描本网段 `55443` 端口并按型号/能力筛选；Windows 安装后建议给 `yeelight-ambient.exe` 放行专用网络的入站 UDP（安装包尚未自动加防火墙规则，TCP 兜底不依赖它）。
- 灯带分段按“屏幕周长百分比”映射：**0% 在左上角，顺时针绕一圈回到左上为 100%**。实体灯带物理上 8 段均分，校准只需要确定**灯带终点铺到屏幕周长的哪里**，中间 7 段自动均分（内部仍保存 9 个边界点）。校准页 8 段采用**亮一段、黑一段**的固定示意色（奇数段依次亮红、黄、绿、紫，偶数段熄灭），拖动标尺最右侧白色终点手柄或直接输入终点百分比即可；支持铺到 95% 末尾留空、终点超过 100% 绕回左上（上限 120%）。校准预览**不抓屏**，直接让灯带 8 段输出同样的亮/灭颜色（避免抓屏开销和色彩偏差）；校准期间若原本没在同步，会临时开预览并在退出后恢复灯光；原本就在同步则退出后继续同步（点「完成」保存，点「取消」还原）。
- 协议细节、踩坑和实测记录见 [docs/protocol.md](docs/protocol.md)。

## 快速开始

### 从源码运行 / 构建

需要 Node.js 22+、Rust stable（`cargo`）。前端是原生 HTML/CSS/JS，没有前端框架依赖。

```bash
npm ci
npm run dev          # 启动 Tauri 桌面应用
npm run build:app    # macOS：只打 .app（不会卡在 DMG 的 Finder 布局）
npm run build        # 打完整安装包（Windows 用这个）
```

只想用浏览器看界面原型（不会控制真灯）：直接用浏览器打开 `src/index.html`。

### Windows

在 Windows 上本地构建需要：

- Rust stable（MSVC 工具链）
- Visual Studio Build Tools 2022，勾选 C++ 生成工具和 Windows SDK

然后在 `src-tauri` 目录运行：

```powershell
cargo build --release
```

产物为 `src-tauri\target\release\yeelight-ambient.exe`，后续增量编译只需几十秒。完整安装包也可以使用 `npm ci && npm run build`，或用 `.github/workflows/build.yml` 在 GitHub Actions 上构建（产物在 `bundle/nsis/` 或 `bundle/msi/`）。

### macOS

在 macOS 上构建 `.app`：

```bash
npm ci
npm run build:app
```

产物在 `src-tauri/target/release/bundle/macos/Yeelight Ambient.app`（也可以继续用 `hdiutil` 打 DMG）。首次开始屏幕同步前，需要给应用授权：

1. 打开「系统设置 → 隐私与安全性 → 屏幕录制」
2. 允许 **Yeelight Ambient**（调试运行 `cargo run` 时则是允许运行它的终端/OpenCode）
3. 重启应用，再点「开始同步」

> 目前没有签名和公证的安装包，macOS 第一次打开未签名应用时，可能要在「系统设置 → 隐私与安全性」里点“仍要打开”。

### 使用提示

- 关闭窗口默认隐藏到系统托盘，不会退出；要彻底退出用托盘菜单 →「退出」。
- 托盘菜单有「打开主界面」和「开始 / 停止同步」；左键点托盘图标也能呼出窗口。
- 灯光映射卡片里每盏灯右侧有「同步」勾选，可以排除掉不参与同步的设备（比如只让灯带跟随屏幕、挂灯保持原样）；至少保留一盏。同步进行中不能修改勾选，先停止同步再调整。
- 同步进行中，被选中设备的控制会锁定；先停止同步再单独调灯。停止或异常失败时会尽量恢复开始前的灯光状态。
- 设备 IP 不写死：优先 SSDP 发现；发现不到时自动扫描本网段，也可以在设备页重新扫描。建议在路由器里给灯固定 DHCP 地址。

## 开源说明

### 许可

本项目采用 [MIT License](LICENSE)。你可以自由使用、修改、分发和商用，只需保留版权与许可声明。欢迎提交 Issue 和 Pull Request；提交的代码默认按 MIT License 贡献。

### 参与贡献

- **报告问题**：请尽量附上操作系统版本、Yeelight 型号与固件版本、复现步骤、期望结果和日志/截图。
- **提交 PR**：请先开 Issue 对齐需求；改动涉及真实设备控制时，请验证「停止同步/退出后灯能恢复原状态」，并在 PR 里说明测试了哪些设备/系统。
- **测试**：提交前至少运行 `cd src-tauri && cargo test -- --test-threads=1`；涉及界面时也请用浏览器打开 `src/index.html` 或 `src/calibration.html` 检查演示模式。
- **安全与隐私**：屏幕画面只在本机低分辨率采样，不保存、不上传；应用不包含遥测。发现安全或隐私问题请优先通过仓库 Security 页面私密反馈，避免在公开 Issue 里粘贴敏感信息。
- **设备安全提醒**：Yeelight 第三方局域网控制协议未加密，请只在可信局域网中启用局域网控制，不要把 `55443` / `55444` 端口暴露到公网。
- **不隶属声明**：Yeelight、Windows、macOS 等名称和商标归各自权利人所有。本项目是社区开源项目，与 Yeelight 官方无隶属或背书关系，使用本软件产生的设备状态变化由使用者自行负责。

## 依赖与致谢

本项目基于公开协议独立实现，不包含 Yeelight 官方闭源 SDK 或其他厂商的私有代码。

### Yeelight 官方接口与协议资料

| 资料 | 用途 |
|---|---|
| [Yeelight Developer](https://en.yeelight.com/developer) | 官方第三方控制协议入口、示例工具与说明 |
| [Yeelight WiFi Light Inter-Operation Specification（PDF）](https://www.yeelight.com/download/Yeelight_Inter-Operation_Spec.pdf) | 设备发现（SSDP）、TCP 55443 JSON 指令、状态属性、UDP 会话等基础协议依据 |
| [LAN Control 帮助](https://www.yeelight.com/faqs/lan_control) | 在 Yeelight 手机 App 中开启「局域网控制」的官方说明 |
| [docs/protocol.md](docs/protocol.md) | 本项目在两盏真实设备上的协议实测记录，包括 `strip8` 分段、`lamp15` 背光、UDP 高速会话和 Windows 发现兜底等官方文档未覆盖的细节 |

社区资料仅用于交叉验证协议行为，本项目未复制其代码：

- [SignalRGB Yeelight 扩展](https://gitlab.com/signalrgb/yeelight)：UDP 会话与灯珠控制细节参考
- [trn2022v/ambilight-app](https://github.com/trn2022v/ambilight-app)：`lamp15` 固件 38 的分段行为参考

### 运行与构建依赖

| 依赖 | 用途 | 许可 |
|---|---|---|
| [Rust](https://www.rust-lang.org/) stable | 核心后端：设备控制、抓屏取色、同步引擎 | MIT / Apache-2.0 |
| [Tauri 2](https://tauri.app/)（含 `tauri-build`、`tauri-plugin-autostart`） | 跨平台桌面壳、托盘、窗口、开机自启 | Apache-2.0 OR MIT |
| [serde](https://serde.rs/) / [serde_json](https://github.com/serde-rs/json) | 设置持久化、设备通信 JSON | MIT OR Apache-2.0 |
| [xcap](https://github.com/nashaofu/xcap) `0.10` | macOS 屏幕抓取与显示器枚举 | Apache-2.0 |
| [windows](https://github.com/microsoft/windows-rs) `0.62` | Windows DXGI Desktop Duplication、Direct3D 11、GDI 抓屏 | MIT OR Apache-2.0 |
| [if-addrs](https://github.com/messense/if-addrs) `0.16` | Windows 下枚举本机网段，做 TCP 发现兜底 | MIT OR BSD-3-Clause |
| 原生 HTML / CSS / JavaScript | 前端界面与全屏校准页，无前端框架 | 本项目代码 |
| [Node.js](https://nodejs.org/) 22+ + [@tauri-apps/cli](https://github.com/tauri-apps/tauri) `2.9` | 开发与打包工具（仅构建期需要） | MIT / Apache-2.0 |
| Visual Studio Build Tools 2022 + Windows SDK | Windows 编译链接与系统库 | Microsoft 许可（仅构建期需要） |
| Xcode Command Line Tools | macOS 编译链接与系统框架 | Apple 许可（仅构建期需要） |

说明：Visual Studio Build Tools、Windows SDK 和 Xcode Command Line Tools 仅在对应平台构建时使用，不随应用运行时一起分发。

## 未来计划

以下是已经讨论过、但**尚未实现**的方向，优先级可能随反馈调整，不代表承诺：

### 近期体验

- **全屏游戏自动切换**：检测前台全屏游戏，自动切到「游戏增强」20 fps 并恢复退出后的模式；优先用 Windows 原生窗口/全屏状态检测，避免注入游戏进程。
- **Windows 多显示器**：把 DXGI 输出枚举和界面上的显示器选择真正接起来（目前 DXGI 只抓主屏）。
- **发布与分发**：补齐 GitHub Releases（Windows exe、macOS app/DMG）、验证 NSIS/MSI 安装包、安装时自动添加防火墙规则、代码签名/公证。
- **低占用优化**：黑屏/锁屏自动暂停或降频；探索用 compute shader 直接算好 8 段和背光颜色，进一步减少读回与 CPU 占用。
- **细节补齐**：全局快捷键实际接入、自定义场景保存/编辑、界面多语言（当前仅简体中文）。

### 游戏联动（探索中）

- **定位先说清楚**：走「状态反馈」而不是「逐击同步」。适合低血量警示、受击闪白、Boss 阶段变化、资源条满/空等持续几百毫秒以上的状态，不追求每一刀都零延迟。
- **首选路线：HUD 画面采样**：复用现有低分辨率抓屏，只采样血球、资源条、受击闪屏等固定区域；不注入、不读内存、不绕过反作弊。会先评估 30–60 fps 小区域高速采样，绕过平滑和阈值，软件链路目标约 100–200ms（含灯带自身响应），并限制闪烁频率避免灯光乱闪。可能先做 Diablo IV 等具体游戏预设。
- **第三方平台评估结论**：Razer Chroma / Corsair iCUE 虽然被 Diablo IV 官方支持，但只面向认证外设，桥接到 Yeelight 需要虚拟设备且软件重、稳定性风险高；SignalRGB 有现成游戏集成但不是 Yeelight 原生支持且部分内容内购；Overwolf 主要覆盖其官方适配网游，Diablo IV 不在支持范围且存在 overlay 稳定性问题。它们暂不作为默认主线方案，仅作为特定游戏的备选或参考。
- **其他游戏**：未来如果做 CS2、英雄联盟等有官方/本地事件接口的游戏，再单独增加事件适配，不做大而全的通用外设 SDK。

### 音乐与更多设备

- **音乐律动**：抓取系统正在播放的声音，按低/中/高频映射灯带颜色（当前界面为占位）。
- **更多 Yeelight 灯**：把同网段其他支持 RGB 的 Yeelight 灯接进来，支持多设备分组与独立映射。

## 开发与测试

```bash
cd src-tauri
cargo test -- --test-threads=1
cargo test udp_roundtrip_restores_lights -- --ignored --test-threads=1  # 会短暂改动真实灯光并恢复
```

> 运行 `--ignored` 的真实设备测试前，请确认灯当前状态，避免正在游戏或使用灯光时被打断；测试结束后应核对两盏灯是否恢复原状态。

### 目录结构

```text
src/                        原生 HTML/CSS/JS 界面（Tauri 加载；也能用浏览器预览）
  index.html                主界面：屏幕同步、场景、设备、设置
  styles.css
  app.js
  calibration.html          全屏灯带分段校准页
  calibration.css
  calibration.js
src-tauri/                  Rust + Tauri 2 后端
  src/
    lib.rs                  命令、托盘、窗口、设置、开机自启、校准会话
    yeelight.rs             SSDP/TCP 发现、TCP 控制、UDP 高速会话、状态保存/恢复
    capture.rs              显示器列表、xcap 抓屏、按周长百分比分段取色、校准色
    sync_engine.rs          同步线程：平滑、阈值、亮度/饱和度、映射、校准模式、预览
    config.rs               同步配置、分段校验与设置持久化
  capabilities/             Tauri 权限
  icons/                    应用图标
  tauri.conf.json
docs/
  images/                   README 图标与界面截图
  plan.md                   产品与开发计划
  protocol.md               协议笔记和实测记录
  research-capture.md       抓屏性能调研与实测数据
  frontend-contract.md      界面与后端对接约定
scripts/probe.py            纯 Python 局域网探测脚本
.github/workflows/build.yml macOS + Windows 自动构建
LICENSE                     MIT License
```

## 已知限制

- **DRM 视频**：Netflix 等受保护内容抓屏可能是黑屏，属于系统保护，不做绕过。
- **macOS 权限**：没有屏幕录制授权时，开始同步会报错并自动恢复灯光；授权后需重启应用。
- **挂灯左右两区**只在固件 38 上验证过命令可下发，实际分区方向需真机看一眼。
- **灯带总长度位置**可在「精确分段校准…」里把终点调到 10%–120% 周长（中间 8 段自动均分）；硬件仍只有 8 个独立控色段（由 `strip_lenth` 决定），不能增加段数。
- **未做代码签名**：macOS / Windows 可能提示未知开发者。
- **Windows 屏幕捕获**：已在真实 Windows 11 PC 上验证 DXGI GPU 抓屏（半屏红蓝测试画面下灯带 8 段与挂灯颜色正确），GDI 作为兜底；Windows 多显示器选择尚未接入 DXGI 输出枚举（目前只抓主屏）。
- **占位功能**：全屏游戏自动切换、音乐律动、自定义场景、全局快捷键目前只有界面或设置占位，尚未实现实际逻辑。
- **游戏事件联动**：当前没有接入游戏官方事件接口；Diablo IV 等没有公开本地事件 API 的游戏暂不支持按击杀/技能/伤害数字实时联动。

## 许可

[MIT License](LICENSE) © 2026 zlaong and Yeelight Ambient contributors
