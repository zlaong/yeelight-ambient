use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const SSDP_ADDR: &str = "239.255.255.250:1982";
const TCP_PORT: u16 = 55443;
const UDP_PORT: u16 = 55444;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub kind: String,
    pub model: String,
    pub display_name: String,
    pub ip: String,
    pub firmware: String,
    pub support: String,
    pub online: bool,
    pub segment_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LightSnapshot {
    pub model: String,
    pub power_on: bool,
    pub bright: u32,
    pub color_mode: u32,
    pub rgb: u32,
    pub hue: u32,
    pub sat: u32,
    pub ct: u32,
    pub strip_length: u32,
    pub main_power: bool,
    pub bg_power: bool,
    pub bg_bright: u32,
    pub bg_rgb: u32,
    pub bg_hue: u32,
    pub bg_sat: u32,
    pub bg_lmode: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceView {
    pub kind: String,
    pub model: String,
    pub display_name: String,
    pub ip: String,
    pub firmware: String,
    pub online: bool,
    pub segment_count: u32,
    pub power: bool,
    pub brightness: u32,
    pub rgb: String,
    pub main_power: Option<bool>,
    pub main_brightness: Option<u32>,
    pub main_ct: Option<u32>,
    pub backlight_power: Option<bool>,
    pub backlight_brightness: Option<u32>,
    pub error: Option<String>,
}

pub fn rgb_hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

#[cfg(test)]
pub fn hex_to_rgb(hex: &str) -> Option<u32> {
    u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).ok()
}

pub fn rgb_int(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn supported_kind(model: &str, support: &str) -> Option<&'static str> {
    if support.contains("bg_set_rgb") {
        Some("lamp")
    } else if support.contains("set_rgb") && (model.starts_with("strip") || model.starts_with("color")) {
        Some("strip")
    } else {
        None
    }
}

fn display_name_for(model: &str) -> String {
    match model {
        "strip8" => "幻彩灯带".into(),
        "lamp15" => "屏幕挂灯 Pro".into(),
        m if m.starts_with("strip") => "彩光灯带".into(),
        m if m.starts_with("lamp") => "屏幕挂灯".into(),
        other => other.to_string(),
    }
}

fn known_segment_count(model: &str) -> u32 {
    match model {
        "strip8" => 8,
        "lamp15" => 2,
        _ => 0,
    }
}

pub fn discover(timeout: Duration) -> Result<Vec<DeviceInfo>, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("无法创建发现套接字：{e}"))?;
    socket
        .set_read_timeout(Some(Duration::from_millis(220)))
        .map_err(|e| e.to_string())?;
    let message = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1982\r\nMAN: \"ssdp:discover\"\r\nST: wifi_bulb\r\n\r\n";
    for _ in 0..3 {
        socket
            .send_to(message.as_bytes(), SSDP_ADDR)
            .map_err(|e| format!("搜索设备失败：{e}"))?;
        thread::sleep(Duration::from_millis(120));
    }

    let deadline = Instant::now() + timeout;
    let mut found: HashMap<String, DeviceInfo> = HashMap::new();
    let mut buffer = [0u8; 4096];

    while Instant::now() < deadline {
        match socket.recv_from(&mut buffer) {
            Ok((size, _)) => {
                let text = String::from_utf8_lossy(&buffer[..size]);
                let mut headers: HashMap<String, String> = HashMap::new();
                for line in text.lines() {
                    if let Some((key, value)) = line.split_once(':') {
                        headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
                    }
                }
                let location = match headers.get("location") {
                    Some(value) => value.clone(),
                    None => continue,
                };
                let ip = location
                    .trim_start_matches("yeelight://")
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                if ip.is_empty() {
                    continue;
                }
                let model = headers.get("model").cloned().unwrap_or_default();
                let support = headers.get("support").cloned().unwrap_or_default();
                let kind = match supported_kind(&model, &support) {
                    Some(kind) => kind,
                    None => continue,
                };
                let id = headers
                    .get("id")
                    .cloned()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| ip.clone());
                found.insert(
                    ip.clone(),
                    DeviceInfo {
                        id,
                        kind: kind.to_string(),
                        display_name: display_name_for(&model),
                        model: model.clone(),
                        ip,
                        firmware: headers.get("fw_ver").cloned().unwrap_or_default(),
                        support,
                        online: true,
                        segment_count: known_segment_count(&model),
                    },
                );
            }
            Err(_) => continue,
        }
    }

    let mut devices: Vec<DeviceInfo> = found.into_values().collect();
    if devices.is_empty() {
        // 有些 Windows 无线网络/防火墙会拦掉组播或单播回包，退回扫本网段 TCP 55443。
        devices = scan_subnet_tcp();
    }
    devices.sort_by_key(|d| if d.kind == "strip" { 0 } else { 1 });
    Ok(devices)
}

fn is_lan_ipv4(ip: &Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 10
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 168)
}

fn primary_lan_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if is_lan_ipv4(&ip) => Some(ip),
        _ => None,
    }
}

fn lan_subnets() -> Vec<[u8; 3]> {
    let mut addresses = Vec::new();
    if let Some(ip) = primary_lan_ipv4() {
        addresses.push(ip);
    } else if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for interface in interfaces {
            if let if_addrs::IfAddr::V4(v4) = interface.addr {
                if is_lan_ipv4(&v4.ip) && !addresses.contains(&v4.ip) {
                    addresses.push(v4.ip);
                }
            }
        }
    }
    let mut subnets = Vec::new();
    for ip in addresses {
        let octets = ip.octets();
        let subnet = [octets[0], octets[1], octets[2]];
        if !subnets.contains(&subnet) {
            subnets.push(subnet);
        }
    }
    subnets
}

fn probe_device(ip: Ipv4Addr) -> Option<DeviceInfo> {
    let ip_text = ip.to_string();
    let props = ["model", "fw_ver", "rgb", "bg_rgb", "bg_power", "strip_lenth"];
    let values = get_prop(&ip_text, &props).ok()?;
    let map: HashMap<&str, String> = props.iter().cloned().zip(values.into_iter()).collect();
    let get = |key: &str| {
        map.get(key)
            .map(|value| value.trim().to_string())
            .unwrap_or_default()
    };
    let model = get("model");
    if model.is_empty() {
        return None;
    }
    let rgb = get("rgb");
    let bg_rgb = get("bg_rgb");
    let bg_power = get("bg_power");
    let kind = if model.starts_with("lamp") && (!bg_rgb.is_empty() || !bg_power.is_empty()) {
        "lamp"
    } else if !rgb.is_empty() && (model.starts_with("strip") || model.starts_with("color")) {
        "strip"
    } else {
        return None;
    };
    let strip_length = parse_u32(&get("strip_lenth"));
    let segment_count = if strip_length > 0 {
        strip_length
    } else {
        known_segment_count(&model)
    };
    Some(DeviceInfo {
        id: format!("tcp:{ip_text}"),
        kind: kind.to_string(),
        display_name: display_name_for(&model),
        model,
        ip: ip_text,
        firmware: get("fw_ver"),
        support: if kind == "lamp" {
            "bg_set_rgb".into()
        } else {
            "set_rgb".into()
        },
        online: true,
        segment_count,
    })
}

fn scan_subnet_tcp() -> Vec<DeviceInfo> {
    let subnets = lan_subnets();
    if subnets.is_empty() {
        return Vec::new();
    }
    let mut targets = Vec::new();
    for subnet in subnets {
        for host in 1..=254u8 {
            targets.push(Ipv4Addr::new(subnet[0], subnet[1], subnet[2], host));
        }
    }
    let workers = 48usize;
    let (sender, receiver) = mpsc::channel::<Ipv4Addr>();
    let mut handles = Vec::new();
    for worker in 0..workers {
        let sender = sender.clone();
        let worker_targets = targets.clone();
        handles.push(thread::spawn(move || {
            for ip in worker_targets.into_iter().skip(worker).step_by(workers) {
                let addr = SocketAddr::from((ip, TCP_PORT));
                if TcpStream::connect_timeout(&addr, Duration::from_millis(280)).is_ok() {
                    let _ = sender.send(ip);
                }
            }
        }));
    }
    drop(sender);
    let mut open_hosts: Vec<Ipv4Addr> = receiver.iter().collect();
    for handle in handles {
        let _ = handle.join();
    }
    open_hosts.sort();
    open_hosts.into_iter().filter_map(probe_device).collect()
}

struct TcpConn {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    next_id: u32,
}

impl TcpConn {
    fn connect(ip: &str) -> Result<Self, String> {
        let addr: SocketAddr = format!("{ip}:{TCP_PORT}")
            .parse()
            .map_err(|e| format!("设备地址无效：{e}"))?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
            .map_err(|e| format!("连接 {ip} 失败：{e}"))?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(2))).ok();
        let reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        Ok(Self {
            writer: stream,
            reader,
            next_id: 1,
        })
    }

    fn write_line(&mut self, method: &str, params: Value) -> Result<u32, String> {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({"id": id, "method": method, "params": params}).to_string();
        self.writer
            .write_all(line.as_bytes())
            .and_then(|_| self.writer.write_all(b"\r\n"))
            .and_then(|_| self.writer.flush())
            .map_err(|e| format!("发送指令失败：{e}"))?;
        Ok(id)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.write_line(method, params)?;
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if Instant::now() > deadline {
                return Err("设备响应超时".into());
            }
            let mut line = String::new();
            let size = self
                .reader
                .read_line(&mut line)
                .map_err(|e| format!("读取设备响应失败：{e}"))?;
            if size == 0 {
                return Err("设备关闭了连接".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if value.get("id").and_then(|x| x.as_u64()) == Some(id as u64) {
                    if let Some(error) = value.get("error") {
                        return Err(format!("设备返回错误：{error}"));
                    }
                    return Ok(value);
                }
            }
        }
    }

    /// 发送指令并等待同一 id 的响应，顺带起到逐条限速的作用。
    fn send(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.request(method, params).map(|_| ())
    }
}

pub fn get_prop(ip: &str, props: &[&str]) -> Result<Vec<String>, String> {
    let mut conn = TcpConn::connect(ip)?;
    let params = serde_json::to_value(props).map_err(|e| e.to_string())?;
    let response = conn.request("get_prop", params)?;
    let array = response
        .get("result")
        .and_then(|value| value.as_array())
        .ok_or_else(|| "设备没有返回属性列表".to_string())?;
    Ok(array.iter().map(value_to_string).collect())
}

fn parse_u32(text: &str) -> u32 {
    text.trim().parse::<u32>().unwrap_or(0)
}

pub fn snapshot(ip: &str, kind: &str) -> Result<LightSnapshot, String> {
    let props: Vec<&str> = if kind == "lamp" {
        vec![
            "power",
            "bright",
            "color_mode",
            "main_power",
            "bg_power",
            "bg_bright",
            "bg_rgb",
            "bg_hue",
            "bg_sat",
            "bg_ct",
            "bg_lmode",
            "ct",
            "strip_lenth",
            "model",
        ]
    } else {
        vec![
            "power",
            "bright",
            "color_mode",
            "rgb",
            "hue",
            "sat",
            "ct",
            "strip_lenth",
            "model",
        ]
    };
    let values = get_prop(ip, &props)?;
    let map: HashMap<&str, String> = props
        .iter()
        .cloned()
        .zip(values.into_iter())
        .collect();
    let get = |key: &str| map.get(key).map(|s| s.as_str()).unwrap_or("");
    let mut snap = LightSnapshot {
        model: get("model").to_string(),
        strip_length: parse_u32(get("strip_lenth")),
        ..Default::default()
    };
    if kind == "lamp" {
        snap.power_on = get("main_power") == "on" || (get("main_power").is_empty() && get("power") == "on");
        snap.bright = parse_u32(get("bright"));
        snap.color_mode = parse_u32(get("color_mode"));
        snap.ct = parse_u32(get("ct"));
        snap.main_power = get("main_power") == "on";
        snap.bg_power = get("bg_power") == "on";
        snap.bg_bright = parse_u32(get("bg_bright"));
        snap.bg_rgb = parse_u32(get("bg_rgb"));
        snap.bg_hue = parse_u32(get("bg_hue"));
        snap.bg_sat = parse_u32(get("bg_sat"));
        snap.bg_lmode = parse_u32(get("bg_lmode"));
        snap.rgb = snap.bg_rgb;
    } else {
        snap.power_on = get("power") == "on";
        snap.bright = parse_u32(get("bright"));
        snap.color_mode = parse_u32(get("color_mode"));
        snap.rgb = parse_u32(get("rgb"));
        snap.hue = parse_u32(get("hue"));
        snap.sat = parse_u32(get("sat"));
        snap.ct = parse_u32(get("ct"));
    }
    Ok(snap)
}

pub fn device_view(device: &DeviceInfo) -> DeviceView {
    match snapshot(&device.ip, &device.kind) {
        Ok(snap) => {
            let segment_count = if snap.strip_length > 0 {
                snap.strip_length
            } else {
                device.segment_count
            };
            if device.kind == "lamp" {
                DeviceView {
                    kind: device.kind.clone(),
                    model: device.model.clone(),
                    display_name: device.display_name.clone(),
                    ip: device.ip.clone(),
                    firmware: device.firmware.clone(),
                    online: true,
                    segment_count,
                    power: snap.main_power,
                    brightness: snap.bright,
                    rgb: rgb_hex(snap.bg_rgb),
                    main_power: Some(snap.main_power),
                    main_brightness: Some(snap.bright),
                    main_ct: Some(snap.ct),
                    backlight_power: Some(snap.bg_power),
                    backlight_brightness: Some(snap.bg_bright),
                    error: None,
                }
            } else {
                DeviceView {
                    kind: device.kind.clone(),
                    model: device.model.clone(),
                    display_name: device.display_name.clone(),
                    ip: device.ip.clone(),
                    firmware: device.firmware.clone(),
                    online: true,
                    segment_count,
                    power: snap.power_on,
                    brightness: snap.bright,
                    rgb: rgb_hex(snap.rgb),
                    main_power: None,
                    main_brightness: None,
                    main_ct: None,
                    backlight_power: None,
                    backlight_brightness: None,
                    error: None,
                }
            }
        }
        Err(error) => DeviceView {
            kind: device.kind.clone(),
            model: device.model.clone(),
            display_name: device.display_name.clone(),
            ip: device.ip.clone(),
            firmware: device.firmware.clone(),
            online: false,
            segment_count: device.segment_count,
            power: false,
            brightness: 0,
            rgb: "#000000".into(),
            main_power: None,
            main_brightness: None,
            main_ct: None,
            backlight_power: None,
            backlight_brightness: None,
            error: Some(error),
        },
    }
}

fn send_single(ip: &str, method: &str, params: Value) -> Result<(), String> {
    let mut conn = TcpConn::connect(ip)?;
    conn.send(method, params)
}

pub fn set_strip_power(ip: &str, on: bool) -> Result<(), String> {
    send_single(ip, "set_power", json!([if on { "on" } else { "off" }, "sudden", 0]))
}

pub fn set_strip_brightness(ip: &str, value: u32) -> Result<(), String> {
    send_single(
        ip,
        "set_bright",
        json!([value.clamp(1, 100), "sudden", 0]),
    )
}

pub fn set_lamp_backlight_power(ip: &str, on: bool) -> Result<(), String> {
    send_single(
        ip,
        "bg_set_power",
        json!([if on { "on" } else { "off" }, "sudden", 0]),
    )
}

pub fn set_lamp_backlight_brightness(ip: &str, value: u32) -> Result<(), String> {
    send_single(
        ip,
        "bg_set_bright",
        json!([value.clamp(1, 100), "sudden", 0]),
    )
}

pub fn set_lamp_main_power(ip: &str, on: bool) -> Result<(), String> {
    send_single(ip, "set_power", json!([if on { "on" } else { "off" }, "sudden", 0]))
}

pub fn set_lamp_main_temp(ip: &str, kelvin: u32) -> Result<(), String> {
    send_single(
        ip,
        "set_ct_abx",
        json!([kelvin.clamp(1700, 6500), "sudden", 0]),
    )
}

/// 开始同步前确保通道处于可写状态（灯带开机、挂灯背光开启）。
pub fn prepare_for_sync(ip: &str, kind: &str, snap: &LightSnapshot) -> Result<(), String> {
    let mut conn = TcpConn::connect(ip)?;
    if kind == "lamp" {
        if !snap.bg_power {
            conn.send("bg_set_power", json!(["on", "sudden", 0]))?;
        }
    } else if !snap.power_on {
        conn.send("set_power", json!(["on", "sudden", 0]))?;
    }
    Ok(())
}

/// 恢复同步前的灯光状态。
pub fn restore_snapshot(ip: &str, kind: &str, snap: &LightSnapshot) -> Result<(), String> {
    let mut conn = TcpConn::connect(ip)?;
    if kind == "lamp" {
        conn.send(
            "bg_set_power",
            json!([if snap.bg_power { "on" } else { "off" }, "sudden", 0]),
        )
        .ok();
        if snap.bg_power {
            conn.send(
                "bg_set_bright",
                json!([snap.bg_bright.clamp(1, 100), "sudden", 0]),
            )
            .ok();
            conn.send("bg_set_rgb", json!([snap.bg_rgb, "sudden", 0]))
                .ok();
        }
    } else {
        conn.send("set_power", json!(["on", "sudden", 0])).ok();
        conn.send(
            "set_bright",
            json!([snap.bright.clamp(1, 100), "sudden", 0]),
        )
        .ok();
        if snap.color_mode == 14 && snap.strip_length > 0 {
            let colors = vec![snap.rgb; snap.strip_length as usize];
            if let Ok(params) = serde_json::to_value(colors) {
                conn.send("set_segment_rgb", params).ok();
            }
        } else {
            conn.send("set_rgb", json!([snap.rgb, "sudden", 0])).ok();
        }
        if !snap.power_on {
            conn.send("set_power", json!(["off", "sudden", 0])).ok();
        }
    }
    Ok(())
}

/// 静态场景：不经过屏幕同步，直接把两盏灯设成固定颜色。
pub fn apply_static_scene(
    strip_ip: Option<&str>,
    lamp_ip: Option<&str>,
    strip_colors: Vec<u32>,
    strip_segment_mode: bool,
    lamp_rgb: u32,
    lamp_brightness: u32,
) -> Result<(), String> {
    if let Some(ip) = strip_ip {
        let mut conn = TcpConn::connect(ip)?;
        conn.send("set_power", json!(["on", "sudden", 0])).ok();
        conn.send("set_bright", json!([100, "sudden", 0])).ok();
        if strip_segment_mode && !strip_colors.is_empty() {
            let params = serde_json::to_value(&strip_colors).map_err(|e| e.to_string())?;
            conn.send("set_segment_rgb", params)?;
        } else {
            let color = *strip_colors.first().unwrap_or(&0xFF_FFFF);
            conn.send("set_rgb", json!([color, "sudden", 0]))?;
        }
    }
    if let Some(ip) = lamp_ip {
        let mut conn = TcpConn::connect(ip)?;
        conn.send("bg_set_power", json!(["on", "sudden", 0])).ok();
        conn.send(
            "bg_set_bright",
            json!([lamp_brightness.clamp(1, 100), "sudden", 0]),
        )
        .ok();
        conn.send("bg_set_rgb", json!([lamp_rgb, "sudden", 0])).ok();
    }
    Ok(())
}

/// 高速 UDP 会话（设备端口 55444）。
pub struct UdpSession {
    socket: UdpSocket,
    token: String,
    next_id: u32,
    last_keepalive: Instant,
}

impl UdpSession {
    pub fn open(ip: &str) -> Result<Self, String> {
        let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("创建实时会话失败：{e}"))?;
        let addr: SocketAddr = format!("{ip}:{UDP_PORT}")
            .parse()
            .map_err(|e| format!("设备地址无效：{e}"))?;
        socket
            .connect(addr)
            .map_err(|e| format!("连接设备实时端口失败：{e}"))?;
        socket
            .set_read_timeout(Some(Duration::from_millis(120)))
            .ok();

        let mut packet = br#"{"id":0,"method":"udp_sess_new","params":[]}"#.to_vec();
        packet.extend_from_slice(b"\r\n");
        socket
            .send(&packet)
            .map_err(|e| format!("请求实时会话失败：{e}"))?;

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut token = String::new();
        let mut buffer = [0u8; 2048];
        while Instant::now() < deadline {
            match socket.recv(&mut buffer) {
                Ok(size) => {
                    if let Ok(value) = serde_json::from_slice::<Value>(&buffer[..size]) {
                        if let Some(found) = value
                            .get("params")
                            .and_then(|p| p.get("token"))
                            .and_then(|t| t.as_str())
                        {
                            token = found.to_string();
                            break;
                        }
                    }
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(error) => return Err(format!("等待实时会话令牌失败：{error}")),
            }
        }
        if token.is_empty() {
            return Err(format!("设备 {ip} 没有返回实时会话令牌"));
        }
        let mut session = Self {
            socket,
            token,
            next_id: 0,
            last_keepalive: Instant::now(),
        };
        session.keepalive()?;
        Ok(session)
    }

    fn drain(&self) {
        let _ = self.socket.set_nonblocking(true);
        let mut buffer = [0u8; 1024];
        loop {
            match self.socket.recv(&mut buffer) {
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let _ = self.socket.set_nonblocking(false);
    }

    fn send_line(&self, line: &str) -> Result<(), String> {
        self.socket
            .send(line.as_bytes())
            .map(|_| ())
            .map_err(|e| format!("发送实时指令失败：{e}"))
    }

    pub fn keepalive(&mut self) -> Result<(), String> {
        self.drain();
        self.next_id += 1;
        let line = json!({
            "id": self.next_id,
            "method": "udp_sess_keep_alive",
            "params": ["keeplive_interval", 10],
            "token": self.token
        })
        .to_string()
            + "\r\n";
        self.send_line(&line)?;
        self.last_keepalive = Instant::now();
        Ok(())
    }

    pub fn command(&mut self, method: &str, params: Value) -> Result<(), String> {
        if self.last_keepalive.elapsed() > Duration::from_secs(4) {
            self.keepalive()?;
        }
        self.next_id += 1;
        let line = json!({
            "id": self.next_id,
            "method": method,
            "params": params,
            "token": self.token
        })
        .to_string()
            + "\r\n";
        self.send_line(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_helpers_roundtrip() {
        assert_eq!(hex_to_rgb("#EF3571"), Some(15_676_785));
        assert_eq!(rgb_hex(15_676_785), "#EF3571");
        assert_eq!(rgb_int(0xEF, 0x35, 0x71), 15_676_785);
    }

    #[test]
    fn tcp_scan_finds_supported_lights() {
        let devices = scan_subnet_tcp();
        assert!(
            devices.iter().any(|device| device.kind == "strip"),
            "TCP 扫描没有发现灯带：{devices:?}"
        );
        assert!(
            devices.iter().any(|device| device.kind == "lamp"),
            "TCP 扫描没有发现屏幕挂灯：{devices:?}"
        );
    }

    #[test]
    fn discovers_supported_lights_and_reads_state() {
        let devices = discover(Duration::from_millis(2600)).expect("SSDP 发现失败");
        assert!(
            devices.iter().any(|device| device.kind == "strip"),
            "没有发现灯带：{devices:?}"
        );
        assert!(
            devices.iter().any(|device| device.kind == "lamp"),
            "没有发现屏幕挂灯：{devices:?}"
        );
        for device in &devices {
            let snap = snapshot(&device.ip, &device.kind).expect("读取状态失败");
            if device.kind == "strip" {
                assert!(snap.strip_length >= 1, "灯带没有返回分段数");
            } else if device.kind == "lamp" {
                assert!(snap.bg_bright >= 1, "挂灯背光亮度异常");
            }
        }
    }

    #[test]
    #[ignore = "会短暂改动真实灯光并恢复"]
    fn udp_roundtrip_restores_lights() {
        let devices = discover(Duration::from_millis(2600)).expect("SSDP 发现失败");
        let strip = devices
            .iter()
            .find(|device| device.kind == "strip")
            .expect("没有灯带");
        let lamp = devices
            .iter()
            .find(|device| device.kind == "lamp")
            .expect("没有挂灯");

        let strip_before = snapshot(&strip.ip, "strip").expect("读取灯带状态");
        let mut strip_session = UdpSession::open(&strip.ip).expect("灯带 UDP 会话");
        strip_session
            .command("set_rgb", json!([0x00FF00, "sudden", 0]))
            .expect("灯带改色");
        std::thread::sleep(Duration::from_millis(400));
        let strip_mid = snapshot(&strip.ip, "strip").expect("读取灯带状态");
        assert_eq!(strip_mid.rgb, 0x00FF00);
        restore_snapshot(&strip.ip, "strip", &strip_before).expect("恢复灯带");

        let lamp_before = snapshot(&lamp.ip, "lamp").expect("读取挂灯状态");
        let mut lamp_session = UdpSession::open(&lamp.ip).expect("挂灯 UDP 会话");
        lamp_session
            .command(
                "bg_set_scene",
                json!(["color", 0x00FF00, 60, 0, "sudden"]),
            )
            .expect("挂灯改色");
        std::thread::sleep(Duration::from_millis(400));
        let lamp_mid = snapshot(&lamp.ip, "lamp").expect("读取挂灯状态");
        assert_eq!(lamp_mid.bg_rgb, 0x00FF00);
        assert_eq!(lamp_mid.bg_bright, 60);
        restore_snapshot(&lamp.ip, "lamp", &lamp_before).expect("恢复挂灯");

        let strip_after = snapshot(&strip.ip, "strip").expect("读取灯带状态");
        let lamp_after = snapshot(&lamp.ip, "lamp").expect("读取挂灯状态");
        assert_eq!(strip_after.rgb, strip_before.rgb);
        assert_eq!(strip_after.power_on, strip_before.power_on);
        assert_eq!(lamp_after.bg_rgb, lamp_before.bg_rgb);
        assert_eq!(lamp_after.bg_bright, lamp_before.bg_bright);
        assert_eq!(lamp_after.bg_power, lamp_before.bg_power);
    }

    #[test]
    #[ignore = "会短暂改动真实灯光并恢复"]
    fn static_scene_applies_and_restores() {
        let devices = discover(Duration::from_millis(2600)).expect("SSDP 发现失败");
        let strip = devices
            .iter()
            .find(|device| device.kind == "strip")
            .expect("没有灯带");
        let lamp = devices
            .iter()
            .find(|device| device.kind == "lamp")
            .expect("没有挂灯");

        let strip_before = snapshot(&strip.ip, "strip").expect("读取灯带状态");
        let lamp_before = snapshot(&lamp.ip, "lamp").expect("读取挂灯状态");

        let colors = vec![
            0xFF3D81, 0xA855F7, 0x6366F1, 0x22D3EE, 0x22D3EE, 0x6366F1, 0xA855F7, 0xFF3D81,
        ];
        apply_static_scene(
            Some(&strip.ip),
            Some(&lamp.ip),
            colors,
            true,
            0x22D3EE,
            85,
        )
        .expect("应用静态场景");

        std::thread::sleep(Duration::from_millis(500));
        let strip_mid = snapshot(&strip.ip, "strip").expect("读取灯带状态");
        let lamp_mid = snapshot(&lamp.ip, "lamp").expect("读取挂灯状态");
        assert_eq!(strip_mid.color_mode, 14, "灯带应处于分段模式");
        assert_eq!(lamp_mid.bg_rgb, 0x22D3EE);
        assert_eq!(lamp_mid.bg_bright, 85);

        restore_snapshot(&strip.ip, "strip", &strip_before).expect("恢复灯带");
        restore_snapshot(&lamp.ip, "lamp", &lamp_before).expect("恢复挂灯");

        let strip_after = snapshot(&strip.ip, "strip").expect("读取灯带状态");
        let lamp_after = snapshot(&lamp.ip, "lamp").expect("读取挂灯状态");
        assert_eq!(strip_after.rgb, strip_before.rgb);
        assert_eq!(strip_after.color_mode, strip_before.color_mode);
        assert_eq!(lamp_after.bg_rgb, lamp_before.bg_rgb);
        assert_eq!(lamp_after.bg_bright, lamp_before.bg_bright);
    }
}
