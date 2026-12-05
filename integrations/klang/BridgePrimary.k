// Rhythmic Bridge — Primary bridge voice for Klang Studio (nash.audio/klang)
//
// Load this file in Klang "Synth Studio" on the MIDI track that holds
// Bridge_01_Primary.mid (exported by Rhythmic Bridge). The MIDI carries the
// generated Euclidean timing; this synth only shapes the sound, so the
// artist keeps full control of pitch offset, decay, tone and waveform live.
//
// Written against the Klang C++ 0.7.x documentation and examples
// (Synth / Note / ADSR / LPF / Dial / Menu). Klang Studio's live compiler
// will flag any version differences; the structure follows the documented
// "Subtractive" example exactly.

#include <klang.h>
using namespace klang::optimised;

struct BridgePrimary : Synth {

    // One polyphonic voice: triangle or sine pluck with a short decay,
    // matching the engine's built-in audition sound (2 ms attack, ~80 ms decay).
    struct Voice : Note {
        Triangle tri;
        Sine sine;
        LPF lpf;
        ADSR env;
        Amplitude level = 1.0;
        param wave = 0;     // 0 = triangle, 1 = sine (from the "Wave" menu)

        event on(Pitch pitch, Amplitude velocity) override {
            Pitch shifted(pitch.value + controls[1]);          // "Pitch" dial: semitone offset
            const Frequency frequency(shifted -> Frequency);
            tri.set(frequency);
            sine.set(frequency);
            env.set(0.002, controls[0], 0.0, 0.03);             // "Decay" dial (seconds)
            level = velocity;
            wave = controls[3];
        }

        event off(Amplitude velocity) override {
            env.release();
        }

        void process() override {
            param tone = controls[2];                            // "Tone" dial: low-pass cutoff (Hz)
            (tri * (1.0 - wave) + sine * wave) * env * level >> lpf(tone) >> out;
            if (env.finished())
                stop();
        }
    };

    BridgePrimary() {
        controls = {
            Dial("Decay", 0.02, 1.0, 0.08),     // seconds
            Dial("Pitch", -24, 24, 0),          // semitones
            Dial("Tone", 200, 12000, 6000),     // Hz
            Menu("Wave", "Triangle", "Sine"),
        };
        notes.add<Voice>(16);
    }
};
