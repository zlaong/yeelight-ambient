# Yeelight Ambient

替代经常崩溃的 Yeelight Station：给桌面两盏 Yeelight 灯做屏幕取色 / 氛围灯同步的小工具。

## 目标

- 屏幕取色 → 灯带 + 屏幕挂灯 RGB 背光同步
- 可选：音乐律动、游戏联动
- 直接走局域网控制，不依赖云端和 Yeelight 账号

## 已确认的硬件（2026-12-20）

| 设备 | 型号 | 局域网 IP | 固件 | 关键能力 | 已验证 |
|---|---|---|---|---|---|
| 幻彩灯带 | `strip8` | 192.168.50.138 | 21 | `set_rgb` / `set_hsv` / `set_bright` / `set_segment_rgb` / `set_music` / UDP 会话 | 读状态、`set_rgb` 改色并恢复 |
| 屏幕挂灯 Pro | `lamp15` | 192.168.50.35 | 38 | RGB 背光走 `bg_set_rgb` / `bg_set_hsv` / `bg_set_power` / `bg_set_bright`，主灯走 `set_ct_abx` / `set_bright`，支持 UDP 会话 | 读状态、`bg_set_rgb` 改背光并恢复 |

同网段的 `strip4`（老灯带）和 `ceiling12`（吸顶灯）不在本项目范围内。

> 设备升级固件或重连路由器后 IP 可能变化，代码里应优先用 SSDP 自动发现，不要写死 IP。

## 当前状态

- 已验证：通过局域网 TCP `55443` 读取状态、控制两盏灯颜色，测试后均恢复原状态。
- 待验证：高帧率流式链路（灯带音乐模式 / 两盏灯的 UDP 会话），用于 30 fps 级别的屏幕同步。
- 尚未开始：屏幕取色、颜色映射、界面、打包。

协议细节和踩坑见 [docs/protocol.md](docs/protocol.md)。

## 本地探测脚本

只依赖 Python 标准库，Mac 和 Windows 都可以跑：

```bash
python3 scripts/probe.py discover
python3 scripts/probe.py state strip8
python3 scripts/probe.py state lamp15
python3 scripts/probe.py color strip8 00FF00
python3 scripts/probe.py color lamp15 00FF00
```

`color` 命令会临时改变灯的颜色，不会自动恢复；测试时记一下原状态。

## 规划

1. 验证高帧率控制链路（UDP 会话 / 音乐模式 / 逐段灯珠）
2. Windows 抓屏取色（优先 Windows Graphics Capture，留意 DRM 视频抓黑问题）
3. 屏幕颜色映射到两盏灯（灯带逐段、挂灯背光分区）
4. 托盘常驻、配置界面、暂停/退出时恢复原灯光
5. 可选：音乐律动、Razer Chroma / 游戏联动

## 目标平台

Windows 10/11 x64（用户那台局域网 PC）；开发与联调目前在 Mac mini 上进行。
