// Times the functions of calls.asm: the best of several runs, in nanoseconds for one call or one turn.
#include <stdio.h>
#include <time.h>
typedef long F(long);
long enter(F *f, long argument, long *context);
#define EACH(X) X(fib_bare) X(fib_overflow) X(fib_register) X(fib_memory) X(fib_carry) X(fib_steps) X(fib_depth_memory) X(fib_depth_register)
#define LOOPS(X) X(loop_none) X(loop_memory) X(loop_register) X(loop_batches) X(loop_none_tight) X(loop_memory_tight) X(loop_register_tight) X(loop_batches_tight)
#define DECLARE(f) F f;
EACH(DECLARE) LOOPS(DECLARE)
static double now(void) { struct timespec t; clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t); return t.tv_sec * 1e9 + t.tv_nsec; }
static void measure(const char *name, F *f, long argument, double units, long want) {
    double best = 1e30; long got = 0;
    for (int i = 0; i < 15; i++) {
        long context[3] = {1L << 60, 1000, 0};
        double start = now(); got = enter(f, argument, context); double t = now() - start;
        if (t < best) best = t;
    }
    printf("%-22s %6.2f ns%s\n", name, best / units, want && got != want ? "  WRONG" : "");
}
int main(void) {
    // fib(32) makes 7,049,155 calls.
#define FIB(f) measure(#f, f, 32, 7049155, 2178309);
    EACH(FIB)
#define LOOP(f) measure(#f, f, 20000000, 20000000, 0);
    LOOPS(LOOP)
}
