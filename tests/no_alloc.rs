#![cfg(feature = "audio")]

//! Vérifie qu'aucune allocation ni désallocation n'a lieu dans le rendu audio.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use seamless::audio::engine::Engine;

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
