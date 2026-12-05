/* Rhythmic Bridge engine C ABI (engine/ffi). Commands are UTF-8 JSON; see README.md. */
#ifndef RB_FFI_H
#define RB_FFI_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

void*    rb_engine_new(void);
void     rb_engine_free(void* engine);
/* Returns a JSON response {"ok":true,"result":...} or {"ok":false,"error":"..."}; free with rb_string_free. */
char*    rb_engine_command(void* engine, const char* json_utf8);
void     rb_string_free(char* s);
/* Lock-free transport reads, safe to call every UI frame from any thread. */
uint64_t rb_transport_position(void* engine);     /* frames at rb_transport_sample_rate */
double   rb_transport_seconds(void* engine);
uint32_t rb_transport_sample_rate(void* engine);  /* 0 when there is no audio device */
int32_t  rb_transport_is_playing(void* engine);
double   rb_transport_duration(void* engine);

#ifdef __cplusplus
}
#endif
#endif
