#![cfg(feature = "audio")]

//! Vérifie qu'aucune allocation ni désallocation n'a lieu dans le rendu audio.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f32::consts::TAU;
use std::sync::Arc;

use seamless::audio::engine::Engine;
use seamless::audio::stretch;
use seamless::deck::PlaybackControl;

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
fn engine_render_does_not_allocate() {
    let (mut engine, _handle) = Engine::new(48_000.0);
    let mut master = vec![0.0_f32; 512];
    let mut cue = vec![0.0_f32; 512];
    start_measure();
    for _ in 0..1_000 {
        engine.render(&mut master, &mut cue);
    }
    let (allocations, deallocations) = stop_measure();
    assert_eq!(allocations, 0, "le callback audio a alloué");
    assert_eq!(deallocations, 0, "le callback audio a désalloué");
}

#[test]
fn attach_and_stop_do_not_deallocate_in_callback() {
    let (mut engine, mut handle) = Engine::new(48_000.0);
    let (producer, consumer) = rtrb::RingBuffer::new(8);
    drop(producer);
    let mut master = vec![0.0_f32; 512];
    let mut cue = vec![0.0_f32; 512];
    handle.attach_deck(0, consumer).expect("attach");
    start_measure();
    engine.render(&mut master, &mut cue);
    handle.stop(0).expect("stop");
    engine.render(&mut master, &mut cue);
    let (allocations, deallocations) = stop_measure();
    assert_eq!(allocations, 0);
    assert_eq!(deallocations, 0);
    start_measure();
    handle.drain_retired();
    let (_, deallocations_after) = stop_measure();
    assert!(deallocations_after > 0);
}

#[test]
fn engine_render_with_active_effects_does_not_allocate() {
    use seamless::dsp::effects::EffectKind;

    let (mut engine, handle) = Engine::new(48_000.0);
    for slot in 0..3 {
        let kind = [EffectKind::Filter, EffectKind::Echo, EffectKind::Bitcrusher][slot];
        handle.set_deck_effect(0, slot, kind, 0.8, 1.0);
        handle.set_deck_effect(1, slot, EffectKind::Flanger, 0.8, 1.0);
        handle.set_master_effect(slot, kind, 0.8, 1.0);
    }
    let mut master = vec![0.0_f32; 512];
    let mut cue = vec![0.0_f32; 512];
    engine.render(&mut master, &mut cue);
    start_measure();
    for _ in 0..100 {
        engine.render(&mut master, &mut cue);
    }
    let (allocations, deallocations) = stop_measure();
    assert_eq!(allocations, 0, "le callback audio a alloué avec les effets");
    assert_eq!(
        deallocations, 0,
        "le callback audio a désalloué avec les effets"
    );
}

#[test]
fn engine_render_with_stretch_worker_does_not_allocate() {
    const SAMPLE_RATE: u32 = 48_000;
    const SOURCE_FRAMES: usize = 24_000;
    let (mut source_producer, source_consumer) = rtrb::RingBuffer::<f32>::new(SOURCE_FRAMES * 2);
    for frame in 0..SOURCE_FRAMES {
        let phase = TAU * 440.0 * frame as f32 / SAMPLE_RATE as f32;
        let sample = phase.sin() * 0.1;
        source_producer.push(sample).expect("push left");
        source_producer.push(sample).expect("push right");
    }
    let control = Arc::new(PlaybackControl::new());
    let (consumer, worker) =
        stretch::spawn(source_consumer, SAMPLE_RATE, Arc::clone(&control)).expect("spawn");
    let (mut engine, mut handle) = Engine::new(SAMPLE_RATE as f32);
    handle.attach_deck(0, consumer).expect("attach");
    let mut master = vec![0.0_f32; 1_024];
    let mut cue = vec![0.0_f32; 1_024];
    for _ in 0..20 {
        engine.render(&mut master, &mut cue);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    start_measure();
    for _ in 0..100 {
        engine.render(&mut master, &mut cue);
    }
    let (allocations, deallocations) = stop_measure();
    worker.stop();
    drop(source_producer);
    assert_eq!(allocations, 0, "le callback audio a alloué avec le stretch");
    assert_eq!(
        deallocations, 0,
        "le callback audio a désalloué avec le stretch"
    );
}

#[test]
fn engine_render_with_active_sampler_does_not_allocate() {
    use seamless::audio::sampler::{PadConfig, PadMode, SamplerSample};

    let (mut engine, mut handle) = Engine::new(48_000.0);
    let sample = Arc::new(SamplerSample::from_mono(
        48_000,
        Some(120.0),
        &vec![0.1; 4_096],
    ));
    handle
        .set_sampler_sample(0, 0, Some(sample))
        .expect("sample");
    handle
        .set_sampler_config(
            0,
            0,
            PadConfig {
                mode: PadMode::Loop,
                ..PadConfig::default()
            },
        )
        .expect("config");
    handle.trigger_sampler(0, 0, 1.0).expect("trigger");
    let mut master = vec![0.0_f32; 512];
    let mut cue = vec![0.0_f32; 512];
    engine.render(&mut master, &mut cue);
    start_measure();
    for _ in 0..100 {
        engine.render(&mut master, &mut cue);
    }
    let (allocations, deallocations) = stop_measure();
    assert_eq!(allocations, 0, "le callback audio a alloue avec le sampler");
    assert_eq!(
        deallocations, 0,
        "le callback audio a desalloue avec le sampler"
    );
}

#[test]
fn engine_render_with_master_tap_does_not_allocate() {
    let (mut engine, mut handle) = Engine::new(48_000.0);
    let (producer, consumer) = rtrb::RingBuffer::<f32>::new(131_072);
    handle.attach_master_tap(0, producer).expect("attach tap");
    handle.set_master_tap_active(0, true);
    let mut master = vec![0.0_f32; 512];
    let mut cue = vec![0.0_f32; 512];
    engine.render(&mut master, &mut cue);
    start_measure();
    for _ in 0..100 {
        engine.render(&mut master, &mut cue);
    }
    let (allocations, deallocations) = stop_measure();
    assert_eq!(
        allocations, 0,
        "le callback audio a alloué avec la prise master"
    );
    assert_eq!(
        deallocations, 0,
        "le callback audio a désalloué avec la prise master"
    );
    handle.set_master_tap_active(0, false);
    drop(consumer);
    handle.detach_master_tap(0).expect("détache la prise");
    start_measure();
    engine.render(&mut master, &mut cue);
    let (allocations, deallocations) = stop_measure();
    assert_eq!(allocations, 0);
    assert_eq!(deallocations, 0);
    start_measure();
    handle.drain_retired();
    let (_, deallocations_after) = stop_measure();
    assert!(deallocations_after > 0);
}

#[cfg(feature = "controllers")]
#[test]
fn dvs_decoder_process_block_does_not_allocate() {
    use seamless::dvs::{DvsDecoder, TimecodeFormat, TimecodeGenerator};

    let format = TimecodeFormat::Serato;
    let mut decoder = DvsDecoder::new(format, 48_000);
    let mut generator = TimecodeGenerator::new(format, 48_000, 0.5);
    let mut buffer = vec![0.0_f32; 48_000 * 2];
    generator.fill_interleaved(&mut buffer, 1.0, 0.0);
    start_measure();
    let position = decoder.process_block(&buffer);
    let (allocations, deallocations) = stop_measure();
    assert!(position.is_some());
    assert_eq!(allocations, 0, "le décodeur DVS a alloué");
    assert_eq!(deallocations, 0, "le décodeur DVS a désalloué");
}
