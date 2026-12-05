// Minimal mock of the Klang API subset used by Bridge_Sequence.k (tests only).
#pragma once
#include <initializer_list>
#include <vector>

namespace klang {
struct Control {
    float value = 0.f;
    operator float() const { return value; }
};
inline Control Dial(const char*, float, float, float initial) { return Control{initial}; }
inline Control Toggle(const char*, bool initial) { return Control{initial ? 1.f : 0.f}; }
struct Controls {
    std::vector<Control> items;
    Controls& operator=(std::initializer_list<Control> list) { items = list; return *this; }
    Control& operator[](int i) { return items[(size_t)i]; }
};
struct SampleRate {
    float f;
    operator float() const { return f; }
};
inline SampleRate fs{48000.f};
namespace Stereo {
struct frame { float l = 0.f, r = 0.f; };
struct Effect {
    frame in, out;
    Controls controls;
    virtual void process() = 0;
    virtual ~Effect() = default;
};
}  // namespace Stereo
namespace optimised { using namespace klang; }
}  // namespace klang
