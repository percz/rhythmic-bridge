//! Transport tests. Everything except `transport_with_default_device` drives
//! the callback body directly, so it runs without an audio device.

use super::*;
use crate::alloc_probe;
use std::thread::sleep;
use std::time::Duration;

/// Stereo ramp: frame `i` is `(i / 65536, -i / 65536)` — exact in `f32`.
fn ramp(sample_rate: u32, frames: usize) -> Arc<AudioBuffer> {
    assert!(frames <= 65_536);
    let mut data = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        data.push(i as f32 / 65_536.0);
        data.push(-(i as f32) / 65_536.0);
    }
    Arc::new(AudioBuffer { sample_rate, channels: 2, data })
}

/// Buffer frame index encoded in a rendered left sample.
fn index(sample: f32) -> i64 {
    (f64::from(sample) * 65_536.0).round() as i64
}

struct Rig {
    shared: Shared,
    local: CallbackState,
}

impl Rig {
    fn new() -> Rig {
        Rig { shared: Shared::new(), local: CallbackState::default() }
    }

    fn with_ramp(frames: usize) -> Rig {
        let rig = Rig::new();
        rig.shared.install(ramp(48_000, frames));
        rig
    }

    /// One stereo callback of `frames` frames; returns the interleaved block.
    fn callback(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![9.0f32; frames * 2];
        render(&self.shared, &mut self.local, &mut out, 2);
        out
    }

    /// Left-channel frame indices of one callback.
    fn indices(&mut self, frames: usize) -> Vec<i64> {
        self.callback(frames).chunks(2).map(|f| index(f[0])).collect()
    }
}

#[test]
fn playback_is_sample_accurate_and_position_is_the_clock() {
    let mut rig = Rig::with_ramp(1_000);
    // Not playing: silence, and the clock does not move.
    assert!(rig.callback(16).iter().all(|&v| v == 0.0));
    assert_eq!(rig.shared.position(), 0);
    rig.shared.play();
    let mut expected_position = 0u64;
    for block in [7usize, 64, 1, 255, 3] {
        let out = rig.callback(block);
        for (i, frame) in out.chunks(2).enumerate() {
            let want = (expected_position as usize + i) as f32 / 65_536.0;
            assert_eq!(frame[0], want);
            assert_eq!(frame[1], -want);
        }
        expected_position += block as u64;
        assert_eq!(rig.shared.position(), expected_position);
        assert!(rig.shared.is_playing());
    }
    // Pause keeps the position, seek keeps the play state.
    rig.shared.pause();
    assert!(rig.callback(8).iter().all(|&v| v == 0.0));
    assert_eq!(rig.shared.position(), expected_position);
    rig.shared.seek(500);
    assert!(!rig.shared.is_playing());
    rig.shared.play();
    rig.shared.seek(600);
    assert!(rig.shared.is_playing());
    assert_eq!(rig.indices(4), vec![600, 601, 602, 603]);
    assert_eq!(rig.shared.position(), 604);
    rig.shared.seek(5_000);
    assert_eq!(rig.shared.position(), 1_000, "seek clamps to the buffer");
}

#[test]
fn end_of_buffer_stops_cleanly() {
    let mut rig = Rig::with_ramp(100);
    rig.shared.play();
    assert_eq!(rig.indices(64), (0..64).collect::<Vec<_>>());
    let out = rig.callback(64);
    for (i, frame) in out.chunks(2).enumerate() {
        if i < 36 {
            assert_eq!(index(frame[0]), 64 + i as i64);
        } else {
            assert_eq!(frame, [0.0, 0.0], "silence after the last frame");
        }
    }
    assert_eq!(rig.shared.position(), 100);
    assert!(!rig.shared.is_playing());
    assert!(rig.callback(32).iter().all(|&v| v == 0.0));
    assert_eq!(rig.shared.position(), 100);
    // play() from the end restarts at 0; stop() rewinds.
    rig.shared.play();
    assert_eq!(rig.shared.position(), 0);
    assert_eq!(rig.indices(3), vec![0, 1, 2]);
    rig.shared.stop();
    assert_eq!((rig.shared.position(), rig.shared.is_playing()), (0, false));
    // A buffer that ends exactly at a block boundary stops in that block.
    rig.shared.play();
    assert_eq!(rig.indices(100), (0..100).collect::<Vec<_>>());
    assert!(!rig.shared.is_playing());
    assert_eq!(rig.shared.position(), 100);
    assert!(rig.callback(1).iter().all(|&v| v == 0.0));
    // An empty buffer stops at once.
    let empty = Rig::new();
    empty.shared.install(Arc::new(AudioBuffer::new(48_000, 2)));
    empty.shared.play();
    let mut rig = Rig { shared: empty.shared, local: CallbackState::default() };
    assert!(rig.callback(8).iter().all(|&v| v == 0.0));
    assert_eq!((rig.shared.position(), rig.shared.is_playing()), (0, false));
}

#[test]
fn loop_wraps_sample_accurately() {
    let mut rig = Rig::with_ramp(100);
    rig.shared.set_loop(true, 10, 25);
    rig.shared.play();
    let mut expected: Vec<i64> = (0..25).collect();
    while expected.len() < 70 {
        expected.extend(10..25);
    }
    expected.truncate(70);
    let mut got = rig.indices(33);
    got.extend(rig.indices(37));
    assert_eq!(got, expected, "frame 24 must be followed by frame 10");
    assert!(rig.shared.is_playing());
    assert_eq!(rig.shared.position(), 10 + ((70 - 25) % 15) as u64);
    // A loop end past the buffer wraps at the last frame.
    rig.shared.set_loop(true, 90, 5_000);
    rig.shared.seek(97);
    assert_eq!(rig.indices(6), vec![97, 98, 99, 90, 91, 92]);
    // A position past the loop end jumps to the loop start.
    rig.shared.set_loop(true, 10, 20);
    rig.shared.seek(50);
    assert_eq!(rig.indices(3), vec![10, 11, 12]);
    // stop() rewinds to the loop start.
    rig.shared.stop();
    assert_eq!((rig.shared.position(), rig.shared.is_playing()), (10, false));
    // Disabling the loop lets playback run to the end.
    rig.shared.set_loop(false, 10, 20);
    rig.shared.seek(98);
    rig.shared.play();
    assert_eq!(rig.indices(2), vec![98, 99]);
    assert!(!rig.shared.is_playing());
    assert_eq!(rig.shared.position(), 100);
}

#[test]
fn degenerate_loops_behave_like_no_loop() {
    for (start, end) in [(20u64, 20u64), (30, 10), (100, 200), (5_000, 6_000)] {
        let mut rig = Rig::with_ramp(100);
        rig.shared.set_loop(true, start, end);
        rig.shared.seek(98);
        rig.shared.play();
        assert_eq!(rig.indices(2), vec![98, 99], "loop {start}..{end}");
        rig.callback(4);
        assert!(!rig.shared.is_playing(), "loop {start}..{end} must not keep running");
        assert_eq!(rig.shared.position(), 100);
        // play() from the end must restart audibly, not get stuck at the end.
        rig.shared.play();
        assert_eq!(rig.shared.position(), 0, "loop {start}..{end}");
        assert_eq!(rig.indices(2), vec![0, 1]);
        rig.shared.stop();
        assert_eq!(rig.shared.position(), 0);
    }
}

#[test]
fn transport_without_a_buffer_is_inert() {
    let mut rig = Rig::new();
    rig.shared.play();
    assert!(!rig.shared.is_playing(), "nothing to play");
    assert!(rig.callback(8).iter().all(|&v| v == 0.0));
    rig.shared.stop();
    rig.shared.pause();
    assert_eq!(rig.shared.position(), 0);
    assert_eq!(rig.shared.loaded_frames(), None);
}

#[test]
fn buffers_are_handed_over_and_freed_by_the_owner() {
    let mut rig = Rig::new();
    let first = ramp(48_000, 100);
    let second = Arc::new(AudioBuffer::silent(48_000, 2, 40));
    let third = ramp(48_000, 60);
    rig.shared.install(Arc::clone(&first));
    rig.shared.play();
    assert_eq!(rig.indices(4), vec![0, 1, 2, 3]);
    // Two loads before the next callback: the callback must end up on the
    // last one, never on a stale buffer.
    rig.shared.install(Arc::clone(&second));
    rig.shared.install(Arc::clone(&third));
    assert_eq!(Arc::strong_count(&second), 1, "an unclaimed buffer is dropped by install");
    assert_eq!(rig.shared.loaded_frames(), Some(60));
    assert_eq!(rig.indices(4), vec![4, 5, 6, 7], "position and play state survive a load");
    assert!(!rig.shared.pending.load(Ordering::Acquire));
    for _ in 0..3 {
        rig.callback(2);
    }
    assert_eq!(rig.shared.position(), 14);
    // The callback parked the old buffer in the mailbox; the next load frees it.
    assert_eq!(Arc::strong_count(&first), 2);
    rig.shared.install(Arc::clone(&second));
    assert_eq!(Arc::strong_count(&first), 1);
    // A shorter buffer clamps the position; playback then ends cleanly.
    rig.shared.seek(30);
    rig.shared.install(ramp(48_000, 20));
    assert_eq!(rig.shared.position(), 20);
    assert!(rig.callback(4).iter().all(|&v| v == 0.0));
    assert!(!rig.shared.is_playing());
    assert_eq!(rig.shared.position(), 20);
}

/// The callback must never wait for the owner: while the owner holds the
/// mailbox (a load in progress) it keeps playing the buffer it has — a
/// blocking `lock()` would deadlock this single-threaded test — and the
/// position it publishes never runs past the length the owner reports, even
/// though the block it rendered came from the longer buffer it still holds.
#[test]
fn contended_mailbox_never_blocks_and_position_stays_within_the_loaded_length() {
    let mut rig = Rig::with_ramp(100);
    rig.shared.play();
    assert_eq!(rig.indices(20), (0..20).collect::<Vec<_>>());
    // The owner loads a shorter buffer and still holds the mailbox when the
    // callback runs.
    rig.shared.install(ramp(48_000, 60));
    assert_eq!(rig.shared.loaded_frames(), Some(60));
    let guard = rig.shared.lock_mailbox();
    let mut out = vec![9.0f32; 64 * 2];
    render(&rig.shared, &mut rig.local, &mut out, 2);
    let got: Vec<i64> = out.chunks(2).map(|f| index(f[0])).collect();
    assert_eq!(got, (20..84).collect::<Vec<_>>(), "keeps playing the buffer it holds");
    assert!(rig.shared.pending.load(Ordering::Acquire), "the hand-over is still pending");
    assert!(rig.shared.is_playing());
    assert_eq!(rig.shared.position(), 60, "the clock never runs past the loaded length");
    // Still contended: the old buffer runs out, and the stop is reported at
    // the owner's length, not the old buffer's.
    render(&rig.shared, &mut rig.local, &mut out, 2);
    let got: Vec<i64> = out[..80].chunks(2).map(|f| index(f[0])).collect();
    assert_eq!(got, (60..100).collect::<Vec<_>>());
    assert!(out[80..].iter().all(|&v| v == 0.0), "silence after the old buffer's last frame");
    assert_eq!((rig.shared.position(), rig.shared.is_playing()), (60, false));
    drop(guard);
    // The hand-over completes on the next block; the transport is stopped
    // at the end of the new buffer and restarts cleanly.
    assert!(rig.callback(8).iter().all(|&v| v == 0.0));
    assert!(!rig.shared.pending.load(Ordering::Acquire));
    assert_eq!((rig.shared.position(), rig.shared.is_playing()), (60, false));
    rig.shared.play();
    assert_eq!(rig.indices(3), vec![0, 1, 2]);
    assert_eq!(rig.shared.position(), 3);
}

#[test]
fn callback_never_allocates_or_frees() {
    let mut rig = Rig::with_ramp(300);
    rig.shared.set_loop(true, 10, 50);
    rig.shared.play();
    let replacement = ramp(48_000, 200);
    let mut out = vec![0.0f32; 128 * 2];
    let mut out_i16 = vec![0i16; 128 * 2];
    // The probe itself works: a heap allocation on this thread is counted.
    let probe_before = alloc_probe::operations();
    drop(std::hint::black_box(vec![1u8; 64]));
    assert!(alloc_probe::operations() >= probe_before + 2);
    let before = alloc_probe::operations();
    // First callback picks up the buffer; then loop wraps.
    for _ in 0..8 {
        render(&rig.shared, &mut rig.local, &mut out, 2);
    }
    let after_looping = alloc_probe::operations();
    rig.shared.install(replacement);
    rig.shared.set_loop(false, 0, 0);
    let before_swap = alloc_probe::operations();
    // Buffer swap, play to the end, stop, then idle silence.
    for _ in 0..8 {
        render(&rig.shared, &mut rig.local, &mut out_i16, 2);
    }
    let after_end = alloc_probe::operations();
    assert_eq!(after_looping - before, 0, "heap use while looping");
    assert_eq!(after_end - before_swap, 0, "heap use across a buffer swap and the end of the buffer");
    assert!(!rig.shared.is_playing());
    assert_eq!(rig.shared.position(), 200);
}

#[test]
fn device_layouts_gain_and_damaged_samples() {
    let buf = Arc::new(AudioBuffer {
        sample_rate: 48_000,
        channels: 2,
        data: vec![0.5, -0.25, f32::NAN, f32::INFINITY, 0.9, -0.9, 0.125, 0.25],
    });
    let shared = Shared::new();
    shared.install(buf);
    let mut local = CallbackState::default();
    // Mono device: average of left and right.
    shared.play();
    let mut mono = [9.0f32; 4];
    render(&shared, &mut local, &mut mono, 1);
    assert_eq!(mono, [0.125, 0.0, 0.0, 0.1875]);
    // Four-channel device: L, R, then silence; a ragged tail does not panic.
    shared.seek(0);
    shared.play();
    let mut quad = [9.0f32; 4 * 2 + 3];
    render(&shared, &mut local, &mut quad, 4);
    assert_eq!(&quad[..8], &[0.5, -0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(&quad[8..], &[0.9, -0.9, 0.0]);
    // Gain is applied and the result is limited to ±1.
    shared.gain.store(2.0f32.to_bits(), Ordering::Relaxed);
    shared.seek(0);
    shared.play();
    let mut stereo = [9.0f32; 8];
    render(&shared, &mut local, &mut stereo, 2);
    assert_eq!(stereo, [1.0, -0.5, 0.0, 0.0, 1.0, -1.0, 0.25, 0.5]);
    // Integer devices get scaled samples.
    shared.gain.store(1.0f32.to_bits(), Ordering::Relaxed);
    shared.seek(0);
    shared.play();
    let mut ints = [7i16; 4];
    render(&shared, &mut local, &mut ints, 2);
    assert_eq!(ints, [16_384, -8_192, 0, 0]);
    // A zero-length callback is harmless.
    render::<f32>(&shared, &mut local, &mut [], 2);
}

#[test]
fn load_converts_to_the_device_rate_and_stereo() {
    // 1 s of 44.1 kHz mono on a 48 kHz device.
    let frames = 44_100usize;
    let data: Vec<f32> =
        (0..frames).map(|i| (0.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 44_100.0).sin()) as f32).collect();
    let source = Arc::new(AudioBuffer::from_mono(44_100, data));
    let ready = prepare(Arc::clone(&source), 48_000).unwrap();
    assert_eq!((ready.sample_rate, ready.channels, ready.frames()), (48_000, 2, 48_000));
    assert!(ready.data.chunks(2).all(|f| f[0] == f[1]), "mono is duplicated to both channels");
    assert!((ready.rms() - source.rms()).abs() < 1e-3, "level {} -> {}", source.rms(), ready.rms());
    // The transport then counts in device frames: 0.5 s is frame 24 000.
    let shared = Shared::new();
    shared.install(ready);
    assert_eq!(shared.loaded_frames(), Some(48_000));
    shared.seek(seconds_to_frames(0.5, 48_000));
    assert_eq!(shared.position(), 24_000);
    // Already in the device format: shared, not copied.
    let native = ramp(48_000, 10);
    assert!(Arc::ptr_eq(&prepare(Arc::clone(&native), 48_000).unwrap(), &native));
    // Device rate but more than two channels: the first two are kept.
    let three = Arc::new(AudioBuffer { sample_rate: 48_000, channels: 3, data: vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6] });
    assert_eq!(prepare(three, 48_000).unwrap().data, vec![0.1, 0.2, 0.4, 0.5]);
    // Degenerate buffers are errors, not panics.
    assert!(matches!(prepare(Arc::new(AudioBuffer::new(0, 2)), 48_000), Err(RbError::InvalidParameter(_))));
    let no_channels = Arc::new(AudioBuffer { sample_rate: 48_000, channels: 0, data: vec![] });
    assert!(matches!(prepare(no_channels, 48_000), Err(RbError::InvalidParameter(_))));
    assert_eq!(prepare(Arc::new(AudioBuffer::new(44_100, 1)), 48_000).unwrap().frames(), 0);
}

#[test]
fn seconds_convert_at_the_device_rate() {
    assert_eq!(seconds_to_frames(0.1, 48_000), 4_800);
    assert_eq!(seconds_to_frames(0.1, 44_100), 4_410);
    assert_eq!(seconds_to_frames(1.0 / 3.0, 48_000), 16_000);
    for bad in [f64::NAN, -1.0, -0.0, f64::NEG_INFINITY] {
        assert_eq!(seconds_to_frames(bad, 48_000), 0);
    }
    assert_eq!(seconds_to_frames(f64::INFINITY, 48_000), POSITION_MASK);
    assert_eq!(seconds_to_frames(1e300, 48_000), POSITION_MASK);
}

/// The callback runs flat out on another thread while the owner issues
/// commands: whatever the interleaving, a command's result must stand.
#[test]
fn owner_commands_always_win_over_a_running_callback() {
    let shared = Arc::new(Shared::new());
    shared.install(ramp(48_000, 4_096));
    let done = Arc::new(AtomicBool::new(false));
    let audio = {
        let shared = Arc::clone(&shared);
        let done = Arc::clone(&done);
        std::thread::spawn(move || {
            let mut local = CallbackState::default();
            let mut out = [0.0f32; 64];
            let mut blocks = 0u64;
            while !done.load(Ordering::Acquire) {
                render(&shared, &mut local, &mut out, 2);
                assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
                blocks += 1;
            }
            blocks
        })
    };
    let mut looping = false;
    for i in 0..20_000u64 {
        if i % 500 == 0 {
            shared.install(ramp(48_000, 2_048 + (i % 1_000) as usize));
        }
        if i % 7 == 0 {
            looping = i % 14 == 0;
            shared.set_loop(looping, 100, 900);
        }
        shared.play();
        std::hint::spin_loop();
        shared.stop();
        let restart = if looping { 100 } else { 0 };
        assert_eq!((shared.position(), shared.is_playing()), (restart, false), "stop must stick (iteration {i})");
        shared.play();
        shared.seek(1_000 + i % 50);
        shared.pause();
        let paused_at = shared.position();
        let frames = shared.loaded_frames().unwrap();
        assert!(paused_at <= frames);
        std::hint::spin_loop();
        assert_eq!(shared.position(), paused_at, "a paused position must not move (iteration {i})");
        assert!(!shared.is_playing());
    }
    done.store(true, Ordering::Release);
    assert!(audio.join().unwrap() > 0);
}

#[test]
fn transport_with_default_device() {
    // No output device (CI): nothing to test, the engine must keep working.
    let player = match Player::new() {
        Ok(player) => player,
        Err(RbError::Audio(_)) => return,
        Err(other) => panic!("a missing device must be RbError::Audio, got {other:?}"),
    };
    let rate = player.sample_rate();
    assert!(rate > 0);
    assert!(player.channels() > 0);
    assert!(!player.has_buffer());
    assert_eq!(player.duration_seconds(), 0.0);
    assert!(!player.is_playing());
    assert!(format!("{player:?}").contains("sample_rate"));

    // Degenerate buffers are rejected, not fatal.
    assert!(player.load(Arc::new(AudioBuffer::new(0, 2))).is_err());
    assert!(!player.has_buffer());

    // A buffer at another rate is converted: durations and positions are
    // in device frames.
    let other_rate = if rate == 44_100 { 48_000 } else { 44_100 };
    player.load(Arc::new(AudioBuffer::silent(other_rate, 2, other_rate as usize / 2))).unwrap();
    assert!(player.has_buffer());
    assert_eq!(player.duration_samples(), u64::from(rate) / 2);
    assert!((player.duration_seconds() - 0.5).abs() < 1e-9, "{}", player.duration_seconds());
    assert_eq!(player.position_samples(), 0);

    player.play();
    assert!(player.is_playing());
    sleep(Duration::from_millis(150));
    let pos = player.position_samples();
    assert!(pos > 0, "position should advance while playing");
    assert!(pos <= player.duration_samples());
    assert_eq!(player.position_seconds(), pos as f64 / f64::from(rate));

    player.pause();
    assert!(!player.is_playing());
    let paused_at = player.position_samples();
    sleep(Duration::from_millis(30));
    assert_eq!(player.position_samples(), paused_at, "a paused clock stands still");
    player.seek(0.1);
    assert_eq!(player.position_samples(), (0.1 * f64::from(rate)).round() as u64);
    player.seek(99.0);
    assert_eq!(player.position_samples(), player.duration_samples());
    player.seek(f64::NAN);
    assert_eq!(player.position_samples(), 0);
    player.seek(0.1);
    player.stop();
    assert_eq!(player.position_samples(), 0);
    assert!(!player.is_playing());

    // Looping wraps instead of finishing.
    player.set_loop(true, 0.0, 0.05);
    assert!(player.loop_enabled());
    assert_eq!(player.loop_range_seconds().0, 0.0);
    assert!((player.loop_range_seconds().1 - 0.05).abs() < 1e-4);
    player.play();
    sleep(Duration::from_millis(150));
    assert!(player.is_playing(), "looping playback keeps running");
    let loop_end = (0.05 * f64::from(rate)).round() as u64;
    assert!(player.position_samples() < loop_end, "position {} outside the loop", player.position_samples());
    player.stop();
    assert_eq!(player.position_samples(), 0);
    player.set_loop(false, 0.0, 0.0);

    // Gain controls.
    player.set_gain_db(-6.0);
    assert!((player.gain() - 0.501).abs() < 1e-3);
    player.set_gain(f32::NAN);
    assert_eq!(player.gain(), 0.0);
    player.set_gain_db(f64::INFINITY);
    assert!(player.gain() < 1e-5);
    player.set_gain(1.0);

    // A short mono buffer at the device rate plays to its end and stops.
    player.load(Arc::new(AudioBuffer::silent(rate, 1, rate as usize / 10))).unwrap();
    assert_eq!(player.duration_samples(), u64::from(rate) / 10);
    player.play();
    sleep(Duration::from_millis(200));
    assert!(!player.is_playing());
    assert_eq!(player.position_samples(), player.duration_samples());
    // play() from the end restarts from 0.
    player.play();
    player.pause();
    assert!(player.position_samples() < player.duration_samples());
    assert!(!player.stream_error());

    // The clock handle follows the player and outlives it without running on.
    let clock = player.clock();
    assert_eq!(clock.sample_rate(), rate);
    assert_eq!(clock.duration_samples(), player.duration_samples());
    player.play();
    assert!(clock.is_playing());
    assert_eq!(clock.position_samples() / u64::from(rate), 0);
    drop(player);
    assert!(!clock.is_playing());
}

#[test]
fn clock_handle_reads_the_transport_from_any_thread() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TransportClock>();
    fn assert_send<T: Send>() {}
    assert_send::<Player>();

    let shared = Arc::new(Shared::new());
    let clock = TransportClock { shared: Arc::clone(&shared), sample_rate: 48_000 };
    assert_eq!((clock.duration_samples(), clock.position_samples(), clock.is_playing()), (0, 0, false));
    shared.install(ramp(48_000, 24_000));
    shared.play();
    let mut local = CallbackState::default();
    let mut out = [0.0f32; 2 * 480];
    render(&shared, &mut local, &mut out, 2);
    let seen = std::thread::spawn({
        let clock = clock.clone();
        move || (clock.position_samples(), clock.position_seconds(), clock.is_playing(), clock.duration_seconds())
    })
    .join()
    .unwrap();
    assert_eq!(seen, (480, 0.01, true, 0.5));
    assert_eq!(clock.sample_rate(), 48_000);
    assert!(format!("{clock:?}").contains("480"));
}
