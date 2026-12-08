pub const FRAME_LEN: usize = 40;
pub const VERSION: u8 = 1;

const SYNC: [u8; 2] = [0xAA, 0x55];
const CHANNEL_MASK: u8 = 0x0F;
const CRC_OFFSET: usize = 38;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SensorFrame {
    pub version: u8,
    pub seq: u16,
    pub t_ms: [u32; 4], // FL, FR, RL, RR
    pub raw: [i32; 4],  // FL, FR, RL, RR
    pub valid_mask: u8,
}

impl SensorFrame {
    pub fn all_valid(&self) -> bool {
        self.valid_mask == CHANNEL_MASK
    }
}

pub fn encode(frame: &SensorFrame) -> [u8; FRAME_LEN] {
    let mut packet = [0; FRAME_LEN];
    packet[..2].copy_from_slice(&SYNC);
    packet[2] = frame.version;
    packet[3..5].copy_from_slice(&frame.seq.to_le_bytes());
    for channel in 0..4 {
        let offset = 4 * channel;
        packet[5 + offset..9 + offset].copy_from_slice(&frame.t_ms[channel].to_le_bytes());
        packet[21 + offset..25 + offset].copy_from_slice(&frame.raw[channel].to_le_bytes());
    }
    packet[37] = frame.valid_mask & CHANNEL_MASK;
    let crc = crc16_ccitt_false(&packet[2..CRC_OFFSET]);
    packet[CRC_OFFSET..].copy_from_slice(&crc.to_le_bytes());
    packet
}

fn crc16_ccitt_false(bytes: &[u8]) -> u16 {
    let mut crc = 0xFFFF;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct DecodeStats {
    pub frames: u64,
    pub comm_errors: u64,
    pub missing_frames: u64,
    pub seq_resets: u64,
    pub discarded_bytes: u64,
}

#[derive(Default)]
pub struct Decoder {
    buffer: Vec<u8>,
    last_seq: Option<u16>,
    stats: DecodeStats,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<SensorFrame> {
        let mut frames = Vec::new();
        for &byte in bytes {
            self.buffer.push(byte);
            self.align();
            if self.buffer.len() < FRAME_LEN {
                continue;
            }

            let crc = u16::from_le_bytes(self.buffer[CRC_OFFSET..].try_into().unwrap());
            if crc != crc16_ccitt_false(&self.buffer[2..CRC_OFFSET]) || self.buffer[2] != VERSION {
                self.stats.comm_errors += 1;
                // A valid sync may start inside this candidate packet.
                self.discard_prefix(1);
                self.align();
                continue;
            }

            let frame = decode(&self.buffer);
            if let Some(last) = self.last_seq.replace(frame.seq) {
                let diff = frame.seq.wrapping_sub(last).wrapping_sub(1);
                if diff < 32768 {
                    self.stats.missing_frames += u64::from(diff);
                } else {
                    self.stats.seq_resets += 1;
                }
            }
            self.stats.frames += 1;
            frames.push(frame);
            self.buffer.clear();
        }
        frames
    }

    pub fn stats(&self) -> &DecodeStats {
        &self.stats
    }

    /// 資料來源重新連上：丟掉上一條連線沒收完的位元組，下一包重新當序號起點。累計統計保留。
    pub fn restart_stream(&mut self) {
        self.discard_prefix(self.buffer.len());
        self.last_seq = None;
    }

    fn align(&mut self) {
        if self.buffer.starts_with(&SYNC) {
            return;
        }
        let discard = self
            .buffer
            .windows(SYNC.len())
            .position(|pair| pair == SYNC)
            .unwrap_or_else(|| {
                self.buffer.len() - usize::from(self.buffer.last() == Some(&SYNC[0]))
            });
        self.discard_prefix(discard);
    }

    fn discard_prefix(&mut self, count: usize) {
        self.buffer.drain(..count);
        self.stats.discarded_bytes += count as u64;
    }
}

fn decode(packet: &[u8]) -> SensorFrame {
    SensorFrame {
        version: packet[2],
        seq: u16::from_le_bytes(packet[3..5].try_into().unwrap()),
        t_ms: std::array::from_fn(|channel| {
            let offset = 5 + 4 * channel;
            u32::from_le_bytes(packet[offset..offset + 4].try_into().unwrap())
        }),
        raw: std::array::from_fn(|channel| {
            let offset = 21 + 4 * channel;
            i32::from_le_bytes(packet[offset..offset + 4].try_into().unwrap())
        }),
        valid_mask: packet[37] & CHANNEL_MASK,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: SensorFrame = SensorFrame {
        version: VERSION,
        seq: 0x1234,
        t_ms: [1000, 1001, 1002, 1003],
        raw: [-8388608, 8388607, -1, 0],
        valid_mask: 0x05,
    };

    #[test]
    fn crc_matches_check_value() {
        assert_eq!(crc16_ccitt_false(b"123456789"), 0x29B1);
    }

    #[test]
    fn encode_matches_documented_packet() {
        #[rustfmt::skip]
        let expected = [
            0xAA, 0x55, 0x01, 0x34, 0x12, 0xE8, 0x03, 0x00,
            0x00, 0xE9, 0x03, 0x00, 0x00, 0xEA, 0x03, 0x00,
            0x00, 0xEB, 0x03, 0x00, 0x00, 0x00, 0x00, 0x80,
            0xFF, 0xFF, 0xFF, 0x7F, 0x00, 0xFF, 0xFF, 0xFF,
            0xFF, 0x00, 0x00, 0x00, 0x00, 0x05, 0xDA, 0xBA,
        ];
        assert_eq!(encode(&EXAMPLE), expected);
    }

    #[test]
    fn round_trip() {
        let mut decoder = Decoder::new();
        assert_eq!(decoder.push(&encode(&EXAMPLE)), [EXAMPLE]);
        assert_eq!(
            decoder.stats(),
            &DecodeStats {
                frames: 1,
                ..DecodeStats::default()
            }
        );
    }

    #[test]
    fn accepts_a_packet_one_byte_at_a_time() {
        let packet = encode(&EXAMPLE);
        let mut decoder = Decoder::new();
        for byte in &packet[..FRAME_LEN - 1] {
            assert!(decoder.push(std::slice::from_ref(byte)).is_empty());
        }
        assert_eq!(decoder.push(&packet[FRAME_LEN - 1..]), [EXAMPLE]);
    }

    #[test]
    fn accepts_a_packet_split_in_half() {
        let packet = encode(&EXAMPLE);
        let mut decoder = Decoder::new();
        assert!(decoder.push(&packet[..FRAME_LEN / 2]).is_empty());
        assert_eq!(decoder.push(&packet[FRAME_LEN / 2..]), [EXAMPLE]);
    }

    #[test]
    fn accepts_three_concatenated_packets() {
        let frames = [5, 6, 7].map(|seq| SensorFrame { seq, ..EXAMPLE });
        let bytes: Vec<_> = frames.iter().flat_map(encode).collect();
        assert_eq!(Decoder::new().push(&bytes), frames);
    }

    #[test]
    fn skips_noise_containing_lone_sync_bytes() {
        let noise = [0x10, 0xAA, 0x20, 0x55, 0xAA];
        let mut decoder = Decoder::new();
        assert!(decoder.push(&noise).is_empty());
        assert_eq!(decoder.push(&encode(&EXAMPLE)), [EXAMPLE]);
        assert_eq!(decoder.stats().discarded_bytes, noise.len() as u64);
    }

    #[test]
    fn skips_corrupt_packet_and_recovers() {
        let mut corrupt = encode(&EXAMPLE);
        corrupt[CRC_OFFSET] ^= 1;
        let mut decoder = Decoder::new();
        let bytes = [corrupt, encode(&EXAMPLE)].concat();
        assert_eq!(decoder.push(&bytes), [EXAMPLE]);
        assert_eq!(decoder.stats().comm_errors, 1);
        assert_eq!(decoder.stats().discarded_bytes, FRAME_LEN as u64);
    }

    #[test]
    fn recovers_when_a_valid_packet_starts_inside_a_corrupt_candidate() {
        let bytes = [&SYNC[..], &encode(&EXAMPLE)[..]].concat();
        let mut decoder = Decoder::new();
        assert_eq!(decoder.push(&bytes), [EXAMPLE]);
        assert_eq!(decoder.stats().comm_errors, 1);
        assert_eq!(decoder.stats().discarded_bytes, SYNC.len() as u64);
    }

    #[test]
    fn counts_an_unsupported_version_as_a_comm_error() {
        let unsupported = SensorFrame {
            version: 2,
            seq: EXAMPLE.seq + 1,
            ..EXAMPLE
        };
        let mut decoder = Decoder::new();
        assert_eq!(decoder.push(&encode(&EXAMPLE)), [EXAMPLE]);
        assert!(decoder.push(&encode(&unsupported)).is_empty());
        let next = SensorFrame {
            seq: EXAMPLE.seq + 2,
            ..EXAMPLE
        };
        assert_eq!(decoder.push(&encode(&next)), [next]);
        assert_eq!(
            decoder.stats(),
            &DecodeStats {
                frames: 2,
                comm_errors: 1,
                missing_frames: 1,
                discarded_bytes: FRAME_LEN as u64,
                ..DecodeStats::default()
            }
        );
    }

    #[test]
    fn ignores_reserved_mask_bits() {
        let frame = SensorFrame {
            valid_mask: EXAMPLE.valid_mask | 0xF0,
            ..EXAMPLE
        };
        let mut packet = encode(&frame);
        assert_eq!(packet[37], EXAMPLE.valid_mask);
        packet[37] = frame.valid_mask;
        let crc = crc16_ccitt_false(&packet[2..CRC_OFFSET]);
        packet[CRC_OFFSET..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(Decoder::new().push(&packet), [EXAMPLE]);
    }

    #[test]
    fn counts_sequence_gaps_and_resets_with_wraparound() {
        for (first, second, missing_frames, seq_resets) in
            [(5, 6, 0, 0), (5, 8, 2, 0), (65535, 0, 0, 0), (100, 3, 0, 1)]
        {
            let mut decoder = Decoder::new();
            for seq in [first, second] {
                decoder.push(&encode(&SensorFrame { seq, ..EXAMPLE }));
            }
            assert_eq!(
                decoder.stats(),
                &DecodeStats {
                    frames: 2,
                    missing_frames,
                    seq_resets,
                    ..DecodeStats::default()
                },
                "sequence {first} -> {second}"
            );
        }
    }

    #[test]
    fn restart_stream_drops_partial_bytes_and_seq_origin() {
        let mut decoder = Decoder::new();
        decoder.push(&encode(&SensorFrame {
            seq: 60000,
            ..EXAMPLE
        }));
        decoder.push(
            &encode(&SensorFrame {
                seq: 60001,
                ..EXAMPLE
            })[..10],
        );
        decoder.restart_stream();
        decoder.push(&encode(&SensorFrame { seq: 0, ..EXAMPLE }));
        assert_eq!(
            decoder.stats(),
            &DecodeStats {
                frames: 2,
                discarded_bytes: 10,
                ..DecodeStats::default()
            }
        );
    }

    #[test]
    fn bounds_the_buffer_during_long_noise_input() {
        let mut decoder = Decoder::new();
        assert!(decoder.push(&[0xAA; 10000]).is_empty());
        assert!(decoder.buffer.len() < FRAME_LEN);
        assert_eq!(decoder.stats().discarded_bytes, 9999);
    }
}
