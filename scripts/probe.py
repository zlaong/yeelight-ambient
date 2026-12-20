#!/usr/bin/env python3
"""Minimal Yeelight LAN probe (standard library only).

Usage:
    python3 scripts/probe.py discover
    python3 scripts/probe.py state <ip|model>
    python3 scripts/probe.py color <ip|model> <RRGGBB> [--brightness N]
"""

import argparse
import json
import socket
import sys
import time

SEARCH_ADDR = ("239.255.255.250", 1982)
PORT = 55443

STRIP_PROPS = ["power", "bright", "color_mode", "rgb", "hue", "sat", "ct", "name"]
LAMP_PROPS = [
    "power", "bright", "color_mode", "main_power",
    "bg_power", "bg_bright", "bg_rgb", "bg_hue", "bg_sat", "bg_ct", "bg_lmode",
    "name",
]


def discover(timeout=3.0):
    msg = (
        "M-SEARCH * HTTP/1.1\r\n"
        "HOST: 239.255.255.250:1982\r\n"
        'MAN: "ssdp:discover"\r\n'
        "ST: wifi_bulb\r\n\r\n"
    ).encode()
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    sock.settimeout(0.5)
    sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 2)
    for _ in range(3):
        sock.sendto(msg, SEARCH_ADDR)
        time.sleep(0.2)

    found = {}
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            data, addr = sock.recvfrom(4096)
        except socket.timeout:
            continue
        props = {}
        for line in data.decode(errors="replace").splitlines():
            if ":" in line:
                key, value = line.split(":", 1)
                props[key.strip().lower()] = value.strip()
        if props.get("location"):
            found[addr[0]] = props
    sock.close()
    return found


def resolve(target, devices):
    if target in devices:
        return target
    matches = [ip for ip, info in devices.items() if info.get("model") == target]
    if len(matches) == 1:
        return matches[0]
    if len(matches) > 1:
        raise SystemExit(f"多台设备型号为 {target}: {', '.join(matches)}，请改用 IP")
    raise SystemExit(f"找不到设备 {target}，先运行 discover 查看")


class Light:
    def __init__(self, ip):
        self.ip = ip
        self._next_id = 0

    def send(self, method, params):
        self._next_id += 1
        request_id = self._next_id
        payload = json.dumps({"id": request_id, "method": method, "params": params}) + "\r\n"
        with socket.create_connection((self.ip, PORT), timeout=3) as sock:
            sock.settimeout(3)
            sock.sendall(payload.encode())
            buf = b""
            while b"\n" not in buf:
                chunk = sock.recv(4096)
                if not chunk:
                    break
                buf += chunk
        for line in buf.decode(errors="replace").splitlines():
            try:
                data = json.loads(line)
            except ValueError:
                continue
            if data.get("id") == request_id:
                return data
        raise RuntimeError(f"{self.ip} 没有返回 id={request_id} 的响应")


def show_state(ip, model):
    light = Light(ip)
    props = LAMP_PROPS if model == "lamp15" else STRIP_PROPS
    result = light.send("get_prop", props).get("result")
    if result is None:
        raise SystemExit(f"读取失败: {result}")
    for key, value in zip(props, result):
        print(f"{key:>10}: {value}")


def set_color(ip, model, color_hex, brightness=None):
    value = int(color_hex.lstrip("#"), 16)
    light = Light(ip)
    if brightness is not None:
        if model == "lamp15":
            print(light.send("bg_set_bright", [brightness, "smooth", 200]))
        else:
            print(light.send("set_bright", [brightness, "smooth", 200]))
    if model == "lamp15":
        print(light.send("bg_set_rgb", [value, "smooth", 200]))
    else:
        print(light.send("set_rgb", [value, "smooth", 200]))


def main():
    parser = argparse.ArgumentParser(description="Yeelight LAN probe")
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("discover", help="搜索局域网里的 Yeelight 设备")

    state_parser = sub.add_parser("state", help="读取设备状态")
    state_parser.add_argument("target", help="IP 或型号，如 strip8 / lamp15")

    color_parser = sub.add_parser("color", help="临时改色（不会恢复原状态）")
    color_parser.add_argument("target", help="IP 或型号，如 strip8 / lamp15")
    color_parser.add_argument("color", help="RRGGBB，如 00FF00")
    color_parser.add_argument("--brightness", type=int, choices=range(1, 101), metavar="1-100")
    args = parser.parse_args()

    devices = discover()
    if args.cmd == "discover":
        if not devices:
            print("没有发现 Yeelight 设备")
            return 1
        for ip, info in sorted(devices.items()):
            print(f"{ip:<16} {info.get('model', '?'):<12} fw={info.get('fw_ver', '?')}")
            support = info.get("support", "")
            if support:
                print(f"{'':<16} support: {support}")
        return 0

    ip = resolve(args.target, devices)
    model = devices[ip].get("model", "")
    if args.cmd == "state":
        show_state(ip, model)
    elif args.cmd == "color":
        set_color(ip, model, args.color, args.brightness)
    return 0


if __name__ == "__main__":
    sys.exit(main())
