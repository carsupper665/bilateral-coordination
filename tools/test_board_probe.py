from pathlib import Path
import socket
import subprocess
import sys
import threading
import unittest

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import board_probe as bp

SAMPLE_BIN = TOOLS_DIR / "testdata" / "sample.bin"

DOC_EXAMPLE_BYTES = bytes(
    [
        0xAA, 0x55, 0x01, 0x34, 0x12, 0xE8, 0x03, 0x00,
        0x00, 0xE9, 0x03, 0x00, 0x00, 0xEA, 0x03, 0x00,
        0x00, 0xEB, 0x03, 0x00, 0x00, 0x00, 0x00, 0x80,
        0xFF, 0xFF, 0xFF, 0x7F, 0x00, 0xFF, 0xFF, 0xFF,
        0xFF, 0x00, 0x00, 0x00, 0x00, 0x05, 0xDA, 0xBA,
    ]
)


class BoardProbeTests(unittest.TestCase):
    def test_crc_check_value(self) -> None:
        self.assertEqual(bp.crc16_ccitt_false(b"123456789"), 0x29B1)

    def test_doc_example_encode_and_decode(self) -> None:
        encoded = bp.encode_frame(
            seq=0x1234,
            t_ms=(1000, 1001, 1002, 1003),
            raw=(-8388608, 8388607, -1, 0),
            valid_mask=0x05,
        )
        self.assertEqual(encoded, DOC_EXAMPLE_BYTES)

        dec = bp.Decoder()
        frames = dec.push(DOC_EXAMPLE_BYTES)
        self.assertEqual(len(frames), 1)
        self.assertEqual(
            frames[0],
            bp.SensorFrame(
                version=1,
                seq=0x1234,
                t_ms=(1000, 1001, 1002, 1003),
                raw=(-8388608, 8388607, -1, 0),
                valid_mask=0x05,
            ),
        )

    def test_decode_sample_bin_and_byte_by_byte(self) -> None:
        data = SAMPLE_BIN.read_bytes()
        expected_seqs = [10, 11, 14, 65535, 0, 5, 2]
        expected_stats = bp.DecodeStats(
            frames=7,
            comm_errors=2,
            missing_frames=6,
            seq_resets=2,
            discarded_bytes=85,
        )

        dec_all = bp.Decoder()
        frames_all = dec_all.push(data)
        self.assertEqual([f.seq for f in frames_all], expected_seqs)
        self.assertEqual(dec_all.stats, expected_stats)

        dec_one = bp.Decoder()
        frames_one = []
        for b in data:
            frames_one.extend(dec_one.push(bytes([b])))
        self.assertEqual([f.seq for f in frames_one], expected_seqs)
        self.assertEqual(dec_one.stats, expected_stats)

    def test_waveform(self) -> None:
        idle = bp.FootState()
        self.assertEqual(bp.waveform(0, idle, idle), (8000, -5000, 12000, 3000))

        left_pressed = bp.FootState(pressed=True, changed_ms=0, start_level=0.0)
        self.assertEqual(
            bp.waveform(50, left_pressed, idle),
            (8000 + 60000, -5000, 12000 + 90000, 3000),
        )
        self.assertEqual(
            bp.waveform(100, left_pressed, idle),
            (8000 + 120000, -5000, 12000 + 180000, 3000),
        )
        self.assertEqual(
            bp.waveform(500, left_pressed, idle),
            (8000 + 120000, -5000, 12000 + 180000, 3000),
        )

        left_released = bp.FootState(pressed=False, changed_ms=500, start_level=1.0)
        self.assertEqual(
            bp.waveform(550, left_released, idle),
            (8000 + 60000, -5000, 12000 + 90000, 3000),
        )
        self.assertEqual(
            bp.waveform(600, left_released, idle),
            (8000, -5000, 12000, 3000),
        )

    def test_drop_every_10_over_1000_packets(self) -> None:
        idle = bp.FootState()
        stream = bytearray()
        for idx in range(1000):
            if not bp.should_drop(idx, 10):
                t = idx * 12
                raw = bp.waveform(t, idle, idle)
                stream.extend(bp.encode_frame(idx & 0xFFFF, (t, t, t, t), raw))

        dec = bp.Decoder()
        dec.push(bytes(stream))
        self.assertEqual(dec.stats.frames, 900)
        self.assertEqual(dec.stats.missing_frames, 100)
        self.assertEqual(dec.stats.comm_errors, 0)

    def test_send_file_to_local_tcp_server(self) -> None:
        expected = SAMPLE_BIN.read_bytes()
        received = bytearray()
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.bind(("127.0.0.1", 0))
        srv.listen(1)
        port = srv.getsockname()[1]

        def accept_all() -> None:
            conn, _ = srv.accept()
            with conn:
                while chunk := conn.recv(4096):
                    received.extend(chunk)
            srv.close()

        th = threading.Thread(target=accept_all, daemon=True)
        th.start()

        rc = bp.main(["send", "--file", str(SAMPLE_BIN), "--host", "127.0.0.1", "--port", str(port)])
        th.join(timeout=5.0)
        self.assertEqual(rc, 0)
        self.assertEqual(bytes(received), expected)

    def test_monitor_file_cli(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(TOOLS_DIR / "board_probe.py"), "monitor", "--file", str(SAMPLE_BIN)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("SUMMARY", proc.stdout)
        self.assertIn("frames=7", proc.stdout)
        self.assertIn("comm_errors=2", proc.stdout)
        self.assertIn("missing_frames=6", proc.stdout)
        self.assertIn("seq_resets=2", proc.stdout)
        self.assertIn("discarded_bytes=85", proc.stdout)


if __name__ == "__main__":
    unittest.main()
