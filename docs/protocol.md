# Yeelight 局域网协议笔记

## 发现设备

- 组播地址 `239.255.255.250:1982`，发送 `M-SEARCH`，`ST: wifi_bulb`
- 响应字段：`Location: yeelight://<ip>:55443`、`model`、`fw_ver`、`support`
- 2026-12-20 实测：`strip8` 和 `lamp15` 都能正常响应 SSDP
- 同一天在真实 Windows 11 PC（Wi-Fi，192.168.50.86）上：TCP 55443/55444 可直连两盏灯，但 SSDP 组播发出去后 3 秒内收不到任何回包（加防火墙放行规则后仍如此，怀疑路由器/Wi-Fi 组播隔离）。因此发现逻辑加了兜底：SSDP 无结果时扫描本网段 55443 端口，用 `get_prop` 的 `model` / `rgb` / `bg_rgb` / `bg_power` 判断设备类型，只保留灯带和挂灯。

## TCP 控制（基础链路，已验证）

- 连接设备 `55443` 端口，按行发送 JSON：`{"id":1,"method":"get_prop","params":[...]}\r\n`
- 设备会返回 `{"id":1,"result":[...]}`；中间可能夹杂 `{"method":"props","params":{...}}` 状态推送，按 `id` 取结果
- 默认有频率限制，适合低频控制；高频同步需要音乐模式 / UDP 会话

### 灯带 `strip8`

- `get_prop`：`power`、`bright`、`color_mode`、`rgb`、`hue`、`sat`、`ct`
- 改色：`set_rgb [<十进制颜色>, "smooth", 200]`
- 支持 `set_hsv`、`set_bright`、`set_power`、`set_segment_rgb`、`set_music`
- 支持 `udp_sess_new`、`udp_sess_keep_alive`、`udp_chroma_sess_new`

### 屏幕挂灯 `lamp15`

- 主灯和 RGB 背光是两套属性：
  - 主灯：`power` / `bright` / `color_mode` / `ct`，控制用 `set_power`、`set_bright`、`set_ct_abx`
  - 背光：`bg_power` / `bg_bright` / `bg_rgb` / `bg_hue` / `bg_sat` / `bg_lmode`，控制用 `bg_set_rgb`、`bg_set_hsv`、`bg_set_power`、`bg_set_bright`
  - 另有 `main_power`（主灯是否点亮）、`bg_toggle`、`dev_toggle`
- **不支持** `set_rgb` / `set_hsv`，RGB 背光必须用 `bg_set_rgb` / `bg_set_hsv`
- 支持 `bg_set_scene`、`bg_start_cf`、`set_segment_rgb`
- 支持 `udp_sess_new`、`udp_sess_keep_alive`、`udp_chroma_sess_new`，不支持 `set_music`

### 2026-12-20 实测记录

- 测试前：`strip8` 开、亮度 100、颜色 `15676785`（`#EF3571`）；`lamp15` 主灯关、背光开、亮度 100、颜色相同
- `strip8` 发送 `set_rgb [65280, "smooth", 200]` 成功变绿，再发送原色后恢复
- `lamp15` 发送 `bg_set_rgb [65280, "smooth", 200]` 成功变绿，再发送原色后恢复
- 两盏灯的颜色都恢复为 `15676785`，主灯状态未变

## 2026-12-20 高帧率链路实测（已验证）

- UDP 会话：向设备 `55444` 发送 `udp_sess_new`，收到 `udp_sess_token` 后，后续指令带顶层 `token`；每 4–5 秒发一次 `udp_sess_keep_alive`。
- 灯带 `strip8`：
  - `strip_lenth` 属性返回 `8`，即 8 段（属性名就是拼错的 `strip_lenth`）。
  - 整条单色用 `set_rgb [颜色, "sudden", 0]`。
  - 分段用 `set_segment_rgb [8 个颜色整数]`，发送后 `color_mode` 变为 14；再用 `set_rgb` 可恢复整条模式。
- 屏幕挂灯 `lamp15`：
  - 单色 + 亮度用 `bg_set_scene ["color", 颜色, 亮度, 0, "sudden"]`，一次下发颜色和亮度；实测 UDP 下 `bg_set_bright` 也生效。
  - 两段用 `set_segment_rgb [左颜色, 右颜色]`。
  - 白色主灯开关是 `set_power ["on"/"off", "sudden", 0]`，实测背景光不受影响。
- 两条灯带/挂灯的高频指令都不需要等设备回包，靠 keepalive 维持会话。

## 待验证：高帧率链路

参考社区项目 [SignalRGB Yeelight 扩展](https://gitlab.com/signalrgb/yeelight) 的实现：

- 向设备 UDP 端口 `55444` 发送 `udp_sess_new` 拿到 token，再发 `udp_sess_keep_alive` 保活
- 颜色指令：灯带用 `set_rgb`，挂灯背光用 `bg_set_rgb` / `bg_set_bright`
- 灯带逐灯珠：`activate_fx_mode {"mode":"direct"}` 后发 `update_leds`
- 注意：社区资料显示 `lamp15` 的 UDP 会话可能会忽略 `set_bright`，亮度要单独验证

参考 [trn2022v/ambilight-app](https://github.com/trn2022v/ambilight-app) 在 `lamp15`（固件 38）上的实测记录：

- 3 区模式用 `set_segment_rgb` 时，每次发包后约 1 秒内实体旋钮/遥控器会失灵
- 亮度/电源只在会话第一次 `set_segment_rgb` 之前生效；之后不会跟着分段命令恢复
- 长时间空闲的 TCP 连接会被设备关闭，写入不一定立刻报错，需要读回响应确认

## 其他待确认项

- `strip8` 的逐段数量与 `set_segment_rgb` 的参数格式（段数、颜色长度）
- 屏幕取色在 DRM 视频（Netflix 等）下的黑屏问题
- 设备在音乐模式/UDP 会话退出后是否需要恢复状态
