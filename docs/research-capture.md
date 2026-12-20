# 屏幕抓取与氛围灯同步方案调研

日期：2026-12-20  
范围：Windows 为主，参考 macOS；目标是在 4K 屏 + 游戏场景下，把氛围灯同步的 CPU / GPU 占用压到最低。

## 一、结论摘要

- Windows 上抓屏有三条主路线：**GDI**、**DXGI Desktop Duplication（DDA）**、**Windows Graphics Capture（WGC）**。GDI 最慢，DDA 延迟最低且最适合全屏游戏，WGC 最现代、通用性和安全性最好（窗口级抓取、跨适配器）。
- 优秀氛围灯软件的共同做法是：**低分辨率取色 + 分区映射 + 平滑/阈值过滤 + 可调帧率 + GPU 处理 + 抓屏失败时降级**，而不是把原图拷回 CPU 再算颜色。
- 对我们这种只取 8 段 + 1 个背光颜色的场景，最优路径是：
  **DXGI Desktop Duplication 拿桌面纹理 → GPU `CopyResource` + `GenerateMips` 降到约 240×135 → 读回约 130 KB 小图 → CPU 只做几十个采样点平均**；失败时回退到 GDI 整屏缩小。
- 默认帧率不需要高：屏幕氛围 10 fps、游戏增强 20 fps，配合平滑和变化阈值，视觉上已经够用，且大幅降低占用。

## 二、主流软件怎么做

| 软件 | 系统/抓屏方式 | 关键设计 | 值得借鉴的点 |
|---|---|---|---|
| **SignalRGB** | Windows；可配置抓屏，NVIDIA 显卡上会自动使用 NVIDIA 的抓屏接口 | 屏幕分区后取主色映射到灯设备布局；要求无边框全屏、关闭 HDR、主屏；抓屏帧率可调；官方称 CPU/GPU 占用很低 | 把帧率交给用户调；按区域取主色，而不是采样整屏；针对 NVIDIA 走专用硬件抓屏 |
| **Philips Hue Sync** | Windows/macOS 闭源；通过 Hue Entertainment API 推流 | 娱乐区域位置对应屏幕区域，最多约 50 fps | 灯和屏幕物理位置绑定，分区映射是体验核心 |
| **lightmime**（Hue 开源替代） | Linux Wayland：ScreenCast → PipeWire → GStreamer | 每帧先缩到 **64×36**，再在 256×144 网格上在线性光里取平均；自动去黑边；30 fps 只占约 **1% 单核、69 MB 内存** | 缩小分辨率 + 线性光取平均 + 黑边检测；低帧率也能有好观感 |
| **Hyperion / HyperionScreenCap** | 跨平台；Windows 用 DirectX 9/11 抓屏后缩放再发 FlatBuffer/Protobuf；Linux X11 优先 XRender + XShm | 抓屏与主守护进程解耦；裁剪/抽点降采样；推荐 35–40 Hz + 80–120 ms 平滑 | 抓屏组件单独跑；抽点/降采样；平滑参数直接决定观感 |
| **Govee Desktop（DreamView）** | Windows 闭源 | 屏幕区域 ↔ 灯段映射；饱和度/灵敏度可调；提供“CPU 性能模式”让用户选低资源或更炫的效果；锁屏自动熄灯 | 把性能和观感做成可调档位；锁屏/黑场自动处理 |
| **DXcam / D3DShot**（抓屏库） | Windows DXGI Desktop Duplication | DXcam 用 D3D11 复制到 staging + 环形缓冲，1080p 可跑 240+ fps；D3DShot 在 1440p 下约 58 fps；都建议 DDA 为主、WGC 兜底 | 环形缓冲避免每帧分配；先整屏拿纹理，再决定 CPU/GPU 裁剪策略 |

参考链接：

- SignalRGB 屏幕抓取说明：<https://docs.signalrgb.com/gettingstarted/about-screen-capture>
- Govee Desktop 用户手册：<https://desktop.govee.com/user-manual/user-guide>
- lightmime 资源占用与管线：<https://lightmime.pataar.nl/docs/comparison.html>
- Hyperion 文档（Hue / 抓屏）：<https://docs.hyperion-project.org/>
- HyperionScreenCap（DirectX 9/11 抓屏）：<https://github.com/sabaatworld/HyperionScreenCap>
- DXcam：<https://github.com/ra1nty/DXcam> ，D3DShot：<https://github.com/SerpentAI/D3DShot>

## 三、Windows 抓屏方式对比

| 方式 | 原理 | 优点 | 缺点 | 适合场景 |
|---|---|---|---|---|
| **GDI BitBlt / StretchBlt** | 从屏幕设备上下文拷像素 | 实现最简单、兼容老系统 | 4K 下慢；实测单次整屏缩放到 160×90 约 20–30 ms CPU；拿不到部分 DirectComposition 内容 | 兜底方案 |
| **DXGI Desktop Duplication** | 从显卡拿到当前桌面纹理（GPU 纹理） | 延迟最低、支持全屏 DirectX 游戏、可直接在 GPU 上后处理、支持脏矩形元数据 | 只能整屏/按显示器；需保证 D3D 设备与显示器适配器一致；锁屏或切显示模式要重建会话；DRM 内容为黑色 | 游戏/视频氛围灯同步首选 |
| **Windows Graphics Capture（WGC）** | 系统合成器按显示器/窗口输出纹理 | 支持窗口级抓取、跨适配器、兼容 UWP/DirectComposition、无需自己管游戏全屏 | 会有黄色捕获边框/系统选择流程；有回调和帧池开销；跨 GPU 时可能回退到系统内存拷贝，性能变差；老系统有帧率问题 | 需要“只抓某个窗口”或需要用户授权时 |

社区实测（4K 主屏，含拷回内存等待时间）：GDI 约 54 ms、DDA 约 8.7 ms、WGC 约 3–5.5 ms；但这是在**整帧读回**的前提下。对我们这种只取几个区域颜色的用途，GPU 端降采样后只读回百 KB 级小图，DDA 的 CPU 开销可以降到接近 0。

参考：

- Microsoft Desktop Duplication API：<https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api>
- Microsoft Windows.Graphics.Capture：<https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture>
- 三种 API 实测对比（2021）：<https://qiita.com/i_saint/items/ad5b0545873d0cff4604>
- Magpie 抓屏方式对比：<https://github.com/Blinue/Magpie/wiki/Comparison-of-capture-methods>

## 四、优秀软件的共同设计模式

1. **分辨率越低越省**：先缩小再取色。氛围灯最终只有 8 段 + 1 个背光色，不需要 4K 精度；lightmime 只处理 64×36，我们目标是约 240×135 的降采样图。
2. **GPU 干活，CPU 只做决策**：抓屏拿到的是 GPU 纹理，缩放、格式转换尽量留在 GPU；CPU 只读回很小的结果。
3. **按区域采样，而不是取整屏平均**：先定义灯带每段/挂灯背光对应屏幕哪一块，再分别取主色；否则所有灯只能同一个颜色。
4. **平滑 + 变化阈值 + 黑场处理**：画面噪声会让灯闪烁；要做平滑、低亮度/黑色阈值、暂停或退出恢复原来的灯状态（Hyperion 专门有 signal detection 和最小亮度设置）。
5. **帧率可调且不必高**：10–20 fps + 平滑已经足够；Hyperion 推荐 35–40 Hz，lightmime 30 fps；帧率减半，CPU 近似减半。
6. **UI 与采集解耦**：采集在后台线程，预览降低刷新甚至不刷新，不能因为界面重绘抢占采集和游戏的资源（我们之前 5 Hz 预览 + CSS 过渡导致 WebView 占用明显）。
7. **失败降级**：优先高性能路径，遇到权限/远程桌面/驱动兼容问题能回退到简单方案并明确提示。

## 五、我们应用采用的方案

```
Windows:
  IDXGIOutputDuplication.AcquireNextFrame()
        ↓ 桌面纹理（GPU 显存）
  ID3D11DeviceContext.CopyResource  →  带 mip 链的纹理
  ID3D11DeviceContext.GenerateMips  →  自动逐级降采样
  CopySubresourceRegion 到 staging 纹理（约 240×135，约 130 KB）
        ↓ Map 读回小图
  8 段区域 + 挂灯背光区域取色（约 800 个采样点）
        ↓ 平滑 / 饱和度 / 亮度上限 / 变化阈值
  UDP 会话 → 灯带 8 段 + 挂灯背光（10 fps / 20 fps）
  失败时回退 GDI（整屏 StretchBlt 缩到 160×90）

macOS:
  ScreenCaptureKit（通过 xcap）以 Logical 分辨率取帧
        ↓ 同上取色和下发
  需要“屏幕录制”权限
```

为什么用 `GenerateMips` 而不是自己写着色器：

- 同样在 GPU 上完成缩放，不需要运行时编译 HLSL 或打包着色器字节码；
- 颜色格式保持 BGRA8，和桌面纹理一致，可直接 `CopyResource`；
- 读回的小图只有 130 KB 左右，CPU 做采样平均耗时不到 1 ms；
- 如果以后要进一步省掉这次读回，可以再加 compute shader，直接在 GPU 上算出 8 个分区颜色后只读回几十字节。

## 六、实测数据

测试环境：Mac mini 作为控制端；Windows PC 为 Windows 11 专业版、NVIDIA RTX 2080 SUPER、4K 显示器（3840×2160，200% 缩放）、16 线程 CPU；通过 SSH 读取进程 CPU 时间，灯为 `strip8` + `lamp15`。验证 GPU 抓屏时，在 PC 前台跑了一个左半屏红 `#FF2828`、右半屏蓝 `#2878FF` 的测试画面。

| 版本 | 抓屏方式 | 同步帧率 | Rust 进程 CPU | WebView2 CPU | 整机占比（16 线程） | 备注 |
|---|---|---|---|---|---|---|
| 初始版 | xcap 4K 整帧（WGC/DXGI） | 6–12 fps | ~1.3 核（约 81%） | ~0.6 核（约 38%） | ~11.7% | 4K 每帧复制 33 MB，明显拖慢游戏 |
| 空载（去掉毛玻璃/动画后） | — | 未同步 | ≈0 | ≈0 | ≈0% | 4 秒采样内只有 0.02s 级活动 |
| GDI 缩放版 | GDI StretchBlt 160×90，20 fps 目标，5 Hz 预览 | 16–18 fps | ~0.42 核（约 42%） | ~0.41 核（约 41%） | ~5.2% | 比初始版低一半，但仍会占近一个核 |
| DXGI + `GenerateMips` 降采样 | DXGI 桌面纹理 → mip 链 | — | — | — | — | 初始化成功，但读回全黑；该路径在 RTX 2080 SUPER 驱动上没有产出有效画面，已放弃 |
| **DXGI + GPU 着色器缩放（最终）** | DXGI 桌面纹理 → 像素着色器画到 240×135 RGBA 目标 → 读回约 130 KB；GDI 作初始帧和兜底 | 稳定 **10.0 fps**（屏幕氛围模式目标 10 fps） | **0.047s / 4s ≈ 1.2% 单核** | **0.125s / 4s ≈ 3.1% 单核**（应用在前台、预览 2.5 Hz 刷新） | **~0.27%** | 测试画面下灯带 8 段和挂灯背光颜色正确匹配（左红右蓝、中间混合，挂灯为平均紫色）；停止后灯光恢复原状 |

补充观察：

- 窗口在后台（例如全屏游戏时）`renderPreview` 会跳过 DOM 更新，WebView2 的 3.1% 单核开销还会进一步下降；Rust 抓屏线程本身只占约 1% 单核左右。
- 同步时“停止”耗时约 1.6 秒，主要是线程退出和恢复灯状态的 TCP 交互。
- DXGI 在桌面暂时无更新时会返回 `LastPresentTime == 0` 的空帧，必须忽略并沿用上一帧；冷启动时用一次 GDI 抓取作为初始帧，避免等桌面第一次变化前黑屏。
- 此前界面上的 `backdrop-filter` 模糊、背光 `filter: blur(32px)` 以及同步时的两个呼吸点循环动画都会在 4K 200% 缩放下持续占用 WebView2/GPU；去掉后空闲占用接近 0。

## 七、后续可优化

- 如果还想把 Rust 抓屏的约 1% 单核再省掉，可以把读回 240×135 小图改成 compute shader 直接在 GPU 上算好 8 段 + 背光颜色，只读回几十字节。
- 增加“抓到黑场/锁屏自动暂停”“切到全屏游戏自动提高帧率”等行为。
- macOS 若需要进一步省资源，可绕过 xcap 直接用 `SCStreamConfiguration` 指定更小的输出宽高，让系统合成器先降采样。
- Windows 多显示器选择目前占位：DXGI 实现可按显示器枚举输出，后续接入界面上的显示器下拉框。
- 本地 Windows 构建：在 `192.168.50.86` 上装一次 Rust + VS Build Tools 后，可以直接同步源码到 PC 本地 `cargo build --release`，不必每次等 GitHub Actions。
