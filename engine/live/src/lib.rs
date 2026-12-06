//! `rb-live`: an optional link to Ableton Live on the same Mac.
//!
//! The "Rhythmic Bridge Link" Max for Live device ([`device`]) reports the
//! set's tempo, tracks, clips (with their audio files), playing slots and
//! meters as OSC over UDP on localhost; [`LiveLink`] receives that and sends
//! back clip launches. No Python, no network beyond 127.0.0.1, and Live's
//! audio files are only ever read.

pub mod device;
pub mod link;
pub mod osc;

pub use link::{LiveClip, LiveDevice, LiveLink, LiveRecording, LiveSong, LiveState, LiveTrack, LISTEN_PORT, SEND_PORT, TIMEOUT};
