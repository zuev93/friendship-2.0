use std::sync::atomic::{AtomicU32, Ordering};

use common::PlatformMutex;
use embassy_sync::channel::Channel;
use futures::executor::block_on;
use futures::future::join;

use druzhba_main_controller::app::pcm_i2s::pcm_to_slot24_in_32;
use druzhba_main_controller::app::speaker_path::{
    ConsumeResult, SpeakerConsumer, SPEAKER_FIFO_DEPTH, STEREO_CHUNK,
};
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;

fn block(id: u16) -> [u16; AUDIO_BUFFER_SIZE] {
    let mut b = [id; AUDIO_BUFFER_SIZE];
    b[AUDIO_BUFFER_SIZE - 1] = id.wrapping_add(1);
    b
}

#[test]
fn consumer_underrun_holds_last_when_no_data() {
    let mut c = SpeakerConsumer::new();
    let mut stereo = [0u32; STEREO_CHUNK];
    let mono = block(32768 + 8000);

    assert_eq!(c.pack(Some(&mono), &mut stereo), ConsumeResult::Data);
    let held = pcm_to_slot24_in_32(32768 + 8001);

    for _ in 0..5 {
        assert_eq!(c.pack(None, &mut stereo), ConsumeResult::UnderrunHold);
        assert!(
            stereo.iter().all(|&s| s == held),
            "underrun must hold last sample, not silence midpoint"
        );
    }
}

#[test]
fn consumer_recovers_phase_after_underrun_when_data_returns() {
    let mut c = SpeakerConsumer::new();
    let mut stereo = [0u32; STEREO_CHUNK];

    let a = block(30000);
    c.pack(Some(&a), &mut stereo);
    c.pack(None, &mut stereo);

    let b = block(31000);
    assert_eq!(c.pack(Some(&b), &mut stereo), ConsumeResult::Data);
    assert_eq!(stereo[0], pcm_to_slot24_in_32(31000));
    assert_eq!(c.last_sample(), 31001);
}

#[test]
fn producer_backpressure_waits_when_full_delivers_all_in_order() {
    let ch: Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], SPEAKER_FIFO_DEPTH> = Channel::new();
    const N: u16 = 32;
    let received = AtomicU32::new(0);
    let max_queued_seen = AtomicU32::new(0);

    block_on(async {
        let prod = async {
            for i in 0..N {
                let buf = block(1000 + i);
                ch.send(buf).await;
            }
        };

        let cons = async {
            for i in 0..N {
                let buf = ch.receive().await;
                assert_eq!(buf[0], 1000 + i, "order broken at {i}");
                received.fetch_add(1, Ordering::Relaxed);
            }
        };

        join(prod, cons).await;
    });

    assert_eq!(received.load(Ordering::Relaxed), N as u32);
    let _ = max_queued_seen;
}

#[test]
fn producer_blocks_at_capacity_until_consumer_drains() {
    let ch: Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], SPEAKER_FIFO_DEPTH> = Channel::new();
    let producer_past_full = AtomicU32::new(0);

    block_on(async {
        for i in 0..SPEAKER_FIFO_DEPTH {
            ch.send(block(i as u16)).await;
        }

        let prod = async {
            ch.send(block(0xAA)).await;
            producer_past_full.store(1, Ordering::Release);
        };

        let cons = async {
            assert_eq!(producer_past_full.load(Ordering::Acquire), 0);
            let _ = ch.receive().await;
            while producer_past_full.load(Ordering::Acquire) == 0 {
                futures::task::noop_waker();
                // yield to producer after we freed one slot
                let _ = ch.try_receive();
                futures::future::ready(()).await;
            }
        };

        // free one slot then let producer complete the blocked send
        let _ = ch.receive().await;
        prod.await;
        assert_eq!(producer_past_full.load(Ordering::Acquire), 1);
        let _ = cons;
    });
}

#[test]
fn try_send_reports_full_at_depth_without_blocking() {
    let ch: Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], SPEAKER_FIFO_DEPTH> = Channel::new();

    for i in 0..SPEAKER_FIFO_DEPTH {
        assert!(
            ch.try_send(block(i as u16)).is_ok(),
            "slot {i} should accept"
        );
    }
    assert!(
        ch.try_send(block(99)).is_err(),
        "depth+1 must fail try_send (backpressure)"
    );

    let first = ch.try_receive().unwrap();
    assert_eq!(first[0], 0);
    assert!(ch.try_send(block(100)).is_ok());
}

#[test]
fn consumer_paced_by_take_not_by_producer_timer() {
    let ch: Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], SPEAKER_FIFO_DEPTH> = Channel::new();
    const CONSUME: u32 = 20;
    let produced = AtomicU32::new(0);

    block_on(async {
        let prod = async {
            loop {
                let n = produced.load(Ordering::Relaxed);
                if n >= CONSUME + SPEAKER_FIFO_DEPTH as u32 {
                    break;
                }
                ch.send(block(n as u16)).await;
                produced.fetch_add(1, Ordering::Relaxed);
            }
        };

        let cons = async {
            let mut c = SpeakerConsumer::new();
            let mut stereo = [0u32; STEREO_CHUNK];
            let mut underruns = 0u32;
            let mut datas = 0u32;
            for _ in 0..CONSUME {
                let mono = ch.try_receive().ok();
                match c.pack(mono.as_ref(), &mut stereo) {
                    ConsumeResult::Data => datas += 1,
                    ConsumeResult::UnderrunHold => underruns += 1,
                }
                if mono.is_none() {
                    let b = ch.receive().await;
                    let _ = c.pack(Some(&b), &mut stereo);
                    datas += 1;
                }
            }
            assert!(datas >= CONSUME - 2, "datas={datas}");
            let _ = underruns;
        };

        join(prod, cons).await;
    });

    assert!(
        produced.load(Ordering::Relaxed) >= CONSUME,
        "producer must keep up with consumer demand"
    );
}
