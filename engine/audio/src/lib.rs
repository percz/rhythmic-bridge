//! `rb-audio`: audio file I/O, resampling, waveform overviews, biquad
//! filters and the cpal playback transport for Rhythmic Bridge.
//!
//! * [`load_audio`] / [`audio_info`] / [`save_wav`] — WAV through `hound`,
//!   everything else (AIFF, FLAC, MP3, WAVs hound rejects) through
//!   `symphonia`. Source files are only ever read.
//! * [`resample()`], [`slice()`], [`to_mono`] — buffer utilities (`rubato`
//!   windowed-sinc conversion).
//! * [`overview()`], [`rms_db`], [`peak_db`] — display and level helpers.
//! * [`Biquad`], [`band_filter`] — RBJ biquads and the 4th-order Butterworth
//!   band-pass used for the "filtered preview" of a band.
//! * [`Player`] / [`TransportClock`] — cpal output transport whose sample position is the
//!   authoritative clock for the UI.
//! * [`Capture`] / [`input_devices`] — cpal input recorded into a ring, for
//!   sampling a track that is playing in Ableton Live.
//!
//! Nothing here panics on user input: failures are [`rb_core::RbError`].

#![warn(missing_docs)]

pub mod capture;
pub mod filter;
pub mod load;
pub mod overview;
pub mod player;
pub mod resample;

pub use capture::{input_devices, Capture, InputDevice};
pub use filter::{band_filter, Biquad};
pub use load::{audio_info, load_audio, save_wav, AudioInfo, MAX_LOAD_CHANNELS};
pub use overview::{overview, peak_db, rms_db, MAX_OVERVIEW_BINS};
pub use player::{Player, TransportClock};
pub use resample::{resample, slice, to_mono};

/// The shared contract crate, re-exported so callers can reach its types
/// through `rb_audio::rb_core` without a separate dependency.
pub use rb_core;

/// Test-only allocator that counts heap operations per thread, so tests can
/// prove that the audio callback neither allocates nor frees.
#[cfg(test)]
pub(crate) mod alloc_probe {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static OPERATIONS: Cell<u64> = const { Cell::new(0) };
    }

    fn count() {
        let _ = OPERATIONS.try_with(|c| c.set(c.get() + 1));
    }

    /// Number of alloc/realloc/dealloc calls made by the current thread.
    pub fn operations() -> u64 {
        OPERATIONS.try_with(Cell::get).unwrap_or(0)
    }

    pub struct Counting;

    // SAFETY: every method forwards to `System` unchanged; the counter is a
    // const-initialised thread-local `Cell` that needs no allocation.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count();
            System.alloc(layout)
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            count();
            System.alloc_zeroed(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            count();
            System.dealloc(ptr, layout)
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            count();
            System.realloc(ptr, layout, new_size)
        }
    }

    #[global_allocator]
    static GLOBAL: Counting = Counting;
}
