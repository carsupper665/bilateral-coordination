use main::{Input, Source};
use std::{io, sync::atomic::{AtomicBool, Ordering}, time::Instant};
use tokio::{io::AsyncReadExt, net::TcpListener, sync::mpsc};

pub const ADDRESS: &str = "127.0.0.1:9000";
static SERIAL_ACTIVE: AtomicBool = AtomicBool::new(false);
pub fn set_serial_active(active: bool) { SERIAL_ACTIVE.store(active, Ordering::Release); }

#[cfg(test)]
pub async fn start(
    address: &str,
    inputs: mpsc::Sender<Input>,
    started_at: Instant,
) -> io::Result<std::net::SocketAddr> {
    let listener = TcpListener::bind(address).await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move {
        if let Err(error) = receive(listener, inputs, started_at).await {
            eprintln!("TCP input at {address} stopped: {error}");
        }
    });
    Ok(address)
}

pub async fn start_managed(address: &str, inputs: mpsc::Sender<Input>, started_at: Instant) -> io::Result<tokio::task::JoinHandle<()>> {
    let listener = TcpListener::bind(address).await?;
    Ok(tokio::spawn(async move { let _ = receive(listener, inputs, started_at).await; }))
}

async fn receive(
    listener: TcpListener,
    inputs: mpsc::Sender<Input>,
    started_at: Instant,
) -> io::Result<()> {
    let mut bytes = [0; 4096];
    loop {
        let (mut stream, peer) = match listener.accept().await {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("Failed to accept TCP input: {error}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        let mut active = !SERIAL_ACTIVE.load(Ordering::Acquire);
        if active && inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.is_err() {
            return Ok(());
        }
        loop {
            let len = match stream.read(&mut bytes).await {
                Ok(0) => break,
                Ok(len) => len,
                Err(error) => {
                    eprintln!("Failed to read TCP input from {peer}: {error}");
                    break;
                }
            };
            if SERIAL_ACTIVE.load(Ordering::Acquire) {
                active = false;
                continue;
            }
            if !active {
                if inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.is_err() { return Ok(()); }
                active = true;
            }
            let input = Input::Serial {
                recv_us: started_at.elapsed().as_micros() as u64,
                bytes: bytes[..len].to_vec(),
            };
            if inputs.send(input).await.is_err() {
                return Ok(());
            }
        }
        if active && !SERIAL_ACTIVE.load(Ordering::Acquire)
            && inputs.send(Input::Link { connected: false, source: Source::Simulated }).await.is_err()
        {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use main::{
        sensor::{encode, SensorFrame, VERSION},
        Config, Event, LinkState,
    };
    use std::time::Duration;
    use tokio::{io::AsyncWriteExt, net::TcpStream, time::timeout};

    #[tokio::test]
    async fn forwards_frames_on_initial_connection_and_reconnect() {
        timeout(Duration::from_secs(5), async {
            let mut core = main::spawn(Config {
                database_url: "sqlite::memory:".into(),
                ..Config::default()
            })
            .await
            .unwrap();
            assert!(matches!(
                core.events.recv().await,
                Some(Event::CalibrationStatus { .. })
            ));
            let address = start("127.0.0.1:0", core.inputs.clone(), Instant::now())
                .await
                .unwrap();

            for sequences in [0..3, 3..4] {
                let mut stream = TcpStream::connect(address).await.unwrap();
                let frames: Vec<_> = sequences
                    .map(|seq| SensorFrame {
                        version: VERSION,
                        seq,
                        t_ms: [10, 11, 12, 13],
                        raw: [i32::from(seq), 20, -30, 40],
                        valid_mask: 15,
                    })
                    .collect();
                let bytes: Vec<_> = frames.iter().flat_map(encode).collect();
                stream.write_all(&bytes).await.unwrap();
                assert_eq!(
                    core.events.recv().await,
                    Some(Event::Link {
                        state: LinkState::Connected,
                        source: Some(Source::Simulated),
                    })
                );
                for expected in frames {
                    assert!(matches!(
                        core.events.recv().await,
                        Some(Event::Sensor { frame, .. }) if frame == expected
                    ));
                }
                drop(stream);
                assert_eq!(
                    core.events.recv().await,
                    Some(Event::Link {
                        state: LinkState::Disconnected,
                        source: Some(Source::Simulated),
                    })
                );
            }
        })
        .await
        .expect("TCP input did not deliver the expected sensor events");
    }

    #[tokio::test]
    async fn notifies_link_connected_and_disconnected() {
        timeout(Duration::from_secs(5), async {
            let mut core = main::spawn(Config {
                database_url: "sqlite::memory:".into(),
                ..Config::default()
            })
            .await
            .unwrap();
            core.events.recv().await.unwrap();
            let address = start("127.0.0.1:0", core.inputs.clone(), Instant::now())
                .await
                .unwrap();
            let stream = TcpStream::connect(address).await.unwrap();
            assert_eq!(
                core.events.recv().await,
                Some(Event::Link {
                        state: LinkState::Connected,
                        source: Some(Source::Simulated),
                    })
            );
            drop(stream);
            assert_eq!(
                core.events.recv().await,
                Some(Event::Link {
                        state: LinkState::Disconnected,
                        source: Some(Source::Simulated),
                    })
            );
        })
        .await
        .expect("TCP input did not deliver link state events");
    }
}
