/* The engine of the trial, not changed, and what an app needs around it: a closing function without a parameter, a recording that a second
 * thread writes, and a log of who closed what on which thread. REVIEW_LOG, REVIEW_REC, REVIEW_DO (hang, or slow MS) say what. */
#define _GNU_SOURCE
#include <pthread.h>
#include <errno.h>
#include <unistd.h>
#define engine_open inner_open
#define engine_close inner_close
#include "engine/engine.c"
#undef engine_open
#undef engine_close
static Engine *owned; static pthread_t opener, writer; static FILE *rec; static volatile int over; static volatile long lines;
static void say(const char *t) { FILE *f = fopen(getenv("REVIEW_LOG"), "a"); if (f) { fprintf(f, "%s\n", t); fclose(f); } }
static void *record(void *x) { (void)x; while (!over) { fprintf(rec, "frame %ld\n", lines++); fflush(rec); usleep(10000); } return 0; }
API void *engine_open(uint32_t v) {
    Engine *e = inner_open(v); if (!e) return e;
    owned = e; opener = pthread_self(); over = 0; lines = 0; rec = fopen(getenv("REVIEW_REC"), "w"); pthread_create(&writer, 0, record, 0); say("open"); return e;
}
static int finish(Engine *e, const char *who) {
    char t[200]; long before = lines; usleep(60000);
    snprintf(t, sizeof t, "%s begins: engine thread %s, recording %s, on the thread of open: %s", who, pthread_tryjoin_np(e->thread, 0) == EBUSY ? "ALIVE" : "GONE", lines > before ? "goes on" : "STANDS", pthread_equal(opener, pthread_self()) ? "yes" : "NO"); say(t);
    const char *d = getenv("REVIEW_DO"); d = d ? d : "";
    if (!strcmp(d, "hang")) for (;;) pause();
    if (!strncmp(d, "slow ", 5)) usleep(1000 * atoi(d + 5));
    over = 1; pthread_join(writer, 0); fputs("END\n", rec); fclose(rec); owned = 0; int r = inner_close(e); say("closed"); return r;
}
API int32_t engine_close(void *e) { if (!e) return -4; return finish(e, "engine_close"); }
/* For `closing fn`: closes what is still open */
API int32_t engine_end(void) { if (!owned) { say("engine_end, nothing is open"); return 0; } return finish(owned, "engine_end"); }
API void engine_block(void) { say("in engine_block"); for (;;) pause(); }
API void engine_crash(void) { *(volatile int *)8 = 1; }
