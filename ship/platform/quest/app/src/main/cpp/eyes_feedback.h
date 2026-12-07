#ifndef H2QUEST_EYES_FEEDBACK_H
#define H2QUEST_EYES_FEEDBACK_H

#include <stdbool.h>
#include <stdint.h>

struct eyes_ack {
    uint64_t ticket, seq;
    bool valid;
};

// Header and chunk lines are stripped of their CRLF by the stream reader.
bool eyes_ticket_header(const char *line, uint64_t *ticket);
bool eyes_chunk_header(const char *line, uint64_t *size, uint64_t *seq,
                       bool *has_seq);

#endif
