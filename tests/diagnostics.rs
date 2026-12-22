#![cfg(feature = "audio")]

//! Tests d'intégration de la télémétrie locale (`src/diagnostics.rs`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use rtrb::RingBuffer;
use seamless::audio::engine::Engine;
use seamless::audio::sampler::SamplerSample;
use seamless::diagnostics::{AudioSnapshot, CounterKind, DiagnosticsEvent, DiagnosticsMonitor};
use seamless::dsp::effects::EffectKind;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static DEALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct CountingAllocator;

fn counting() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if counting() {
            let _ = ALLOCATIONS.try_with(|value| value.set(value.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if counting() {
            let _ = DEALLOCATIONS.try_with(|value| value.set(value.get() + 1));
        }
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if counting() {
            let _ = ALLOCATIONS.try_with(|value| value.set(value.get() + 1));
        }
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn start_measure() {
    ALLOCATIONS.with(|value| value.set(0));
    DEALLOCATIONS.with(|value| value.set(0));
    COUNTING.with(|value| value.set(true));
}

fn stop_measure() -> (usize, usize) {
    COUNTING.with(|value| value.set(false));
    (ALLOCATIONS.with(Cell::get), DEALLOCATIONS.with(Cell::get))
}

#[test]
fn snapshot_reports_counters_latency_and_occupied_slots() {
    let (mut engine, mut handle) = Engine::new(48_000.0);
    let (_producer, consumer) = RingBuffer::new(2);
    handle.attach_deck(0, consumer).expect("attach");

    handle.set_deck_effect(0, 0, EffectKind::Filter, 0.5, 0.5);
    handle.set_master_effect(1, EffectKind::Delay, 0.5, 0.5);
    let (tap, _tap_consumer) = RingBuffer::new(16);
    handle.attach_master_tap(0, tap).expect("tap");
    handle.set_master_tap_active(0, true);

    let sample = Arc::new(SamplerSample {
        sample_rate: 48_000,
        bpm: None,
        left: vec![0.25; 10_000],
        right: vec![0.25; 10_000],
    });
    handle
        .set_sampler_sample(0, 0, Some(sample))
        .expect("sample");
    handle.trigger_sampler(0, 0, 1.0).expect("trigger");

    let mut master = vec![0.0; 512];
    let mut cue = vec![0.0; 512];
    engine.render(&mut master, &mut cue);

    let snapshot = AudioSnapshot::capture(&handle);
    assert_eq!(snapshot.buffer_frames, 256);
    assert_eq!(snapshot.sample_rate, 48_000);
    assert_eq!(snapshot.limiter_latency_frames, 72);
    assert_eq!(snapshot.deck_underruns[0], 1);
    assert!(snapshot.deck_playing[0]);
    assert_eq!(snapshot.playing_decks(), 1);
    assert_eq!(snapshot.deck_effect_slots_active, 1);
    assert_eq!(snapshot.master_effect_slots_active, 1);
    assert_eq!(snapshot.master_tap_attached, 1);
    assert_eq!(snapshot.master_tap_active, 1);
    assert!(snapshot.master_tap_overflows[0] > 0);
    assert_eq!(snapshot.sampler_active_pads, 1);
    assert!(!snapshot.sampler_recording);

    let buffer_ms = 256.0 / 48_000.0 * 1_000.0;
    assert!((snapshot.buffer_latency_ms() - buffer_ms).abs() < 1e-3);
    assert!((snapshot.limiter_latency_ms() - 1.5).abs() < 1e-3);
    assert!((snapshot.known_latency_ms() - (buffer_ms + 1.5)).abs() < 1e-3);
    assert!(snapshot.error_total() >= 1);
}

#[test]
fn monitor_journals_engine_counter_deltas() {
    let (_engine, handle) = Engine::new(48_000.0);
    let mut monitor = DiagnosticsMonitor::new();
    assert_eq!(monitor.observe(AudioSnapshot::capture(&handle)), 0);
    assert!(monitor.is_empty());

    let shared = handle.shared();
    shared.report_xrun();
    shared.report_xrun();
    shared.report_cue_overflow();
    shared.report_cue_underrun();
    shared.report_device_error();
    shared.report_cue_overflow();
    let added = monitor.observe(AudioSnapshot::capture(&handle));
    assert_eq!(added, 4);

    let events = monitor.events().collect::<Vec<_>>();
    assert_eq!(
        events[0],
        DiagnosticsEvent {
            kind: CounterKind::Xrun,
            total: 2,
            delta: 2,
            buffer_frames: 0,
            sample_rate: 48_000,
        }
    );
    assert_eq!(events[1].kind, CounterKind::CueOverflow);
    assert_eq!(events[1].delta, 2);
    assert_eq!(events[2].kind, CounterKind::CueUnderrun);
    assert_eq!(events[3].kind, CounterKind::DeviceError);
    assert_eq!(monitor.last().map(|snapshot| snapshot.xruns), Some(2));

    assert_eq!(monitor.observe(AudioSnapshot::capture(&handle)), 0);
}

#[test]
fn capture_and_monitor_do_not_allocate() {
    let (mut engine, handle) = Engine::new(48_000.0);
    let mut master = vec![0.0; 512];
    let mut cue = vec![0.0; 512];
    engine.render(&mut master, &mut cue);

    start_measure();
    let snapshot = AudioSnapshot::capture(&handle);
    let mut monitor = DiagnosticsMonitor::new();
    monitor.observe(snapshot);
    monitor.observe(snapshot);
    let _ = monitor.events().count();
    let (allocations, deallocations) = stop_measure();

    assert_eq!(allocations, 0, "la télémétrie côté UI a alloué");
    assert_eq!(deallocations, 0, "la télémétrie côté UI a désalloué");
}
