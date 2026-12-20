# Yeelight Ambient

替代经常崩溃的 Yeelight Station：给桌面两盏 Yeelight 灯做屏幕取色 / 氛围灯同步的桌面小工具。

- **跨平台**：Windows 10/11 + macOS（同一套 Rust 核心 + HTML 界面）
- **本地直连**：只走局域网，不经过云端，不需要账号
- **轻量**：Rust 后端 + Tauri 2，复用系统 WebView；macOS 包里约 11 MB 可执行文件

## 当前进度

| 功能 | 状态 |
|---|---|
| 自动发现灯带 / 屏幕挂灯（SSDP，只列出支持 RGB 的灯） | 已完成 |
| 设备页单独控制灯带电源/亮度、挂灯背光开关/亮度、主灯开关/色温 | 已完成（真实控制） |
| 屏幕同步：抓屏取色 → 灯带 8 段（按屏幕周长顺时针）+ 挂灯背光单色/左右两区 | 已完成（真实 Windows PC 验证通过） |
| 灯带精确分段校准：全屏 8 段交替亮/黑示意色，只调终点百分比、中间 7 段自动均分，支持留空与超过 100% 绕回 | 已完成 |
| 观感调节：亮度上限、饱和度、平滑、变化阈值，实时生效 | 已完成 |
| 同步模式：屏幕氛围（10 fps）/ 游戏增强（20 fps） | 已完成（实时切换抓屏帧率；优先保证不卡电脑和游戏） |
| 暂停 / 退出恢复灯光原状态 | 已完成 |
| 场景预设：放松 / 观影 / 游戏 / 夜间（静态灯光） | 已完成 |
| 多显示器选择、设置持久化、系统托盘、开机自启 | 已完成 |
| 全屏游戏自动切换 | 只保存设置，尚未实现窗口检测 |
| 音乐律动、自定义场景 | 占位，后续版本再做 |
| Windows 版本 | 已在本机 Windows 11 上本地构建并验证 exe；安装包工作流已备好，尚未验证 NSIS/MSI 打包 |

## 在两盏灯上的实测结论（2026-12-20）

| 设备 | 型号 | 局域网 IP | 固件 | 备注 |
|---|---|---|---|---|
| 幻彩灯带 | `strip8` | 192.168.50.138 | 21 | `strip_lenth` 返回 8，支持 8 段独立控色 |
| 屏幕挂灯 Pro | `lamp15` | 192.168.50.35 | 38 | 主灯和 RGB 背光互相独立，背光有两段 |

- 两盏灯都支持高速 UDP 会话（设备 `55444` 端口），同步时按设定帧率（屏幕氛围 10 fps、游戏增强 20 fps）连续下发，颜色变化小于阈值时跳过发包。
- Windows 的抓屏优先走 **DXGI Desktop Duplication + GPU 着色器缩放**：桌面纹理直接在显卡上缩成 240×135 小图再读回，DXGI 不可用时回退 GDI（整屏缩成 160×90）；应用在后台（例如全屏游戏时）不重绘预览。
- 真实 Windows PC 上实测（4K、RTX 2080 SUPER、16 线程）：同步 10 fps 时 Rust 进程约占 **1.2% 单核**、WebView2 约 **3.1% 单核**（应用在前台且预览刷新时），整机约 **0.27%**；空闲时接近 0。详细对比见 [docs/research-capture.md](docs/research-capture.md)。
- 真实 Windows PC（Windows 11，连接 Wi-Fi）上发现 SSDP 组播收不到灯泡回包，因此增加了 **TCP 网段扫描兜底**：SSDP 无结果时并发扫描本网段 `55443` 端口并按型号/能力筛选；Windows 安装后建议给 `yeelight-ambient.exe` 放行专用网络的入站 UDP（安装包尚未自动加防火墙规则，TCP 兜底不依赖它）。
- 灯带分段按“屏幕周长百分比”映射：**0% 在左上角，顺时针绕一圈回到左上为 100%**。因为实体灯带物理上 8 段均分，校准只需要确定**灯带终点铺到屏幕周长的哪里**，中间 7 段自动均分（内部仍保存 9 个边界点）。点「精确分段校准…」会在当前显示器弹出全屏校准页：8 段采用**亮一段、黑一段**的固定示意色（奇数段依次亮红、黄、绿、紫，偶数段熄灭，方便一眼区分相邻段），拖动标尺最右侧白色终点手柄或直接输入终点百分比即可；支持铺到 95% 末尾留空、终点超过 100% 绕回左上（上限 120%）。校准预览**不抓屏**，直接让灯带 8 段输出同样的亮/灭颜色（避免抓屏开销和色彩偏差）；校准期间若原本没在同步，会临时开预览并在退出后恢复灯光；原本就在同步则退出后继续同步（点「完成」保存，点「取消」还原）。
- 协议细节、踩坑和实测记录见 [docs/protocol.md](docs/protocol.md)。

## 直接使用

### macOS

已经在本机构建好（Apple Silicon）：

- 安装包：`src-tauri/target/release/bundle/dmg/Yeelight Ambient_0.1.0_aarch64.dmg`
- 应用：`src-tauri/target/release/bundle/macos/Yeelight Ambient.app`

首次开始屏幕同步前，需要给应用授权：

1. 打开「系统设置 → 隐私与安全性 → 屏幕录制」
2. 允许 **Yeelight Ambient**（调试运行 `cargo run` 时则是允许运行它的终端/OpenCode）
3. 重启应用，再点「开始同步」

> 未签名的本地应用第一次打开时，可能要在「系统设置 → 隐私与安全性」里点“仍要打开”。

### Windows

工作流在 `.github/workflows/build.yml`，推到 GitHub 后手动触发（Actions → build → Run workflow）即可得到 exe / msi 产物；也可以在 Windows 上本地构建：

```powershell
npm ci
npm run build
```

产物在 `src-tauri/target/release/bundle/nsis/` 或 `msi/`。

如果只想快速本地生成可执行文件（不打包安装器），安装好 Visual Studio Build Tools（C++）和 Rust 后直接在 `src-tauri` 目录运行：

```powershell
cargo build --release
```

得到 `src-tauri\target\release\yeelight-ambient.exe`，后续迭代增量编译只需几十秒。

### 使用提示

- 关闭窗口默认隐藏到系统托盘，不会退出；要彻底退出用托盘菜单 →「退出」。
- 托盘菜单有「打开主界面」和「开始 / 停止同步」；左键点托盘图标也能呼出窗口。
- 灯光映射卡片里每盏灯右侧有「同步」勾选，可以排除掉不参与同步的设备（比如只让灯带跟随屏幕、挂灯保持原样）；至少保留一盏。同步进行中不能修改勾选，先停止同步再调整。
- 同步进行中，被选中设备的控制会锁定；先停止同步再单独调灯。停止或异常失败时会尽量恢复开始前的灯光状态。

## 开发

需要 Node.js 22+、Rust stable（`cargo`）。

```bash
npm ci
npm run dev          # 启动 Tauri 桌面应用
npm run build:app    # macOS：只打 .app（不会卡在 DMG 的 Finder 布局）
npm run build        # 打完整安装包（Windows 用这个）
```

只用浏览器看界面（原型演示模式，不会控制真灯）：直接用浏览器打开 `src/index.html`。

### 测试

```bash
cd src-tauri
cargo test -- --test-threads=1
cargo test udp_roundtrip_restores_lights -- --ignored --test-threads=1  # 会短暂改动真实灯光并恢复
```

## 目录结构

```
src/                      纯 HTML/CSS/JS 界面（Tauri 加载；也能用浏览器预览）
  index.html
  styles.css
  app.js
  calibration.html        全屏灯带分段校准页
  calibration.css
  calibration.js
src-tauri/                Rust + Tauri 2 后端
  src/
    lib.rs                命令、托盘、窗口、设置、开机自启
    yeelight.rs           SSDP 发现、TCP 控制、UDP 实时会话、状态保存/恢复
    capture.rs            显示器列表、xcap 连续抓屏、按周长百分比分段取色
    sync_engine.rs        同步线程：平滑、阈值、亮度/饱和度、映射、预览推送
    config.rs             同步配置与设置持久化
  capabilities/           Tauri 权限
  icons/                  应用图标
  tauri.conf.json
docs/
  plan.md                 产品与开发计划
  protocol.md             协议笔记和实测记录
  frontend-contract.md    界面与后端对接约定
scripts/probe.py          纯 Python 局域网探测脚本
.github/workflows/build.yml   macOS + Windows 自动构建
```

## 已知限制

- **DRM 视频**：Netflix 等受保护内容抓屏可能是黑屏，属于系统保护，不做绕过。
- **macOS 权限**：没有屏幕录制授权时，开始同步会报错并自动恢复灯光；授权后需重启应用。
- **挂灯左右两区**只在固件 38 上验证过命令可下发，实际分区方向需真机看一眼。
- **灯带总长度位置**可在「精确分段校准…」里把终点调到 10%–120% 周长（中间 8 段自动均分）；硬件仍只有 8 个独立控色段（由 `strip_lenth` 决定），不能增加段数。
- **未做代码签名**：macOS / Windows 可能提示未知开发者。
- **Windows 屏幕捕获**：已在真实 Windows 11 PC 上验证 DXGI GPU 抓屏（半屏红蓝测试画面下灯带 8 段与挂灯颜色正确），GDI 作为兜底；Windows 多显示器选择尚未接入 DXGI 输出枚举（目前只抓主屏）。
