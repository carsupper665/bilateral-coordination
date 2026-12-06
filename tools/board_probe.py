import argparse, socket, struct, sys, threading, time
from contextlib import ExitStack
from dataclasses import dataclass

FRAME_LEN, SYNC, VERSION, CHANNEL_MASK, SEND_HZ = 40, b"\xAA\x55", 1, 0x0F, 80
# 波形常數：FL, FR, RL, RR
ZERO_OFFSET = (8000, -5000, 12000, 3000)
PRESS_TOTAL = 300000
FRONT_PRESS, REAR_PRESS, RAMP_MS = int(PRESS_TOTAL * 0.4), PRESS_TOTAL - int(PRESS_TOTAL * 0.4), 100
_HEADER_STRUCT, _CRC_STRUCT = struct.Struct("<2sBH4I4iB"), struct.Struct("<H")


@dataclass
class SensorFrame:
    version: int
    seq: int
    t_ms: tuple[int, int, int, int]
    raw: tuple[int, int, int, int]
    valid_mask: int


@dataclass
class DecodeStats:
    frames: int = 0
    comm_errors: int = 0
    missing_frames: int = 0
    seq_resets: int = 0
    discarded_bytes: int = 0


@dataclass(frozen=True)
class FootState:
    pressed: bool = False
    changed_ms: int = 0
    start_level: float = 0.0


def crc16_ccitt_false(data: bytes) -> int:
    crc = 0xFFFF
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = (((crc << 1) ^ 0x1021) if (crc & 0x8000) else (crc << 1)) & 0xFFFF
    return crc


def encode_frame(seq: int, t_ms: tuple[int, ...], raw: tuple[int, ...], valid_mask: int = CHANNEL_MASK, version: int = VERSION) -> bytes:
    body = _HEADER_STRUCT.pack(SYNC, version, seq & 0xFFFF, *t_ms, *raw, valid_mask & CHANNEL_MASK)
    return body + _CRC_STRUCT.pack(crc16_ccitt_false(body[2:]))


class Decoder:
    def __init__(self) -> None:
        self._buf = bytearray()
        self._last_seq: int | None = None
        self.stats = DecodeStats()

    def push(self, data: bytes) -> list[SensorFrame]:
        frames: list[SensorFrame] = []
        for byte in data:
            self._buf.append(byte)
            self._align()
            if len(self._buf) < FRAME_LEN:
                continue
            if _CRC_STRUCT.unpack_from(self._buf, 38)[0] != crc16_ccitt_false(self._buf[2:38]) or self._buf[2] != VERSION:
                self.stats.comm_errors += 1
                self._discard(1)
                self._align()
                continue
            _, ver, seq, *rest = _HEADER_STRUCT.unpack_from(self._buf, 0)
            frame = SensorFrame(ver, seq, tuple(rest[:4]), tuple(rest[4:8]), rest[8] & CHANNEL_MASK)
            if self._last_seq is not None:
                diff = (frame.seq - self._last_seq - 1) & 0xFFFF
                if diff < 32768:
                    self.stats.missing_frames += diff
                else:
                    self.stats.seq_resets += 1
            self._last_seq, self.stats.frames = frame.seq, self.stats.frames + 1
            frames.append(frame)
            self._buf.clear()
        return frames

    def _align(self) -> None:
        if self._buf.startswith(SYNC):
            return
        idx = self._buf.find(SYNC)
        keep = 1 if idx == -1 and self._buf and self._buf[-1] == SYNC[0] else 0
        self._discard(idx if idx != -1 else len(self._buf) - keep)

    def _discard(self, count: int) -> None:
        if count > 0:
            del self._buf[:count]
            self.stats.discarded_bytes += count


def foot_level(t_ms: int, state: FootState) -> float:
    dt = max(0, t_ms - state.changed_ms) / RAMP_MS
    return min(1.0, state.start_level + dt) if state.pressed else max(0.0, state.start_level - dt)


def waveform(t_ms: int, left: FootState, right: FootState) -> tuple[int, int, int, int]:
    lv, rv = foot_level(t_ms, left), foot_level(t_ms, right)
    return (
        ZERO_OFFSET[0] + round(FRONT_PRESS * lv),
        ZERO_OFFSET[1] + round(FRONT_PRESS * rv),
        ZERO_OFFSET[2] + round(REAR_PRESS * lv),
        ZERO_OFFSET[3] + round(REAR_PRESS * rv),
    )


def should_drop(packet_index: int, drop_every: int) -> bool:
    return drop_every > 0 and packet_index % drop_every == (1 if drop_every > 1 else 0)


def _rate_str(s: DecodeStats) -> str:
    total = s.frames + s.missing_frames
    return "-" if total == 0 else f"{s.frames / total * 100:.1f}%"


def _print_second(latest_raw: tuple[int, ...] | None, vc: list[int], s: DecodeStats) -> None:
    raw_str = " ".join(str(v) for v in latest_raw) if latest_raw else "- - - -"
    print(f"raw=[{raw_str}] valid/s=[{'/'.join(map(str, vc))}] comm_errors={s.comm_errors} missing_frames={s.missing_frames} seq_resets={s.seq_resets} rate={_rate_str(s)}", flush=True)


def _run_monitor(args: argparse.Namespace) -> int:
    if bool(args.port) == bool(args.file):
        print("請指定序列埠或 --file（二擇一）", file=sys.stderr)
        return 2
    decoder, latest_raw, vc, next_tick = Decoder(), None, [0, 0, 0, 0], time.monotonic() + 1.0
    with ExitStack() as stack:
        rec_fp = stack.enter_context(open(args.record, "wb")) if args.record else None
        if args.file:
            src = stack.enter_context(open(args.file, "rb"))
        else:
            try:
                import serial
            except ImportError:
                print("開啟序列埠需要安裝 pyserial", file=sys.stderr)
                return 1
            src = stack.enter_context(serial.Serial(args.port, args.baud, timeout=0.1))
        try:
            while True:
                chunk = src.read(4096)
                if not chunk:
                    if args.file:
                        break
                else:
                    if rec_fp:
                        rec_fp.write(chunk)
                    if args.raw:
                        print(chunk.hex(" "), flush=True)
                    else:
                        for f in decoder.push(chunk):
                            latest_raw = f.raw
                            for ch in range(4):
                                vc[ch] += bool(f.valid_mask & (1 << ch))
                if not args.raw and time.monotonic() >= next_tick:
                    _print_second(latest_raw, vc, decoder.stats)
                    vc, next_tick = [0, 0, 0, 0], time.monotonic() + 1.0
        except KeyboardInterrupt:
            pass
    if not args.raw:
        if any(vc):
            _print_second(latest_raw, vc, decoder.stats)
        s = decoder.stats
        print(f"SUMMARY frames={s.frames} comm_errors={s.comm_errors} missing_frames={s.missing_frames} seq_resets={s.seq_resets} discarded_bytes={s.discarded_bytes} rate={_rate_str(s)}", flush=True)
    return 0


def _send_all(sock: socket.socket | None, data: bytes, host: str, port: int, stop: threading.Event) -> socket.socket | None:
    while not stop.is_set():
        if sock is None:
            try:
                sock = socket.create_connection((host, port), timeout=2.0)
                print(f"已連線 {host}:{port}", flush=True)
            except OSError as exc:
                print(f"連線 {host}:{port} 失敗（{exc}），1 秒後重試", flush=True)
                stop.wait(1.0)
                continue
        try:
            sock.sendall(data)
            return sock
        except OSError as exc:
            print(f"連線中斷（{exc}），1 秒後重試", flush=True)
            sock.close()
            sock = None
            stop.wait(1.0)
    return sock


def _run_send_file(args: argparse.Namespace) -> int:
    stop, sock, interval = threading.Event(), None, 1.0 / SEND_HZ
    try:
        with open(args.file, "rb") as fp:
            data = fp.read()
        next_t = time.monotonic()
        for off in range(0, len(data), FRAME_LEN):
            sock = _send_all(sock, data[off : off + FRAME_LEN], args.host, args.port, stop)
            if sock is None:
                break
            next_t = max(next_t + interval, time.monotonic())
            if (wait := next_t - time.monotonic()) > 0:
                time.sleep(wait)
    except KeyboardInterrupt:
        stop.set()
    finally:
        if sock:
            sock.close()
    return 0


def _run_send_gui(args: argparse.Namespace) -> int:
    import tkinter as tk

    lock, stop, start_t = threading.Lock(), threading.Event(), time.monotonic()
    states = {"left": FootState(), "right": FootState()}
    pending: dict[str, str | None] = {"left": None, "right": None}
    now_ms = lambda: int((time.monotonic() - start_t) * 1000)

    def set_foot(side: str, pressed: bool) -> None:
        with lock:
            cur = states[side]
            if cur.pressed != pressed:
                t = now_ms()
                states[side] = FootState(pressed, t, foot_level(t, cur))

    def worker() -> None:
        sock, interval, next_t, idx = None, 1.0 / SEND_HZ, time.monotonic(), 0
        try:
            while not stop.is_set():
                t = now_ms()
                with lock:
                    raw = waveform(t, states["left"], states["right"])
                if not should_drop(idx, args.drop_every):
                    sock = _send_all(sock, encode_frame(idx & 0xFFFF, (t, t, t, t), raw), args.host, args.port, stop)
                idx += 1
                next_t = max(next_t + interval, time.monotonic())
                stop.wait(max(0.0, next_t - time.monotonic()))
        finally:
            if sock:
                sock.close()

    root = tk.Tk()
    root.title("Board Probe")
    tk.Label(root, text="F = 左腳 / J = 右腳（按住踩、放開離）", padx=20, pady=20).pack()
    key_map = {"f": "left", "j": "right"}

    def on_key(event: tk.Event, pressed: bool) -> None:
        side = key_map.get(event.keysym.lower())
        if not side:
            return
        if pending[side]:
            root.after_cancel(pending[side])
            pending[side] = None
        if pressed:
            set_foot(side, True)
        else:
            pending[side] = root.after(20, lambda s=side: set_foot(s, False))

    root.bind("<KeyPress>", lambda e: on_key(e, True))
    root.bind("<KeyRelease>", lambda e: on_key(e, False))
    th = threading.Thread(target=worker, daemon=True)
    th.start()
    try:
        root.mainloop()
    finally:
        stop.set()
        th.join(timeout=2.0)
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="板子資訊流監看與模擬送出工具")
    sub = parser.add_subparsers(dest="mode", required=True)
    p_mon = sub.add_parser("monitor")
    for a, kw in [(("port",), {"nargs": "?"}), (("--baud",), {"type": int, "default": 115200}), (("--record",), {}), (("--raw",), {"action": "store_true"}), (("--file",), {})]:
        p_mon.add_argument(*a, **kw)
    p_send = sub.add_parser("send")
    for a, kw in [(("--host",), {"default": "127.0.0.1"}), (("--port",), {"type": int, "default": 9000}), (("--drop-every",), {"type": int, "default": 0}), (("--file",), {})]:
        p_send.add_argument(*a, **kw)
    args = parser.parse_args(argv)
    return _run_monitor(args) if args.mode == "monitor" else (_run_send_file(args) if args.file else _run_send_gui(args))


if __name__ == "__main__":
    raise SystemExit(main())
