use std::fs;
use std::path::Path;

use main::sensor::{encode, DecodeStats, Decoder, SensorFrame, VERSION};

fn example_frame(version: u8, seq: u16) -> SensorFrame {
    SensorFrame {
        version,
        seq,
        t_ms: [1000, 1001, 1002, 1003],
        raw: [-8388608, 8388607, -1, 0],
        valid_mask: 0x05,
    }
}

fn build_sample_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 10)));
    bytes.extend_from_slice(&[0x10, 0xAA, 0x20, 0x55, 0xAA]);
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 11)));

    let mut bad_crc = encode(&example_frame(VERSION, 12));
    bad_crc[38] ^= 0x01;
    bytes.extend_from_slice(&bad_crc);

    bytes.extend_from_slice(&encode(&example_frame(2, 13)));
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 14)));
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 65535)));
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 0)));
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 5)));
    bytes.extend_from_slice(&encode(&example_frame(VERSION, 2)));
    bytes
}

#[test]
fn sample_bin_matches_expected_bytes_and_decode_stats() {
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/testdata/sample.bin");
    let fixture_bytes = fs::read(&fixture_path).expect("failed to read tools/testdata/sample.bin");

    let expected_bytes = build_sample_bytes();
    assert_eq!(fixture_bytes, expected_bytes);

    let mut decoder = Decoder::new();
    let frames = decoder.push(&fixture_bytes);
    let seqs: Vec<u16> = frames.iter().map(|frame| frame.seq).collect();

    assert_eq!(seqs, vec![10, 11, 14, 65535, 0, 5, 2]);
    assert_eq!(
        decoder.stats(),
        &DecodeStats {
            frames: 7,
            comm_errors: 2,
            missing_frames: 6,
            seq_resets: 2,
            discarded_bytes: 85,
        }
    );
}
