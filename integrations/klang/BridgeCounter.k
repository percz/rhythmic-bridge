// Rhythmic Bridge — Secondary (counter-rhythm) bridge voice for Klang Studio
//
// Load this file in Klang "Synth Studio" on the MIDI track that holds
// Bridge_02_Counter.mid. It is an unpitched hi-hat / filtered-noise
// percussion: noise through a high-pass filter with a short decay, plus an
// optional metallic ring (a square wave at an inharmonic frequency) so it can
// sit anywhere between a closed hat and an FM-style tick. Velocity follows
// the exported MIDI, so accents survive.
//
// Written against the Klang C++ 0.7.x documentation; see README.md.

#include <klang.h>
using namespace klang::optimised;

struct BridgeCounter : Synth {

    struct Voice : Note {
        Noise noise;
        Square ring;
        HPF hpf;
        ADSR env;
        Amplitude level = 1.0;

        event on(Pitch pitch, Amplitude velocity) override {
            // Inharmonic ring frequency, lightly keyed by the incoming note so
            // different MIDI notes give slightly different metallic colours.
            const Frequency base(pitch -> Frequency);
            ring.set(base * 3.37);
            env.set(0.0005, controls[0], 0.0, 0.02);            // "Decay" dial (seconds)
            level = velocity;
        }

        event off(Amplitude velocity) override {
            env.release();
        }

        void process() override {
            param tone = controls[1];                            // "Tone" dial: high-pass cutoff (Hz)
            param metal = controls[2];                           // "Metal" dial: 0 = pure noise, 1 = ringy
            (noise * (1.0 - metal) + ring * metal * 0.5) * env * level >> hpf(tone) >> out;
            if (env.finished())
                stop();
        }
    };

    BridgeCounter() {
        controls = {
            Dial("Decay", 0.01, 0.6, 0.06),      // seconds
            Dial("Tone", 1000, 12000, 7000),     // Hz
            Dial("Metal", 0.0, 1.0, 0.0),
        };
        notes.add<Voice>(8);
    }
};
