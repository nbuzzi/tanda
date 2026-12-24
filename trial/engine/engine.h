/* A stand-in for the engine of a program for streaming. It has a thread of its own and makes events and counters, but captures and
 * sends nothing. It never calls back: everything that it has to say waits until somebody asks with engine_poll.
 *
 * All messages are packed, little-endian, without gaps. Each begins with 8 bytes: u16 kind, u16 size of what follows, u32 number.
 *
 *   to the engine                              from the engine
 *   1 add source   u32 id, u8 kind, text       100 ready     u32 id of the source
 *   2 show source  u32 id, u8 on               101 state     u8 0 off, 1 live
 *   3 level        u32 id, f32 gain, u8 mute   102 counters  u64 frames, u64 bytes, u32 dropped
 *   4 start        u32 kbit, u16 fps, text     103 levels    u16 count, then u32 id, i16 hundredths of a dB each
 *   5 stop                                     104 trouble   i32 code, text
 *
 * A text is u16 bytes and then UTF-8. The number of an event about a command is the number of the command. */
#ifndef ENGINE_H
#define ENGINE_H
#include <stdint.h>
#ifdef _WIN32
#define API __declspec(dllexport)
#else
#define API
#endif

/* Null when it cannot open, and then engine_error() says why. */
API void *engine_open(uint32_t version);
API const char *engine_error(void);
/* 0, or below 0 when the command is not accepted: -1 broken, -2 unknown source, -3 not now, -4 closed. */
API int32_t engine_command(void *engine, const uint8_t *message, uint32_t size);
/* Writes as many whole events as fit and gives back their bytes; 0 when there is nothing. */
API int32_t engine_poll(void *engine, uint8_t *to, uint32_t room);
/* Ends what is going on. Its last events are lost. */
API int32_t engine_close(void *engine);

/* Only to measure what a call costs. */
API void engine_nothing(void);
API uint32_t engine_take(const uint8_t *from, uint32_t size);
API uint32_t engine_give(uint8_t *to, uint32_t size);
#endif
