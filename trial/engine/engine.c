/* See engine.h. Build: sh build.sh */
#define _POSIX_C_SOURCE 200809L
#include "engine.h"
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

enum { SOURCES = 32, QUEUE = 1 << 16, VERSION = 1 };

typedef struct {
    uint32_t id;
    uint8_t on, mute;
    float gain;
} Source;

typedef struct {
    pthread_t thread;
    pthread_mutex_t lock;
    int closing, live;
    Source sources[SOURCES];
    int count;
    uint32_t kbit, last;
    uint16_t fps;
    uint64_t frames, bytes;
    uint32_t dropped;
    struct timespec started;
    uint8_t queue[QUEUE]; /* whole events, one behind the other */
    size_t used;
} Engine;

static const char *problem = "";

static void put16(uint8_t *to, uint32_t x) { to[0] = x; to[1] = x >> 8; }
static void put32(uint8_t *to, uint32_t x) { put16(to, x); put16(to + 2, x >> 16); }
static void put64(uint8_t *to, uint64_t x) { put32(to, x); put32(to + 4, x >> 32); }
static uint32_t get16(const uint8_t *at) { return at[0] | at[1] << 8; }
static uint32_t get32(const uint8_t *at) { return get16(at) | get16(at + 2) << 16; }

/* The lock is held. When nobody asks for a long time, new events are dropped and counted. */
static void event(Engine *e, uint16_t kind, uint32_t number, const uint8_t *body, size_t size) {
    if (e->used + 8 + size > QUEUE) { e->dropped++; return; }
    uint8_t *to = e->queue + e->used;
    put16(to, kind);
    put16(to + 2, size);
    put32(to + 4, number);
    if (size) memcpy(to + 8, body, size);
    e->used += 8 + size;
}

static void trouble(Engine *e, uint32_t number, int32_t code, const char *text) {
    uint8_t body[256];
    size_t size = strlen(text);
    put32(body, code);
    put16(body + 4, size);
    memcpy(body + 6, text, size);
    event(e, 104, number, body, 6 + size);
}

static void state(Engine *e, uint32_t number) {
    uint8_t body = e->live;
    event(e, 101, number, &body, 1);
}

static double since(const struct timespec *from) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (now.tv_sec - from->tv_sec) + (now.tv_nsec - from->tv_nsec) / 1e9;
}

/* Fifty times a second: levels each time, counters each tenth time. */
static void *work(void *with) {
    Engine *e = with;
    struct timespec pause = {0, 20000000};
    for (uint32_t turn = 0;; turn++) {
        nanosleep(&pause, NULL);
        pthread_mutex_lock(&e->lock);
        if (e->closing) { pthread_mutex_unlock(&e->lock); return NULL; }
        uint8_t body[2 + SOURCES * 6];
        int shown = 0;
        for (int i = 0; i < e->count; i++) {
            Source *s = &e->sources[i];
            if (!s->on) continue;
            int peak = s->mute || s->gain <= 0 ? -9600 : -600 - (int)((turn * 37 + s->id * 101) % 1200) + (int)((s->gain - 1) * 600);
            put32(body + 2 + shown * 6, s->id);
            put16(body + 6 + shown * 6, (uint32_t)peak);
            shown++;
        }
        put16(body, shown);
        if (shown) event(e, 103, 0, body, 2 + shown * 6);
        if (e->live) {
            uint64_t frames = since(&e->started) * e->fps;
            e->bytes += (frames - e->frames) * (e->kbit * 125 / e->fps);
            e->frames = frames;
            if (turn % 10 == 0) {
                put64(body, e->frames);
                put64(body + 8, e->bytes);
                put32(body + 16, e->dropped);
                event(e, 102, 0, body, 20);
            }
            /* The address "lost" connects, and breaks after half a second. */
            if (e->last && since(&e->started) > 0.5) {
                e->live = 0;
                trouble(e, e->last, -20, "the server closed the connection");
                state(e, e->last);
            }
        }
        pthread_mutex_unlock(&e->lock);
    }
}

void *engine_open(uint32_t version) {
    if (version != VERSION) { problem = "this engine speaks version 1"; return NULL; }
    Engine *e = calloc(1, sizeof *e);
    if (!e) { problem = "no memory"; return NULL; }
    pthread_mutex_init(&e->lock, NULL);
    if (pthread_create(&e->thread, NULL, work, e)) { problem = "no thread"; free(e); return NULL; }
    problem = "";
    return e;
}

const char *engine_error(void) { return problem; }

/* Is there a whole text in the last `size` bytes? */
static int text(const uint8_t *at, size_t size) { return size >= 2 && get16(at) == size - 2; }

static int32_t command(Engine *e, uint32_t kind, uint32_t number, const uint8_t *body, size_t size) {
    Source *s = NULL;
    if (kind >= 1 && kind <= 3) {
        if (size < 5) return -1;
        for (int i = 0; i < e->count; i++) if (e->sources[i].id == get32(body)) s = &e->sources[i];
        if (kind != 1 && !s) return -2;
    }
    switch (kind) {
    case 1:
        if (!text(body + 5, size - 5) || s || e->count == SOURCES) return -1;
        e->sources[e->count++] = (Source){get32(body), 0, 0, 1};
        event(e, 100, number, body, 4);
        return 0;
    case 2:
        s->on = body[4] != 0;
        return 0;
    case 3:
        if (size != 9) return -1;
        memcpy(&s->gain, body + 4, 4);
        s->mute = body[8];
        return 0;
    case 4:
        if (size < 8 || !text(body + 6, size - 6) || !get16(body + 4)) return -1;
        if (e->live) return -3;
        if (size == 8) { trouble(e, number, -10, "no address to send to"); return 0; }
        e->kbit = get32(body);
        e->fps = get16(body + 4);
        e->last = size == 12 && !memcmp(body + 8, "lost", 4) ? number : 0;
        e->frames = e->bytes = 0;
        e->live = 1;
        clock_gettime(CLOCK_MONOTONIC, &e->started);
        state(e, number);
        return 0;
    case 5:
        if (!e->live) return -3;
        e->live = 0;
        state(e, number);
        return 0;
    }
    return -1;
}

int32_t engine_command(void *engine, const uint8_t *message, uint32_t size) {
    Engine *e = engine;
    if (!e) return -4;
    if (size < 8 || get16(message + 2) != size - 8) return -1;
    pthread_mutex_lock(&e->lock);
    int32_t back = command(e, get16(message), get32(message + 4), message + 8, size - 8);
    pthread_mutex_unlock(&e->lock);
    return back;
}

int32_t engine_poll(void *engine, uint8_t *to, uint32_t room) {
    Engine *e = engine;
    if (!e) return -4;
    pthread_mutex_lock(&e->lock);
    size_t size = 0;
    while (size < e->used) {
        size_t next = size + 8 + get16(e->queue + size + 2);
        if (next > room) break;
        size = next;
    }
    memcpy(to, e->queue, size);
    memmove(e->queue, e->queue + size, e->used - size);
    e->used -= size;
    pthread_mutex_unlock(&e->lock);
    return size;
}

int32_t engine_close(void *engine) {
    Engine *e = engine;
    if (!e) return -4;
    pthread_mutex_lock(&e->lock);
    e->closing = 1;
    pthread_mutex_unlock(&e->lock);
    pthread_join(e->thread, NULL);
    pthread_mutex_destroy(&e->lock);
    free(e);
    /* So that a test can see that it was closed. */
    const char *file = getenv("ENGINE_CLOSED");
    FILE *f = file ? fopen(file, "w") : NULL;
    if (f) { fputs("closed\n", f); fclose(f); }
    return 0;
}

void engine_nothing(void) {}

uint32_t engine_take(const uint8_t *from, uint32_t size) { return size ? from[0] + from[size - 1] : 0; }

/* Touches the first and the last byte only, so that the cost of the call is seen and not the one of the work. */
uint32_t engine_give(uint8_t *to, uint32_t size) {
    if (size) { to[0]++; to[size - 1]++; }
    return size;
}
