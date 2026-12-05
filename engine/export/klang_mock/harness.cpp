// Runs the generated Bridge_Sequence.k (force-included) with zero input and
// prints: <first audible sample index> <number of triggered events>.
#include <cmath>
#include <cstdio>
#include <cstdlib>

int main(int argc, char** argv) {
    long n = argc > 1 ? std::atol(argv[1]) : 48000;
    BridgeSequence b;
    b.controls[0].value = 1.f;  // Run
    b.controls[1].value = 1.f;  // Gain
    long first = -1;
    for (long i = 0; i < n; ++i) {
        b.in.l = 0.f;
        b.in.r = 0.f;
        b.process();
        if (first < 0 && std::fabs(b.out.l) + std::fabs(b.out.r) > 1e-4f) first = i;
    }
    std::printf("%ld %d\n", first, b.triggered);
    return 0;
}
