#pragma once
#include <android/native_window.h>
#include <media/NdkMediaFormat.h>
#include <sys/types.h>
typedef struct AMediaCodec AMediaCodec;
typedef int media_status_t;
#define AMEDIA_OK 0
#define AMEDIACODEC_INFO_TRY_AGAIN_LATER (-1)
#define AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED (-2)
#define AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED (-3)
typedef struct {
    int32_t offset, size;
    int64_t presentationTimeUs;
    uint32_t flags;
} AMediaCodecBufferInfo;
AMediaCodec *AMediaCodec_createCodecByName(const char *name);
AMediaCodec *AMediaCodec_createDecoderByType(const char *mime);
media_status_t AMediaCodec_configure(AMediaCodec *c, const AMediaFormat *f, ANativeWindow *w,
                                     void *crypto, uint32_t flags);
media_status_t AMediaCodec_start(AMediaCodec *c);
media_status_t AMediaCodec_stop(AMediaCodec *c);
media_status_t AMediaCodec_delete(AMediaCodec *c);
ssize_t AMediaCodec_dequeueInputBuffer(AMediaCodec *c, int64_t timeout_us);
uint8_t *AMediaCodec_getInputBuffer(AMediaCodec *c, size_t idx, size_t *cap);
media_status_t AMediaCodec_queueInputBuffer(AMediaCodec *c, size_t idx, off_t off, size_t len,
                                            uint64_t pts_us, uint32_t flags);
ssize_t AMediaCodec_dequeueOutputBuffer(AMediaCodec *c, AMediaCodecBufferInfo *info,
                                        int64_t timeout_us);
media_status_t AMediaCodec_releaseOutputBuffer(AMediaCodec *c, size_t idx, _Bool render);
AMediaFormat *AMediaCodec_getOutputFormat(AMediaCodec *c);
