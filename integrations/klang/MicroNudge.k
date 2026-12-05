// Rhythmic Bridge — MicroNudge for Klang Studio (nash.audio/klang)
//
// A stereo effect for the ORIGINAL tracks: a tiny, sample-accurate delay
// (0–50 ms, fractional) that shifts a track's transients by a few
// milliseconds so they sit on the bridge's rhythmic grid, plus an optional
// echo whose time can be set to the bridge period (e.g. 166.7 ms for a 6 Hz
// rhythm) to fill the gap between the two rhythmic structures.
//
// Rhythmic Bridge's export manifest (bridge_manifest.json, "klang" section)
// suggests nudge values: the offset in ms between the selected source
// component's pulses and the generated grid at the transition point. This is
// a mix-stage effect; it never modifies the artist's audio files or clips.
//
// Written against the Klang C++ 0.7.x documentation (Stereo::Effect,
// Stereo::Delay, Dial); the structure follows the documented PingPong example.

#include <klang.h>
using namespace klang::optimised;

struct MicroNudge : Stereo::Effect {
    Stereo::Delay<9600>  nudge;    // up to 200 ms at 48 kHz
    Stereo::Delay<96000> echo;     // up to 2 s at 48 kHz

    MicroNudge() {
        controls = {
            Dial("Nudge (ms)", 0.0, 50.0, 0.0),      // fractional ms, +1 sample of inherent latency
            Dial("Echo (ms)", 0.0, 1000.0, 166.7),   // set to the bridge period for a rhythmic echo
            Dial("Echo Fdbk", 0.0, 0.9, 0.3),
            Dial("Echo Mix", 0.0, 1.0, 0.0),         // 0 = nudge only
        };
    }

    void process() {
        param nudgeSamples = controls[0] * fs / 1000.0;
        param echoSamples  = controls[1] * fs / 1000.0;
        param feedback     = controls[2];
        param mix          = controls[3];

        // Fractional-delay tap (read before write so a 0 ms setting is 1 sample).
        signal dryL = nudge.l(nudgeSamples);
        signal dryR = nudge.r(nudgeSamples);
        nudge.l << in.l;
        nudge.r << in.r;

        signal wetL = echo.l(echoSamples + 1.0);
        signal wetR = echo.r(echoSamples + 1.0);
        echo.l << dryL + wetL * feedback;
        echo.r << dryR + wetR * feedback;

        dryL * (1.0 - mix) + wetL * mix >> out.l;
        dryR * (1.0 - mix) + wetR * mix >> out.r;
    }
};
