#ifndef VOXI_CAPTURE_H
#define VOXI_CAPTURE_H

#include <stdint.h>

typedef struct voxi_capture_session voxi_capture_session;
/* Event kinds 1-5 are stable; kind 6 (deviceObserved) reports a device endpoint.
 * For device observations and device-change boundaries, detail is AudioObjectID.
 *
 * A capture run starts at generation 1. Generation advances by one only after a
 * successful microphone rebind. The microphone DeviceChanged and Gap callbacks
 * for that rebind carry the new generation, and all subsequently accepted PCM
 * from the replacement microphone carries the same generation. PCM from the old
 * stream is suppressed after stop/quiescence and must not be delivered as part of
 * the new generation. System-audio capture remains associated with the current
 * run generation and is not rebound when the microphone changes. */
typedef void (*voxi_capture_event_cb)(void *context, uint32_t kind, uint32_t role, uint64_t timestamp_ns, uint32_t detail, uint32_t channels, uint64_t generation);
typedef void (*voxi_capture_pcm_cb)(void *context, uint32_t role, const float *samples, uint32_t sample_count, uint64_t timestamp_ns, uint64_t generation);

voxi_capture_session *voxi_capture_create(void *context, voxi_capture_event_cb event_callback, voxi_capture_pcm_cb pcm_callback);
int32_t voxi_capture_start(voxi_capture_session *session);
/* Returns zero only after capture callbacks are quiescent. On a non-zero return,
 * the caller must retain both this session and its callback context and may retry. */
int32_t voxi_capture_stop(voxi_capture_session *session);
/* The caller must pass only a session whose voxi_capture_stop call returned zero.
 * This function does not stop capture; destroying a non-quiescent session is invalid. */
void voxi_capture_destroy(voxi_capture_session *session);

#endif
