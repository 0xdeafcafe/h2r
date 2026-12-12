#pragma once
#include <stddef.h>
#include <stdint.h>
typedef struct AMediaFormat AMediaFormat;
#define AMEDIAFORMAT_KEY_MIME "mime"
#define AMEDIAFORMAT_KEY_WIDTH "width"
#define AMEDIAFORMAT_KEY_HEIGHT "height"
#define AMEDIAFORMAT_KEY_MAX_INPUT_SIZE "max-input-size"
AMediaFormat *AMediaFormat_new(void);
void AMediaFormat_delete(AMediaFormat *f);
void AMediaFormat_setString(AMediaFormat *f, const char *k, const char *v);
void AMediaFormat_setInt32(AMediaFormat *f, const char *k, int32_t v);
void AMediaFormat_setBuffer(AMediaFormat *f, const char *k, const void *d, size_t n);
int AMediaFormat_getInt32(AMediaFormat *f, const char *k, int32_t *out);
